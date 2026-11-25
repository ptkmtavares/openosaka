use std::sync::Arc;

use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

use crate::{
    RenderError, TextureSampling,
    context::{GpuContext, GpuProfile, block_on},
    presenter::Presenter,
};
use openosaka_config::{Backend, Fit, Gpu};

/// `{OUTPUT}` is the premultiplied sample, or its straight-alpha form on a surface composited as post-multiplied.
const SHADER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var pixels: sampler;
struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) index: u32) -> Out {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return Out(vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0), vec2<f32>(corner.x, 1.0 - corner.y));
}
@fragment fn fs(in: Out) -> @location(0) vec4<f32> {
    let color = textureSample(image, pixels, in.uv);
    return {OUTPUT};
}
";
/// The sample as it is: the texture is premultiplied, which is what a `PreMultiplied` surface composites.
const PREMULTIPLIED_OUTPUT: &str = "color";
/// The straight-alpha form for a `PostMultiplied` surface; the epsilon only guards the division where alpha is 0 and
/// the premultiplied colour is already 0.
const POSTMULTIPLIED_OUTPUT: &str = "vec4<f32>(color.rgb / max(color.a, 0.0001), color.a)";

/// A still RGBA image stretched over its own window: the startup window. Pixels with zero alpha are transparent where
/// the platform composites alpha and black otherwise. The window is the image's size on the desktop, so a 1:1 draw is
/// exact and any other size is filtered.
pub struct Splash {
    // Declared first: the presenter (surface) drops before the context that owns the device.
    presenter: Presenter,
    context: GpuContext,
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}

impl Splash {
    /// `rgba` is `image.0` × `image.1` pixels; `surface` the window's physical size.
    pub fn new<W, D>(
        window: Arc<W>,
        display: D,
        image: (u32, u32),
        rgba: &[u8],
        surface: (u32, u32),
        backend: Backend,
        gpu: &Gpu,
    ) -> Result<Self, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
        D: HasDisplayHandle + std::fmt::Debug + Clone + Send + Sync + 'static,
    {
        let (width, height) = image;
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * crate::RGBA_BYTES as u64
            || width == 0
            || height == 0
        {
            return Err(RenderError("splash image is not width*height RGBA8".into()));
        }
        // Canvas (0, 0): the splash has no scene target, only the swapchain.
        let (context, presenter) = GpuContext::create(
            window,
            display,
            surface,
            (0, 0),
            Fit::Letterbox,
            backend,
            GpuProfile::Interactive,
            gpu,
            TextureSampling::LEVEL_ZERO,
            true,
        )?;
        let device = &context.device;
        // An oversized texture would only reach the uncaptured-error slot and leave a blank window.
        let limit = device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(RenderError(format!(
                "splash image {width}x{height} exceeds the {limit} texel limit of the GPU"
            )));
        }
        let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("splash image"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // Premultiplied, so the filter of a scaled draw does not bleed the colour of transparent texels into the edge.
        let mut premultiplied = Vec::with_capacity(rgba.len());
        for &[r, g, b, a] in rgba.as_chunks::<{ crate::RGBA_BYTES }>().0 {
            let scale = |channel: u8| ((u16::from(channel) * u16::from(a) + 127) / 255) as u8;
            premultiplied.extend([scale(r), scale(g), scale(b), a]);
        }
        context.queue.write_texture(
            texture.as_image_copy(),
            &premultiplied,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(crate::RGBA_BYTES as u32 * width),
                rows_per_image: Some(height),
            },
            extent,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("splash"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("splash"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("splash"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let output = if presenter.alpha_mode() == wgpu::CompositeAlphaMode::PostMultiplied {
            POSTMULTIPLIED_OUTPUT
        } else {
            PREMULTIPLIED_OUTPUT
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("splash"),
            source: wgpu::ShaderSource::Wgsl(SHADER.replace("{OUTPUT}", output).into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("splash"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("splash"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: presenter.surface_format(),
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self { presenter, context, pipeline, group })
    }

    /// Reconfigures the splash surface to `width` by `height`.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        self.presenter.resize_surface(width, height)
    }

    /// Presents the image over the whole surface. A skipped frame (occluded, timeout, outdated) is not an error.
    pub fn draw(&mut self) -> Result<(), RenderError> {
        if self.presenter.width == 0 || self.presenter.height == 0 {
            return Ok(());
        }
        let texture = match self.presenter.surface()?.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Occluded | wgpu::CurrentSurfaceTexture::Timeout => return Ok(()),
            wgpu::CurrentSurfaceTexture::Outdated => return self.presenter.reconfigure(),
            wgpu::CurrentSurfaceTexture::Lost => return Err(RenderError("splash surface was lost".into())),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RenderError::context(
                    "acquiring splash surface",
                    self.presenter.take_uncaptured_error().unwrap_or_default(),
                ));
            }
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder =
            self.context.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("splash") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("splash"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
        let scope = self.context.device.push_error_scope(wgpu::ErrorFilter::Validation);
        self.context.queue.submit([encoder.finish()]);
        if let Some(error) = block_on(scope.pop()) {
            return Err(RenderError::context("presenting the splash", error));
        }
        self.context.queue.present(texture);
        Ok(())
    }
}
