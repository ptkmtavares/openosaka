use super::{
    ATLAS_SHADER, DEPTH_SHADER,
    frame::{SHADOW_FRAME_BYTES, inject},
    mesh::RigidMesh,
    views::{VIEW_ATLAS, ViewDraw, view_tile},
};

const FACE_COUNT: u32 = 6;
const SCENE_DEPTH_FORMAT: wgpu::TextureFormat = super::DEPTH_MAP_FORMAT;

/// The projection and depth pipeline of the cube faces of the rigid atlas.
struct Radial {
    pipeline: wgpu::RenderPipeline,
    face_buffers: [wgpu::Buffer; 6],
    face_groups: [wgpu::BindGroup; 6],
}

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
                size: 32,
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

    fn set_light(&self, queue: &wgpu::Queue, light: [f32; 3]) {
        for (face, buffer) in self.face_buffers.iter().enumerate() {
            let words = [[light[0], light[1], light[2], 0.0], [face as f32, 0.0, 0.0, 0.0]]
                .map(|row| row.map(f32::to_ne_bytes));
            queue.write_buffer(buffer, 0, words.as_flattened().as_flattened());
        }
    }
}

/// Texels along a face of the rigid atlas, which keeps the steps small in shadows by the far walls. The atlas is
/// 3072 texels wide, within the 4096 every Vulkan device supports (Direct3D 12 supports 16384), and is drawn only when
/// the rigid geometry or the light changes.
const ATLAS_FACE: u32 = 1024;
/// Cube faces are packed three across in two rows.
pub(crate) const ATLAS_COLUMNS: u32 = 3;
const ATLAS_ROWS: u32 = FACE_COUNT / ATLAS_COLUMNS;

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
}

impl SceneMaps {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let depth_map = |label, width, height| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SCENE_DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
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
            rigid: depth_map("room shadow atlas", ATLAS_FACE * ATLAS_COLUMNS, ATLAS_FACE * ATLAS_ROWS),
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
        }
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
        moving: Option<(MovingCasters<'_>, &[ViewDraw])>,
    ) {
        let key = (mesh.key, light.map(f32::to_bits));
        if self.cached_rigid != Some(key) {
            if self.cached_rigid.is_none_or(|(_, before)| before != key.1) {
                self.radial.set_light(queue, light);
            }
            self.draw_rigid(encoder, mesh);
            self.cached_rigid = Some(key);
            tracing::debug!(target: "openosaka::graphics", event = "graphics.room_shadow_map",
                rigid_vertices = mesh.vertices, light = ?light, "Room shadow map refreshed");
        }
        if let Some((moving, draws)) = moving {
            self.draw_moving(encoder, moving, draws);
        }
    }

    fn draw_rigid(&self, encoder: &mut wgpu::CommandEncoder, mesh: &RigidMesh) {
        let mut pass = depth_pass(encoder, &self.rigid);
        if mesh.vertices == 0 {
            return;
        }
        pass.set_pipeline(&self.radial.pipeline);
        pass.set_vertex_buffer(0, mesh.buffer.slice(..));
        for face in 0..FACE_COUNT {
            let x = face % ATLAS_COLUMNS * ATLAS_FACE;
            let y = face / ATLAS_COLUMNS * ATLAS_FACE;
            pass.set_viewport(x as f32, y as f32, ATLAS_FACE as f32, ATLAS_FACE as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, ATLAS_FACE, ATLAS_FACE);
            pass.set_bind_group(0, &self.radial.face_groups[face as usize], &[]);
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
