use std::{num::NonZeroU64, ops::Range};

use openosaka_scene::scene::{CanvasPlace, MAX_MOD_LIGHTS, PreparedDraw, PreparedScene};

use crate::{
    RenderError,
    context::with_error_scopes,
    draws::{DrawBindings, RetainedDraws, takes_mod_lights},
    resources::SceneResources,
    shadow::{frame::SHADOW_FRAME_BYTES, inverse_view, lit_to_world, maps::FrameCasters},
    uploads::Uploads,
};
use openosaka_config::DEFAULT_BRIGHTNESS_PERCENT;

/// Clip-space scale of the draws that cover the whole target ([`CanvasPlace::Cover`]). The credits' backdrop is exactly
/// as large as the canvas, and with the half pixel shift of `raster_origin` its top edge leaves the first row of pixels
/// to the room behind it; twice the size covers every row at any extent.
const FILL_CLIP_SCALE: [f32; 2] = [2.0; 2];

/// Bytes in one constant row: a `vec4<f32>`.
pub(crate) const ROW_BYTES: usize = 16;
/// Rows in one matrix block: a 4x4 matrix.
const MATRIX_ROWS: usize = 4;
/// Rows of one bone palette entry (a 3x4 matrix).
const PALETTE_ROWS_PER_ENTRY: usize = 3;
/// Bytes of one `f32`.
const WORD_BYTES: usize = std::mem::size_of::<f32>();

// Per draw: the `DrawBlock` of `shaders/scene.wgsl`, one dynamic-offset slot per draw (group 0, binding 0). The field
// offsets below are its layout, and the layout the shader declares.
/// Offset of the draw's matrix rows: c0..c3, c4..c7 or c8..c11 by shader family.
const DRAW_MATRIX: usize = 0;
/// Offset of the material colour row (`c78`): multiplies the lit colour after the clamp; unlit draws use it as the
/// diffuse colour.
const DRAW_MATERIAL: usize = DRAW_MATRIX + MATRIX_ROWS * ROW_BYTES;
/// Offset of the ambient row (`c80`): added to the lit colour; the draw's ambient plus its material extra.
const DRAW_AMBIENT: usize = DRAW_MATERIAL + ROW_BYTES;
/// Offset of the object light row (`c82`): the light direction in object space for the room, static and overlay
/// lighting.
const DRAW_OBJECT_LIGHT: usize = DRAW_AMBIENT + ROW_BYTES;
/// Offset of the two texture-coordinate rows (`c91`, `c92`).
const DRAW_UV: usize = DRAW_OBJECT_LIGHT + ROW_BYTES;
/// Offset of the index words: the first palette row of the draw, the index of its light, how it receives room shadows,
/// and one unused word.
const DRAW_INDICES: usize = DRAW_UV + 2 * ROW_BYTES;
/// Offset of the raster row ([`raster_row`]).
const DRAW_RASTER: usize = DRAW_INDICES + ROW_BYTES;
/// The material colour added independently of the room's ambient visibility.
const DRAW_MATERIAL_EXTRA: usize = DRAW_RASTER + ROW_BYTES;
/// Offset of the three rows from the space the draw's fragments light in to the world, for room shadows.
const DRAW_LIT_TO_WORLD: usize = DRAW_MATERIAL_EXTRA + ROW_BYTES;
/// Bytes one draw binds. The slot of each draw is this rounded up to the device's uniform offset alignment.
pub(crate) const DRAW_BLOCK_BYTES: u64 = (DRAW_LIT_TO_WORLD + 3 * ROW_BYTES) as u64;

