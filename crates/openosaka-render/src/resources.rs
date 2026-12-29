use std::sync::atomic::{AtomicU64, Ordering};

use openosaka_scene::scene::{
    NamedTexture, PreparedDraw, PreparedScene, SceneAssets, ShaderFamily, TextBalloon, VertexSource,
};
use wgpu::util::DeviceExt;

use crate::{
    RGBA_BYTES, RenderError, SceneQuality, SceneTextures, TextureCompression,
    baked_shadows::corrected_room_vertices,
    balloon,
    card::CardTexture,
    constants::{DRAW_BLOCK_BYTES, FRAME_BLOCK_BYTES, PALETTE_BYTES, ROW_BYTES},
    context::with_error_scopes,
    effects::{EffectTarget, Effects},
    pipelines::{
        PipelineSet, SceneLights, TRIANGLE_LIST, create_clamp_sampler, create_scene_pipelines, draw_layout,
        frame_bind_layout, scene_bind_layout, vertex_stride,
    },
    shadow::{ShadowPass, shadow_bind_layout},
    transcode::{Prepared, for_each_ordered, prepare_texture},
    uploads::Uploads,
    validate::validate_draw,
};

static NEXT_RESOURCES_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct GpuTexture {
    texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    /// Texel bytes of the levels uploaded.
    bytes: u64,
    /// Uploaded as BC7 (else RGBA8).
    compressed: bool,
    /// Sampled clamped to the edge, not repeated.
    pub(crate) edge_clamped: bool,
}

impl GpuTexture {
    pub(crate) fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }
}

pub(crate) struct IndexBuffer {
    pub(crate) buffer: wgpu::Buffer,
    pub(crate) count: u32,
}

pub(crate) struct GeometryBuffers {
    pub(crate) vertex: wgpu::Buffer,
    pub(crate) vertex_count: u32,
    pub(crate) stride: usize,
    pub(crate) index: IndexBuffer,
}

/// Everything a scene draws from that does not depend on the surface: pipelines, textures, geometry buffers.
/// Shared by every presenter of one [`crate::GpuContext`]; per-presenter state lives in `UniformSlots`.
pub(crate) struct SceneResources {
    /// Unique per built instance; `UniformSlots` record it so they never outlive the resources they bind.
    pub(crate) id: u64,
    /// The pipelines of passes with one sample per pixel (the interface's pass over the stage).
    pub(crate) pipelines: PipelineSet,
    /// The same pipelines for the multisampled scene pass; `None` with one sample per pixel, where `pipelines` serve it.
    multisampled_pipelines: Option<PipelineSet>,
    depth_format: wgpu::TextureFormat,
    mip_bias: i32,
    pub(crate) shadow: Option<ShadowPass>,
    shadow_layout: Option<wgpu::BindGroupLayout>,
    has_list_pipelines: bool,
    has_light_pipelines: bool,
    /// The mods' shaders, compiled for these resources.
    pub(crate) effects: Effects,
    /// The samples per pixel of the scene pass these resources were built for.
    pub(crate) samples: u32,
    pub(crate) scene_layout: wgpu::BindGroupLayout,
    pub(crate) frame_layout: wgpu::BindGroupLayout,
    /// Linear repeat sampler of the scene textures, which tile (see `SceneResources::new`).
    pub(crate) sampler: wgpu::Sampler,
    /// Linear clamp sampler of the textures marked `edge_clamped`.
    pub(crate) clamp_sampler: wgpu::Sampler,
    /// By index in the catalogue, the composed balloons after it. An interface texture is uploaded when a draw first
    /// names it: the shop's, the ending's and the menu's screens are most of the catalogue's pixels and seldom shown.
    /// A balloon is composed then, once.
    pub(crate) textures: Vec<Option<GpuTexture>>,
    /// Whether textures that can be are uploaded as BC7.
    bc7: bool,
    /// The composed card of the TV's name plate, when the scene has one.
    card: Option<CardTexture>,
    pub(crate) geometry_buffers: Vec<Vec<Option<GeometryBuffers>>>,
    /// GPU buffers of generated geometry (no HGM source): the balloon triangle.
    pub(crate) generated: Option<GeometryBuffers>,
    /// GPU buffers of the speech balloon's quad, made by the first frame that draws it.
    pub(crate) speech: Option<GeometryBuffers>,
    generated_tip_words: Option<[u32; 2]>,
    pub(crate) uniform_stride: u64,
    /// Offset of the bone palette binding in a presenter's frame buffer: the frame constants rounded up to the
    /// device's uniform offset alignment.
    pub(crate) frame_palette_offset: u64,
    /// Rows between two valid palette window offsets: the device's uniform offset alignment in palette rows.
    pub(crate) palette_align_rows: usize,
    pub(crate) draw_capacity: usize,
    uploaded_cloth_revision: Option<(u64, u64)>,
    validated_revision: Option<(u64, u64)>,
}

