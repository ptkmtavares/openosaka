//! Room shadows from bounded light-space depth maps.

mod ambient;
pub(crate) mod casters;
mod crop;
pub(crate) mod frame;
pub(crate) mod inspect;
pub(crate) mod maps;
pub(crate) mod mesh;
mod source;
mod views;

use openosaka_scene::scene::{PreparedDraw, PreparedScene, SceneAssets, ShaderFamily};

use self::{
    ambient::AmbientVolume,
    casters::{Receiver, TriangleCache, invert_affine},
    crop::{Crop, FACES, face_crops},
    frame::{FrameBytes, SHADOW_FRAME_BYTES},
    maps::{MovingCasters, SceneMaps},
    mesh::RigidMesh,
    views::CasterViews,
};
use crate::RenderError;

/// The pure functions of the shadow depth maps: the depth the maps store and the cube projection of the rigid atlas.
pub(crate) const DEPTH_SHADER: &str = include_str!("shadow/depth.wgsl");
/// The projection of a cube face of the rigid atlas, and the shader that writes its depth.
pub(crate) const ATLAS_SHADER: &str = include_str!("shadow/atlas.wgsl");
/// Scene shader code with room shadows, before [`frame::inject`] fills in the numbers it takes from Rust.
pub(crate) const SCENE_SHADOWS_SHADER: &str =
    concat!(include_str!("shadow/depth.wgsl"), "\n", include_str!("shaders/room_shadows.wgsl"));
/// The depth format of the scene's shadow maps. Sixteen bits halve their memory next to `Depth32Float`; the shaders
/// write a reversed linear depth (`atlas_depth`) because the perspective one is too coarse in 16 bits.
pub(crate) const DEPTH_MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;
/// The format of the ambient occlusion volume: occlusion rather than openness, so a texture nothing was written to
/// occludes nothing.
pub(crate) const OCCLUSION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// Emitter radius in room units: how far beyond a view's sphere a receiver may stand and still read it (it widens the
/// view's cone), which keeps the filter's taps at a silhouette. Source: tuned by eye on debug captures of the base
/// room, with no original counterpart; the lighting comparison uses the same radius for its soft shadows.
pub(crate) const LIGHT_RADIUS: f32 = 16.0;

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
    views: CasterViews,
    frame: FrameBytes,
    generation: u64,
    pending: bool,
    light: Option<[f32; 3]>,
    /// Where the rigid casters fall in each face of the light's cube, for the rigid set and light they were made for.
    crops: [Crop; FACES],
    crops_for: Option<(u64, [u32; 3])>,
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
            views: CasterViews::new(),
            frame: FrameBytes::new(),
            generation: 0,
            pending: false,
            light: None,
            crops: [Crop::EMPTY; FACES],
            crops_for: None,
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
        self.mesh.update(device, queue, &triangles.rigid, rigid_key)?;
        let crops_for = (rigid_key, [x, y, z].map(f32::to_bits));
        if self.crops_for != Some(crops_for) {
            self.crops = face_crops([x, y, z], &triangles.rigid);
            self.crops_for = Some(crops_for);
        }
        self.ambient.update(
            queue,
            &[&triangles.rigid, &triangles.decals, &triangles.resting],
            self.triangles.ambient_key(),
            synchronous,
        );
        let view = scene.camera.view;
        let eye = |row: usize| -view[row] * view[12] - view[row + 1] * view[13] - view[row + 2] * view[14];
        self.views.update([x, y, z], triangles);
        let placement = self.ambient.placement();
        self.frame.set_light([x, y, z], LIGHT_RADIUS);
        self.frame.set_eye([eye(0), eye(4), eye(8)]);
        self.frame.set_counts(!triangles.rigid.is_empty(), self.views.active());
        self.frame.set_crops(&self.crops);
        self.frame.set_ambient(placement.origin, placement.scale);
        self.frame.set_views(self.views.slots());
        self.light = Some([x, y, z]);
        self.shared_frame = key;
        self.moving_dirty = true;
        self.generation += 1;
        Ok(())
    }

    pub(crate) fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        moving: Option<MovingCasters<'_>>,
    ) {
        if let Some(light) = self.light {
            let moving = moving.filter(|_| self.moving_dirty).map(|moving| (moving, self.views.draws()));
            self.maps.encode(queue, encoder, &self.mesh, light, &self.crops, moving);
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

    pub(crate) fn receiver(&self, index: usize) -> Receiver {
        if self.light.is_none() {
            return Receiver::None;
        }
        self.triangles.receivers.get(index).copied().unwrap_or(Receiver::None)
    }

    /// Whether draw `index` is a part of the actor's own model.
    pub(crate) fn actor(&self, index: usize) -> bool {
        self.triangles.actors.get(index).copied().unwrap_or(false)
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

    /// The layout of the group that binds a frame buffer's caster views to the moving casters' depth pass.
    pub(crate) fn views_layout(&self) -> &wgpu::BindGroupLayout {
        self.maps.views_layout()
    }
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
