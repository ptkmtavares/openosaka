use super::lighting::{MeshBuffers, Upload};
use crate::RenderError;

/// Texels per side of the deforming geometry's map: about one room unit per texel around a standing actor.
const MAP_SIZE: u32 = 256;
const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The map's distance where nothing deforming lies, beyond any receiver.
const EMPTY_DISTANCE: f64 = 1.0e20;

/// The deforming geometry's distance from the main light, drawn on every frame through a frustum fitted to it, so its
/// shadow keeps the outline of the body at a fixed, small cost.
pub(crate) struct DeformingMap {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    map: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// Whether the current frame has deforming geometry in front of the light.
    drawn: bool,
}

/// The frustum the map is drawn through, for the receivers reading it.
pub(crate) struct DeformingView {
    pub(crate) rows: [[f32; 4]; 4],
    /// Map texels per radian near the frustum's axis, and 1 when the map holds anything.
    pub(crate) params: [f32; 4],
}

impl DeformingMap {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("deforming map view layout"),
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
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("deforming map view"),
            size: 5 * 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("deforming map view"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("deforming map shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lighting_deforming.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("deforming map layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("deforming map"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("deforming_vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("deforming_fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(MAP_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let target = |format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("deforming map"),
                    size: wgpu::Extent3d { width: MAP_SIZE, height: MAP_SIZE, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            pipeline,
            uniform,
            group,
            map: target(MAP_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING),
            depth: target(DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT),
            drawn: false,
        }
    }

    pub(crate) fn map(&self) -> &wgpu::TextureView {
        &self.map
    }

    pub(crate) fn bytes() -> u64 {
        u64::from(MAP_SIZE) * u64::from(MAP_SIZE) * 8
    }

    /// Fits the frustum from `light` (`[x, y, z, emitter radius]`) around `bounds` (`[x, y, z, r]`), widened by the
    /// emitter radius so the penumbra beyond the outline stays inside, and uploads it for the next [`Self::encode`].
    pub(crate) fn prepare(
        &mut self,
        upload: &mut impl Upload,
        light: [f32; 4],
        bounds: [f32; 4],
    ) -> Result<DeformingView, RenderError> {
        let axis: [f32; 3] = std::array::from_fn(|i| bounds[i] - light[i]);
        let distance = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        let radius = bounds[3] + light[3];
        self.drawn = bounds[3] > 0.0 && distance > radius * 1.01;
        if !self.drawn {
            return Ok(DeformingView { rows: [[0.0; 4]; 4], params: [0.0; 4] });
        }
        let forward = axis.map(|v| v / distance);
        let helper = if forward[1].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let cross = |a: [f32; 3], b: [f32; 3]| {
            [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
        };
        let right = {
            let r = cross(forward, helper);
            let length = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
            r.map(|v| v / length)
        };
        let up = cross(right, forward);
        let tangent = (radius / (distance * distance - radius * radius).sqrt()).max(1e-4);
        let near = (distance - radius).max(1e-2);
        let far = distance + radius;
        let (scale, offset) = (far / (far - near), -near * far / (far - near));
        let row = |v: [f32; 3], s: f32, add: f32| {
            let dot = v[0] * light[0] + v[1] * light[1] + v[2] * light[2];
            [v[0] * s, v[1] * s, v[2] * s, -dot * s + add]
        };
        let rows = [
            row(right, 1.0 / tangent, 0.0),
            row(up, 1.0 / tangent, 0.0),
            row(forward, scale, offset),
            row(forward, 1.0, 0.0),
        ];
        let words = [rows[0], rows[1], rows[2], rows[3], light].map(|row| row.map(f32::to_ne_bytes));
        upload.write(&self.uniform, words.as_flattened().as_flattened())?;
        // An angle of `tangent` from the axis reaches the map's edge, half the map away.
        Ok(DeformingView { rows, params: [MAP_SIZE as f32 * 0.5 / tangent, 1.0, 0.0, 0.0] })
    }

    /// Draws the map; without deforming geometry in front of the light the lookup does not read it, so nothing is drawn.
    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder, mesh: &MeshBuffers) {
        if !self.drawn || mesh.moving_vertices == 0 {
            return;
        }
        let colors = [Some(wgpu::RenderPassColorAttachment {
            view: &self.map,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r: EMPTY_DISTANCE, g: 0.0, b: 0.0, a: 0.0 }),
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, mesh.moving.slice(..));
        pass.draw(0..mesh.moving_vertices, 0..1);
    }
}
