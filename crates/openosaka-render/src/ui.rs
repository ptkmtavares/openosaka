//! The in-game menu's pass: egui's meshes drawn over the finished frame.
//!
//! The menu crate tessellates its interface into [`UiPaint`]; [`GpuContext::draw_with_ui`] draws it with `egui-wgpu`
//! after the presentation pass, on the surface (window pixels) or, offscreen, on the presenter's stage. The renderer,
//! its pipeline, its buffers and every texture it holds are created by the first paint and dropped by
//! [`GpuContext::release_ui`], so a game whose menu is closed holds none of them.
//!
//! The targets are UNORM: egui-wgpu then writes the colours of the interface as they are, with dithering off so a
//! flat colour reads back exactly.

use epaint::ClippedPrimitive;
use epaint::textures::TexturesDelta;
use openosaka_config::DEFAULT_BRIGHTNESS_PERCENT;

use crate::RenderError;
use crate::context::GpuContext;

/// Size of the uniform block `shaders/ui_grade.wgsl` reads: the gain, padded to the 16 bytes of a uniform block.
const GAIN_BYTES: u64 = 16;

/// Everything the menu asks the renderer to draw in one frame.
pub struct UiPaint<'a> {
    /// The tessellated meshes, in points: window pixels divided by `pixels_per_point`.
    pub primitives: &'a [ClippedPrimitive],
    /// The texture changes since the last frame: new fonts and images, and the ones to forget. The renderer takes them
    /// out when it applies them, even when the frame itself is skipped, so a skipped frame never loses an upload and
    /// the delta is empty again afterwards.
    pub textures: &'a mut TexturesDelta,
    /// Window pixels per point of `primitives`.
    pub pixels_per_point: f32,
    /// The scene passed to the same call is the one this presenter drew last, unchanged, so its scene target is kept
    /// and only the interface is drawn again. The caller knows when the world is paused and nothing else changed.
    pub reuse_scene: bool,
}

/// The format the interface is drawn in for a target: the surface's, or the stage's offscreen.
pub(crate) fn target_format(offscreen: bool, surface: wgpu::TextureFormat) -> wgpu::TextureFormat {
    if offscreen { wgpu::TextureFormat::Rgba8Unorm } else { surface }
}

/// What the interface is drawn into.
pub(crate) struct UiTarget<'a> {
    /// The surface or the stage.
    pub(crate) view: &'a wgpu::TextureView,
    /// Its size in pixels.
    pub(crate) size: (u32, u32),
    /// `color.ui_brightness` in percent.
    pub(crate) brightness_percent: u16,
}

/// The egui renderer and the format it was built for.
pub(crate) struct UiPass {
    format: wgpu::TextureFormat,
    renderer: egui_wgpu::Renderer,
    /// What `color.ui_brightness` needs, built the first time the brightness is not neutral.
    grade: Option<Grade>,
}

/// The pass that lays the menu over the frame with a gain: a layer the menu is drawn into first, and the pipeline that
/// composites it.
struct Grade {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    gain: wgpu::Buffer,
    /// The brightness, in percent, whose gain `gain` holds.
    written: Option<u16>,
    layer: Option<Layer>,
}

/// The layer of one target size.
struct Layer {
    size: (u32, u32),
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

impl Grade {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("menu grade bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(GAIN_BYTES),
                    },
                    count: None,
                },
            ],
        });
        let layout_ref = [Some(&layout)];
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("menu grade pipeline layout"),
            bind_group_layouts: &layout_ref,
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("menu grade shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ui_grade.wgsl").into()),
        });
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let targets = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState { color: over, alpha: over }),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("menu grade"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_grade"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_grade"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let gain = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("menu grade gain"),
            size: GAIN_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, layout, gain, written: None, layer: None }
    }

    /// The layer for a target of `size`, made again when the size changed.
    fn layer(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> (&wgpu::RenderPipeline, &Layer) {
        let kept = self.layer.take().filter(|layer| layer.size == size);
        let layer = if let Some(layer) = kept {
            layer
        } else {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("menu layer"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("menu grade bind group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: self.gain.as_entire_binding() },
                ],
            });
            Layer { size, view, group }
        };
        (&self.pipeline, &*self.layer.insert(layer))
    }
}