impl SceneResources {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        depth_format: wgpu::TextureFormat,
        samples: u32,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        quality: SceneQuality,
    ) -> Result<Self, RenderError> {
        with_error_scopes(device, "creating renderer resources", || {
            Self::build(device, queue, depth_format, samples, assets, scene, quality)
        })
    }

    fn build(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        depth_format: wgpu::TextureFormat,
        samples: u32,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        quality: SceneQuality,
    ) -> Result<Self, RenderError> {
        if scene.draws.is_empty() {
            return Err(RenderError("prepared scene contains no source draws".into()));
        }
        if assets.textures.is_empty() {
            return Err(RenderError("resolved source texture catalog is empty".into()));
        }
        let limits = device.limits();
        for (what, bytes) in
            [("draw block", DRAW_BLOCK_BYTES), ("frame constants", FRAME_BLOCK_BYTES), ("bone palette", PALETTE_BYTES)]
        {
            if bytes > limits.max_uniform_buffer_binding_size {
                return Err(RenderError(format!(
                    "device uniform binding limit {} is below the source {what} size {bytes}",
                    limits.max_uniform_buffer_binding_size
                )));
            }
        }
        let alignment = u64::from(limits.min_uniform_buffer_offset_alignment.max(1));
        let uniform_stride =
            align_up(DRAW_BLOCK_BYTES, alignment).ok_or_else(|| RenderError("uniform stride overflow".into()))?;
        let frame_palette_offset = align_up(FRAME_BLOCK_BYTES, alignment)
            .ok_or_else(|| RenderError("frame palette offset overflow".into()))?;
        // Every source submesh can become a draw when traversal gates change, so the dynamic
        // uniform buffer covers all of them, not only the first prepared scene's draws.
        let draw_capacity = assets.draw_capacity().max(scene.draws.len());
        let uniform_bytes = uniform_stride
            .checked_mul(draw_capacity as u64)
            .ok_or_else(|| RenderError("uniform buffer size overflow".into()))?;
        if uniform_bytes > limits.max_buffer_size {
            return Err(RenderError(format!(
                "source constant buffer size {uniform_bytes} exceeds device limit {}",
                limits.max_buffer_size
            )));
        }
        let last_dynamic_offset = uniform_stride
            .checked_mul((draw_capacity - 1) as u64)
            .ok_or_else(|| RenderError("last dynamic uniform offset overflow".into()))?;
        if last_dynamic_offset > u64::from(u32::MAX) {
            return Err(RenderError(format!(
                "last dynamic uniform offset {last_dynamic_offset} exceeds wgpu's u32 offset limit"
            )));
        }
        usize::try_from(uniform_bytes)
            .map_err(|_| RenderError("uniform buffer does not fit host address space".into()))?;

        let scene_layout = scene_bind_layout(device);
        let frame_layout = frame_bind_layout(device);
        let shadow_layout = quality.room_shadows.then(|| shadow_bind_layout(device));
        let shadow = quality.room_shadows.then(|| ShadowPass::new(device, assets, quality.inspect_shadows));
        let mip_bias = if quality.mipmaps { quality.mip_bias_milli } else { 0 };
        // The scene pass draws at `samples` per pixel, the interface's pass over the stage at one.
        let sample_counts: &[u32] = if samples > 1 { &[1, samples] } else { &[1] };
        let mut sets = create_scene_pipelines(
            device,
            depth_format,
            &scene_layout,
            &frame_layout,
            mip_bias,
            shadow_layout.as_ref(),
            sample_counts,
            &[false],
            SceneLights::Source,
        )
        .into_iter();
        let draws = sets.next().ok_or_else(|| RenderError("no scene pipelines were created".into()))?;
        let pipelines = PipelineSet { draws, ..PipelineSet::default() };
        let multisampled_pipelines = sets.next().map(|draws| PipelineSet { draws, ..PipelineSet::default() });
        let mut effects = Effects::new(
            device,
            &assets.effects,
            &assets.assets,
            &|name| assets.texture_index(name),
            &EffectTarget {
                depth_format,
                samples,
                mip_bias_milli: mip_bias,
                scene_layout: &scene_layout,
                frame_layout: &frame_layout,
                shadow_layout: shadow_layout.as_ref(),
            },
            quality.mod_shaders,
        );
        // CONFIRMED in the original's effective pipeline: every texture is bound with mip count 1, so it samples
        // level 0 only. `mipmaps=off` keeps exactly that: one uploaded level, `lod_max_clamp` 0 and no
        // anisotropy. `mipmaps=on` is opt-in: scene textures upload the content's whole
        // chain and the sampler may reach every level (trilinear, anisotropic up to `graphics.anisotropy`); UI and mask
        // textures stay one level, so the shared sampler still reads their level 0 only.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(if quality.mipmaps {
                "source mip chain linear repeat sampler"
            } else {
                "source level-0 linear repeat sampler"
            }),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            lod_min_clamp: 0.0,
            lod_max_clamp: if quality.mipmaps { MAX_LOD_CLAMP } else { 0.0 },
            compare: None,
            anisotropy_clamp: if quality.mipmaps { u16::from(quality.anisotropy.clamp(1, 16)) } else { 1 },
            border_color: None,
        });
        let clamp_sampler = create_clamp_sampler(device);
        // The device has the feature only when the context asked for it ([`crate::context::wants_bc`]); a scene sampled
        // with compression off never uses it.
        let bc7 = quality.compression == TextureCompression::Auto
            && device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let mut textures = Vec::with_capacity(assets.textures.len());
        let mut staged = 0usize;
        // The renderer owns the pixels: decoded (or transcoded to BC7) on worker threads, written to the GPU here in
        // catalogue order and dropped, so a simulation that never draws holds none and a rebuilt context reads the
        // scene's texture files again.
        let maps_read = effects.has_materials();
        for_each_ordered(
            &assets.textures,
            |texture| {
                let drawn = !texture.ui && (!texture.map || maps_read);
                drawn.then(|| prepare_texture(texture, bc7, quality.mipmaps))
            },
            |index, prepared| {
                let Some(prepared) = prepared else {
                    textures.push(None);
                    return Ok(());
                };
                let texture = &assets.textures[index];
                let uploaded = upload_prepared(device, queue, &limits, texture, prepared?, quality.mipmaps)?;
                staged += uploaded.bytes as usize;
                textures.push(Some(uploaded));
                if staged >= UPLOAD_BATCH_BYTES {
                    flush_uploads(device, queue)?;
                    staged = 0;
                }
                Ok::<(), RenderError>(())
            },
        )?;

        effects.bind_maps(device, &sampler, |map| Some(&textures.get(map)?.as_ref()?.view));
        textures.resize_with(assets.textures.len() + assets.balloons.len(), || None);

        let geometry_buffers: Vec<Vec<Option<GeometryBuffers>>> = assets
            .assets
            .iter()
            .map(|asset| {
                let mut buffers = Vec::new();
                buffers.resize_with(asset.model.geometries.len(), || None);
                buffers
            })
            .collect();
        let mut resources = Self {
            id: NEXT_RESOURCES_ID.fetch_add(1, Ordering::Relaxed),
            pipelines,
            multisampled_pipelines,
            depth_format,
            mip_bias,
            shadow,
            shadow_layout,
            has_list_pipelines: false,
            has_light_pipelines: false,
            effects,
            samples,
            scene_layout,
            frame_layout,
            sampler,
            clamp_sampler,
            textures,
            bc7,
            card: CardTexture::new(assets)?,
            geometry_buffers,
            generated: None,
            speech: None,
            generated_tip_words: None,
            uniform_stride,
            frame_palette_offset,
            palette_align_rows: usize::try_from(alignment).unwrap_or(usize::MAX).div_ceil(ROW_BYTES).max(1),
            draw_capacity,
            uploaded_cloth_revision: None,
            validated_revision: None,
        };
        resources.prepare_frame(device, queue, assets, scene)?;
        Ok(resources)
    }

    /// The pipelines for the scene pass, which draws at the context's sample count.
    pub(crate) fn scene_pass_pipelines(&self) -> &PipelineSet {
        self.multisampled_pipelines.as_ref().unwrap_or(&self.pipelines)
    }

    /// What the scene's textures occupy on the GPU.
    pub(crate) fn texture_stats(&self) -> SceneTextures {
        let uploaded = || self.textures.iter().flatten();
        SceneTextures {
            textures: uploaded().count(),
            compressed: uploaded().filter(|texture| texture.compressed).count(),
            bytes: uploaded().map(|texture| texture.bytes).sum(),
        }
    }

    pub(crate) fn replaces_shadow(&self, draw: &PreparedDraw<'_, '_>) -> bool {
        self.shadow.as_ref().is_some_and(|shadow| shadow.replaces_shadow(draw))
    }

    /// The layout of the scene pass's group 2, with room shadows.
    pub(crate) fn shadow_layout(&self) -> Option<&wgpu::BindGroupLayout> {
        self.shadow_layout.as_ref()
    }

    /// Uploads the geometry and interface textures of draws not seen before (gate changes) and validates the draws,
    /// once per scene revision.
    pub(crate) fn prepare_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
    ) -> Result<(), RenderError> {
        let revision = (scene.producer_id, scene.revision);
        if self.validated_revision != Some(revision) {
            let room_shadows = self.shadow.is_some();
            for draw in &scene.draws {
                if self.replaces_shadow(draw) {
                    continue;
                }
                prepare_geometry(
                    device,
                    queue,
                    assets,
                    draw,
                    &mut self.geometry_buffers,
                    &mut self.generated,
                    &mut self.speech,
                    &mut self.generated_tip_words,
                    room_shadows,
                )?;
                let buffers = draw_buffers(self.generated.as_ref(), self.speech.as_ref(), &self.geometry_buffers, draw);
                validate_draw(scene, draw, self.textures.len(), buffers)?;
                if let Some(slot @ None) = self.textures.get_mut(draw.texture_frame_id) {
                    let limits = device.limits();
                    *slot = Some(match assets.textures.get(draw.texture_frame_id) {
                        Some(texture) => {
                            let prepared = prepare_texture(texture, self.bc7, false)?;
                            upload_prepared(device, queue, &limits, texture, prepared, false)?
                        }
                        // Validated above: every other index is a balloon's.
                        None => upload_balloon(
                            device,
                            queue,
                            &limits,
                            &assets.balloons[draw.texture_frame_id - assets.textures.len()],
                        )?,
                    });
                }
            }
            self.add_pipelines(device, scene)?;
            let set = self.multisampled_pipelines.as_mut().unwrap_or(&mut self.pipelines);
            self.effects.add_pipelines(device, &assets.effects, &scene.draws, &mut set.effects);
            self.validated_revision = Some(revision);
        }
        // After the uploads above: the plate's texture is an interface one.
        if let (Some(card), Some(shown)) = (&mut self.card, &scene.card) {
            card.show(queue, &self.textures, shown);
        }
        Ok(())
    }

    /// Makes the pipelines `scene` needs that no scene needed before: those of triangle lists, and those of the lights
    /// of mods.
    fn add_pipelines(&mut self, device: &wgpu::Device, scene: &PreparedScene<'_, '_>) -> Result<(), RenderError> {
        let new_lists = !self.has_list_pipelines && scene.draws.iter().any(|draw| draw.primitive_type == TRIANGLE_LIST);
        let new_lights = !self.has_light_pipelines && !scene.mod_lights.is_empty();
        if !new_lists && !new_lights {
            return Ok(());
        }
        let sample_counts: &[u32] = if self.samples > 1 { &[1, self.samples] } else { &[1] };
        let has_lists = self.has_list_pipelines || new_lists;
        let (lists, lights) = with_error_scopes(device, "creating scene pipelines", || {
            let lists = new_lists.then(|| {
                create_scene_pipelines(
                    device,
                    self.depth_format,
                    &self.scene_layout,
                    &self.frame_layout,
                    self.mip_bias,
                    self.shadow_layout.as_ref(),
                    sample_counts,
                    &[true],
                    SceneLights::Source,
                )
            });
            // With the lists new to lit resources, only their light pipelines are missing.
            let topologies: &[bool] = match (new_lights, has_lists) {
                (true, true) => &[false, true],
                (true, false) => &[false],
                (false, _) if self.has_light_pipelines && new_lists => &[true],
                (false, _) => &[],
            };
            let lights = (!topologies.is_empty()).then(|| {
                create_scene_pipelines(
                    device,
                    self.depth_format,
                    &self.scene_layout,
                    &self.frame_layout,
                    self.mip_bias,
                    self.shadow_layout.as_ref(),
                    sample_counts,
                    topologies,
                    SceneLights::Mods,
                )
            });
            Ok((lists, lights))
        })?;
        for (set, lists) in self.pipeline_sets().zip(lists.into_iter().flatten()) {
            set.draws.extend(lists);
        }
        for (set, lights) in self.pipeline_sets().zip(lights.into_iter().flatten()) {
            set.lights.extend(lights);
        }
        self.has_list_pipelines = has_lists;
        self.has_light_pipelines |= new_lights;
        Ok(())
    }

    /// The pipeline sets, in the order of the sample counts they are built with.
    fn pipeline_sets(&mut self) -> impl Iterator<Item = &mut PipelineSet> {
        std::iter::once(&mut self.pipelines).chain(self.multisampled_pipelines.iter_mut())
    }

    /// Space for the cloth uploads of this scene in the frame's staging chunk.
    pub(crate) fn cloth_staging_bytes(&self, scene: &PreparedScene<'_, '_>) -> u64 {
        if self.uploaded_cloth_revision == Some((scene.producer_id, scene.revision)) {
            return 0;
        }
        scene
            .draws
            .iter()
            .filter(|draw| draw.vertex_source == VertexSource::DynamicCloth)
            .filter_map(|draw| draw.cloth_index.and_then(|index| scene.cloths.get(index)))
            .map(|cloth| crate::uploads::staging_bytes(cloth.output_vertices().len()))
            .sum()
    }

    /// Uploads the solver output of every dynamic cloth draw unless `scene`'s revision is already on the GPU.
    pub(crate) fn upload_cloth(
        &self,
        uploads: &mut Uploads<'_>,
        scene: &PreparedScene<'_, '_>,
    ) -> Result<bool, RenderError> {
        let scene_revision = (scene.producer_id, scene.revision);
        if self.uploaded_cloth_revision == Some(scene_revision) {
            return Ok(false);
        }
        let mut uploaded = false;
        for draw in &scene.draws {
            if draw.vertex_source != VertexSource::DynamicCloth {
                continue;
            }
            let cloth_index =
                draw.cloth_index.ok_or_else(|| RenderError("type-7 cloth draw has no source solver index".into()))?;
            let cloth = scene
                .cloths
                .get(cloth_index)
                .ok_or_else(|| RenderError(format!("type-7 cloth draw references missing solver {cloth_index}")))?;
            let output = cloth.output_vertices();
            let geometry = self
                .geometry_buffers
                .get(draw.asset_index)
                .and_then(|asset| asset.get(draw.geometry_index))
                .and_then(Option::as_ref)
                .ok_or_else(|| RenderError("type-7 cloth GPU geometry was not preallocated".into()))?;
            if geometry.stride != draw_layout(draw).0
                || usize::try_from(geometry.vertex_count).ok().and_then(|count| count.checked_mul(geometry.stride))
                    != Some(output.len())
            {
                return Err(RenderError(format!(
                    "type-7 cloth GPU geometry {}/{} does not match its {}-byte solver output",
                    draw.asset_index,
                    draw.geometry_index,
                    output.len()
                )));
            }
            uploads.write(&geometry.vertex, output)?;
            uploaded = true;
        }
        Ok(uploaded)
    }

    /// Records that the GPU geometry holds `scene`'s cloth output (after a successful present).
    pub(crate) fn mark_cloth_uploaded(&mut self, scene: &PreparedScene<'_, '_>) {
        self.uploaded_cloth_revision = Some((scene.producer_id, scene.revision));
    }
}