// Per frame: the `FrameConstants` struct and the `skin_palette` array of `shaders/scene.wgsl` (group 1, bindings 0
// and 1), two bindings of one buffer.
/// Offset of the raster origin row: `(1/width, -1/height)`, brightness gain, and one unused word.
const FRAME_RASTER_ORIGIN: usize = 0;
/// Offset of the global multiplier row (`c74`): multiplies the lit colour; source lighting does so only when the
/// draw sets `global_multiplier`.
const FRAME_GLOBAL_MULTIPLIER: usize = FRAME_RASTER_ORIGIN + ROW_BYTES;
/// Offset of the light parameters row (`c75`): `.y` scales the light direction, `.z` is the lit colour's alpha; `.x`
/// is unused.
const FRAME_LIGHT_PARAMS: usize = FRAME_GLOBAL_MULTIPLIER + ROW_BYTES;
/// Offset of the upper clamp row (`c76`) for the lit colour; its `.x`, written as 1, is also the `w` of skinned
/// positions and normals.
const FRAME_UPPER_CLAMP: usize = FRAME_LIGHT_PARAMS + ROW_BYTES;
/// Offset of the light array.
const FRAME_LIGHTS: usize = FRAME_UPPER_CLAMP + ROW_BYTES;
/// Bytes of one light: colour (`c81`), view position (`c83`) and world position (`c84`) rows.
const LIGHT_BYTES: usize = 3 * ROW_BYTES;
/// Offset of the number of mod lights that show, a row of words.
const FRAME_MOD_COUNT: usize = FRAME_LIGHTS + MAX_LIGHTS * LIGHT_BYTES;
/// Offset of the mod light array.
const FRAME_MOD_LIGHTS: usize = FRAME_MOD_COUNT + ROW_BYTES;
/// Bytes of one mod light: position and radius, then colour.
const MOD_LIGHT_BYTES: usize = 2 * ROW_BYTES;
/// Offset of the camera's place in the room, for the material effects of mods.
const FRAME_EYE: usize = FRAME_MOD_LIGHTS + MAX_MOD_LIGHTS * MOD_LIGHT_BYTES;
/// Offset of the effect row of a mod's shaders: the time and the fade of the screen effect. It is the last row, where
/// `shaders/effect_screen.wgsl` reads it.
const FRAME_EFFECT: usize = FRAME_EYE + ROW_BYTES;
/// Lights one frame may carry: the main light, the shop's overlay light, an overlay skin's light and the ending
/// indicator's (`PreparedScene::lights`), with room to spare.
pub(crate) const MAX_LIGHTS: usize = 8;
/// Bytes of the frame constants binding.
pub(crate) const FRAME_BLOCK_BYTES: u64 = (FRAME_EFFECT + ROW_BYTES) as u64;
/// Rows of the palette window a draw is drawn with: 16 KiB, the largest uniform binding the GLES 3.0 baseline
/// guarantees. A frame's palette may hold any number of rows; draws reach it through windows of this size.
pub(crate) const PALETTE_BINDING_ROWS: usize = 1024;
/// Bytes of the skin palette binding.
pub(crate) const PALETTE_BYTES: u64 = (PALETTE_BINDING_ROWS * ROW_BYTES) as u64;

/// Bone palette entries one draw may address from its first (the source's per-draw register window of 28 matrices).
const DRAW_PALETTE_ENTRIES: usize = 28;

/// Writes native-order words without silently dropping data when the destination is too short.
fn put_bytes(
    dest: &mut [u8],
    offset: usize,
    words: impl IntoIterator<Item = [u8; WORD_BYTES]>,
) -> Result<(), RenderError> {
    let dest = dest.get_mut(offset..).ok_or_else(|| RenderError("constant offset is out of bounds".into()))?;
    let mut slots = dest.as_chunks_mut::<WORD_BYTES>().0.iter_mut();
    for word in words {
        let slot = slots.next().ok_or_else(|| RenderError("constant destination is too small".into()))?;
        *slot = word;
    }
    Ok(())
}

/// Writes floating-point words in the device's native byte order.
fn put_words(dest: &mut [u8], offset: usize, words: impl IntoIterator<Item = f32>) -> Result<(), RenderError> {
    put_bytes(dest, offset, words.into_iter().map(f32::to_ne_bytes))
}

/// Writes floating-point rows in the device's native byte order.
fn put_rows<'a>(
    dest: &mut [u8],
    offset: usize,
    rows: impl IntoIterator<Item = &'a [f32; 4]>,
) -> Result<(), RenderError> {
    let dest = dest.get_mut(offset..).ok_or_else(|| RenderError("constant offset is out of bounds".into()))?;
    let mut slots = dest.as_chunks_mut::<ROW_BYTES>().0.iter_mut();
    for row in rows {
        let slot = slots.next().ok_or_else(|| RenderError("constant destination is too small".into()))?;
        slot.copy_from_slice(row.map(f32::to_ne_bytes).as_flattened());
    }
    Ok(())
}

