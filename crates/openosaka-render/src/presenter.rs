use wgpu::util::DeviceExt;

use crate::{
    PresentModeRequest, RenderError,
    context::{ErrorSink, block_on, with_error_scopes},
    group::{Group, GroupKey, Groups, lock},
    layout::scene_layout,
};
use openosaka_config::Fit;

#[cfg(test)]
use crate::constants::UniformSlots;

/// Surface configuration chosen from the adapter's capabilities when a surface is first created.
pub(crate) struct SurfaceSetup {
    pub(crate) config: wgpu::SurfaceConfiguration,
    /// Present modes the surface supports, from `get_capabilities` at creation.
    pub(crate) present_modes: Vec<wgpu::PresentMode>,
}

/// One presentation surface of a [`crate::GpuContext`]: its swapchain configuration, size and the scene target of its
/// content rectangle, which presenters of the same context and rectangle share. Drop it before the window it presents to
/// and before its context.
pub struct Presenter {
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    present_modes: Vec<wgpu::PresentMode>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Virtual original canvas the content rectangle must preserve the aspect of.
    canvas: (u32, u32),
    fit: Fit,
    device: wgpu::Device,
    errors: ErrorSink,
    present_layout: wgpu::BindGroupLayout,
    depth_format: wgpu::TextureFormat,
    /// The scene target of the presenter's content rectangle; `None` at zero extent.
    pub(crate) targets: Option<RenderTargets>,
    /// The scene targets of the presenter's context: the group of a new content rectangle is found or made here.
    groups: Groups,
    /// The group's `generation` when this presenter's last frame was drawn or found drawn; the frame is
    /// readable only while the group still has it.
    pub(crate) shown_generation: u64,
    pub(crate) has_readable_frame: bool,
    /// No surface exists or is wanted ([`Presenter::offscreen`]): draws skip acquisition and presentation.
    pub(crate) offscreen: bool,
    /// Runs right before a surface frame is presented: see [`Presenter::set_pre_present`].
    pub(crate) pre_present: Option<Box<dyn Fn() + Send>>,
}

impl Presenter {
    pub(crate) fn new(
        context: &crate::GpuContext,
        surface: wgpu::Surface<'static>,
        setup: SurfaceSetup,
        canvas: (u32, u32),
        fit: Fit,
    ) -> Self {
        Self {
            surface: Some(surface),
            config: setup.config,
            present_modes: setup.present_modes,
            width: 0,
            height: 0,
            canvas,
            fit,
            device: context.device.clone(),
            errors: context.errors.clone(),
            present_layout: context.present_layout.clone(),
            depth_format: context.depth_format,
            targets: None,
            groups: context.groups.clone(),
            shown_generation: 0,
            has_readable_frame: false,
            offscreen: false,
            pre_present: None,
        }
    }

