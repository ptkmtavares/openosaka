//! Room shadows the scene pass draws itself: visibility baked on the rigid triangles when the rigid geometry or the main
//! light changes, and per frame trees of the deforming and the recently moved geometry the scene's fragments trace.

pub(crate) mod lighting;
pub(crate) mod lighting_cache;
mod lighting_deforming;
pub(crate) mod lighting_geometry;
pub(crate) mod lighting_raster;
pub(crate) mod lighting_spheres;
pub(crate) mod lighting_world;

use openosaka_scene::scene::{PreparedDraw, PreparedScene, SceneAssets, ShaderFamily};

use self::{
    lighting::MeshBuffers,
    lighting_cache::{Cache, bounds},
    lighting_geometry::{Receiver, TriangleCache, invert_affine},
    lighting_raster::Raster,
    lighting_spheres::{MAX_SPHERES, SphereScratch},
    lighting_world::{TreeBuilder, World},
};
use crate::RenderError;

/// The scene shader's room shadow code, after `shaders/scene.wgsl`: the shared math and ray tests, then
/// `fs_room_shadows`.
pub(crate) const SCENE_SHADOWS_SHADER: &str = concat!(
    include_str!("shadow/lighting_math.wgsl"),
    "\n",
    include_str!("shadow/lighting_trace.wgsl"),
    "\n",
    include_str!("shaders/room_shadows.wgsl"),
);
/// Bytes of `ShadowFrame` in `shaders/room_shadows.wgsl`: the light, eye, counts and sphere bounds rows, then the
/// spheres.
pub(crate) const SHADOW_FRAME_BYTES: u64 = ((4 + MAX_SPHERES) * 16) as u64;
const LIGHT_RADIUS: f32 = 16.0;
const CONTACT_RANGE: f32 = 28.0;

pub(crate) fn legacy_shadow(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> bool {
    lighting_geometry::legacy_shadow(assets, draw)
}

/// The layout of the scene pass's group 2 with `graphics.room_shadows`: the frame's `ShadowFrame` and trees, both in
/// the frame constants buffer, then what [`ShadowPass::bindings`] holds.
pub(crate) fn shadow_bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let storage = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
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
            storage(1),
            storage(2),
            storage(3),
            storage(4),
            storage(5),
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
        ],
    })
}

/// What the scene's group 2 binds besides the frame's own data (bindings 2 to 6 of [`shadow_bind_layout`]).
pub(crate) struct ShadowBindings<'a> {
    pub(crate) rigid_tree: &'a wgpu::Buffer,
    pub(crate) node_table: &'a wgpu::Buffer,
    pub(crate) rigid_vertices: &'a wgpu::Buffer,
    pub(crate) nodes: &'a wgpu::Buffer,
    pub(crate) raster_faces: &'a wgpu::TextureView,
}

/// The scalar inputs of a lit frame. Direct draws may change the light, camera or pose under the same scene revision.
#[derive(PartialEq)]
struct FrameInputs {
    scene: (u64, u64),
    rigid_key: u64,
    light: [[u32; 4]; 3],
    view: [u32; 16],
}

/// The GPU work of a prepared frame, before its scene pass: the rigid radial depth around `light` when it is not
/// already drawn, and the bake.
struct Work {
    light: [f32; 3],
    bake: bool,
}

pub(crate) struct ShadowPass {
    /// The constants the bake reads (the lighting comparison's `Frame`): the ambient occlusion range and the light.
    bake_frame: wgpu::Buffer,
    bake_inputs: wgpu::BindGroup,
    /// Bound in place of the nodes before the first bake.
    empty: wgpu::Buffer,
    mesh: MeshBuffers,
    triangles: TriangleCache,
    spheres: SphereScratch,
    raster: Raster,
    world: World,
    cache: Cache,
    deforming_tree: TreeBuilder,
    moved_tree: TreeBuilder,
    header: [u8; SHADOW_FRAME_BYTES as usize],
    /// The last frame packed with a main light. Without one, no draw receives.
    frame_inputs: Option<FrameInputs>,
    frame_receivers: Vec<Receiver>,
    generation: u64,
    bindings_generation: u64,
    pending: bool,
    work: Option<Work>,
}