/// GPU buffers of a draw: the balloon's quad or the generated slot for those draws, else its model geometry slot.
pub(crate) fn draw_buffers<'a>(
    generated: Option<&'a GeometryBuffers>,
    speech: Option<&'a GeometryBuffers>,
    geometry_buffers: &'a [Vec<Option<GeometryBuffers>>],
    draw: &PreparedDraw<'_, '_>,
) -> Option<&'a GeometryBuffers> {
    if draw.vertex_source == VertexSource::Speech {
        speech
    } else if draw.generated {
        generated
    } else {
        geometry_buffers.get(draw.asset_index)?.get(draw.geometry_index)?.as_ref()
    }
}

/// Upper bound of the sampler's level of detail with `mipmaps=on`: wgpu's own default, far above any chain
/// (a 16384 px texture has 15 levels).
const MAX_LOD_CLAMP: f32 = 32.0;

/// Levels uploaded for a texture whose content has `mips_available` of them: all of them with `enabled`, else only
/// level 0 (the original's one-level footprint). Never below one.
pub(crate) fn texture_level_count(mips_available: usize, enabled: bool) -> u32 {
    if enabled { u32::try_from(mips_available).unwrap_or(u32::MAX).max(1) } else { 1 }
}

/// Uploads the decoded pixels of the catalogue's `texture`, with its mip chain when `mipmaps` and it is not an interface
/// texture.
fn upload_prepared(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    limits: &wgpu::Limits,
    texture: &NamedTexture,
    prepared: Prepared,
    mipmaps: bool,
) -> Result<GpuTexture, RenderError> {
    let mipmaps = mipmaps && !texture.ui;
    let uploaded = match prepared {
        Prepared::Bc7(blocks) => upload_bc7_texture(device, queue, limits, &texture.name, &blocks, mipmaps)?,
        Prepared::Rgba(pixels) => upload_texture(device, queue, limits, &texture.name, &pixels, mipmaps)?,
    };
    Ok(GpuTexture { edge_clamped: texture.edge_clamped, ..uploaded })
}

