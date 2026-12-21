use super::{
    ATLAS_SHADER, DEPTH_SHADER,
    crop::{ATLAS_SIZE, ATLAS_TILES, Crop, FACES},
    frame::{SHADOW_FRAME_BYTES, inject},
    mesh::RigidMesh,
    views::{VIEW_ATLAS, ViewDraw, view_tile},
};

const SCENE_DEPTH_FORMAT: wgpu::TextureFormat = super::DEPTH_MAP_FORMAT;

/// Bytes a texel of the depth maps takes: [`super::DEPTH_MAP_FORMAT`] is 16 bits.
pub(crate) const DEPTH_BYTES: u64 = 2;

/// The projection and depth pipeline of the cube faces of the rigid atlas.
struct Radial {
    pipeline: wgpu::RenderPipeline,
    face_buffers: [wgpu::Buffer; FACES],
    face_groups: [wgpu::BindGroup; FACES],
}

/// Bytes of a face's constants: the light's position, the face's number, and its crop (centre then scale).
const FACE_BYTES: u64 = 48;

impl Radial {
    fn new(device: &wgpu::Device) -> Self {
        let face_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("raster light face"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let face_buffers = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("raster face constants"),
                size: FACE_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let face_groups = std::array::from_fn(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("raster face bindings"),
                layout: &face_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: face_buffers[i].as_entire_binding() }],
            })
        });
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raster radial depth shader"),
            source: wgpu::ShaderSource::Wgsl(format!("{DEPTH_SHADER}\n{ATLAS_SHADER}").into()),
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("raster depth layout"),
            bind_group_layouts: &[Some(&face_layout)],
            immediate_size: 0,
        });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("raster radial depth"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs_atlas"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 0,
                        shader_location: 0,
                    }],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: SCENE_DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shadow_shader,
                entry_point: Some("fs_atlas"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline: shadow_pipeline, face_buffers, face_groups }
    }

    fn set_faces(&self, queue: &wgpu::Queue, light: [f32; 3], crops: &[Crop; FACES]) {
        for (face, (buffer, crop)) in self.face_buffers.iter().zip(crops).enumerate() {
            let words = [[light[0], light[1], light[2], 0.0], [face as f32, 0.0, 0.0, 0.0], crop.row()]
                .map(|row| row.map(f32::to_ne_bytes));
            queue.write_buffer(buffer, 0, words.as_flattened().as_flattened());
        }
    }
}

/// Shadow maps for the scene: a radial atlas of the rigid geometry, kept until the geometry or the light changes, and
/// one view per group of moving casters, drawn in one pass so the Osaka mesh need not sample its own shadow.
pub(crate) struct SceneMaps {
    radial: Radial,
    rigid: wgpu::TextureView,
    moving: wgpu::TextureView,
    views_pipeline: wgpu::RenderPipeline,
    views_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    cached_rigid: Option<(u64, [u32; 3])>,
    /// How many times the rigid atlas was drawn.
    rigid_draws: u64,
}