/// One presenter's constant buffers for one [`SceneResources`], with the draw bind groups that bind them. Per
/// presenter because the buffers are rewritten for each presenter's surface extent and revision.
///
/// Per draw an alignment-rounded slot of `draw_buffer` (matrix, material, ambient, light direction, texture rows, the first
/// row of its palette and the index of its light) at a dynamic offset; per frame one `frame_buffer` holding the
/// constants and lights and, at the next offset alignment, every bone palette row of the frame, which draws address
/// by their first row. Only uniform buffers with dynamic offsets: the GLES 3.0 baseline has no storage buffers. With
/// room shadows the frame buffer also holds, after the palette, the frame's shadow data ([`ShadowRegion`]).
pub(crate) struct UniformSlots {
    /// `SceneResources::id` the bind groups were built against.
    pub(crate) resources_id: u64,
    draw_buffer: wgpu::Buffer,
    draw_scratch: Vec<u8>,
    frame_buffer: wgpu::Buffer,
    frame_scratch: Vec<u8>,
    /// Offset of the palette region in `frame_buffer`.
    palette_offset: usize,
    /// Rows the palette region of `frame_buffer` holds (at least one window; grown when a scene's windows reach past).
    palette_capacity_rows: usize,
    /// Byte offset of each draw's palette window of the scene last packed (the dynamic offset of binding 1, group 1).
    palette_windows: Vec<u32>,
    pub(crate) frame_group: wgpu::BindGroup,
    /// Group 0 by texture frame, made when a scene first draws the texture.
    groups: Vec<Option<wgpu::BindGroup>>,
    /// Where the frame's room shadow data lies in `frame_buffer`, and the group that binds it; `None` without room
    /// shadows.
    shadow: Option<SlotShadow>,
    /// Bytes of packed draw and frame constants, excluding unused capacity.
    packed_bytes: [usize; 2],
    packed_revision: Option<UniformRevision>,
    uploaded_revision: Option<UniformRevision>,
    retained: RetainedDraws,
}

/// The room shadow data of a frame buffer: its region, group 2 of the scene pass, and the group of the moving
/// casters' depth pass.
struct SlotShadow {
    region: ShadowRegion,
    group: wgpu::BindGroup,
    views: wgpu::BindGroup,
}

/// The frame's `ShadowFrame` and the two adjacent streams of moving caster vertices, after the palette.
#[derive(Clone, Copy)]
struct ShadowRegion {
    offset: usize,
    vertices_offset: usize,
    vertices_capacity: usize,
}

impl ShadowRegion {
    fn after(palette_end: usize, resources: &SceneResources, vertices: usize) -> Result<Self, RenderError> {
        let overflow = || RenderError("room shadow region offset overflow".into());
        let alignment = resources.palette_align_rows * ROW_BYTES;
        let offset = palette_end.checked_next_multiple_of(alignment).ok_or_else(overflow)?;
        let vertices_offset = offset.checked_add(SHADOW_FRAME_BYTES as usize).ok_or_else(overflow)?;
        let vertices_capacity = vertices.checked_next_power_of_two().ok_or_else(overflow)?;
        vertices_offset.checked_add(vertices_capacity).ok_or_else(overflow)?;
        Ok(Self { offset, vertices_offset, vertices_capacity })
    }

    fn end(self) -> usize {
        self.vertices_offset + self.vertices_capacity
    }
}

/// The scene, extent, brightness and room shadow data generation constants were packed for.
type UniformRevision = (u64, u64, u32, u32, [u32; 2], u16, u64);

/// The render target dimensions, clip-space scale and brightness a scene's constants are packed for.
#[derive(Clone, Copy)]
pub(crate) struct SceneExtent {
    /// Width of the scene target in pixels.
    pub(crate) width: u32,
    /// Height of the scene target in pixels.
    pub(crate) height: u32,
    /// Factors applied to clip-space X and Y before the raster-origin shift.
    pub(crate) clip_scale: [f32; 2],
    /// RGB intensity in percent, with alpha unchanged.
    pub(crate) brightness_percent: u16,
}

impl SceneExtent {
    fn revision(self, scene: &PreparedScene<'_, '_>, shadow_generation: u64) -> UniformRevision {
        (
            scene.producer_id,
            scene.revision,
            self.width,
            self.height,
            self.clip_scale.map(f32::to_bits),
            self.brightness_percent,
            shadow_generation,
        )
    }
}

impl UniformSlots {
    pub(crate) fn new(device: &wgpu::Device, resources: &SceneResources, world: bool) -> Result<Self, RenderError> {
        with_error_scopes(device, "creating renderer resources", || {
            let draw_bytes = resources.uniform_stride * resources.draw_capacity as u64;
            let draw_size = usize::try_from(draw_bytes)
                .map_err(|_| RenderError("uniform buffer does not fit host address space".into()))?;
            let mut draw_scratch = Vec::new();
            draw_scratch
                .try_reserve_exact(draw_size)
                .map_err(|error| RenderError::context("allocating reusable uniform upload memory", error))?;
            draw_scratch.resize(draw_size, 0);
            let draw_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("source draw blocks"),
                size: draw_bytes,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let palette_offset = usize::try_from(resources.frame_palette_offset)
                .map_err(|_| RenderError("frame palette offset does not fit host address space".into()))?;
            let palette_end = palette_offset + PALETTE_BINDING_ROWS * ROW_BYTES;
            let region = resources
                .shadow
                .as_ref()
                .filter(|_| world)
                .map(|pass| {
                    let vertices = pass.moving_vertices().iter().map(|vertices| std::mem::size_of_val(*vertices)).sum();
                    ShadowRegion::after(palette_end, resources, vertices)
                })
                .transpose()?;
            let (frame_buffer, frame_group) = frame_bindings(device, resources, PALETTE_BINDING_ROWS, region)?;
            let shadow =
                region.map(|region| slot_shadow(device, resources, &frame_buffer, region)).transpose()?.flatten();
            Ok(Self {
                resources_id: resources.id,
                draw_buffer,
                draw_scratch,
                frame_buffer,
                frame_scratch: vec![0; region.map_or(palette_end, ShadowRegion::end)],
                palette_offset,
                palette_capacity_rows: PALETTE_BINDING_ROWS,
                palette_windows: Vec::with_capacity(resources.draw_capacity),
                frame_group,
                groups: vec![None; resources.textures.len()],
                shadow,
                packed_bytes: [0; 2],
                packed_revision: None,
                uploaded_revision: None,
                retained: RetainedDraws::with_capacity(resources.draw_capacity),
            })
        })
    }