/// Composes the picture of `balloon` and uploads it with its mip chain, whatever `graphics.mipmaps` says: the picture
/// is drawn larger than it is shown, and only its own levels keep the reduction smooth.
fn upload_balloon(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    limits: &wgpu::Limits,
    balloon: &TextBalloon,
) -> Result<GpuTexture, RenderError> {
    let picture = balloon::compose(balloon, limits.max_texture_dimension_2d);
    let uploaded = upload_texture(device, queue, limits, &balloon.name, &picture, true)?;
    Ok(GpuTexture { edge_clamped: true, ..uploaded })
}

/// Texture bytes written between queue flushes. Each `write_texture` stages data until submission completes, so
/// flushing in batches bounds transient host-visible staging memory.
pub(crate) const UPLOAD_BATCH_BYTES: usize = 4 * 1024 * 1024;

/// Submits the pending texture writes and waits for them, which releases their staging buffers.
fn flush_uploads(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(), RenderError> {
    queue.submit(std::iter::empty());
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map(drop)
        .map_err(|error| RenderError::context("waiting for texture uploads", error))
}

/// A texel format the scene uploads textures in: its wgpu format and how a level is cut into blocks (a block is one texel
/// of RGBA8, a 4x4 tile of 16 bytes for BC7).
#[derive(Debug, Clone, Copy)]
struct TexelFormat {
    format: wgpu::TextureFormat,
    /// Texels along one side of a block.
    block_side: u32,
    /// Bytes of one block.
    block_bytes: u32,
}

impl TexelFormat {
    /// Linear RGBA8, the pixels the content decodes to.
    const RGBA8: Self = Self { format: wgpu::TextureFormat::Rgba8Unorm, block_side: 1, block_bytes: RGBA_BYTES as u32 };
    /// BC7, linear like the RGBA8 it replaces: blocks of 4x4 texels in 16 bytes, which is what UASTC transcodes to
    /// (`openosaka_content::Bc7Texture`).
    const BC7: Self = Self { format: wgpu::TextureFormat::Bc7RgbaUnorm, block_side: 4, block_bytes: 16 };

    /// Blocks along a side of `texels` texels (a partial block at the edge is a whole one).
    fn blocks(self, texels: u32) -> u32 {
        texels.div_ceil(self.block_side)
    }

    /// Bytes of a level of `width` x `height` texels.
    fn level_bytes(self, width: u32, height: u32) -> u64 {
        u64::from(self.blocks(width)) * u64::from(self.blocks(height)) * u64::from(self.block_bytes)
    }
}

/// Uploads one RGBA8 texture: level 0 only, or with `mipmaps` the content's whole chain
/// ([`texture_level_count`], level `i` is `max(1, w >> i) x max(1, h >> i)`).
pub(crate) fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    limits: &wgpu::Limits,
    name: &str,
    texture: &openosaka_content::DecodedTexture,
    mipmaps: bool,
) -> Result<GpuTexture, RenderError> {
    upload_levels(
        device,
        queue,
        limits,
        name,
        TexelFormat::RGBA8,
        (texture.width, texture.height),
        &texture.mips,
        mipmaps,
    )
}

