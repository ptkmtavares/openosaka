use std::ops::Range;

use super::{
    frame::{SHADOW_FRAME_BYTES, inject},
    mesh::RigidMesh,
    shell::RIGID_ATLAS,
    views::{CasterViews, MOVING_ATLAS, Tile, View},
};

const SCENE_DEPTH_FORMAT: wgpu::TextureFormat = super::DEPTH_MAP_FORMAT;

/// Bytes a texel of the depth maps takes: [`super::DEPTH_MAP_FORMAT`] is 16 bits.
pub(crate) const DEPTH_BYTES: u64 = 2;

/// Shadow maps for the scene: the atlas of the casters that stand still, kept until they or the light change, and the
/// atlas of the moving ones, drawn every frame. Both hold views of the light and are drawn alike.
pub(crate) struct SceneMaps {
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
            source: wgpu::ShaderSource::Wgsl(inject(include_str!("views.wgsl")).into()),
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
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        Self {
            rigid: depth_map("room shadow atlas", RIGID_ATLAS[0], RIGID_ATLAS[1]),
            moving: depth_map("moving room shadow atlas", MOVING_ATLAS, MOVING_ATLAS),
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

    /// Draws the rigid atlas when `mesh` or the light changed since it was drawn, and the moving one when `moving` is
    /// given. `frame` binds the views, `rigid`'s before those of the moving casters.
    pub(crate) fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::BindGroup,
        (mesh, rigid, light): (&RigidMesh, &[View], [f32; 3]),
        moving: Option<(wgpu::BufferSlice<'_>, &CasterViews)>,
    ) {
        let key = (mesh.key, light.map(f32::to_bits));
        if self.cached_rigid != Some(key) {
            // Every face sees the whole set, so a receiver reads all the casters between it and the light from one face.
            let faces = (0..).zip(rigid).map(|(index, view)| (index, view.tile, 0..mesh.vertices));
            self.draw(encoder, &self.rigid, frame, mesh.buffer.slice(..), faces);
            self.cached_rigid = Some(key);
            self.rigid_draws += 1;
            tracing::debug!(target: "openosaka::graphics", event = "graphics.room_shadow_map",
                rigid_vertices = mesh.vertices, light = ?light, "Room shadow map refreshed");
        }
        if let Some((vertices, views)) = moving {
            let first_view = rigid.len() as u32;
            let runs = views.draws().iter().filter_map(|draw| {
                let view = views.views().get(draw.view as usize)?;
                Some((first_view + draw.view, view.tile, draw.first..draw.first + draw.count))
            });
            self.draw(encoder, &self.moving, frame, vertices, runs);
        }
    }

    /// Draws each run of casters into its view's tile in `atlas`; the instance tells the shader which view of the frame
    /// it is.
    fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        atlas: &wgpu::TextureView,
        frame: &wgpu::BindGroup,
        vertices: wgpu::BufferSlice<'_>,
        runs: impl Iterator<Item = (u32, Tile, Range<u32>)>,
    ) {
        let mut pass = depth_pass(encoder, atlas);
        pass.set_pipeline(&self.views_pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_vertex_buffer(0, vertices);
        for (view, [x, y, width, height], casters) in runs {
            pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, width, height);
            pass.draw(casters, view..view + 1);
        }
    }
}

/// What the depth passes read of a frame's buffer: the group binding its views, and the vertices of the moving casters
/// when there are some.
pub(crate) struct FrameCasters<'a> {
    pub(crate) views: &'a wgpu::BindGroup,
    pub(crate) moving: Option<wgpu::BufferSlice<'a>>,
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