    /// Keeps the retained draw commands of this group in step with the draws `range` of `scene` (see [`RetainedDraws`]).
    pub(crate) fn retain_draws(
        &mut self,
        device: &wgpu::Device,
        depth_format: wgpu::TextureFormat,
        scene: &PreparedScene<'_, '_>,
        resources: &SceneResources,
        range: Range<usize>,
    ) -> Result<(), RenderError> {
        self.retained.sync(
            device,
            depth_format,
            scene,
            resources,
            DrawBindings {
                frame_group: &self.frame_group,
                groups: &self.groups,
                windows: &self.palette_windows,
                shadow: self.shadow.as_ref().map(|shadow| &shadow.group),
            },
            range,
        )
    }

    /// The retained commands of the scene [`retain_draws`](Self::retain_draws) last saw, if recorded.
    pub(crate) fn retained_bundle(&self) -> Option<&wgpu::RenderBundle> {
        self.retained.bundle()
    }

    /// Packs the constants of `scene`, making room for them before the frame reserves its staging space.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        resources: &SceneResources,
        scene: &PreparedScene<'_, '_>,
        extent: SceneExtent,
    ) -> Result<(), RenderError> {
        let shadow_generation = self.shadow.as_ref().and(resources.shadow.as_ref()).map_or(0, |pass| pass.generation());
        let revision = extent.revision(scene, shadow_generation);
        if self.packed_revision != Some(revision) {
            // A failed rebuild may leave the windows or scratch buffers partially replaced.
            self.packed_revision = None;
            self.uploaded_revision = None;
            self.ensure_capacity(device, resources, scene)?;
        }
        if self.packed_revision != Some(revision) {
            self.bind_textures(device, resources, scene)?;
            self.write_uniforms(resources, scene, extent)?;
            let draws = scene.draws.len() * resources.uniform_stride as usize;
            let end = match (&self.shadow, &resources.shadow) {
                (Some(shadow), Some(pass)) => {
                    let [deforming, moved] = pass.moving_vertices();
                    shadow.region.vertices_offset + std::mem::size_of_val(deforming) + std::mem::size_of_val(moved)
                }
                _ => self.palette_offset + scene.palette_rows.len() * PALETTE_ROWS_PER_ENTRY * ROW_BYTES,
            };
            self.packed_bytes = [draws, end];
            self.packed_revision = Some(revision);
        }
        Ok(())
    }

    /// Makes the draw bind group of each texture `scene` draws that has none yet.
    fn bind_textures(
        &mut self,
        device: &wgpu::Device,
        resources: &SceneResources,
        scene: &PreparedScene<'_, '_>,
    ) -> Result<(), RenderError> {
        let draw_binding =
            NonZeroU64::new(DRAW_BLOCK_BYTES).ok_or_else(|| RenderError("draw block has no size".into()))?;
        for draw in &scene.draws {
            let Some(slot @ None) = self.groups.get_mut(draw.texture_frame_id) else { continue };
            // A draw the room shadows replace has its texture left out: nothing encodes it.
            let Some(Some(texture)) = resources.textures.get(draw.texture_frame_id) else { continue };
            *slot = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("source texture draw bindings"),
                layout: &resources.scene_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.draw_buffer,
                            offset: 0,
                            size: Some(draw_binding),
                        }),
                    },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&texture.view) },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(if texture.edge_clamped {
                            &resources.clamp_sampler
                        } else {
                            &resources.sampler
                        }),
                    },
                ],
            }));
        }
        Ok(())
    }

    fn pending_bytes(&self) -> [usize; 2] {
        if self.packed_revision == self.uploaded_revision { [0; 2] } else { self.packed_bytes }
    }

    pub(crate) fn staging_bytes(&self) -> u64 {
        self.pending_bytes().into_iter().map(crate::uploads::staging_bytes).sum()
    }

    pub(crate) fn upload(&self, uploads: &mut Uploads<'_>) -> Result<(), RenderError> {
        let [draws, frame] = self.pending_bytes();
        uploads.write(&self.draw_buffer, &self.draw_scratch[..draws])?;
        uploads.write(&self.frame_buffer, &self.frame_scratch[..frame])
    }

    /// Marks the prepared constants usable after the commands uploading them have been submitted.
    pub(crate) fn mark_uploaded(&mut self) {
        self.uploaded_revision = self.packed_revision;
    }

    /// Grows the frame buffer (and with it the frame bind group, the room shadow group and the retained commands that
    /// name them) when the palette or moving shadow geometry outgrows its region; it
    /// never shrinks.
    fn ensure_capacity(
        &mut self,
        device: &wgpu::Device,
        resources: &SceneResources,
        scene: &PreparedScene<'_, '_>,
    ) -> Result<(), RenderError> {
        let mut reach = PALETTE_BINDING_ROWS;
        self.palette_windows.clear();
        for window in palette_windows(&scene.draws, resources.palette_align_rows) {
            let window = window?;
            reach = reach.max(window + PALETTE_BINDING_ROWS);
            let offset = window
                .checked_mul(ROW_BYTES)
                .and_then(|offset| u32::try_from(offset).ok())
                .ok_or_else(|| RenderError("palette window offset exceeds wgpu's limit".into()))?;
            self.palette_windows.push(offset);
        }
        let rows = reach.max(scene.palette_rows.len() * PALETTE_ROWS_PER_ENTRY);
        let vertices = resources
            .shadow
            .as_ref()
            .map_or(0, |pass| pass.moving_vertices().iter().map(|vertices| std::mem::size_of_val(*vertices)).sum());
        let vertices_fit = self.shadow.as_ref().is_none_or(|shadow| vertices <= shadow.region.vertices_capacity);
        if rows <= self.palette_capacity_rows && vertices_fit {
            return Ok(());
        }
        let rows = rows.max(self.palette_capacity_rows).next_multiple_of(PALETTE_BINDING_ROWS);
        let palette_end = self.palette_offset + rows * ROW_BYTES;
        let region = match &self.shadow {
            Some(shadow) => {
                Some(ShadowRegion::after(palette_end, resources, vertices.max(shadow.region.vertices_capacity))?)
            }
            None => None,
        };
        let (buffer, group) = frame_bindings(device, resources, rows, region)?;
        let shadow = region.map(|region| slot_shadow(device, resources, &buffer, region)).transpose()?.flatten();
        self.frame_scratch.resize(region.map_or(palette_end, ShadowRegion::end), 0);
        self.frame_buffer = buffer;
        self.frame_group = group;
        self.shadow = shadow;
        self.palette_capacity_rows = rows;
        // The new buffer is empty and the retained commands name the old group.
        self.packed_revision = None;
        self.uploaded_revision = None;
        self.retained.reset();
        Ok(())
    }

    /// The views of the frame and its contiguous moving caster streams, in their already uploaded frame buffer.
    pub(crate) fn frame_casters(&self, counts: [u32; 2]) -> Option<FrameCasters<'_>> {
        let shadow = self.shadow.as_ref()?;
        let start = shadow.region.vertices_offset as u64;
        let bytes = counts.into_iter().map(u64::from).sum::<u64>() * ROW_BYTES as u64;
        let moving = (bytes != 0).then(|| self.frame_buffer.slice(start..start + bytes));
        Some(FrameCasters { views: &shadow.views, moving })
    }

    /// The bind groups and palette windows the draws of the scene last prepared are encoded against, with the room
    /// shadow group when the resources draw room shadows.
    pub(crate) fn bindings(&self) -> DrawBindings<'_> {
        DrawBindings {
            frame_group: &self.frame_group,
            groups: &self.groups,
            windows: &self.palette_windows,
            shadow: self.shadow.as_ref().map(|shadow| &shadow.group),
        }
    }

    fn write_uniforms(
        &mut self,
        resources: &SceneResources,
        scene: &PreparedScene<'_, '_>,
        extent: SceneExtent,
    ) -> Result<(), RenderError> {
        if scene.draws.len() > resources.draw_capacity {
            return Err(RenderError(format!(
                "prepared scene has {} draws, exceeding preallocated capacity {}",
                scene.draws.len(),
                resources.draw_capacity
            )));
        }
        let SceneExtent { width, height, clip_scale, brightness_percent } = extent;
        // D3D8 pixel centers are integer-based; wgpu viewport centers are half-integer.
        // NDC spans two units across each extent, so a half-pixel shift is +/-1/extent.
        let gain = f32::from(brightness_percent) / f32::from(DEFAULT_BRIGHTNESS_PERCENT);
        let raster_origin = [1.0 / width as f32, -1.0 / height as f32, gain, 0.0];
        let pass = self.shadow.as_ref().and(resources.shadow.as_ref());
        let lit = !scene.mod_lights.is_empty();
        let effects = &resources.effects;
        let inverse_view = (pass.is_some() || lit || effects.has_materials()).then(|| inverse_view(scene));
        let eye = inverse_view.map_or([0.0; 3], |inverse| [inverse[12], inverse[13], inverse[14]]);
        write_frame_constants(&mut self.frame_scratch[..self.palette_offset], scene, raster_origin, eye)?;
        let palette_end = self.palette_offset + scene.palette_rows.len() * PALETTE_ROWS_PER_ENTRY * ROW_BYTES;
        put_rows(&mut self.frame_scratch[self.palette_offset..palette_end], 0, scene.palette_rows.iter().flatten())?;
        if let (Some(shadow), Some(pass)) = (&self.shadow, &resources.shadow) {
            let region = shadow.region;
            let header = pass.frame_bytes();
            let short = || RenderError("room shadow data outgrew its region".into());
            self.frame_scratch
                .get_mut(region.offset..region.offset + header.len())
                .ok_or_else(short)?
                .copy_from_slice(header);
            let [deforming, moved] = pass.moving_vertices();
            let vertices = self.frame_scratch.get_mut(region.vertices_offset..region.end()).ok_or_else(short)?;
            put_rows(vertices, 0, deforming.iter().chain(moved))?;
        }
        let stride = usize::try_from(resources.uniform_stride)
            .map_err(|_| RenderError("uniform stride does not fit host address space".into()))?;
        for (index, draw) in scene.draws.iter().enumerate() {
            let window = self.palette_windows[index] as usize / ROW_BYTES;
            let offset = index.checked_mul(stride).ok_or_else(|| RenderError("uniform slot offset overflow".into()))?;
            let dest = self
                .draw_scratch
                .get_mut(offset..offset + stride)
                .ok_or_else(|| RenderError("uniform slot out of bounds".into()))?;
            let receiver = pass.map_or(0, |pass| pass.receiver_kind(index));
            let rows = inverse_view
                .as_ref()
                .filter(|_| receiver != 0 || (lit && takes_mod_lights(draw)) || effects.of_draw(draw).is_some())
                .map(|inverse| lit_to_world(draw, inverse));
            write_draw_block(dest, scene, draw, clip_scale, window, (receiver, rows.unwrap_or_default()))?;
        }
        Ok(())
    }
}

