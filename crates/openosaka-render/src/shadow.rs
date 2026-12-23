//! Room shadows from bounded light-space depth maps.

mod ambient;
pub(crate) mod casters;
pub(crate) mod frame;
pub(crate) mod inspect;
pub(crate) mod maps;
pub(crate) mod mesh;
mod shell;
mod source;
mod views;

use openosaka_scene::scene::{PreparedDraw, PreparedScene, SceneAssets, ShaderFamily};

use self::{
    ambient::AmbientVolume,
    casters::{Receiver, Span, TriangleCache, invert_affine},
    frame::{FrameBytes, SHADOW_FRAME_BYTES},
    maps::{FrameCasters, SceneMaps},
    mesh::RigidMesh,
    shell::FURNITURE,
    views::{Caster, CasterViews, MOVING},
};
use crate::RenderError;

/// Scene shader code with room shadows, before [`frame::inject`] fills in the numbers it takes from Rust.
pub(crate) const SCENE_SHADOWS_SHADER: &str = include_str!("shaders/room_shadows.wgsl");
/// The depth format of the scene's shadow maps. Sixteen bits halve their memory next to `Depth32Float`. They are
/// fine enough because each view stores the depth over the range of its own casters.
pub(crate) const DEPTH_MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;
/// The format of the ambient occlusion volume: occlusion rather than openness, so a texture nothing was written to
/// occludes nothing.
pub(crate) const OCCLUSION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub(crate) fn shadow_bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("room shadow bindings"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(SHADOW_FRAME_BYTES),
                },
                count: None,
            },
            texture(1),
            texture(2),
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D3,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// The textures and the sampler the scene shader reads the room shadows from.
pub(crate) struct SceneMapBindings<'a> {
    pub(crate) rigid_atlas: &'a wgpu::TextureView,
    pub(crate) moving_atlas: &'a wgpu::TextureView,
    pub(crate) comparison: &'a wgpu::Sampler,
}

pub(crate) struct ShadowPass {
    mesh: RigidMesh,
    triangles: TriangleCache,
    maps: SceneMaps,
    ambient: AmbientVolume,
    /// Whether the maps can be read back (`SceneQuality::inspect_shadows`).
    inspectable: bool,
    /// The views of the casters that stand still, and the rigid set and light they were made for.
    rigid_views: CasterViews,
    rigid_views_for: Option<(u64, [u32; 3])>,
    moving_views: CasterViews,
    frame: FrameBytes,
    generation: u64,
    pending: bool,
    light: Option<[f32; 3]>,
    /// Only shared draws promise that a revision identifies the geometry and light.
    shared_frame: Option<(u64, u64)>,
    moving_dirty: bool,
}

impl ShadowPass {
    pub(crate) fn new(device: &wgpu::Device, assets: &SceneAssets, inspectable: bool) -> Self {
        Self {
            mesh: RigidMesh::new(device),
            triangles: TriangleCache::new(assets),
            maps: SceneMaps::new(device, inspectable),
            ambient: AmbientVolume::new(device, inspectable),
            inspectable,
            rigid_views: CasterViews::new(FURNITURE),
            rigid_views_for: None,
            moving_views: CasterViews::new(MOVING),
            frame: FrameBytes::new(),
            generation: 0,
            pending: false,
            light: None,
            shared_frame: None,
            moving_dirty: false,
        }
    }

    pub(crate) fn replaces_shadow(&self, draw: &PreparedDraw<'_, '_>) -> bool {
        self.triangles.replaces_shadow(draw)
    }

