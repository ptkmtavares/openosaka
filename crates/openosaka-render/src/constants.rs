use std::{num::NonZeroU64, ops::Range};

use openosaka_scene::scene::{PreparedDraw, PreparedScene};

use crate::{
    RenderError,
    context::with_error_scopes,
    draws::{DrawBindings, RetainedDraws},
    resources::SceneResources,
    uploads::Uploads,
};
use openosaka_config::DEFAULT_BRIGHTNESS_PERCENT;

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
/// Offset of the index words: the first palette row of the draw and the index of its light.
const DRAW_INDICES: usize = DRAW_UV + 2 * ROW_BYTES;
/// Offset of the raster row: clip-space XY scale to fit the surface (`[1.0; 2]` for unscaled draws).
const DRAW_RASTER: usize = DRAW_INDICES + ROW_BYTES;
/// The material colour added independently of the room's ambient visibility.
const DRAW_MATERIAL_EXTRA: usize = DRAW_RASTER + ROW_BYTES;
/// Bytes one draw binds. The slot of each draw is this rounded up to the device's uniform offset alignment.
pub(crate) const DRAW_BLOCK_BYTES: u64 = (DRAW_MATERIAL_EXTRA + ROW_BYTES) as u64;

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
/// Lights one frame may carry: the main light, the shop's overlay light, an overlay skin's light and the ending
/// indicator's (`PreparedScene::lights`), with room to spare.
pub(crate) const MAX_LIGHTS: usize = 8;
/// Bytes of the frame constants binding.
pub(crate) const FRAME_BLOCK_BYTES: u64 = (FRAME_LIGHTS + MAX_LIGHTS * LIGHT_BYTES) as u64;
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
    put_words(dest, offset, rows.into_iter().flatten().copied())
}

/// One presenter's constant buffers for one [`SceneResources`], with the draw bind groups that bind them. Per
/// presenter because the buffers are rewritten for each presenter's surface extent and revision.
///
/// Per draw an alignment-rounded slot of `draw_buffer` (matrix, material, ambient, light direction, texture rows, the first
/// row of its palette and the index of its light) at a dynamic offset; per frame one `frame_buffer` holding the
/// constants and lights and, at the next offset alignment, every bone palette row of the frame, which draws address
/// by their first row. Only uniform buffers with dynamic offsets: the GLES 3.0 baseline has no storage buffers.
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
    pub(crate) groups: Vec<wgpu::BindGroup>,
    packed_revision: Option<UniformRevision>,
    uploaded_revision: Option<UniformRevision>,
    retained: RetainedDraws,
}

type UniformRevision = (u64, u64, u32, u32, [u32; 2], u16);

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
    fn revision(self, scene: &PreparedScene<'_, '_>) -> UniformRevision {
        (
            scene.producer_id,
            scene.revision,
            self.width,
            self.height,
            self.clip_scale.map(f32::to_bits),
            self.brightness_percent,
        )
    }
}