/// The frame buffer for a palette region of `rows` rows and, with room shadows, the shadow `region` after it, and the
/// group that binds the frame constants and the first palette window of it (rebound per draw at a dynamic offset).
fn frame_bindings(
    device: &wgpu::Device,
    resources: &SceneResources,
    rows: usize,
    region: Option<ShadowRegion>,
) -> Result<(wgpu::Buffer, wgpu::BindGroup), RenderError> {
    let palette_end = resources.frame_palette_offset + (rows * ROW_BYTES) as u64;
    let size = region.map_or(palette_end, |region| region.end() as u64);
    let limits = device.limits();
    if size > limits.max_buffer_size {
        return Err(RenderError(format!(
            "frame palette of {rows} rows needs a {size}-byte buffer, over the device limit {}",
            limits.max_buffer_size
        )));
    }
    let mut usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
    usage.set(wgpu::BufferUsages::VERTEX, region.is_some());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("source frame constants and bone palettes"),
        size,
        usage,
        mapped_at_creation: false,
    });
    let frame_binding =
        NonZeroU64::new(FRAME_BLOCK_BYTES).ok_or_else(|| RenderError("frame block has no size".into()))?;
    let palette_binding =
        NonZeroU64::new(PALETTE_BYTES).ok_or_else(|| RenderError("palette binding has no size".into()))?;
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("source frame bindings"),
        layout: &resources.frame_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: Some(frame_binding),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: resources.frame_palette_offset,
                    size: Some(palette_binding),
                }),
            },
        ],
    });
    Ok((buffer, group))
}