    /// Prepares just the shadow casters of the scene. Moving vertices travel with its constants. With `synchronous`
    /// the room's occlusion is baked before this returns, so an offscreen frame does not depend on timing.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        shared: bool,
        synchronous: bool,
    ) -> Result<(), RenderError> {
        if self.pending {
            self.invalidate();
        }
        self.pending = true;
        // A bake that finished moves the volume, which the frame's header says where, so the frame is made again even
        // when its scene is the one of the last.
        let baked = self.ambient.poll(queue);
        let key = shared.then_some((scene.producer_id, scene.revision));
        if key.is_some() && self.shared_frame == key && !baked {
            return Ok(());
        }
        self.shared_frame = None;
        let Some(light) = scene.lights.first() else {
            if self.light.take().is_some() {
                self.generation += 1;
            }
            return Ok(());
        };
        let rigid_key = self.triangles.update(assets, scene)?;
        let triangles = &self.triangles.triangles;
        let [x, y, z, _] = light.world_position;
        let light = [x, y, z];
        self.mesh.update(device, queue, &triangles.rigid, rigid_key)?;
        let views_for = (rigid_key, light.map(f32::to_bits));
        if self.rigid_views_for != Some(views_for) {
            let casters = triangles.rigid_spans.iter().map(|span| caster(&triangles.rigid, 0, span));
            self.rigid_views.update(light, casters);
            self.rigid_views.see_all(light, &triangles.rigid);
            self.rigid_views_for = Some(views_for);
        }
        // The frame uploads the moved casters after the deforming ones.
        let moved_base = triangles.moving.len() as u32;
        self.moving_views.update(
            light,
            triangles.spans.iter().map(|span| {
                let (vertices, base) = if span.moved { (&triangles.moved, moved_base) } else { (&triangles.moving, 0) };
                caster(vertices, base, span)
            }),
        );
        self.ambient.update(
            queue,
            &[&triangles.rigid, &triangles.decals, &triangles.resting],
            self.triangles.ambient_key(),
            synchronous,
        );
        let view = scene.camera.view;
        let eye = |row: usize| -view[row] * view[12] - view[row + 1] * view[13] - view[row + 2] * view[14];
        let placement = self.ambient.placement();
        self.frame.set_light(light);
        self.frame.set_eye([eye(0), eye(4), eye(8)]);
        self.frame.set_ambient(placement.origin, placement.scale);
        self.frame.set_views(self.rigid_views.views(), self.moving_views.views());
        self.light = Some(light);
        self.shared_frame = key;
        self.moving_dirty = true;
        self.generation += 1;
        Ok(())
    }

    pub(crate) fn encode(&mut self, encoder: &mut wgpu::CommandEncoder, frame: FrameCasters<'_>) {
        if let Some(light) = self.light {
            let moving = frame.moving.filter(|_| self.moving_dirty).map(|vertices| (vertices, &self.moving_views));
            self.maps.encode(encoder, frame.views, (&self.mesh, &self.rigid_views, light), moving);
            self.moving_dirty = false;
        }
    }

    pub(crate) fn commit(&mut self) {
        self.pending = false;
    }

    pub(crate) fn invalidate(&mut self) {
        self.maps.invalidate();
        self.shared_frame = None;
        self.pending = false;
    }

    /// Identifies the shadow data packed with a draw, even when a direct draw changes inputs under one scene revision.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// How draw `index` receives, as the number the scene shader reads.
    pub(crate) fn receiver_kind(&self, index: usize) -> u32 {
        if self.light.is_none() { Receiver::None.kind() } else { self.triangles.receiver_kind(index) }
    }

    /// The bytes of the frame's `ShadowFrame`.
    pub(crate) fn frame_bytes(&self) -> &[u8] {
        self.frame.as_bytes()
    }

    pub(crate) fn moving_vertices(&self) -> [&[[f32; 4]]; 2] {
        if self.light.is_none() {
            return [&[], &[]];
        }
        [&self.triangles.triangles.moving, &self.triangles.triangles.moved]
    }

    pub(crate) fn map_bindings(&self) -> SceneMapBindings<'_> {
        SceneMapBindings {
            rigid_atlas: self.maps.rigid_atlas(),
            moving_atlas: self.maps.moving_atlas(),
            comparison: self.maps.comparison(),
        }
    }

    /// The room's ambient occlusion volume and its sampler.
    pub(crate) fn ambient(&self) -> (&wgpu::TextureView, &wgpu::Sampler) {
        self.ambient.bindings()
    }

    /// The layout of the group that binds a frame buffer's caster views to the depth passes.
    pub(crate) fn views_layout(&self) -> &wgpu::BindGroupLayout {
        self.maps.views_layout()
    }
}