    /// A presenter with no surface: [`crate::GpuContext::draw`] renders the scene to the source target only and
    /// [`crate::GpuContext::readback_rgba`] reads it back; `size` is both the canvas and the image size.
    pub(crate) fn offscreen(context: &crate::GpuContext, size: (u32, u32)) -> Result<Self, RenderError> {
        let mut presenter = Self {
            surface: None,
            config: wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: wgpu::TextureFormat::Rgba8Unorm,
                width: size.0,
                height: size.1,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 1,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: Vec::new(),
                color_space: wgpu::SurfaceColorSpace::Auto,
            },
            present_modes: vec![wgpu::PresentMode::Fifo],
            width: 0,
            height: 0,
            canvas: size,
            fit: Fit::Bars,
            device: context.device.clone(),
            errors: context.errors.clone(),
            present_layout: context.present_layout.clone(),
            depth_format: context.depth_format,
            targets: None,
            groups: context.groups.clone(),
            shown_generation: 0,
            has_readable_frame: false,
            offscreen: true,
            pre_present: None,
        };
        presenter.resize(size.0, size.1)?;
        Ok(presenter)
    }

    /// Sets a hook run right before each surface frame is presented (its commit), and only then: a draw that
    /// presents nothing (occluded, timed out, outdated) does not run it. A windowing layer uses it to ask the
    /// compositor for a frame callback that the commit carries.
    pub fn set_pre_present(&mut self, hook: impl Fn() + Send + 'static) {
        self.pre_present = Some(Box::new(hook));
    }

    /// Releases the presentation surface while retaining renderer resources.
    ///
    /// This is a terminal, idempotent shutdown operation.
    pub fn release_surface(&mut self) {
        self.has_readable_frame = false;
        drop(self.surface.take());
    }

    /// Sets the surface and render targets to `width` by `height`.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        if width != self.width || height != self.height {
            self.has_readable_frame = false;
            self.resize_surface(width, height)?;
        }
        self.resize_targets()
    }

    /// Changes the virtual original canvas (the menu's Resolution): the content rectangle and scene target follow
    /// its aspect. The next [`crate::GpuContext::draw`] must be given a scene projected for the new canvas.
    pub fn set_canvas(&mut self, canvas: (u32, u32)) -> Result<(), RenderError> {
        if canvas != self.canvas {
            self.canvas = canvas;
            self.has_readable_frame = false;
        }
        self.resize_targets()
    }

    /// Selects vsync (`Fifo`) or the first supported of Immediate → Mailbox → Fifo (the `AutoNoVsync`
    /// priority; wgpu does not report its resolution, so it is computed from the surface capabilities).
    /// Applied now when the surface is live, else at the next resize.
    pub fn set_present_mode(
        &mut self,
        requested: PresentModeRequest,
    ) -> Result<crate::EffectivePresentMode, RenderError> {
        let resolved = match requested {
            PresentModeRequest::Vsync => wgpu::PresentMode::Fifo,
            PresentModeRequest::NoVsync => [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox]
                .into_iter()
                .find(|mode| self.present_modes.contains(mode))
                .unwrap_or(wgpu::PresentMode::Fifo),
        };
        if resolved != self.config.present_mode {
            self.config.present_mode = resolved;
            if self.width != 0 && self.height != 0 {
                self.reconfigure()?;
            }
        }
        Ok(resolved)
    }

    pub(crate) fn surface_format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub(crate) fn surface(&self) -> Result<&wgpu::Surface<'static>, RenderError> {
        self.surface.as_ref().ok_or_else(|| RenderError("renderer presentation surface has been released".into()))
    }

    /// Scene layout of the current surface extent and canvas; `None` at zero extent.
    pub(crate) fn layout(&self) -> Option<((u32, u32, u32, u32), f32)> {
        scene_layout(self.canvas, (self.width, self.height), self.fit)
    }

    /// Resizes the swapchain only (the splash has no scene target).
    pub(crate) fn resize_surface(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        if width == 0 || height == 0 {
            self.width = width;
            self.height = height;
            return Ok(());
        }
        self.config.width = width;
        self.config.height = height;
        if !self.offscreen {
            self.reconfigure()?;
        }
        self.width = width;
        self.height = height;
        Ok(())
    }

    /// Applies the stored configuration (extent, present mode) to the surface; requires a nonzero extent.
    pub(crate) fn reconfigure(&self) -> Result<(), RenderError> {
        let surface = self.surface()?;
        let validation_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(&self.device, &self.config);
        if let Some(error) = block_on(validation_scope.pop()) {
            return Err(RenderError::context("configuring native surface", error));
        }
        self.take_uncaptured_error()
            .map_or(Ok(()), |error| Err(RenderError::context("configuring native surface", error)))
    }

    pub(crate) fn take_uncaptured_error(&self) -> Option<String> {
        self.errors.lock().ok()?.take()
    }

    fn resize_targets(&mut self) -> Result<(), RenderError> {
        let Some((rect, x_scale)) = self.layout() else {
            self.targets = None; // zero extent (minimized): free the GPU targets until the next nonzero size
            return Ok(());
        };
        let key = GroupKey::new(rect.2, rect.3, x_scale);
        if self.targets.as_ref().is_some_and(|targets| targets.rect() == rect && targets.key == key) {
            return Ok(());
        }
        let target = with_error_scopes(&self.device, "resizing renderer targets", || {
            let group = self.groups.acquire(&self.device, self.depth_format, key)?;
            create_targets(&self.device, &self.present_layout, group, key, rect)
        })?;
        self.targets = Some(target);
        Ok(())
    }

    /// Reads the constants of this presenter's group; tests look at what the group retained.
    #[cfg(test)]
    pub(crate) fn with_uniforms<R>(&self, read: impl FnOnce(&UniformSlots) -> R) -> Option<R> {
        let targets = self.targets.as_ref()?;
        let group = crate::group::lock(&targets.group).ok()?;
        group.uniforms.as_ref().map(read)
    }
}

/// What a presenter needs of the scene target its content rectangle falls in: the group that owns the target, and the
/// present pass's bind group, which samples the group's colour target and knows where the rectangle lies in the surface.
pub(crate) struct RenderTargets {
    pub(crate) group: Group,
    pub(crate) key: GroupKey,
    pub(crate) present_group: wgpu::BindGroup,
    /// Content rectangle within the surface; `width`/`height` are the scene-target extent.
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl RenderTargets {
    pub(crate) fn rect(&self) -> (u32, u32, u32, u32) {
        (self.x, self.y, self.width, self.height)
    }
}

/// `rect` is the content rectangle `(x, y, width, height)` inside the surface; `group` is the one of its extent.
fn create_targets(
    device: &wgpu::Device,
    present_layout: &wgpu::BindGroupLayout,
    group: Group,
    key: GroupKey,
    rect: (u32, u32, u32, u32),
) -> Result<RenderTargets, RenderError> {
    let (x, y, width, height) = rect;
    // The present shader subtracts this surface-space origin from the fragment position (vec4<i32>).
    let mut origin_bytes = [0u8; crate::pipelines::ORIGIN_BYTES];
    origin_bytes[..4].copy_from_slice(&(x as i32).to_ne_bytes());
    origin_bytes[4..8].copy_from_slice(&(y as i32).to_ne_bytes());
    let content_origin = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("presentation content-rectangle origin"),
        contents: &origin_bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let present_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("same source image presented to the native surface"),
        layout: present_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&lock(&group)?.color_view),
            },
            wgpu::BindGroupEntry { binding: 1, resource: content_origin.as_entire_binding() },
        ],
    });
    Ok(RenderTargets { group, key, present_group, x, y, width, height })
}