/// Group 2 of the scene pass: the `ShadowFrame` region and the reusable light-space atlas bindings.
fn slot_shadow(
    device: &wgpu::Device,
    resources: &SceneResources,
    buffer: &wgpu::Buffer,
    region: ShadowRegion,
) -> Result<Option<SlotShadow>, RenderError> {
    let (Some(pass), Some(layout)) = (&resources.shadow, resources.shadow_layout()) else { return Ok(None) };
    let maps = pass.map_bindings();
    let (ambient, ambient_sampler) = pass.ambient();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("room shadow bindings"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: region.offset as u64,
                    size: NonZeroU64::new(SHADOW_FRAME_BYTES),
                }),
            },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(maps.rigid_atlas) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(maps.moving_atlas) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(maps.comparison) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(ambient) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(ambient_sampler) },
        ],
    });
    let views = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("room shadow caster view bindings"),
        layout: pass.views_layout(),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: region.offset as u64,
                size: NonZeroU64::new(SHADOW_FRAME_BYTES),
            }),
        }],
    });
    Ok(Some(SlotShadow { region, group, views }))
}

/// The first palette row of the window each draw of `draws` is drawn with, in order. The window (`PALETTE_BINDING_ROWS`
/// rows, bound at a dynamic offset that is a multiple of `align_rows`) stays where it is while the next draw's palette
/// fits in it, so a scene whose palettes total at most one window never rebinds it. A draw reads up to
/// `DRAW_PALETTE_ENTRIES` entries from its first one, whatever its own entry count. A draw whose palette fits no window
/// is an error.
pub(crate) fn palette_windows(
    draws: &[PreparedDraw<'_, '_>],
    align_rows: usize,
) -> impl Iterator<Item = Result<usize, RenderError>> {
    let mut origin = 0;
    draws.iter().map(move |draw| {
        if !draw.palette_rows.is_empty() {
            let start = draw.palette_rows.start * PALETTE_ROWS_PER_ENTRY;
            let end = start + draw.palette_rows.len().max(DRAW_PALETTE_ENTRIES) * PALETTE_ROWS_PER_ENTRY;
            if start < origin || end > origin + PALETTE_BINDING_ROWS {
                origin = start / align_rows * align_rows;
                if end > origin + PALETTE_BINDING_ROWS {
                    return Err(RenderError(format!(
                        "draw {} reads palette rows {start}..{end}, more than one {PALETTE_BINDING_ROWS}-row window holds",
                        draw.queue_sequence
                    )));
                }
            }
        }
        Ok(origin)
    })
}

