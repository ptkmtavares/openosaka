//! GPU room visibility from rigid baked grids and moving occluders.

pub(crate) mod lighting;
pub(crate) mod lighting_cache;
mod lighting_deforming;
pub(crate) mod lighting_geometry;
pub(crate) mod lighting_raster;
pub(crate) mod lighting_spheres;
pub(crate) mod lighting_world;

use openosaka_scene::scene::{PreparedDraw, PreparedScene, SceneAssets};

use self::{
    lighting::{COMMON_SHADER, MASK_FORMAT, MeshBuffers},
    lighting_cache::Cache,
    lighting_geometry::TriangleCache,
    lighting_raster::Raster,
    lighting_spheres::SphereScratch,
    lighting_world::World,
};
use crate::RenderError;

const POSITION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const SURFACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Uint;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const LIGHT_RADIUS: f32 = 16.0;
const CONTACT_RANGE: f32 = 28.0;

pub(crate) fn eligible(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> Result<bool, RenderError> {
    lighting_geometry::eligible(assets, draw)
}

pub(crate) fn legacy_shadow(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> bool {
    lighting_geometry::legacy_shadow(assets, draw)
}

pub(crate) fn shadow_bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("room shadow mask layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    })
}

/// The per-pixel targets of the shadow pass for one scene group, as large as the group's own textures: a group drawn
/// into the corner of larger textures draws its shadow targets the same way.
pub(crate) struct ShadowTargets {
    size: (u32, u32),
    position: wgpu::TextureView,
    surface: wgpu::TextureView,
    depth: wgpu::TextureView,
    mask: wgpu::TextureView,
    common: wgpu::BindGroup,
    mask_group: wgpu::BindGroup,
}

pub(crate) struct ShadowPass {
    uniform: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    common_layout: wgpu::BindGroupLayout,
    mask_layout: wgpu::BindGroupLayout,
    camera_pipeline: wgpu::RenderPipeline,
    mesh: MeshBuffers,
    triangles: TriangleCache,
    spheres: SphereScratch,
    raster: Raster,
    world: World,
    cache: Cache,
    pending: bool,
}

impl ShadowPass {
    pub(crate) fn new(device: &wgpu::Device, mask_layout: &wgpu::BindGroupLayout) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("room shadow frame"),
            size: 7 * 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let constants = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let camera_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[constants] });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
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
                constants,
                texture(1, wgpu::TextureSampleType::Float { filterable: false }),
                texture(2, wgpu::TextureSampleType::Uint),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&camera_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("room shadow positions"),
            source: wgpu::ShaderSource::Wgsl(COMMON_SHADER.into()),
        });
        let camera_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("room shadow positions"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("world_in_camera"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                })],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("write_world"),
                compilation_options: Default::default(),
                targets: &[Some(POSITION_FORMAT.into()), Some(SURFACE_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let raster = Raster::new(device, &common_layout);
        let world = World::new(device, &common_layout);
        let cache = Cache::new(device, &common_layout, world.layout(), raster.textures_layout());
        Self {
            uniform,
            camera_group,
            common_layout,
            mask_layout: mask_layout.clone(),
            camera_pipeline,
            mesh: MeshBuffers::new(device),
            triangles: TriangleCache::new(),
            spheres: SphereScratch::new(),
            raster,
            world,
            cache,
            pending: false,
        }
    }

    /// Encodes the visibility mask of `scene` drawn at `size` into the corner of `targets`, which are made or made again
    /// for `capacity` (the scene group's texture size) when they are of another size. Returns the bind group the scene
    /// pass reads the mask through.
    #[expect(clippy::too_many_arguments, reason = "the live scene, targets and encoder are borrowed for this pass")]
    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        targets: &mut Option<ShadowTargets>,
        (capacity, size): ((u32, u32), (u32, u32)),
        clip_scale: [f32; 2],
    ) -> Result<wgpu::BindGroup, RenderError> {
        if self.pending {
            self.invalidate();
        }
        self.pending = true;
        if size.0 == 0
            || size.1 == 0
            || size.0 > capacity.0
            || size.1 > capacity.1
            || capacity.0 > device.limits().max_texture_dimension_2d
            || capacity.1 > device.limits().max_texture_dimension_2d
        {
            return Err(RenderError("invalid room shadow extent".into()));
        }
        let targets = match targets {
            Some(targets) if targets.size == capacity => targets,
            slot => slot.insert(self.create_targets(device, capacity)),
        };
        let Some(light) = scene.lights.first() else {
            clear_mask(encoder, &targets.mask);
            return Ok(targets.mask_group.clone());
        };
        let (rigid_key, rigid_changed) = self.triangles.update(assets, scene)?;
        let triangles = &self.triangles.triangles;
        if triangles.rigid.is_empty() && triangles.moving.is_empty() && triangles.moved.is_empty() {
            clear_mask(encoder, &targets.mask);
            return Ok(targets.mask_group.clone());
        }
        self.mesh.update(device, queue, triangles, rigid_key, rigid_changed)?;
        self.world.prepare_rigid(device, triangles, self.mesh.rigid_key)?;
        let [lx, ly, lz, _] = light.world_position;
        let view = scene.camera.view;
        let inverse_translation =
            |row: usize| -view[row] * view[12] - view[row + 1] * view[13] - view[row + 2] * view[14];
        let mut uniforms = [[0.0; 4]; 7];
        uniforms[..4].copy_from_slice(&scene.pv_rows);
        uniforms[4] = [inverse_translation(0), inverse_translation(4), inverse_translation(8), CONTACT_RANGE];
        uniforms[5] = [lx, ly, lz, LIGHT_RADIUS];
        uniforms[6] = [clip_scale[0], clip_scale[1], 1.0 / size.0 as f32, -1.0 / size.1 as f32];
        let bytes = uniforms.map(|row| row.map(f32::to_ne_bytes));
        queue.write_buffer(&self.uniform, 0, bytes.as_flattened().as_flattened());
        let occluders = self.spheres.update(&triangles.moving);
        let moved = !triangles.moved.is_empty();
        let bake =
            self.cache.prepare(device, queue, &triangles.rigid, &self.mesh, uniforms[5], occluders, moved, true)?;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("room shadow positions"),
                color_attachments: &[Some(color(&targets.position)), Some(color(&targets.surface))],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if capacity != size {
                pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, size.0, size.1);
            }
            pass.set_pipeline(&self.camera_pipeline);
            pass.set_bind_group(0, Some(&self.camera_group), &[]);
            // Instance 1 marks receivers without baked nodes: skinned, cloth and recently moved geometry.
            for (buffer, count, instance) in [
                (&self.mesh.rigid, self.mesh.rigid_vertices, 0),
                (&self.mesh.moving, self.mesh.moving_vertices, 1),
                (&self.mesh.moved, self.mesh.moved_vertices, 1),
            ] {
                if count != 0 {
                    pass.set_vertex_buffer(0, Some(buffer.slice(..)));
                    pass.draw(0..count, instance..instance + 1);
                }
            }
        }
        self.raster.encode_rigid(queue, encoder, &self.mesh, [lx, ly, lz]);
        self.raster.encode_moved(encoder, &self.mesh);
        if bake.now {
            tracing::debug!(target: "openosaka::graphics", event = "graphics.room_shadows_baked", rigid_vertices = triangles.rigid.len(), moving_vertices = triangles.moving.len(), moved_vertices = triangles.moved.len(), "Room shadows baked");
            self.cache.encode_bake(encoder, &targets.common, self.world.group());
        }
        self.cache.encode(
            encoder,
            &self.mesh,
            &targets.common,
            self.world.group(),
            self.raster.shadow_group(),
            &targets.mask,
        );
        Ok(targets.mask_group.clone())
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

    fn create_targets(&self, device: &wgpu::Device, size: (u32, u32)) -> ShadowTargets {
        let target = |format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("room shadow target"),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let sampled = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let position = target(POSITION_FORMAT, sampled);
        let surface = target(SURFACE_FORMAT, sampled);
        let depth = target(DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let mask = target(MASK_FORMAT, sampled);
        let common = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.common_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&position) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&surface) },
            ],
        });
        let mask_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.mask_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&mask) }],
        });
        ShadowTargets { size, position, surface, depth, mask, common, mask_group }
    }
}

fn color(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
    }
}

fn clear_mask(encoder: &mut wgpu::CommandEncoder, mask: &wgpu::TextureView) {
    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("clear room shadow mask"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: mask,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}
