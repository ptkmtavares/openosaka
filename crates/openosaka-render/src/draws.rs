use std::ops::Range;

use openosaka_scene::scene::{PreparedDraw, PreparedScene};
use wgpu::util::RenderEncoder;

use crate::{
    RenderError,
    pipelines::pipeline_index,
    resources::{SceneResources, draw_buffers},
};

/// The error of a range of draws that reaches past the `len` the scene (or its palette windows) has.
fn outside(range: &Range<usize>, len: usize) -> RenderError {
    RenderError(format!("draws {}..{} are outside the {len} the scene has", range.start, range.end))
}

/// The bind groups a scene's draws are encoded against, and the palette window of each draw.
#[derive(Clone, Copy)]
pub(crate) struct DrawBindings<'a> {
    /// Group 1: the frame constants and the palette window.
    pub(crate) frame_group: &'a wgpu::BindGroup,
    /// Group 0 by texture frame: the draw block and the texture.
    pub(crate) groups: &'a [wgpu::BindGroup],
    /// Dynamic offset of the palette binding of each draw.
    pub(crate) windows: &'a [u32],
    /// Group 2: the room shadow mask of the scene group, with `graphics.room_shadows`.
    pub(crate) shadow: Option<&'a wgpu::BindGroup>,
}

/// Encodes the draws `range` of `scene` against `resources` into `encoder`: a render pass, or the render bundle that
/// retains the same commands ([`RetainedDraws`]). `pipelines` are the pipelines of the pass the draws land in (their
/// sample count must be that pass's). The one place that turns a prepared draw into GPU commands. The
/// constants of draw `i` are the slot `i` of the scene's constant buffer, whichever range is drawn.
pub(crate) fn encode_draws<'a>(
    encoder: &mut impl RenderEncoder<'a>,
    scene: &PreparedScene<'_, '_>,
    resources: &'a SceneResources,
    pipelines: &'a [wgpu::RenderPipeline],
    bindings: DrawBindings<'a>,
    range: Range<usize>,
) -> Result<(), RenderError> {
    let DrawBindings { frame_group, groups, windows, shadow } = bindings;
    if let Some(group) = shadow {
        encoder.set_bind_group(2, Some(group), &[]);
    }
    let first = range.start;
    let draws = scene.draws.get(range.clone()).ok_or_else(|| outside(&range, scene.draws.len()))?;
    let contact = resources.contact_shadow.as_ref().filter(|shadow| shadow.has_receiver(draws));
    // The palette window is bound with the first draw and again whenever it moves.
    let mut bound_window = None;
    for (index, draw) in draws.iter().enumerate().map(|(offset, draw)| (first + offset, draw)) {
        if resources.replaces_shadow(index) {
            continue;
        }
        let geometry = draw_buffers(resources.generated.as_ref(), &resources.geometry_buffers, draw)
            .ok_or_else(|| RenderError(format!("draw {index} geometry was not validated before encoding")))?;
        let window = *windows.get(index).ok_or_else(|| RenderError(format!("draw {index} has no palette window")))?;
        if bound_window != Some(window) {
            encoder.set_bind_group(1, Some(frame_group), &[window]);
            bound_window = Some(window);
        }
        let dynamic_offset = u64::try_from(index)
            .ok()
            .and_then(|index| index.checked_mul(resources.uniform_stride))
            .and_then(|offset| u32::try_from(offset).ok())
            .ok_or_else(|| RenderError(format!("draw {index} dynamic offset exceeds wgpu's limit")))?;
        let pipeline = pipelines
            .get(pipeline_index(draw))
            .ok_or_else(|| RenderError(format!("draw {index} has no matching pipeline")))?;
        let group = groups
            .get(draw.texture_frame_id)
            .ok_or_else(|| RenderError(format!("draw {index} has no texture bind group")))?;
        encoder.set_pipeline(pipeline);
        encoder.set_bind_group(0, Some(group), &[dynamic_offset]);
        encoder.set_vertex_buffer(0, Some(geometry.vertex.slice(..)));
        encoder.set_index_buffer(geometry.index.buffer.slice(..), wgpu::IndexFormat::Uint16);
        encoder.draw_indexed(draw.first_index..draw.first_index + draw.index_count, 0, 0..1);
        if let Some(shadow) = contact.filter(|shadow| shadow.casts(draw)) {
            encoder.set_pipeline(&shadow.pipeline);
            encoder.draw(0..4, 0..1);
        }
    }
    Ok(())
}