/// The frame constants of `scene` into `dest` (the `FrameConstants` block): the raster origin, the source's constant
/// rows that no draw changes, every light, and the camera's place `eye` in the room.
pub(crate) fn write_frame_constants(
    dest: &mut [u8],
    scene: &PreparedScene<'_, '_>,
    raster_origin: [f32; 4],
    eye: [f32; 3],
) -> Result<(), RenderError> {
    let dest = dest
        .get_mut(..FRAME_BLOCK_BYTES as usize)
        .ok_or_else(|| RenderError("frame constant slot is too small".into()))?;
    if scene.lights.len() > MAX_LIGHTS {
        return Err(RenderError(format!("prepared scene has {} lights, at most {MAX_LIGHTS} fit", scene.lights.len())));
    }
    // A scene's palette is unbounded: draws reach it through windows ([`palette_windows`]).
    put_words(dest, FRAME_RASTER_ORIGIN, raster_origin)?;
    put_words(dest, FRAME_GLOBAL_MULTIPLIER, [1.0; 4])?;
    put_words(dest, FRAME_LIGHT_PARAMS, [0.0, 0.5, 1.0, 2.0])?;
    put_words(dest, FRAME_UPPER_CLAMP, [1.0; 4])?;
    for (index, light) in scene.lights.iter().enumerate() {
        put_rows(dest, FRAME_LIGHTS + index * LIGHT_BYTES, [&light.rgba, &light.view_position, &light.world_position])?;
    }
    let mod_lights = scene.mod_lights.as_slice();
    put_bytes(dest, FRAME_MOD_COUNT, [mod_lights.len() as u32, 0, 0, 0].map(u32::to_ne_bytes))?;
    for (index, light) in mod_lights.iter().enumerate() {
        let [x, y, z] = light.world_position;
        let [r, g, b] = light.color;
        put_rows(dest, FRAME_MOD_LIGHTS + index * MOD_LIGHT_BYTES, [&[x, y, z, light.radius], &[r, g, b, 0.0]])?;
    }
    put_words(dest, FRAME_EYE, [eye[0], eye[1], eye[2], 0.0])?;
    let fade = scene.screen.map_or(0.0, |screen| screen.fade);
    put_words(dest, FRAME_EFFECT, [scene.shader_seconds, fade, 0.0, 0.0])?;
    Ok(())
}