impl UiPass {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let options = egui_wgpu::RendererOptions { dithering: false, ..egui_wgpu::RendererOptions::default() };
        Self { format, renderer: egui_wgpu::Renderer::new(device, format, options), grade: None }
    }

    /// Records the interface into `target` over what it holds. Returns the command buffers the renderer made, which
    /// are submitted before `encoder`'s.
    ///
    /// At a brightness other than neutral the interface is drawn into a transparent layer first, and the layer is laid
    /// over the target with the gain; at the neutral value it is drawn straight into the target.
    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        UiTarget { view: target, size, brightness_percent }: UiTarget<'_>,
        paint: &UiPaint<'_>,
    ) -> Vec<wgpu::CommandBuffer> {
        let screen =
            egui_wgpu::ScreenDescriptor { size_in_pixels: [size.0, size.1], pixels_per_point: paint.pixels_per_point };
        let buffers = self.renderer.update_buffers(device, queue, encoder, paint.primitives, &screen);
        let draw = |renderer: &mut egui_wgpu::Renderer,
                    encoder: &mut wgpu::CommandEncoder,
                    view: &wgpu::TextureView,
                    load: wgpu::LoadOp<wgpu::Color>| {
            let color_attachments = [Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })];
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &color_attachments,
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.render(&mut pass.forget_lifetime(), paint.primitives, &screen);
        };
        if brightness_percent == DEFAULT_BRIGHTNESS_PERCENT {
            draw(&mut self.renderer, encoder, target, wgpu::LoadOp::Load);
            return buffers;
        }
        let format = self.format;
        let grade = self.grade.get_or_insert_with(|| Grade::new(device, format));
        if grade.written != Some(brightness_percent) {
            let mut block = [0_u8; GAIN_BYTES as usize];
            let gain = f32::from(brightness_percent) / f32::from(DEFAULT_BRIGHTNESS_PERCENT);
            block[..4].copy_from_slice(&gain.to_ne_bytes());
            queue.write_buffer(&grade.gain, 0, &block);
            grade.written = Some(brightness_percent);
        }
        let (pipeline, layer) = grade.layer(device, format, size);
        draw(&mut self.renderer, encoder, &layer.view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
        let color_attachments = [Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &color_attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &layer.group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        buffers
    }
}

impl GpuContext {
    /// Drops the interface renderer: its pipeline, buffers and every texture it holds. The next paint builds it again,
    /// and must send every texture again (an egui context that was released does).
    pub fn release_ui(&mut self) {
        self.ui = None;
    }

    /// The interface renderer for a target of `format`, built on first use.
    ///
    /// # Errors
    ///
    /// The renderer was built for another format: its textures belong to that renderer, so [`GpuContext::release_ui`]
    /// comes first.
    pub(crate) fn ui_pass(&mut self, format: wgpu::TextureFormat) -> Result<&mut UiPass, RenderError> {
        let pass = self.ui.get_or_insert_with(|| UiPass::new(&self.device, format));
        if pass.format == format {
            Ok(pass)
        } else {
            Err(RenderError(format!(
                "the interface renderer draws {:?} targets; release it before drawing to {format:?}",
                pass.format
            )))
        }
    }

    /// Applies, and takes out of `textures`, the changes that must exist before painting: new and changed images.
    pub(crate) fn apply_ui_textures(
        &mut self,
        format: wgpu::TextureFormat,
        textures: &mut TexturesDelta,
    ) -> Result<(), RenderError> {
        self.ui_pass(format)?;
        let Some(pass) = self.ui.as_mut() else { return Ok(()) };
        for (id, deltas) in textures.set.drain() {
            for delta in &deltas {
                pass.renderer.update_texture(&self.device, &self.queue, id, delta);
            }
        }
        Ok(())
    }

    /// Forgets, and takes out of `textures`, the textures to free, once the frame that may still have used them is over.
    pub(crate) fn free_ui_textures(&mut self, textures: &mut TexturesDelta) {
        for id in textures.free.drain() {
            if let Some(pass) = self.ui.as_mut() {
                pass.renderer.free_texture(&id);
            }
        }
    }
}
