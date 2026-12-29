use std::ops::Range;

use openosaka_scene::scene::{PreparedDraw, PreparedScene, ShaderFamily, VertexSource};
use wgpu::util::RenderEncoder;

use crate::{
    RenderError,
    effects::{EffectDraw, MAPS_GROUP},
    pipelines::{PipelineSet, light_pipeline_index, pipeline_index},
    resources::{SceneResources, draw_buffers},
};

/// Whether the lights of mods light `draw`: a surface the room's light lights, not the interface, the speech balloon or
/// generated geometry.
pub(crate) fn takes_mod_lights(draw: &PreparedDraw<'_, '_>) -> bool {
    draw.light_index == 0
        && !draw.generated
        && draw.vertex_source != VertexSource::Speech
        && !matches!(
            draw.shader_family,
            ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat
        )
}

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
    pub(crate) groups: &'a [Option<wgpu::BindGroup>],
    /// Dynamic offset of the palette binding of each draw.
    pub(crate) windows: &'a [u32],
    /// Group 2: the room shadow data of the frame, with `graphics.room_shadows`.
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
    pipelines: &'a PipelineSet,
    bindings: DrawBindings<'a>,
    range: Range<usize>,
) -> Result<(), RenderError> {
    let DrawBindings { frame_group, groups, windows, shadow } = bindings;
    if let Some(group) = shadow {
        encoder.set_bind_group(2, Some(group), &[]);
    }
    let first = range.start;
    let draws = scene.draws.get(range.clone()).ok_or_else(|| outside(&range, scene.draws.len()))?;
    // The palette window is bound with the first draw and again whenever it moves; the maps of a material effect likewise.
    let (mut bound_window, mut bound_maps) = (None, None);
    for (index, draw) in draws.iter().enumerate().map(|(offset, draw)| (first + offset, draw)) {
        if resources.replaces_shadow(draw) {
            continue;
        }
        let (generated, speech) = (resources.generated.as_ref(), resources.speech.as_ref());
        let geometry = draw_buffers(generated, speech, &resources.geometry_buffers, draw)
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
        let effect = resources.effects.of_draw(draw).and_then(|effect| {
            let made = pipelines.effects.get(effect.slot)?;
            Some((effect.maps, made.surface.as_ref()?, made.outline.as_ref()))
        });
        let pipeline = match effect {
            // An effect has the lights of mods in the colour it is given.
            Some((maps, surface, _)) => {
                if bound_maps != Some(maps) {
                    let group = resources.effects.map_group(maps);
                    let group = group.ok_or_else(|| RenderError(format!("draw {index} has no map bind group")))?;
                    encoder.set_bind_group(MAPS_GROUP, Some(group), &[]);
                    bound_maps = Some(maps);
                }
                surface
            }
            None if !scene.mod_lights.is_empty() && takes_mod_lights(draw) => pipelines
                .lights
                .get(light_pipeline_index(draw))
                .ok_or_else(|| RenderError(format!("draw {index} has no light pipeline")))?,
            None => pipelines
                .draws
                .get(pipeline_index(draw))
                .ok_or_else(|| RenderError(format!("draw {index} has no matching pipeline")))?,
        };
        let group = groups
            .get(draw.texture_frame_id)
            .and_then(Option::as_ref)
            .ok_or_else(|| RenderError(format!("draw {index} has no texture bind group")))?;
        encoder.set_pipeline(pipeline);
        encoder.set_bind_group(0, Some(group), &[dynamic_offset]);
        encoder.set_vertex_buffer(0, Some(geometry.vertex.slice(..)));
        encoder.set_index_buffer(geometry.index.buffer.slice(..), wgpu::IndexFormat::Uint16);
        let indices = draw.first_index..draw.first_index + draw.index_count;
        encoder.draw_indexed(indices.clone(), 0, 0..1);
        // After the surface, whose depth then rejects most of the outline before it is shaded.
        if let Some((_, _, Some(outline))) = effect {
            encoder.set_pipeline(outline);
            encoder.draw_indexed(indices, 0, 0..1);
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
    /// Whether the draw has the lights of mods in its colour.
    lit: bool,
    /// Its material's effect, if it has one.
    effect: Option<EffectDraw>,
}

impl DrawShape {
    fn of(
        scene: &PreparedScene<'_, '_>,
        resources: &SceneResources,
        draw: &PreparedDraw<'_, '_>,
        palette_window: u32,
    ) -> Self {
        let effect = resources.effects.of_draw(draw);
        Self {
            effect,
            lit: effect.is_none() && !scene.mod_lights.is_empty() && takes_mod_lights(draw),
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
    /// The room shadow group the commands bind, remade when what it binds is made again.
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
                .all(|((shape, draw), &window)| *shape == DrawShape::of(scene, resources, draw, window));
        if !repeated {
            self.shapes.clear();
            self.shapes
                .extend(draws.iter().zip(windows).map(|(draw, &window)| DrawShape::of(scene, resources, draw, window)));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::with_prepared_scene;
    use openosaka_scene::scene::PreparedModLight;

    /// A light of a mod reddens the lit surfaces within its radius, and none of them changes the picture by a bit.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn a_mod_light_reddens_the_room_and_none_leaves_it_alone() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = crate::GpuContext::headless(
                (320, 240),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                &openosaka_config::Gpu::Auto,
                crate::SceneQuality::LEVEL_ZERO,
            )
            .unwrap();
            let mut capture = |frame: &_| {
                context.draw(&mut presenter, assets, frame, None).unwrap();
                context.readback_rgba(&mut presenter).unwrap()
            };
            assert!(scene.draws.iter().any(takes_mod_lights), "the room takes the light");
            let dark = capture(scene);
            let light =
                PreparedModLight { world_position: [0.0, 60.0, 0.0], radius: 600.0, color: [1.0, 0.0, 0.0], id: 0 };
            scene.mod_lights = std::iter::once(light).collect();
            scene.revision += 1;
            let lit = capture(scene);
            let sum = |image: &[u8], channel| {
                image.as_chunks::<4>().0.iter().map(|pixel| u64::from(pixel[channel])).sum::<u64>()
            };
            assert!(sum(&lit, 0) > sum(&dark, 0), "the room reddens");
            assert_eq!(sum(&lit, 1), sum(&dark, 1), "and only reddens");
            assert_eq!(sum(&lit, 2), sum(&dark, 2), "and only reddens");
            scene.mod_lights = Default::default();
            scene.revision += 1;
            assert!(capture(scene) == dark, "without the light the picture is what it was");
        });
    }
}