/// Everything [`encode_draws`] reads from one draw except its position in the list (the dynamic offset): two draw
/// lists with equal shapes encode the same commands, whatever their matrices, palette contents, colours and lights.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DrawShape {
    generated: bool,
    asset: usize,
    geometry: usize,
    texture_frame: usize,
    pipeline: usize,
    first_index: u32,
    index_count: u32,
    /// The palette window (dynamic offset of the frame group's palette binding) the draw is drawn with.
    palette_window: u32,
}

impl DrawShape {
    fn of(draw: &PreparedDraw<'_, '_>, palette_window: u32) -> Self {
        Self {
            generated: draw.generated,
            asset: draw.asset_index,
            geometry: draw.geometry_index,
            texture_frame: draw.texture_frame_id,
            pipeline: pipeline_index(draw),
            first_index: draw.first_index,
            index_count: draw.index_count,
            palette_window,
        }
    }
}

/// The draw commands of the primary scene for one presenter, kept as a render bundle while consecutive presents draw
/// the same shapes (every present between two published frames, and most published frames: a frame changes numbers,
/// not what is drawn). It saves re-encoding and revalidating every draw at each present, including on GL where wgpu
/// replays the bundle's commands one by one.
///
/// It lives in the presenter's [`UniformSlots`], whose bind groups the commands name: a rebuilt `SceneResources`
/// (a new `id`) drops both together. The first present of a new shape list is encoded directly; the bundle is
/// recorded when the next present repeats it, so a shape list drawn once never pays for a bundle.
pub(crate) struct RetainedDraws {
    shapes: Vec<DrawShape>,
    /// The generated vertex buffer the commands were recorded against: the balloon and the ending mask share one
    /// slot that is recreated when their sizes differ, which no shape records.
    generated: Option<wgpu::Buffer>,
    /// The room shadow mask group the commands bind, remade with the scene group's shadow targets.
    shadow: Option<wgpu::BindGroup>,
    bundle: Option<wgpu::RenderBundle>,
}

impl RetainedDraws {
    /// A record with room for `draws` shapes, the most a scene of the presenter's resources can have.
    pub(crate) fn with_capacity(draws: usize) -> Self {
        Self { shapes: Vec::with_capacity(draws), generated: None, shadow: None, bundle: None }
    }

    /// Forgets the shapes and the bundle, keeping the room.
    pub(crate) fn reset(&mut self) {
        self.shapes.clear();
        self.generated = None;
        self.shadow = None;
        self.bundle = None;
    }

    /// Brings the record up to date with the draws `range` of `scene`: the bundle is kept while the shapes repeat, recorded
    /// when they repeat for the first time, and dropped when they change (a range of another length changes them).
    pub(crate) fn sync(
        &mut self,
        device: &wgpu::Device,
        depth_format: wgpu::TextureFormat,
        scene: &PreparedScene<'_, '_>,
        resources: &SceneResources,
        bindings: DrawBindings<'_>,
        range: Range<usize>,
    ) -> Result<(), RenderError> {
        let draws = scene.draws.get(range.clone()).ok_or_else(|| outside(&range, scene.draws.len()))?;
        let windows = bindings.windows.get(range.clone()).ok_or_else(|| outside(&range, bindings.windows.len()))?;
        let generated = resources.generated.as_ref().map(|geometry| &geometry.vertex);
        let repeated = self.shapes.len() == draws.len()
            && self.generated.as_ref() == generated
            && self.shadow.as_ref() == bindings.shadow
            && self
                .shapes
                .iter()
                .zip(draws)
                .zip(windows)
                .all(|((shape, draw), &window)| *shape == DrawShape::of(draw, window));
        if !repeated {
            self.shapes.clear();
            self.shapes.extend(draws.iter().zip(windows).map(|(draw, &window)| DrawShape::of(draw, window)));
            self.generated = generated.cloned();
            self.shadow = bindings.shadow.cloned();
            self.bundle = None;
        } else if self.bundle.is_none() {
            let mut encoder = device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                label: Some("retained primary scene draws"),
                color_formats: &[Some(wgpu::TextureFormat::Rgba8Unorm)],
                depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                    format: depth_format,
                    depth_read_only: false,
                    // The scene pass attaches no stencil operations: its stencil aspect is read-only.
                    stencil_read_only: true,
                }),
                sample_count: resources.samples,
                multiview: None,
            });
            encode_draws(&mut encoder, scene, resources, resources.scene_pass_pipelines(), bindings, range)?;
            self.bundle =
                Some(encoder.finish(&wgpu::RenderBundleDescriptor { label: Some("retained primary scene draws") }));
        }
        Ok(())
    }

    /// The recorded commands, when [`sync`](Self::sync) has recorded them for the scene about to be drawn.
    pub(crate) fn bundle(&self) -> Option<&wgpu::RenderBundle> {
        self.bundle.as_ref()
    }
}
