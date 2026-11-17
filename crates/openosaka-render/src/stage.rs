//! The full-size stage of a presenter whose scene target is not as large as its content rectangle.
//!
//! With `display.render_scale` below 1 the 3D view is drawn into a smaller target (see [`crate::group`]) and the present
//! pass stretches it over the rectangle. The 2D interface (the TV shop, the credits, the menu) is not part of that
//! picture: it is drawn at the full size, after the view has been stretched. The stage is where that happens: the
//! stretched view is drawn into it, the interface on top, and the result is copied to the surface. A frame with no
//! interface skips the stage and is stretched straight to the surface; an offscreen presenter has no surface, so its
//! stage is the image [`crate::GpuContext::readback_rgba`] reads.

use crate::{
    RenderError, constants::UniformSlots, context::with_error_scopes, group::readback_layout,
    pipelines::create_present_group,
};

/// The full-size image of one presenter and what drawing the interface into it needs.
pub(crate) struct Stage {
    /// The content rectangle's own size, RGBA8 like the scene target.
    pub(crate) color: wgpu::Texture,
    pub(crate) color_view: wgpu::TextureView,
    /// Depth for the interface's own draws, made by the first frame that has an interface.
    depth: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Present-pass source that stretches the scene target over the whole stage.
    pub(crate) source_group: wgpu::BindGroup,
    /// Present-pass source that copies the stage into the surface, at the content rectangle.
    pub(crate) copy_group: wgpu::BindGroup,
    /// Created by the first readback of the stage; dropped with it.
    pub(crate) readback: Option<wgpu::Buffer>,
    pub(crate) readback_size: u64,
    pub(crate) padded_bytes_per_row: u32,
    /// Constants of the primary scene's interface draws at the stage's size (the scene target's are at the view's).
    pub(crate) primary_ui: Option<UniformSlots>,
    /// Constants of the overlay scene (the menu) at the stage's size.
    pub(crate) overlay_ui: Option<UniformSlots>,
}

impl Stage {
    /// A stage for the content rectangle `rect` `(x, y, width, height)` of a surface, stretching `source`.
    pub(crate) fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        source: &wgpu::TextureView,
        rect: (u32, u32, u32, u32),
    ) -> Result<Self, RenderError> {
        let (x, y, width, height) = rect;
        with_error_scopes(device, "creating the full-size stage", || {
            let (padded_bytes_per_row, readback_size) = readback_layout(&device.limits(), width, height)?;
            let color = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("full-size stage RGBA8 UNORM target"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
            let source_group = create_present_group(device, layout, sampler, source, (0, 0), (width, height));
            let copy_group = create_present_group(device, layout, sampler, &color_view, (x, y), (width, height));
            Ok(Self {
                color,
                color_view,
                depth: None,
                source_group,
                copy_group,
                readback: None,
                readback_size,
                padded_bytes_per_row,
                primary_ui: None,
                overlay_ui: None,
            })
        })
    }

    /// Makes the depth target of the interface's draws if there is none yet; `size` is the stage's.
    pub(crate) fn ensure_depth(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, size: (u32, u32)) {
        self.depth.get_or_insert_with(|| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("full-size stage depth target"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        });
    }

    /// The depth target, once [`ensure_depth`](Self::ensure_depth) has made it.
    pub(crate) fn depth(&self) -> Option<&wgpu::TextureView> {
        self.depth.as_ref().map(|(_, view)| view)
    }
}

/// A present pass: draws `source` (the pipeline's, with the rectangle it carries) over the rectangle `rect`
/// `(x, y, width, height)` of `target`, which it clears to black first.
pub(crate) fn present_pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    source: &wgpu::BindGroup,
    rect: (u32, u32, u32, u32),
) {
    let (x, y, width, height) = rect;
    let color_attachments = [Some(wgpu::RenderPassColorAttachment {
        view: target,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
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
    pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
    pass.set_scissor_rect(x, y, width, height);
    pass.set_bind_group(0, source, &[]);
    pass.draw(0..3, 0..1);
}