/// How a draw at `place` lands on a target that shows the canvas at `clip_scale`: its clip-space XY scale, its shift
/// in Y and the factor of its depth, which at zero puts it on the near plane, in front of the 3D view.
fn raster_row(place: CanvasPlace, clip_scale: [f32; 2]) -> [f32; 4] {
    let [x, y] = clip_scale;
    match place {
        CanvasPlace::Canvas => [x, y, 0.0, 1.0],
        CanvasPlace::Anchored(height) => [x, y, height * (1.0 - y), 0.0],
        CanvasPlace::Cover => [FILL_CLIP_SCALE[0], FILL_CLIP_SCALE[1], 0.0, 0.0],
    }
}

/// The block of `draw` into `dest` (the `DrawBlock`, `DRAW_BLOCK_BYTES` long; the rest of the slot is left alone).
/// `palette_origin` is the first row of the palette window the draw is drawn with (see [`palette_windows`]);
/// `receiver` is how the draw receives room shadows (`Receiver::kind`, 0 for not at all) and `lit_to_world` its rows to
/// the world, zero for a draw that neither receives shadows nor takes the lights of mods.
pub(crate) fn write_draw_block(
    dest: &mut [u8],
    scene: &PreparedScene<'_, '_>,
    draw: &PreparedDraw<'_, '_>,
    clip_scale: [f32; 2],
    palette_origin: usize,
    (receiver, lit_to_world): (u32, [[f32; 4]; 3]),
) -> Result<(), RenderError> {
    let dest = dest
        .get_mut(..DRAW_BLOCK_BYTES as usize)
        .ok_or_else(|| RenderError(format!("draw {} constant slot is too small", draw.queue_sequence)))?;
    if scene.palette_rows.get(draw.palette_rows.clone()).is_none() {
        return Err(RenderError(format!("draw {} palette range is outside prepared scene", draw.queue_sequence)));
    }
    if draw.light_index >= scene.lights.len() {
        return Err(RenderError(format!("draw {} references missing source light", draw.queue_sequence)));
    }
    let palette_row = u32::try_from(if draw.palette_rows.is_empty() {
        0
    } else {
        (draw.palette_rows.start * PALETTE_ROWS_PER_ENTRY)
            .checked_sub(palette_origin)
            .ok_or_else(|| RenderError(format!("draw {} palette window starts after its rows", draw.queue_sequence)))?
    })
    .map_err(|_| RenderError(format!("draw {} palette row does not fit a word", draw.queue_sequence)))?;
    let light_index = u32::try_from(draw.light_index)
        .map_err(|_| RenderError(format!("draw {} light index does not fit a word", draw.queue_sequence)))?;
    put_rows(dest, DRAW_MATRIX, &draw.matrix_rows)?;
    put_words(dest, DRAW_MATERIAL, draw.material_rgba)?;
    let extra = draw.material_extra.unwrap_or([0.0; 4]);
    put_words(dest, DRAW_AMBIENT, std::array::from_fn::<f32, 4, _>(|lane| draw.ambient[lane] + extra[lane]))?;
    put_words(dest, DRAW_OBJECT_LIGHT, draw.object_light_position)?;
    put_rows(dest, DRAW_UV, &draw.uv_rows)?;
    put_bytes(dest, DRAW_INDICES, [palette_row, light_index, receiver, 0].map(u32::to_ne_bytes))?;
    put_words(dest, DRAW_RASTER, raster_row(draw.place, clip_scale))?;
    put_words(dest, DRAW_MATERIAL_EXTRA, extra)?;
    put_rows(dest, DRAW_LIT_TO_WORLD, &lit_to_world)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clip-space height and depth of a point under the raster row of `place` on a target that shows the canvas at `scale`.
    fn land(place: CanvasPlace, scale: [f32; 2], y: f32, z: f32) -> (f32, f32) {
        let row = raster_row(place, scale);
        (y * row[1] + row[2], z * row[3])
    }

    #[test]
    fn places_follow_a_window_taller_than_the_canvas() {
        const TALL: [f32; 2] = [1.0, 0.25];
        for (name, place, scale, y, expected) in [
            ("canvas shrinks to the middle", CanvasPlace::Canvas, TALL, 1.0, (0.25, 0.5)),
            ("edge follows the window's", CanvasPlace::Anchored(1.0), TALL, 1.0, (1.0, 0.0)),
            ("text at rest stays in the middle", CanvasPlace::Anchored(0.0), TALL, 0.5, (0.125, 0.0)),
            ("text outside the canvas is outside the window", CanvasPlace::Anchored(-1.25), TALL, -1.25, (-1.25, 0.0)),
            ("the canvas itself moves nothing", CanvasPlace::Anchored(-0.5), [1.0; 2], -0.375, (-0.375, 0.0)),
            ("a fill covers past the edge", CanvasPlace::Cover, TALL, 1.0, (2.0, 0.0)),
        ] {
            assert_eq!(land(place, scale, y, 0.5), expected, "{name}");
        }
    }
}