/// [`upload_texture`] for a texture transcoded to BC7; the device must have been created with
/// `TEXTURE_COMPRESSION_BC`.
pub(crate) fn upload_bc7_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    limits: &wgpu::Limits,
    name: &str,
    texture: &openosaka_content::Bc7Texture,
    mipmaps: bool,
) -> Result<GpuTexture, RenderError> {
    upload_levels(
        device,
        queue,
        limits,
        name,
        TexelFormat::BC7,
        (texture.width, texture.height),
        &texture.mips,
        mipmaps,
    )
}

/// Creates a texture of `format` and writes `levels` into it, level 0 only or (`mipmaps`) every level the content has.
/// A level of a compressed format is written as the blocks that cover it: a 2x2 or 1x1 level is one block, and its copy
/// extent is the block's, which wgpu requires of a compressed copy.
#[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
fn upload_levels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    limits: &wgpu::Limits,
    name: &str,
    format: TexelFormat,
    (width, height): (u32, u32),
    levels: &[Vec<u8>],
    mipmaps: bool,
) -> Result<GpuTexture, RenderError> {
    if width == 0 || height == 0 || width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d
    {
        return Err(RenderError(format!(
            "{name}: invalid or unsupported {:?} texture extent {width}x{height}",
            format.format
        )));
    }
    if !width.is_multiple_of(format.block_side) || !height.is_multiple_of(format.block_side) {
        return Err(RenderError(format!(
            "{name}: {:?} needs a whole number of blocks, not {width}x{height}",
            format.format
        )));
    }
    if levels.is_empty() {
        return Err(RenderError(format!("{name}: texture has no level 0")));
    }
    let count = texture_level_count(levels.len(), mipmaps);
    if count > width.max(height).ilog2() + 1 {
        return Err(RenderError(format!("{name}: {count} levels exceed the mip chain of {width}x{height}")));
    }
    let level_extent = |level: u32| ((width >> level).max(1), (height >> level).max(1));
    for (level, data) in (0..count).zip(levels) {
        let (level_width, level_height) = level_extent(level);
        let expected = format.level_bytes(level_width, level_height);
        if usize::try_from(expected).ok() != Some(data.len()) {
            return Err(RenderError(format!(
                "{name}: level {level} has {} bytes, expected {expected} for {level_width}x{level_height}",
                data.len()
            )));
        }
    }
    let image = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(name),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: format.format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | if cfg!(test) { wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::empty() },
        view_formats: &[],
    });
    let mut bytes = 0u64;
    for (level, data) in (0..count).zip(levels) {
        let (level_width, level_height) = level_extent(level);
        let (blocks_x, blocks_y) = (format.blocks(level_width), format.blocks(level_height));
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &image,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(blocks_x * format.block_bytes),
                rows_per_image: Some(blocks_y),
            },
            wgpu::Extent3d {
                width: blocks_x * format.block_side,
                height: blocks_y * format.block_side,
                depth_or_array_layers: 1,
            },
        );
        bytes += data.len() as u64;
    }
    let view = image.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(GpuTexture { texture: image, view, bytes, compressed: format.block_side > 1, edge_clamped: false })
}