impl SceneMaps {
    /// With `inspectable` the depth maps can be copied out (`COPY_SRC`), which the debug tools read them with.
    pub(crate) fn new(device: &wgpu::Device, inspectable: bool) -> Self {
        let usage = if inspectable {
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
        };
        let depth_map = |label, width, height| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SCENE_DEPTH_FORMAT,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let views_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("room shadow caster views"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(SHADOW_FRAME_BYTES),
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("room shadow caster view shader"),
            source: wgpu::ShaderSource::Wgsl(inject(&format!("{DEPTH_SHADER}\n{}", include_str!("views.wgsl"))).into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("room shadow caster view layout"),
            bind_group_layouts: &[Some(&views_layout)],
            immediate_size: 0,
        });
        let views_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("room shadow caster views"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_view"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 0,
                        shader_location: 0,
                    }],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: SCENE_DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_view"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            radial: Radial::new(device),
            rigid: depth_map("room shadow atlas", ATLAS_SIZE[0], ATLAS_SIZE[1]),
            moving: depth_map("room shadow caster views", VIEW_ATLAS, VIEW_ATLAS),
            views_pipeline,
            views_layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("room shadow comparison"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare: Some(wgpu::CompareFunction::GreaterEqual),
                ..Default::default()
            }),
            cached_rigid: None,
            rigid_draws: 0,
        }
    }

    /// How many times the rigid atlas was drawn.
    pub(crate) fn rigid_draws(&self) -> u64 {
        self.rigid_draws
    }

    /// The depth atlas of the rigid casters.
    pub(crate) fn rigid_atlas(&self) -> &wgpu::TextureView {
        &self.rigid
    }

    /// The depth atlas of the moving casters' views.
    pub(crate) fn moving_atlas(&self) -> &wgpu::TextureView {
        &self.moving
    }

    /// The sampler that compares a receiver's depth with the atlases'.
    pub(crate) fn comparison(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    /// The layout of the group that binds the frame's caster views to their depth pass.
    pub(crate) fn views_layout(&self) -> &wgpu::BindGroupLayout {
        &self.views_layout
    }

    pub(crate) fn invalidate(&mut self) {
        self.cached_rigid = None;
    }

    pub(crate) fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        mesh: &RigidMesh,
        light: [f32; 3],
        crops: &[Crop; FACES],
        moving: Option<(MovingCasters<'_>, &[ViewDraw])>,
    ) {
        let key = (mesh.key, light.map(f32::to_bits));
        if self.cached_rigid != Some(key) {
            self.radial.set_faces(queue, light, crops);
            self.draw_rigid(encoder, mesh, crops);
            self.cached_rigid = Some(key);
            self.rigid_draws += 1;
            tracing::debug!(target: "openosaka::graphics", event = "graphics.room_shadow_map",
                rigid_vertices = mesh.vertices, light = ?light, "Room shadow map refreshed");
        }
        if let Some((moving, draws)) = moving {
            self.draw_moving(encoder, moving, draws);
        }
    }

    fn draw_rigid(&self, encoder: &mut wgpu::CommandEncoder, mesh: &RigidMesh, crops: &[Crop; FACES]) {
        let mut pass = depth_pass(encoder, &self.rigid);
        if mesh.vertices == 0 {
            return;
        }
        pass.set_pipeline(&self.radial.pipeline);
        pass.set_vertex_buffer(0, mesh.buffer.slice(..));
        for (face, ([x, y, width, height], crop)) in ATLAS_TILES.into_iter().zip(crops).enumerate() {
            if crop.is_empty() {
                continue;
            }
            pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, width, height);
            pass.set_bind_group(0, &self.radial.face_groups[face], &[]);
            pass.draw(0..mesh.vertices, 0..1);
        }
    }

    /// Draws each run of moving casters into its view; the instance tells the shader which view.
    fn draw_moving(&self, encoder: &mut wgpu::CommandEncoder, moving: MovingCasters<'_>, draws: &[ViewDraw]) {
        let mut pass = depth_pass(encoder, &self.moving);
        pass.set_pipeline(&self.views_pipeline);
        pass.set_bind_group(0, moving.views, &[]);
        pass.set_vertex_buffer(0, moving.vertices);
        for draw in draws {
            let (x, y, size) = view_tile(draw.view);
            pass.set_viewport(x as f32, y as f32, size as f32, size as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, size, size);
            pass.draw(draw.first..draw.first + draw.count, draw.view..draw.view + 1);
        }
    }
}

/// The frame's moving caster vertices, as uploaded, and the group binding the frame's views.
pub(crate) struct MovingCasters<'a> {
    pub(crate) vertices: wgpu::BufferSlice<'a>,
    pub(crate) views: &'a wgpu::BindGroup,
}

/// A pass that clears `depth` to the reversed far plane.
fn depth_pass<'a>(encoder: &'a mut wgpu::CommandEncoder, depth: &wgpu::TextureView) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
