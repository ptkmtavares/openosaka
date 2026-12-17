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

use crate::RenderError;
use crate::context::GpuContext;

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

/// The egui renderer and the format it was built for.
pub(crate) struct UiPass {
    format: wgpu::TextureFormat,
    renderer: egui_wgpu::Renderer,
}

impl UiPass {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let options = egui_wgpu::RendererOptions { dithering: false, ..egui_wgpu::RendererOptions::default() };
        Self { format, renderer: egui_wgpu::Renderer::new(device, format, options) }
    }

    /// Records the interface into `target` over what it holds. Returns the command buffers the renderer made, which
    /// are submitted before `encoder`'s.
    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        paint: &UiPaint<'_>,
    ) -> Vec<wgpu::CommandBuffer> {
        let screen =
            egui_wgpu::ScreenDescriptor { size_in_pixels: [size.0, size.1], pixels_per_point: paint.pixels_per_point };
        let buffers = self.renderer.update_buffers(device, queue, encoder, paint.primitives, &screen);
        let color_attachments = [Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })];
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &color_attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.renderer.render(&mut pass.forget_lifetime(), paint.primitives, &screen);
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