/// The casters of `span` in `vertices`, which start at vertex `base` of their map's buffer.
fn caster<'a>(vertices: &'a [[f32; 4]], base: u32, span: &Span) -> Caster<'a> {
    let vertices = vertices.get(span.start as usize..span.end as usize).unwrap_or_default();
    Caster { vertices, first: base + span.start, actor: span.actor }
}

/// Rows from the space a fragment lights in to world space. Skins light in view space and cloth in world space.
pub(crate) fn lit_to_world(draw: &PreparedDraw<'_, '_>, inverse_view: &[f32; 16]) -> [[f32; 4]; 3] {
    let rows = |m: &[f32; 16]| std::array::from_fn(|axis| [m[axis], m[4 + axis], m[8 + axis], m[12 + axis]]);
    match draw.shader_family {
        ShaderFamily::Skin2 | ShaderFamily::Skin3 | ShaderFamily::Skin4 => rows(inverse_view),
        ShaderFamily::Dynamic => [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        _ => rows(&draw.world),
    }
}

pub(crate) fn inverse_view(scene: &PreparedScene<'_, '_>) -> [f32; 16] {
    invert_affine(&scene.camera.view)
        .unwrap_or([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame of `scene` with room shadows, as RGBA rows, under a light that leaves the colours below white: the
    /// ambient light the scene starts with is white already, and would hide what a shadow takes away.
    fn capture(assets: &SceneAssets, scene: &mut PreparedScene<'_, '_>) -> Vec<u8> {
        let (mut context, mut presenter) = crate::GpuContext::headless(
            (640, 480),
            openosaka_config::Backend::Vulkan,
            crate::GpuProfile::Interactive,
            &openosaka_config::Gpu::Auto,
            crate::SceneQuality { room_shadows: true, ..crate::SceneQuality::LEVEL_ZERO },
        )
        .unwrap();
        assert_eq!(context.shadows_warning(), None);
        scene.revision += 1;
        scene.lights.make_mut()[0].rgba = [0.6, 0.6, 0.6, 1.0];
        for draw in scene.draws.make_mut() {
            draw.ambient = [0.3, 0.3, 0.3, 0.0];
            draw.material_extra = None;
        }
        context.draw(&mut presenter, assets, scene, None).unwrap();
        context.readback_rgba(&mut presenter).unwrap()
    }

    /// Adds `caster` to the scene, casting from `world` and unseen by the camera.
    fn add_unseen_caster<'a, 'b>(
        scene: &mut PreparedScene<'a, 'b>,
        mut caster: PreparedDraw<'a, 'b>,
        world: [f32; 16],
    ) {
        caster.world = world;
        caster.matrix_rows = [[0.0; 4]; 4];
        scene.draws.make_mut().push(caster);
    }

    /// The frame of `scene` with a sheet at `height`, unseen by the camera, over its draws: the draws themselves
    /// flattened and made `width` times as wide.
    fn covered(assets: &SceneAssets, scene: &mut PreparedScene<'_, '_>, height: f32, width: f32) -> Vec<u8> {
        let own = scene.draws.len();
        for index in 0..own {
            let caster = scene.draws[index].clone();
            let mut world = caster.world;
            for (axis, scale) in [(0, width), (1, 0.01), (2, width)] {
                world[4 * axis..4 * axis + 3].iter_mut().for_each(|value| *value *= scale);
            }
            world[13] = height;
            add_unseen_caster(scene, caster, world);
        }
        let image = capture(assets, scene);
        scene.draws.make_mut().truncate(own);
        image
    }

    fn brightness(pixel: &[u8]) -> i32 {
        pixel[..3].iter().map(|&channel| i32::from(channel)).sum()
    }

    /// The pixels clearly brighter in `a` than in `b`: a lost shadow adds a hundred or more to the three channels, and
    /// the ambient occlusion of another cover up to 15.
    fn brighter(a: &[u8], b: &[u8]) -> usize {
        let pixels = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
        pixels.filter(|(a, b)| brightness(*a) > brightness(*b) + 24).count()
    }

    /// The triangles of the kotatsu's quilt are nearly in line with the light, and each took the shadow of the table
    /// top above it or lost it by its own slope.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn a_steep_surface_is_as_dark_under_a_close_cover_as_under_a_far_one() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            scene.draws.make_mut().retain(|draw| draw.mesh.name == "kotatsuBodyShape");
            let open = capture(assets, scene);
            // The table top ends 36.9 units above the floor, and the light is 300 above it.
            let (close, far) = (covered(assets, scene, 40.0, 4.0), covered(assets, scene, 90.0, 4.0));
            assert!(brighter(&open, &far) > 1000, "the cover shadows the quilt");
            // The close cover also takes some ambient light from the quilt, so it may only be darker.
            assert_eq!(brighter(&close, &far), 0, "pixels the close cover leaves lit");
        });
    }

    /// Every view of the casters that stand still draws all of them, also the triangles that reach behind the light.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn a_cover_that_reaches_behind_the_light_shades_as_one_that_does_not() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            scene.draws.make_mut().retain(|draw| draw.mesh.name == "kotatsuBodyShape");
            // To one side, so that the views look across the room and the wide cover ends behind them.
            scene.lights.make_mut()[0].world_position = [250.0, 300.0, 0.0, 1.0];
            let open = capture(assets, scene);
            let narrow = covered(assets, scene, 90.0, 8.0);
            let wide = covered(assets, scene, 90.0, 60.0);
            assert!(brighter(&open, &narrow) > 1000, "the cover shadows the quilt");
            // The wide cover also takes some ambient light from the quilt, so it may only be darker.
            assert_eq!(brighter(&wide, &narrow), 0, "pixels the wide cover leaves lit");
        });
    }

    /// The straw hat, a part of hers like the hair over her face, is held between the light and her body.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn osaka_takes_the_shadow_of_her_own_parts() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            let hat = scene.draws.iter().find(|draw| draw.mesh.name == "cap_MugiwaraShape").unwrap().clone();
            scene.draws.make_mut().retain(|draw| draw.mesh.name == "osaka2003EShape");
            // The light at the camera, so the side of her in the picture is lit.
            let view = scene.camera.view;
            let eye: [f32; 3] =
                std::array::from_fn(|axis| -(0..3).map(|row| view[4 * axis + row] * view[12 + row]).sum::<f32>());
            let light = &mut scene.lights.make_mut()[0];
            light.world_position = [eye[0], eye[1], eye[2], 1.0];
            light.view_position = [0.0, 0.0, 0.0, 1.0];
            let open = capture(assets, scene);
            // The hat is about 160 units above the origin of its mesh, where her head is, and her body is below it.
            let mut world = hat.world;
            for axis in 0..3 {
                world[4 * axis..4 * axis + 3].iter_mut().for_each(|value| *value *= 3.0);
                world[12 + axis] = [0.0, 80.0 - 3.0 * 160.0, 0.0][axis] + 0.4 * (eye[axis] - [0.0, 80.0, 0.0][axis]);
            }
            add_unseen_caster(scene, hat, world);
            let covered = capture(assets, scene);
            let background = &open[..4];
            let (mut hers, mut darker) = (0, 0);
            for (before, after) in open.as_chunks::<4>().0.iter().zip(covered.as_chunks::<4>().0) {
                if before[..] != *background {
                    hers += 1;
                    darker += usize::from(brightness(after) < brightness(before) * 9 / 10);
                }
            }
            assert!(hers > 1000, "she is in the frame: {hers} pixels");
            assert!(darker * 4 > hers, "her hat darkens {darker} of her {hers} pixels");
        });
    }
}