/// One existing generated slot serves the balloon and ending mask. Equal counts do not imply equal
/// contents: refresh the balloon's 60 bytes only when its consumed XY words differ.
pub(crate) fn prepare_generated_geometry(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    draw: &PreparedDraw<'_, '_>,
    generated: &mut Option<GeometryBuffers>,
    previous_tip: &mut Option<[u32; 2]>,
) -> Result<(), RenderError> {
    let source = &draw.geometry.vertex_bytes;
    let tip = if source.len() == 60 {
        Some(draw.balloon_tip.map(|tip| tip.map(f32::to_bits)).unwrap_or_else(|| {
            [
                u32::from_le_bytes([source[40], source[41], source[42], source[43]]),
                u32::from_le_bytes([source[44], source[45], source[46], source[47]]),
            ]
        }))
    } else {
        None
    };
    let fits = generated.as_ref().is_some_and(|buffers| {
        buffers.vertex_count == draw.vertex_count
            && buffers.stride == vertex_stride(draw.shader_family)
            && buffers.index.count == draw.geometry.index_count
    });
    if fits && *previous_tip == tip {
        return Ok(());
    }
    let mut scratch = [0u8; 60];
    let bytes = draw
        .generated_vertex_bytes(&mut scratch)
        .map_err(|error| RenderError::context("generated overlay upload", error))?;
    if let Some(buffers) = generated.as_ref().filter(|_| fits) {
        queue.write_buffer(&buffers.vertex, 0, bytes);
    } else {
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("generated overlay vertex stream"),
            contents: bytes,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | if cfg!(test) { wgpu::BufferUsages::COPY_SRC } else { wgpu::BufferUsages::empty() },
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("generated overlay Uint16 index stream"),
            contents: &draw.geometry.index_bytes,
            usage: wgpu::BufferUsages::INDEX,
        });
        *generated = Some(GeometryBuffers {
            vertex,
            vertex_count: draw.vertex_count,
            stride: vertex_stride(draw.shader_family),
            index: IndexBuffer { buffer: index, count: draw.geometry.index_count },
        });
    }
    *previous_tip = tip;
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "the geometry slots and the upload choice belong to one resource set")]
fn prepare_geometry(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets: &SceneAssets,
    draw: &PreparedDraw<'_, '_>,
    geometry_buffers: &mut [Vec<Option<GeometryBuffers>>],
    generated: &mut Option<GeometryBuffers>,
    speech: &mut Option<GeometryBuffers>,
    generated_tip_words: &mut Option<[u32; 2]>,
    room_shadows: bool,
) -> Result<(), RenderError> {
    if draw.vertex_source == VertexSource::Speech {
        // The quad never changes: a balloon differs in its matrix and texture.
        if speech.is_none() {
            prepare_generated_geometry(device, queue, draw, speech, &mut None)?;
        }
        return Ok(());
    }
    if draw.generated {
        return prepare_generated_geometry(device, queue, draw, generated, generated_tip_words);
    }
    let asset = assets.assets.get(draw.asset_index).ok_or_else(|| {
        RenderError(format!("draw {} references missing asset {}", draw.queue_sequence, draw.asset_index))
    })?;
    let geometry = asset.model.geometries.get(draw.geometry_index).ok_or_else(|| {
        RenderError(format!("draw {} references missing geometry {}", draw.queue_sequence, draw.geometry_index))
    })?;
    if !std::ptr::eq(geometry, draw.geometry) {
        return Err(RenderError(format!(
            "draw {} geometry id does not identify its borrowed model geometry",
            draw.queue_sequence
        )));
    }
    let mesh = asset.model.meshes.get(draw.mesh_index).ok_or_else(|| {
        RenderError(format!("draw {} references missing mesh {}", draw.queue_sequence, draw.mesh_index))
    })?;
    let submesh = mesh.submeshes.get(draw.submesh_index).ok_or_else(|| {
        RenderError(format!("draw {} references missing submesh {}", draw.queue_sequence, draw.submesh_index))
    })?;
    let material = asset.model.materials.get(draw.material_index).ok_or_else(|| {
        RenderError(format!("draw {} references missing material {}", draw.queue_sequence, draw.material_index))
    })?;
    if !std::ptr::eq(mesh, draw.mesh)
        || !std::ptr::eq(submesh, draw.submesh)
        || !std::ptr::eq(material, draw.material)
        || submesh.geometry_index != draw.geometry_index
        || submesh.material_index != draw.material_index
    {
        return Err(RenderError(format!(
            "draw {} source mesh/submesh/material ids do not identify their borrowed model records",
            draw.queue_sequence
        )));
    }
    if geometry.vertex_count != draw.vertex_count || geometry.index_count != draw.index_count {
        return Err(RenderError(format!(
            "draw {} index/vertex counts do not match its model geometry",
            draw.queue_sequence
        )));
    }
    let expected_stride = draw_layout(draw).0;
    if geometry.stride as usize != expected_stride {
        return Err(RenderError(format!(
            "{}/{}: shader family {:?} requires stride {expected_stride}, source stride is {}",
            asset.name, geometry.name, draw.shader_family, geometry.stride
        )));
    }
    let vertex_bytes = &geometry.vertex_bytes;
    let expected_vertex_bytes = (draw.vertex_count as usize)
        .checked_mul(expected_stride)
        .ok_or_else(|| RenderError(format!("draw {} vertex byte count overflows", draw.queue_sequence)))?;
    if vertex_bytes.len() != expected_vertex_bytes {
        return Err(RenderError(format!(
            "{}/{}: source vertex bytes {} do not match {} vertices at stride {}",
            asset.name,
            geometry.name,
            vertex_bytes.len(),
            draw.vertex_count,
            expected_stride
        )));
    }

    let asset_buffers = geometry_buffers
        .get_mut(draw.asset_index)
        .and_then(|asset| asset.get_mut(draw.geometry_index))
        .ok_or_else(|| RenderError("source geometry GPU slot is missing".into()))?;
    if let Some(geometry_buffers) = asset_buffers {
        if geometry_buffers.vertex_count != draw.vertex_count || geometry_buffers.stride != expected_stride {
            return Err(RenderError(format!(
                "draw {} reuses a source geometry with conflicting vertex layout",
                draw.queue_sequence
            )));
        }
    } else {
        // Room shadows draw the furniture's shadows themselves, so the copies painted into the room's colours go.
        // The correction checks the colours it replaces, so a room a mod reshaped is left as it is.
        let corrected = if room_shadows && asset.name == "ROOM" && draw.shader_family == ShaderFamily::Room {
            corrected_room_vertices(draw.geometry_index, vertex_bytes, geometry.mask, expected_stride)
        } else {
            None
        };
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model vertex stream"),
            contents: corrected.as_deref().unwrap_or(vertex_bytes),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model Uint16 index stream"),
            contents: &geometry.index_bytes,
            usage: wgpu::BufferUsages::INDEX,
        });
        *asset_buffers = Some(GeometryBuffers {
            vertex,
            vertex_count: draw.vertex_count,
            stride: expected_stride,
            index: IndexBuffer { buffer: index, count: geometry.index_count },
        });
    }
    Ok(())
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    value.checked_next_multiple_of(alignment)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::{
        context::block_on,
        tests::{level_readback, with_prepared_scene},
    };

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn room_shadows_replace_the_original_quad_before_upload() {
        with_prepared_scene(false, |assets, scene| {
            let quad = scene.draws.iter().find(|draw| draw.source_transform_name == "maruKage").unwrap();
            let room = scene.draws.iter().find(|draw| draw.mesh.name == "deskShape2003").unwrap();
            for room_shadows in [false, true] {
                let (mut context, mut presenter) = crate::GpuContext::headless(
                    (160, 120),
                    openosaka_config::Backend::Vulkan,
                    crate::GpuProfile::Interactive,
                    &openosaka_config::Gpu::Auto,
                    crate::SceneQuality { room_shadows, ..crate::SceneQuality::LEVEL_ZERO },
                )
                .unwrap();
                let outcome = context.draw(&mut presenter, assets, scene, None).unwrap();
                assert!(outcome.submitted);
                let (_, resources) = context.primary.as_ref().unwrap();
                assert_eq!(
                    resources.geometry_buffers[quad.asset_index][quad.geometry_index].is_none(),
                    room_shadows,
                    "the legacy quad is uploaded only without room shadows"
                );
                assert!(resources.geometry_buffers[room.asset_index][room.geometry_index].is_some());
            }
        });
    }

    fn vertex_readback(device: &wgpu::Device, queue: &wgpu::Queue, bound: &wgpu::Buffer) -> Vec<u8> {
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("balloon bound-VB regression readback"),
            size: 60,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(bound, 0, &readback, 0, 60);
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
        rx.recv().unwrap().unwrap();
        let bytes = slice.get_mapped_range().unwrap().to_vec();
        readback.unmap();
        bytes
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn same_size_generated_balloon_rewrites_the_bound_vertex_buffer() {
        with_prepared_scene(true, |_, frame| {
            let draw =
                frame.draws.make_mut().iter_mut().find(|draw| draw.source_transform_name == "TvBalloon").unwrap();
            let source_bytes = draw.geometry.vertex_bytes.to_vec();

            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            descriptor.backends = wgpu::Backends::VULKAN;
            let instance = wgpu::Instance::new(descriptor);
            let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: None,
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }))
            .unwrap();
            let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
            let mut slot = None;
            let mut tip_words = None;
            prepare_generated_geometry(&device, &queue, draw, &mut slot, &mut tip_words).unwrap();
            // This is the same selection used immediately before RenderPass::set_vertex_buffer.
            let bound = draw_buffers(slot.as_ref(), None, &[], draw).unwrap().vertex.clone();
            assert_eq!(vertex_readback(&device, &queue, &bound), source_bytes);
            for tip in [[7100.0, 6850.0], [6900.0, 6850.0], [5600.0, 6950.0]] {
                draw.balloon_tip = Some(tip);
                prepare_generated_geometry(&device, &queue, draw, &mut slot, &mut tip_words).unwrap();
                let mut scratch = [0u8; 60];
                let expected = draw.generated_vertex_bytes(&mut scratch).unwrap();
                assert_eq!(vertex_readback(&device, &queue, &bound), expected);
                assert_eq!(draw.geometry.vertex_bytes, source_bytes, "constructor/source stays immutable");
                assert_eq!(&expected[..40], &source_bytes[..40]);
                assert_eq!(&expected[48..], &source_bytes[48..]);
            }
        });
    }

    #[test]
    fn texture_level_count_follows_the_setting_and_the_available_chain() {
        assert_eq!(texture_level_count(5, false), 1);
        assert_eq!(texture_level_count(5, true), 5);
        assert_eq!(texture_level_count(1, true), 1);
        assert_eq!(texture_level_count(0, true), 1);
    }

    /// `mipmaps` on uploads every level of the content's chain (extent `max(1, w >> i)`); off keeps the single level 0.
    #[test]
    fn upload_texture_writes_the_whole_chain_only_when_mipmaps_are_enabled() {
        // The production selection, so the hosted runners prove their own path: lavapipe through Vulkan on Linux, WARP
        // through Direct3D 12 on Windows (no GPU there). A machine with a GPU runs on it.
        let (context, _presenter) = crate::GpuContext::headless(
            (4, 2),
            openosaka_config::Backend::Auto,
            crate::GpuProfile::Wallpaper,
            &openosaka_config::Gpu::Auto,
            crate::SceneQuality::LEVEL_ZERO,
        )
        .expect("an adapter, hardware or software");
        let (device, queue) = (context.device.clone(), context.queue.clone());
        let limits = device.limits();
        let texture = openosaka_content::DecodedTexture {
            width: 4,
            height: 2,
            mips: vec![vec![10; 4 * 2 * 4], vec![20; 2 * 4], vec![30; 4]],
        };
        let on = upload_texture(&device, &queue, &limits, "chain", &texture, true).unwrap();
        assert_eq!(on.texture().mip_level_count(), 3);
        for (level, extent, fill) in [(0, (4, 2), 10), (1, (2, 1), 20), (2, (1, 1), 30)] {
            let bytes = level_readback(&device, &queue, on.texture(), level, extent);
            assert_eq!(bytes, vec![fill; (extent.0 * extent.1 * 4) as usize], "level {level}");
        }
        let off = upload_texture(&device, &queue, &limits, "level0", &texture, false).unwrap();
        assert_eq!(off.texture().mip_level_count(), 1);
        assert_eq!(level_readback(&device, &queue, off.texture(), 0, (4, 2)), vec![10; 4 * 2 * 4]);
        let wrong = openosaka_content::DecodedTexture { width: 4, height: 2, mips: vec![vec![0; 32], vec![0; 4]] };
        let error =
            upload_texture(&device, &queue, &limits, "wrong", &wrong, true).err().expect("level 1 size mismatch");
        assert!(error.to_string().contains("level 1"), "{error}");
        assert!(
            upload_texture(&device, &queue, &limits, "wrong-off", &wrong, false).is_ok(),
            "off never reads further levels"
        );
    }

    /// The blocks of `level` of a BC7 `texture` read back, `blocks` of them across and down, tightly packed.
    fn bc7_level_readback(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        level: u32,
        blocks: (u32, u32),
    ) -> Vec<u8> {
        const BLOCK_BYTES: u32 = 16;
        const BLOCK_SIDE: u32 = 4;
        let row = (blocks.0 * BLOCK_BYTES).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bc7 level readback"),
            size: u64::from(row * blocks.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(blocks.1),
                },
            },
            wgpu::Extent3d { width: blocks.0 * BLOCK_SIDE, height: blocks.1 * BLOCK_SIDE, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let packed =
            mapped.chunks(row as usize).flat_map(|line| &line[..(blocks.0 * BLOCK_BYTES) as usize]).copied().collect();
        drop(mapped);
        readback.unmap();
        packed
    }

    /// A BC7 chain is written as the blocks that cover each level: the 4x4, 2x2 and 1x1 ends of an 8x8 chain are one block
    /// each, and a texture that is not a whole number of blocks is refused.
    #[test]
    #[ignore = "needs a Vulkan adapter that supports BC texture compression"]
    fn upload_bc7_texture_writes_the_blocks_that_cover_each_level() {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("a hardware Vulkan adapter");
        assert!(adapter.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC), "the adapter has no BC support");
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: wgpu::Features::TEXTURE_COMPRESSION_BC,
            ..Default::default()
        }))
        .unwrap();
        let limits = device.limits();
        let blocks =
            |first: u8, count: usize| -> Vec<u8> { (0..count * 16).map(|i| first.wrapping_add(i as u8)).collect() };
        let texture = openosaka_content::Bc7Texture {
            width: 8,
            height: 8,
            mips: vec![blocks(1, 4), blocks(50, 1), blocks(100, 1), blocks(150, 1)],
        };
        let on = upload_bc7_texture(&device, &queue, &limits, "chain", &texture, true).unwrap();
        assert_eq!(on.texture().mip_level_count(), 4);
        assert_eq!(on.texture().format(), wgpu::TextureFormat::Bc7RgbaUnorm);
        for (level, across, written) in
            [(0, 2, &texture.mips[0]), (1, 1, &texture.mips[1]), (2, 1, &texture.mips[2]), (3, 1, &texture.mips[3])]
        {
            let read =
                bc7_level_readback(&device, &queue, on.texture(), level, (across, written.len() as u32 / 16 / across));
            assert_eq!(&read, written, "level {level}");
        }
        let off = upload_bc7_texture(&device, &queue, &limits, "level0", &texture, false).unwrap();
        assert_eq!(off.texture().mip_level_count(), 1);

        let odd = openosaka_content::Bc7Texture { width: 6, height: 4, mips: vec![blocks(0, 2)] };
        let error =
            upload_bc7_texture(&device, &queue, &limits, "odd", &odd, false).err().expect("6 is not a block side");
        assert!(error.to_string().contains("whole number of blocks"), "{error}");
        let short = openosaka_content::Bc7Texture { width: 8, height: 8, mips: vec![blocks(0, 4), blocks(0, 2)] };
        let error = upload_bc7_texture(&device, &queue, &limits, "short", &short, true).err().expect("level 1 size");
        assert!(error.to_string().contains("level 1"), "{error}");
    }

    /// Bytes the allocator holds live: the staging buffers of texture writes that the GPU has not consumed yet, besides the
    /// resources themselves.
    fn live_bytes(device: &wgpu::Device) -> u64 {
        device.generate_allocator_report().expect("a Vulkan device reports its allocator").total_allocated_bytes
    }

    /// The first texture upload flushes the queue about every `UPLOAD_BATCH_BYTES`, so the host-visible staging copies it
    /// holds when `SceneResources::new` returns are at most one batch, not every texture it uploads.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn the_first_texture_upload_does_not_stage_the_whole_catalogue() {
        with_prepared_scene(false, |assets, scene| {
            let (context, _presenter) = crate::GpuContext::headless(
                (640, 480),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                &openosaka_config::Gpu::Auto,
                crate::SceneQuality::LEVEL_ZERO,
            )
            .unwrap();
            let resources = SceneResources::new(
                &context.device,
                &context.queue,
                context.depth_format,
                1,
                assets,
                scene,
                crate::SceneQuality::LEVEL_ZERO,
            )
            .unwrap();
            // The first draw submits what the upload left pending; what is staged is what that submission still holds.
            context.queue.submit(std::iter::empty());
            let unpolled = live_bytes(&context.device);
            context.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let staged = unpolled - live_bytes(&context.device);
            eprintln!("STAGING held when the upload returned: {:.2} MiB", staged as f64 / (1 << 20) as f64);
            // Interface textures wait for a draw that names them.
            let catalogue: usize = assets
                .textures
                .iter()
                .filter(|texture| !texture.ui)
                .map(|texture| texture.image.decode(openosaka_content::TextureLevels::Base).unwrap().base_rgba().len())
                .sum();
            assert!(catalogue > UPLOAD_BATCH_BYTES, "it spans more than one batch");
            assert!(
                staged <= UPLOAD_BATCH_BYTES as u64,
                "{staged} bytes of {catalogue} were still staged after the upload"
            );
            drop(resources);
        });
    }

    /// A rebuilt context decodes the scene's encoded images again: the textures of a second context hold the pixels of
    /// the first, and the scene itself holds no decoded pixels in between.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn a_rebuilt_context_uploads_the_same_texture_pixels() {
        with_prepared_scene(false, |assets, scene| {
            let build = || {
                let (context, _presenter) = crate::GpuContext::headless(
                    (640, 480),
                    openosaka_config::Backend::Vulkan,
                    crate::GpuProfile::Interactive,
                    &openosaka_config::Gpu::Auto,
                    crate::SceneQuality::LEVEL_ZERO,
                )
                .unwrap();
                let resources = SceneResources::new(
                    &context.device,
                    &context.queue,
                    context.depth_format,
                    1,
                    assets,
                    scene,
                    crate::SceneQuality::LEVEL_ZERO,
                )
                .unwrap();
                (context, resources)
            };
            let (first_context, first) = build();
            let first_pixels: Vec<Option<Vec<u8>>> = assets
                .textures
                .iter()
                .zip(&first.textures)
                .map(|(named, texture)| {
                    texture.as_ref().map(|texture| {
                        level_readback(
                            &first_context.device,
                            &first_context.queue,
                            texture.texture(),
                            0,
                            (named.image.width, named.image.height),
                        )
                    })
                })
                .collect();
            drop((first, first_context));
            let (second_context, second) = build();
            for ((named, texture), before) in assets.textures.iter().zip(&second.textures).zip(&first_pixels) {
                assert_eq!(texture.is_some(), before.is_some(), "{}", named.name);
                let (Some(texture), Some(before)) = (texture, before) else { continue };
                let extent = (named.image.width, named.image.height);
                let after = level_readback(&second_context.device, &second_context.queue, texture.texture(), 0, extent);
                assert!(&after == before, "{}: the rebuilt texture differs", named.name);
            }
        });
    }

    /// With compression on, a hardware adapter that supports BC gets the UASTC textures as BC7 and the rest as RGBA8, in a
    /// fraction of the bytes; with it off every texture is RGBA8, the pixels the content decodes to.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a hardware Vulkan adapter that supports BC texture compression"]
    fn compression_auto_uploads_the_uastc_textures_as_bc7_and_off_uploads_rgba8() {
        with_prepared_scene(false, |assets, scene| {
            let stats = |compression, mipmaps| {
                let quality = crate::SceneQuality { mipmaps, compression, ..crate::SceneQuality::LEVEL_ZERO };
                let (context, _presenter) = crate::GpuContext::headless(
                    (640, 480),
                    openosaka_config::Backend::Vulkan,
                    crate::GpuProfile::Interactive,
                    &openosaka_config::Gpu::Auto,
                    quality,
                )
                .unwrap();
                assert_ne!(context.adapter_kind(), crate::AdapterKind::Software, "this test needs a hardware adapter");
                let resources = SceneResources::new(
                    &context.device,
                    &context.queue,
                    context.depth_format,
                    1,
                    assets,
                    scene,
                    quality,
                )
                .unwrap();
                let candidates = assets
                    .textures
                    .iter()
                    .zip(&resources.textures)
                    .filter(|(named, uploaded)| uploaded.is_some() && named.image.can_transcode_bc7())
                    .count();
                (resources.texture_stats(), candidates)
            };
            for mipmaps in [false, true] {
                let (off, _) = stats(openosaka_config::TextureCompression::Off, mipmaps);
                let (auto, candidates) = stats(openosaka_config::TextureCompression::Auto, mipmaps);
                eprintln!("mipmaps {mipmaps}: off {off:?}, auto {auto:?}");
                assert_eq!(off.compressed, 0, "off is RGBA8 everywhere");
                assert_eq!(auto.textures, off.textures);
                assert!(candidates > 0, "the scene has UASTC textures to compress: {candidates}");
                assert_eq!(auto.compressed, candidates, "every UASTC texture of whole blocks is BC7, no other one");
                assert!(auto.bytes < off.bytes, "BC7 is smaller: {} against {}", auto.bytes, off.bytes);
            }
        });
    }
}