impl ShadowPass {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let bake_frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("room shadow bake constants"),
            size: 7 * 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let common_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1, wgpu::TextureSampleType::Float { filterable: false }),
                texture(2, wgpu::TextureSampleType::Uint),
            ],
        });
        // The bake reads no camera targets; its layout, shared with the lighting comparison's lookup, binds them.
        let placeholder = |format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("room shadow bake placeholder"),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let positions = placeholder(wgpu::TextureFormat::Rgba32Float);
        let surfaces = placeholder(wgpu::TextureFormat::Rg32Uint);
        let bake_inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &common_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: bake_frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&positions) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&surfaces) },
            ],
        });
        let raster = Raster::new(device, &common_layout);
        let world = World::new(device, &common_layout);
        let cache = Cache::new(device, &common_layout, world.layout(), raster.textures_layout());
        Self {
            bake_frame,
            bake_inputs,
            empty: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("room shadow placeholder"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            mesh: MeshBuffers::new(device),
            triangles: TriangleCache::new(),
            spheres: SphereScratch::new(),
            raster,
            world,
            cache,
            deforming_tree: TreeBuilder::default(),
            moved_tree: TreeBuilder::default(),
            header: [0; SHADOW_FRAME_BYTES as usize],
            frame_inputs: None,
            frame_receivers: Vec::new(),
            generation: 0,
            bindings_generation: 0,
            pending: false,
            work: None,
        }
    }

    /// Extracts the frame's shadow casters, keeps the rigid geometry's buffers, tree and baked nodes for its rigid set
    /// and main light, and builds the frame's own shadow data ([`Self::frame_data`]) when the scene changed.
    /// [`Self::encode`] records what the GPU has to draw or bake before the scene pass.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
    ) -> Result<(), RenderError> {
        if self.pending {
            self.invalidate();
        }
        self.pending = true;
        self.work = None;
        let Some(light) = scene.lights.first() else {
            if self.frame_inputs.take().is_some() {
                self.generation += 1;
            }
            return Ok(());
        };
        let rigid_key = self.triangles.update(assets, scene)?;
        let triangles = &self.triangles.triangles;
        let inputs = FrameInputs {
            scene: (scene.producer_id, scene.revision),
            rigid_key,
            light: [light.world_position, light.view_position, light.rgba].map(|row| row.map(f32::to_bits)),
            view: scene.camera.view.map(f32::to_bits),
        };
        let [x, y, z, _] = light.world_position;
        let light = [x, y, z, LIGHT_RADIUS];
        let remade = self.mesh.update_rigid(device, queue, &triangles.rigid, rigid_key)?;
        let rebuilt = self.world.prepare_rigid(device, &triangles.rigid, rigid_key)?;
        let bake = self.cache.prepare_nodes(device, &triangles.rigid, &self.mesh, light, remade)?;
        if remade || rebuilt || bake.now {
            self.bindings_generation += 1;
        }
        if bake.now {
            tracing::debug!(target: "openosaka::graphics", event = "graphics.room_shadows_baked", rigid_vertices = triangles.rigid.len(), nodes = bake.nodes, rigid_key, light = ?[x, y, z], "Room shadows baked");
            let mut rows = [[0.0; 4]; 7];
            rows[4][3] = CONTACT_RANGE;
            rows[5] = light;
            let bytes = rows.map(|row| row.map(f32::to_ne_bytes));
            queue.write_buffer(&self.bake_frame, 0, bytes.as_flattened().as_flattened());
        }
        self.work = Some(Work { light: [x, y, z], bake: bake.now });
        if self.frame_inputs.as_ref() == Some(&inputs)
            && self.frame_receivers == self.triangles.receivers
            && self.deforming_tree.matches(&triangles.moving)
            && self.moved_tree.matches(&triangles.moved)
        {
            return Ok(());
        }
        self.frame_inputs = None;
        let limits = device.limits();
        let deforming_bytes = self.deforming_tree.update(&limits, &triangles.moving)?.len();
        self.moved_tree.update(&limits, &triangles.moved)?;
        let spheres = self.spheres.update(&triangles.moving);
        let spheres = &spheres[..spheres.len().min(MAX_SPHERES)];
        let view = scene.camera.view;
        let eye = |row: usize| -view[row] * view[12] - view[row + 1] * view[13] - view[row + 2] * view[14];
        let moved_start = u32::try_from(deforming_bytes / 16)
            .map_err(|_| RenderError("the deforming shadow tree is too large".into()))?;
        let counts = [spheres.len() as u32, moved_start, 0, 0].map(f32::from_bits);
        let rows = [light, [eye(0), eye(4), eye(8), CONTACT_RANGE], counts, bounds(spheres)];
        let words = rows.iter().chain(spheres).chain(std::iter::repeat(&[0.0; 4])).flatten();
        for (slot, word) in self.header.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *slot = word.to_ne_bytes();
        }
        self.frame_receivers.clone_from(&self.triangles.receivers);
        self.frame_inputs = Some(inputs);
        self.generation += 1;
        Ok(())
    }

    /// Records the rigid radial depth and the bake when the frame [`Self::prepare`] prepared needs them, before the
    /// scene pass reads them.
    pub(crate) fn encode(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder) {
        let Some(work) = self.work.take() else { return };
        self.raster.encode_rigid(queue, encoder, &self.mesh, work.light);
        if work.bake {
            self.cache.encode_bake(encoder, &self.bake_inputs, self.world.group());
        }
    }

    pub(crate) fn commit(&mut self) {
        self.cache.commit();
        self.pending = false;
    }

    pub(crate) fn invalidate(&mut self) {
        self.cache.invalidate();
        self.raster.invalidate();
        self.pending = false;
    }

    /// Counts the changes of the frame's shadow data: constants packed for another generation are packed again.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Counts the changes of [`Self::bindings`]: a group made for another generation is made again.
    pub(crate) fn bindings_generation(&self) -> u64 {
        self.bindings_generation
    }

    /// How draw `index` of the scene last prepared receives room shadows.
    pub(crate) fn receiver(&self, index: usize) -> Receiver {
        if self.frame_inputs.is_none() {
            return Receiver::None;
        }
        self.triangles.receivers.get(index).copied().unwrap_or(Receiver::None)
    }

    /// The frame's `ShadowFrame`, then its deforming and its moved tree, which the scene reads one after the other.
    pub(crate) fn frame_data(&self) -> (&[u8], [&[u8]; 2]) {
        (&self.header, [self.deforming_tree.bytes(), self.moved_tree.bytes()])
    }

    pub(crate) fn bindings(&self) -> ShadowBindings<'_> {
        let (node_table, nodes) = self.cache.node_buffers().unwrap_or((&self.empty, &self.empty));
        ShadowBindings {
            rigid_tree: self.world.rigid_tree(),
            node_table,
            rigid_vertices: &self.mesh.rigid,
            nodes,
            raster_faces: self.raster.rigid_faces(),
        }
    }
}

/// The rows from the space a draw's fragments light in (`PixelLitOutput::lit_position`) to the world: the draw's own
/// transform for rigid geometry, the camera's inverse view for skins, which light in view space, and the identity for
/// cloth, whose vertices are in the world. `inverse_view` is the camera's inverse view.
pub(crate) fn lit_to_world(draw: &PreparedDraw<'_, '_>, inverse_view: &[f32; 16]) -> [[f32; 4]; 3] {
    let rows = |m: &[f32; 16]| std::array::from_fn(|axis| [m[axis], m[4 + axis], m[8 + axis], m[12 + axis]]);
    match draw.shader_family {
        ShaderFamily::Skin2 | ShaderFamily::Skin3 | ShaderFamily::Skin4 => rows(inverse_view),
        ShaderFamily::Dynamic => [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        _ => rows(&draw.world),
    }
}

/// The camera's inverse view of `scene`, or the identity for a view that has none (no draw then receives a lit point
/// in a known place).
pub(crate) fn inverse_view(scene: &PreparedScene<'_, '_>) -> [f32; 16] {
    invert_affine(&scene.camera.view)
        .unwrap_or([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0])
}