impl UniformSlots {
    pub(crate) fn new(device: &wgpu::Device, resources: &SceneResources) -> Result<Self, RenderError> {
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
            let (frame_buffer, frame_group) = frame_bindings(device, resources, PALETTE_BINDING_ROWS)?;
            let draw_binding =
                NonZeroU64::new(DRAW_BLOCK_BYTES).ok_or_else(|| RenderError("draw block has no size".into()))?;
            let groups = resources
                .textures
                .iter()
                .map(|texture| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("source texture draw bindings"),
                        layout: &resources.scene_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &draw_buffer,
                                    offset: 0,
                                    size: Some(draw_binding),
                                }),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&texture.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(if texture.edge_clamped {
                                    &resources.clamp_sampler
                                } else {
                                    &resources.sampler
                                }),
                            },
                        ],
                    })
                })
                .collect();
            Ok(Self {
                resources_id: resources.id,
                draw_buffer,
                draw_scratch,
                frame_buffer,
                frame_scratch: vec![0; palette_offset + PALETTE_BINDING_ROWS * ROW_BYTES],
                palette_offset,
                palette_capacity_rows: PALETTE_BINDING_ROWS,
                palette_windows: Vec::with_capacity(resources.draw_capacity),
                frame_group,
                groups,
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
        shadow: Option<&wgpu::BindGroup>,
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
                shadow,
            },
            range,
        )
    }

    /// The retained commands of the scene [`retain_draws`](Self::retain_draws) last saw, if recorded.
    pub(crate) fn retained_bundle(&self) -> Option<&wgpu::RenderBundle> {
        self.retained.bundle()
    }

    /// Packs and uploads the constants of `scene` unless this presenter already uploaded them.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        uploads: &mut Uploads<'_>,
        resources: &SceneResources,
        scene: &PreparedScene<'_, '_>,
        extent: SceneExtent,
    ) -> Result<(), RenderError> {
        if self.packed_revision != Some(extent.revision(scene)) {
            // A failed rebuild may leave the windows or scratch buffers partially replaced.
            self.packed_revision = None;
            self.uploaded_revision = None;
            self.ensure_palette_capacity(device, resources, scene)?;
        }
        if self.write_uniforms(resources, scene, extent)? {
            let draws = scene.draws.len() * resources.uniform_stride as usize;
            uploads.write(&self.draw_buffer, &self.draw_scratch[..draws])?;
            let palette = scene.palette_rows.len() * PALETTE_ROWS_PER_ENTRY * ROW_BYTES;
            uploads.write(&self.frame_buffer, &self.frame_scratch[..self.palette_offset + palette])?;
        }
        Ok(())
    }

    /// Marks the prepared constants usable after the commands uploading them have been submitted.
    pub(crate) fn mark_uploaded(&mut self) {
        self.uploaded_revision = self.packed_revision;
    }

    /// Grows the frame buffer (and with it the frame bind group and the retained commands that name it) when a window
    /// of `scene` would reach past its end; it never shrinks.
    fn ensure_palette_capacity(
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
        if rows <= self.palette_capacity_rows {
            return Ok(());
        }
        let rows = rows.next_multiple_of(PALETTE_BINDING_ROWS);
        let (buffer, group) = frame_bindings(device, resources, rows)?;
        self.frame_scratch.resize(self.palette_offset + rows * ROW_BYTES, 0);
        self.frame_buffer = buffer;
        self.frame_group = group;
        self.palette_capacity_rows = rows;
        // The new buffer is empty and the retained commands name the old group.
        self.packed_revision = None;
        self.uploaded_revision = None;
        self.retained.reset();
        Ok(())
    }

    /// The bind groups and palette windows the draws of the scene last prepared are encoded against, with the room
    /// shadow mask `shadow` of the scene group when the resources draw room shadows.
    pub(crate) fn bindings<'a>(&'a self, shadow: Option<&'a wgpu::BindGroup>) -> DrawBindings<'a> {
        DrawBindings { frame_group: &self.frame_group, groups: &self.groups, windows: &self.palette_windows, shadow }
    }

    fn write_uniforms(
        &mut self,
        resources: &SceneResources,
        scene: &PreparedScene<'_, '_>,
        extent: SceneExtent,
    ) -> Result<bool, RenderError> {
        if scene.draws.len() > resources.draw_capacity {
            return Err(RenderError(format!(
                "prepared scene has {} draws, exceeding preallocated capacity {}",
                scene.draws.len(),
                resources.draw_capacity
            )));
        }
        let SceneExtent { width, height, clip_scale, brightness_percent } = extent;
        let revision = extent.revision(scene);
        if self.packed_revision == Some(revision) {
            return Ok(self.uploaded_revision != Some(revision));
        }
        // D3D8 pixel centers are integer-based; wgpu viewport centers are half-integer.
        // NDC spans two units across each extent, so a half-pixel shift is +/-1/extent.
        let gain = f32::from(brightness_percent) / f32::from(DEFAULT_BRIGHTNESS_PERCENT);
        let raster_origin = [1.0 / width as f32, -1.0 / height as f32, gain, 0.0];
        write_frame_constants(&mut self.frame_scratch[..self.palette_offset], scene, raster_origin)?;
        let palette_end = self.palette_offset + scene.palette_rows.len() * PALETTE_ROWS_PER_ENTRY * ROW_BYTES;
        put_rows(&mut self.frame_scratch[self.palette_offset..palette_end], 0, scene.palette_rows.iter().flatten())?;
        let stride = usize::try_from(resources.uniform_stride)
            .map_err(|_| RenderError("uniform stride does not fit host address space".into()))?;
        for (index, draw) in scene.draws.iter().enumerate() {
            let window = self.palette_windows[index] as usize / ROW_BYTES;
            // Scale the credits text with the canvas, but keep its backdrop and the ending fade mask covering the
            // whole target. Scaling those fills would leave the expanded room visible around them.
            let clip_scale = if matches!(draw.source_transform_name, "endingMask" | "backgroundEndRollShape") {
                [1.0; 2]
            } else {
                clip_scale
            };
            let offset = index.checked_mul(stride).ok_or_else(|| RenderError("uniform slot offset overflow".into()))?;
            let dest = self
                .draw_scratch
                .get_mut(offset..offset + stride)
                .ok_or_else(|| RenderError("uniform slot out of bounds".into()))?;
            write_draw_block(dest, scene, draw, clip_scale, window, resources.receives_shadow(index))?;
        }
        self.packed_revision = Some(revision);
        Ok(true)
    }
}

/// The frame buffer for a palette region of `rows` rows, and the group that binds the frame constants and the first
/// palette window of it (rebound per draw at a dynamic offset).
fn frame_bindings(
    device: &wgpu::Device,
    resources: &SceneResources,
    rows: usize,
) -> Result<(wgpu::Buffer, wgpu::BindGroup), RenderError> {
    let size = resources.frame_palette_offset + (rows * ROW_BYTES) as u64;
    let limit = device.limits().max_buffer_size;
    if size > limit {
        return Err(RenderError(format!(
            "frame palette of {rows} rows needs a {size}-byte buffer, over the device limit {limit}"
        )));
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("source frame constants and bone palettes"),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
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
/// rows that no draw changes, and every light.
pub(crate) fn write_frame_constants(
    dest: &mut [u8],
    scene: &PreparedScene<'_, '_>,
    raster_origin: [f32; 4],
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
    Ok(())
}

/// The block of `draw` into `dest` (the `DrawBlock`, `DRAW_BLOCK_BYTES` long; the rest of the slot is left alone).
/// `palette_origin` is the first row of the palette window the draw is drawn with (see [`palette_windows`]).
pub(crate) fn write_draw_block(
    dest: &mut [u8],
    scene: &PreparedScene<'_, '_>,
    draw: &PreparedDraw<'_, '_>,
    clip_scale: [f32; 2],
    palette_origin: usize,
    receives_shadow: bool,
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
    put_bytes(dest, DRAW_INDICES, [palette_row, light_index, u32::from(receives_shadow), 0].map(u32::to_ne_bytes))?;
    put_words(dest, DRAW_RASTER, [clip_scale[0], clip_scale[1], 0.0, 0.0])?;
    put_words(dest, DRAW_MATERIAL_EXTRA, extra)?;
    Ok(())
}
