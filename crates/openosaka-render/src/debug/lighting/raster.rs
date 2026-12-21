use super::{
    buffers::MeshBuffers,
    shaders::{MASK_FORMAT, common_shader},
};
use crate::shadow::{ATLAS_SHADER, DEPTH_SHADER};

/// Texels along a face of the comparison's radial depth maps.
const SHADOW_SIZE: u32 = 384;
const FACE_COUNT: u32 = 6;

/// Rasterized radial-depth shadows for the lighting capture.
pub(crate) struct Raster {
    radial: Radial,
    mask_pipeline: wgpu::RenderPipeline,
    rigid_faces: [wgpu::TextureView; 6],
    moving_faces: [wgpu::TextureView; 6],
    depth: wgpu::TextureView,
    textures_layout: wgpu::BindGroupLayout,
    shadow_group: wgpu::BindGroup,
    cached_rigid: Option<(u64, [u32; 3])>,
}

/// The projection and radial depth pipeline of the comparison's cube faces.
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
            source: wgpu::ShaderSource::Wgsl(
                format!("{DEPTH_SHADER}\n{ATLAS_SHADER}\n{}", include_str!("raster_depth.wgsl")).into(),
            ),
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("raster depth layout"),
            bind_group_layouts: &[Some(&face_layout)],
            immediate_size: 0,
        });
        let targets = [Some(wgpu::TextureFormat::R32Float.into())];
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("raster radial depth"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs_depth"),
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
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shadow_shader,
                entry_point: Some("fs_depth"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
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

impl Raster {
    pub(crate) fn new(device: &wgpu::Device, common: &wgpu::BindGroupLayout) -> Self {
        let radial = Radial::new(device);
        let array_texture = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: SHADOW_SIZE, height: SHADOW_SIZE, depth_or_array_layers: FACE_COUNT },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let rigid = array_texture("rigid radial shadow faces");
        let moving = array_texture("moving radial shadow faces");
        let faces = |texture: &wgpu::Texture| {
            std::array::from_fn(|i| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i as u32,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
        };
        let rigid_faces = faces(&rigid);
        let moving_faces = faces(&moving);
        let array_view = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let rigid_array = array_view(&rigid);
        let moving_array = array_view(&moving);
        let depth = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("raster shadow depth"),
                size: wgpu::Extent3d { width: SHADOW_SIZE, height: SHADOW_SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let textures_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("raster shadow textures"),
            entries: &std::array::from_fn::<_, 2, _>(|i| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }),
        });
        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("raster shadow texture bindings"),
            layout: &textures_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&rigid_array) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&moving_array) },
            ],
        });
        let mask_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raster lighting mask shader"),
            source: wgpu::ShaderSource::Wgsl(format!("{}\n{}", common_shader(), include_str!("raster.wgsl")).into()),
        });
        let mask_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("raster lighting mask layout"),
            bind_group_layouts: &[Some(common), Some(&textures_layout)],
            immediate_size: 0,
        });
        let mask_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("raster lighting mask"),
            layout: Some(&mask_layout),
            vertex: wgpu::VertexState {
                module: &mask_shader,
                entry_point: Some("fullscreen"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &mask_shader,
                entry_point: Some("raster_mask"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: MASK_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            radial,
            mask_pipeline,
            rigid_faces,
            moving_faces,
            depth,
            textures_layout,
            shadow_group,
            cached_rigid: None,
        }
    }

    /// The layout of [`Self::shadow_group`]: binding 0 holds the rigid faces and binding 1 the deforming faces.
    pub(crate) fn textures_layout(&self) -> &wgpu::BindGroupLayout {
        &self.textures_layout
    }

    pub(crate) fn shadow_group(&self) -> &wgpu::BindGroup {
        &self.shadow_group
    }

    fn face_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        face: usize,
        view: &wgpu::TextureView,
        buffer: &wgpu::Buffer,
        vertices: u32,
    ) {
        let colors = [Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r: 1.0e20, g: 0.0, b: 0.0, a: 0.0 }),
                store: wgpu::StoreOp::Store,
            },
        })];
        // Unlabelled: wgpu copies a pass label into a new string every frame.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &colors,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.radial.pipeline);
        pass.set_bind_group(0, &self.radial.face_groups[face], &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..vertices, 0..1);
    }

    pub(crate) fn texture_bytes(&self) -> u64 {
        u64::from(SHADOW_SIZE).pow(2) * u64::from(2 * FACE_COUNT + 1) * 4
    }

    pub(crate) fn invalidate(&mut self) {
        self.cached_rigid = None;
    }

    pub(crate) fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        mesh: &MeshBuffers,
        light: [f32; 3],
        input: &wgpu::BindGroup,
        output: &wgpu::TextureView,
    ) -> bool {
        let key = (mesh.rigid_key, light.map(f32::to_bits));
        let redraw_rigid = self.cached_rigid != Some(key);
        if redraw_rigid {
            self.radial.set_light(queue, light);
        }
        for face in 0..6 {
            if redraw_rigid {
                self.face_pass(encoder, face, &self.rigid_faces[face], &mesh.rigid, mesh.rigid_vertices);
            }
            self.face_pass(encoder, face, &self.moving_faces[face], &mesh.moving, mesh.moving_vertices);
        }
        self.cached_rigid = Some(key);
        let colors = [Some(wgpu::RenderPassColorAttachment {
            view: output,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("raster visibility mask"),
            color_attachments: &colors,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.mask_pipeline);
        pass.set_bind_group(0, input, &[]);
        pass.set_bind_group(1, &self.shadow_group, &[]);
        pass.draw(0..3, 0..1);
        redraw_rigid
    }
}
