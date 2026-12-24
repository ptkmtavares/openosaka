use std::sync::Arc;

use crate::{
    PresentModeRequest, RenderError,
    context::{ErrorSink, take_error, with_error_scopes},
    cutout::{Cut, Cutout},
    group::{Group, GroupKey, Groups, lock, target_fits},
    layout::{SceneLayout, largest_fitting_scale, scene_extent, scene_layout},
    look::{PresentLook, Resampling},
    pipelines::{PresentKind, create_present_group},
    smaa::{SmaaLibrary, SmaaSource, SmaaTargets},
    stage::Stage,
};
use openosaka_config::{
    DEFAULT_BRIGHTNESS_PERCENT, DEFAULT_CONTRAST_PERCENT, DEFAULT_FRAME_LATENCY, DEFAULT_GAMMA_MILLI,
    DEFAULT_SATURATION_PERCENT, DEFAULT_SHARPEN_PERCENT, Fit, MAX_RENDER_SCALE_MILLI, PostAa, RENDER_SCALE_UNIT,
    Settings, UpscaleFilter,
};

#[cfg(test)]
use crate::constants::UniformSlots;

/// How the presenter draws the scene, beyond the surface it presents to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    /// `graphics.render_scale` in thousandths ([`RENDER_SCALE_UNIT`] = 1.0): the 3D view is drawn into a target this
    /// multiple of the content rectangle's size, which the present pass stretches up with the `upscale_filter` (below
    /// [`RENDER_SCALE_UNIT`]) or averages down with an area filter (above it, supersampling). The 2D interface stays at
    /// the full size. [`RENDER_SCALE_UNIT`] draws exactly what the rectangle holds. A scale whose target the device
    /// cannot hold is lowered to the largest that fits ([`Presenter::render_scale_milli`]).
    pub scale_milli: u32,
    /// `color.brightness` in percent: scales the 3D view's RGB before drawing the interface (100 is neutral).
    pub brightness_percent: u16,
    /// `color.ui_brightness` in percent: scales only the in-game interface's RGB (100 is neutral).
    pub ui_brightness_percent: u16,
    /// `graphics.upscale_filter`: how the present pass stretches up a 3D view that is drawn smaller than it is shown
    /// (`scale_milli` below [`RENDER_SCALE_UNIT`]). A view drawn larger is always averaged down with an area filter.
    pub upscale_filter: UpscaleFilter,
    /// `graphics.post_aa`: post-process anti-aliasing of the 3D view, never of the 2D interface: FXAA in the present
    /// pass, or SMAA in passes of its own before it (`Off` is neutral).
    pub post_aa: PostAa,
    /// `graphics.sharpen` in percent: sharpens the 3D view in the present pass, never the 2D interface (0 is off).
    pub sharpen_percent: u8,
    /// `color.gamma` in thousandths: raises the 3D view's RGB to `1 / gamma` (1000 is neutral).
    pub gamma_milli: u16,
    /// `color.contrast` in percent: scales the 3D view's distance from mid grey (100 is neutral).
    pub contrast_percent: u16,
    /// `color.saturation` in percent: scales the 3D view's distance from its luma (100 is neutral).
    pub saturation_percent: u16,
    /// A presenter whose scene would have the same shape as that of a larger presenter of the same context, and at
    /// most twice smaller, shows that one (drawn once per frame by [`crate::GpuContext::draw_shared`]) instead of
    /// drawing its own, averaged down. A presenter that supersamples (`scale_milli` above [`RENDER_SCALE_UNIT`])
    /// shares only a scene of its own extent. The wallpaper sets it ([`RenderOptions::for_wallpaper`]), the window
    /// never does.
    pub share_scene: bool,
    /// Nothing but this presenter draws into or reads its scene target (the window; a wallpaper output may share its). When
    /// the view is also copied as it is, the target is made a step larger than the rectangle and the sizes of a window
    /// resize are drawn into its corner, instead of a new target for every size.
    pub own_scene: bool,
    /// `frame.latency`: the frames the GPU may queue ahead of the display (surface configuration's
    /// `desired_maximum_frame_latency`), 1 to 3. It applies to a presenter with a surface at its next
    /// [`Presenter::set_render_options`]; a presenter without one ignores it.
    pub latency: u8,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            scale_milli: RENDER_SCALE_UNIT,
            brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            ui_brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            upscale_filter: UpscaleFilter::Linear,
            post_aa: PostAa::Off,
            sharpen_percent: DEFAULT_SHARPEN_PERCENT,
            gamma_milli: DEFAULT_GAMMA_MILLI,
            contrast_percent: DEFAULT_CONTRAST_PERCENT,
            saturation_percent: DEFAULT_SATURATION_PERCENT,
            share_scene: false,
            own_scene: false,
            latency: DEFAULT_FRAME_LATENCY,
        }
    }
}

impl RenderOptions {
    /// The look of the 3D view in the present pass that the options carry.
    pub(crate) fn look(&self) -> PresentLook {
        PresentLook {
            filter: self.upscale_filter,
            post_aa: self.post_aa,
            sharpen_percent: self.sharpen_percent,
            brightness_percent: self.brightness_percent,
            gamma_milli: self.gamma_milli,
            contrast_percent: self.contrast_percent,
            saturation_percent: self.saturation_percent,
        }
    }

    /// The options the `[graphics]` and `[color]` settings ask for, for a window: it never shares a scene.
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            scale_milli: settings.graphics.render_scale_milli,
            brightness_percent: settings.color.brightness_percent,
            ui_brightness_percent: settings.color.ui_brightness_percent,
            upscale_filter: settings.graphics.upscale_filter,
            post_aa: settings.graphics.post_aa,
            sharpen_percent: settings.graphics.sharpen_percent,
            gamma_milli: settings.color.gamma_milli,
            contrast_percent: settings.color.contrast_percent,
            saturation_percent: settings.color.saturation_percent,
            share_scene: false,
            own_scene: false,
            latency: settings.frame.latency,
        }
    }

    /// [`RenderOptions::from_settings`] for a wallpaper output: outputs of the same shape and different sizes share one
    /// scene, drawn at the largest.
    pub fn for_wallpaper(settings: &Settings) -> Self {
        Self { share_scene: true, ..Self::from_settings(settings) }
    }
}

/// Surface configuration chosen from the adapter's capabilities when a surface is first created.
pub(crate) struct SurfaceSetup {
    pub(crate) config: wgpu::SurfaceConfiguration,
    /// Present modes the surface supports, from `get_capabilities` at creation.
    pub(crate) present_modes: Vec<wgpu::PresentMode>,
    /// The alpha mode that composites with what is behind the window, when the surface has one.
    pub(crate) see_through: Option<wgpu::CompositeAlphaMode>,
}

/// One presentation surface of a [`crate::GpuContext`]: its swapchain configuration, size and the scene target of its
/// content rectangle, which presenters of the same context and rectangle share. Drop it before the window it presents to
/// and before its context.
pub struct Presenter {
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    present_modes: Vec<wgpu::PresentMode>,
    see_through: Option<wgpu::CompositeAlphaMode>,
    /// The cut of a see-through window ([`Presenter::set_cutout`]).
    pub(crate) cutout: Option<Cutout>,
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
    /// `graphics.render_scale` as asked, in thousandths (at most `MAX_RENDER_SCALE_MILLI`).
    requested_scale_milli: u32,
    /// The scale the scene target is drawn at: the request, or the largest below it whose target the device can hold.
    render_scale_milli: u32,
    /// The (requested, drawn) scales of the clamp [`Presenter::take_scale_warning`] last handed out; `None` when none.
    reported_clamp: Option<(u32, u32)>,
    look: PresentLook,
    pub(crate) ui_brightness_percent: u16,
    /// `RenderOptions::share_scene`: this presenter takes the scene of a larger output of the same shape, when there is one.
    share_scene: bool,
    /// `RenderOptions::own_scene`.
    own_scene: bool,
    /// How many groups the context had made when this presenter last looked for a group to share.
    seen_groups: u64,
    /// Stretches a scene target of another size over the content rectangle.
    present_sampler: wgpu::Sampler,
    /// The SMAA passes' shared resources.
    smaa: Arc<SmaaLibrary>,
    /// The full-size stage, made by the first frame that needs it (see [`crate::stage`]); lives as long as `targets`.
    pub(crate) stage: Option<Stage>,
    /// The stage holds the frame this presenter last presented, interface included.
    pub(crate) stage_shown: bool,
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
        Self::with_target(context, Some(surface), setup, canvas, fit, false)
    }

    fn with_target(
        context: &crate::GpuContext,
        surface: Option<wgpu::Surface<'static>>,
        setup: SurfaceSetup,
        canvas: (u32, u32),
        fit: Fit,
        offscreen: bool,
    ) -> Self {
        Self {
            surface,
            config: setup.config,
            present_modes: setup.present_modes,
            see_through: setup.see_through,
            cutout: None,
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
            reported_clamp: None,
            requested_scale_milli: RENDER_SCALE_UNIT,
            render_scale_milli: RENDER_SCALE_UNIT,
            look: PresentLook::default(),
            ui_brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            share_scene: false,
            own_scene: false,
            seen_groups: 0,
            present_sampler: context.present_sampler.clone(),
            smaa: Arc::clone(&context.smaa),
            stage: None,
            stage_shown: false,
            shown_generation: 0,
            has_readable_frame: false,
            offscreen,
            pre_present: None,
        }
    }

    /// A presenter with no surface: [`crate::GpuContext::draw`] renders the scene to the source target only and
    /// [`crate::GpuContext::readback_rgba`] reads it back; `size` is both the canvas and the image size.
    pub(crate) fn offscreen(context: &crate::GpuContext, size: (u32, u32)) -> Result<Self, RenderError> {
        let setup = SurfaceSetup {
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
            see_through: None,
        };
        let mut presenter = Self::with_target(context, None, setup, size, Fit::Letterbox, true);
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

    /// Changes sizing, the 3D view's look (filter, anti-aliasing, sharpening, grading), interface brightness and
    /// sharing (see [`RenderOptions`]) for the next draw.
    pub fn set_render_options(&mut self, options: RenderOptions) -> Result<(), RenderError> {
        let scale = options.scale_milli.clamp(1, MAX_RENDER_SCALE_MILLI);
        self.own_scene = options.own_scene;
        if scale != self.requested_scale_milli || options.share_scene != self.share_scene {
            self.requested_scale_milli = scale;
            self.share_scene = options.share_scene;
            self.has_readable_frame = false;
        }
        let look = options.look();
        if look != self.look || options.ui_brightness_percent != self.ui_brightness_percent {
            self.look = look;
            self.ui_brightness_percent = options.ui_brightness_percent;
            self.has_readable_frame = false;
        }
        let latency = u32::from(options.latency.clamp(1, 3));
        if latency != self.config.desired_maximum_frame_latency {
            self.config.desired_maximum_frame_latency = latency;
            if self.surface.is_some() && self.width != 0 && self.height != 0 {
                self.reconfigure()?;
            }
        }
        self.resize_targets()
    }

    /// The scale, in thousandths, the 3D view is drawn at ([`RENDER_SCALE_UNIT`] = the content rectangle's size): the
    /// `scale_milli` of the options, or the largest below it whose scene target the device can hold. It follows the
    /// content rectangle, so it is final after [`Presenter::set_render_options`] and moves with a resize.
    pub fn render_scale_milli(&self) -> u32 {
        self.render_scale_milli
    }

    /// The warning to show when the device cannot hold the scene target `scale_milli` asks for and the presenter draws
    /// at [`Presenter::render_scale_milli`] instead, once per change of that state: the same clamp is not reported
    /// again (a resize may lower or raise it, so frontends call this after every resize or option change), and a
    /// restored scale reports nothing.
    pub fn take_scale_warning(&mut self) -> Option<String> {
        let clamp = (self.render_scale_milli != self.requested_scale_milli)
            .then_some((self.requested_scale_milli, self.render_scale_milli));
        if clamp == self.reported_clamp {
            return None;
        }
        self.reported_clamp = clamp;
        let thousandths = |milli: u32| f64::from(milli) / f64::from(RENDER_SCALE_UNIT);
        clamp.map(|(asked, drawn)| {
            format!(
                "graphics.render_scale {:.3} needs a larger scene target than this GPU can hold; drawing at {:.3}",
                thousandths(asked),
                thousandths(drawn)
            )
        })
    }

    /// Sets the surface and render targets to `width` by `height`.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        if width != self.width || height != self.height {
            self.has_readable_frame = false;
            self.resize_surface(width, height)?;
        }
        self.resize_targets()
    }

    /// Whether the surface can composite with what is behind it, as [`Presenter::set_cutout`] needs.
    pub fn can_see_through(&self) -> bool {
        self.see_through.is_some()
    }

    /// Cuts the window where the window system cannot shape it: with `Some` only what `cut` keeps is seen, and the rest
    /// shows what is behind; `None` presents the whole surface again. The window itself must be transparent.
    ///
    /// # Errors
    /// The surface has no alpha mode that composites with what is behind it, or a pipeline cannot be made.
    pub fn set_cutout(&mut self, cut: Option<Cut<'_>>) -> Result<(), RenderError> {
        let alpha_mode = match cut {
            Some(cut) => {
                let alpha_mode = self
                    .see_through
                    .ok_or_else(|| RenderError("the graphics driver cannot show a see-through window".into()))?;
                // The pipelines last as long as the window is cut: a resize only moves the hidden area.
                let mut cutout = match self.cutout.take() {
                    Some(cutout) => cutout,
                    None => Cutout::new(&self.device, self.config.format)?,
                };
                let hidden = cutout.hide(&self.device, cut);
                self.cutout = Some(cutout);
                hidden?;
                alpha_mode
            }
            None => {
                self.cutout = None;
                wgpu::CompositeAlphaMode::Opaque
            }
        };
        if self.config.alpha_mode != alpha_mode {
            self.config.alpha_mode = alpha_mode;
            if !self.offscreen && self.width != 0 && self.height != 0 {
                self.reconfigure()?;
            }
        }
        Ok(())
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

    /// The virtual original canvas the content rectangle preserves the aspect of.
    pub fn canvas(&self) -> (u32, u32) {
        self.canvas
    }

    /// Changes how the canvas fits the surface (`display.fit`): the content rectangle and scene target follow it.
    pub fn set_fit(&mut self, fit: Fit) -> Result<(), RenderError> {
        if fit != self.fit {
            self.fit = fit;
            self.has_readable_frame = false;
        }
        self.resize_targets()
    }

    /// Selects the surface's present mode: `requested` or the nearest supported mode below it (see
    /// [`PresentModeRequest`]; wgpu does not report its resolution, so it is computed from the surface capabilities).
    /// Applied now when the surface is live, else at the next resize.
    pub fn set_present_mode(
        &mut self,
        requested: PresentModeRequest,
    ) -> Result<crate::EffectivePresentMode, RenderError> {
        let resolved = requested.resolve(&self.present_modes);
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

    pub(crate) fn alpha_mode(&self) -> wgpu::CompositeAlphaMode {
        self.config.alpha_mode
    }

    pub(crate) fn surface(&self) -> Result<&wgpu::Surface<'static>, RenderError> {
        self.surface.as_ref().ok_or_else(|| RenderError("renderer presentation surface has been released".into()))
    }

    /// Scene layout of the current surface extent and canvas; `None` at zero extent.
    pub(crate) fn layout(&self) -> Option<SceneLayout> {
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
        with_error_scopes(&self.device, "configuring native surface", || {
            surface.configure(&self.device, &self.config);
            Ok(())
        })
    }

    pub(crate) fn take_uncaptured_error(&self) -> Option<String> {
        take_error(&self.errors)
    }

    /// The scene target (and the stage) for the current surface, canvas and options: the group of the extent the view is
    /// drawn at is found or made, and a presenter that shares scenes takes the largest live group that serves it. A
    /// presenter that owns its scene and copies its view as it is keeps its target through the sizes of a window resize
    /// ([`RenderTargets::exclusive`]).
    fn resize_targets(&mut self) -> Result<(), RenderError> {
        let Some((rect, clip_scale)) = self.layout() else {
            // Zero extent (minimized): free the GPU targets until the next nonzero size.
            self.targets = None;
            self.stage = None;
            self.stage_shown = false;
            return Ok(());
        };
        let limits = self.device.limits();
        self.render_scale_milli =
            largest_fitting_scale((rect.2, rect.3), self.requested_scale_milli, |extent| target_fits(&limits, extent));
        let (width, height) = scene_extent((rect.2, rect.3), self.render_scale_milli);
        let separate_interface = self.render_scale_milli != RENDER_SCALE_UNIT
            || self.look.processes()
            || self.ui_brightness_percent != DEFAULT_BRIGHTNESS_PERCENT;
        let want = GroupKey::new(width, height, clip_scale, separate_interface);
        // Nothing else reads the target and the present pass copies it texel for texel (no SMAA, no processing, no stage):
        // the scene can be drawn into the corner of a larger target, which is what a window the user is resizing needs.
        let exclusive = self.own_scene
            && !self.share_scene
            && !separate_interface
            && self.look.post_aa != PostAa::Smaa
            && self.look.kind(Resampling::Exact) == PresentKind::Copy;
        let held = self.targets.as_ref().filter(|targets| targets.rect() == rect && targets.want == want);
        let same_look = held.is_some_and(|targets| targets.look == self.look && targets.exclusive == exclusive);
        if same_look && (!self.share_scene || self.seen_groups == self.groups.made()) {
            return Ok(());
        }
        let held = held.map(|targets| Arc::clone(&targets.group));
        if exclusive && self.refit_targets(&limits, rect, want)? {
            return Ok(());
        }
        let target = with_error_scopes(&self.device, "resizing renderer targets", || {
            // A supersampled scene is already larger than the rectangle: sharing a larger one would average it down by
            // more than the area filter's two taps an axis cover, so such a presenter shares only a scene of its own
            // extent.
            let share = self.share_scene && self.render_scale_milli <= RENDER_SCALE_UNIT;
            let (group, key) = if exclusive {
                (self.groups.create_exclusive(&self.device, self.depth_format, want)?, want)
            } else {
                self.groups.acquire(&self.device, self.depth_format, want, share)?
            };
            if same_look && held.is_some_and(|held| Arc::ptr_eq(&held, &group)) {
                return Ok(None);
            }
            let scene_view = lock(&group)?.color_view.clone();
            let smaa = (self.look.post_aa == PostAa::Smaa)
                .then(|| {
                    let source =
                        SmaaSource { view: &scene_view, size: (key.width, key.height), filter: self.look.filter };
                    SmaaTargets::new(&self.smaa, &source, (rect.2, rect.3))
                })
                .transpose()?;
            let present_group = create_present_group(
                &self.device,
                &self.present_layout,
                &self.present_sampler,
                smaa.as_ref().map_or(&scene_view, SmaaTargets::output),
                rect,
                &self.look,
            );
            Ok(Some(RenderTargets { group, key, want, present_group, smaa, rect, look: self.look, exclusive }))
        })?;
        self.seen_groups = self.groups.made();
        if let Some(target) = target {
            self.targets = Some(target);
            self.stage = None;
            self.stage_shown = false;
            self.has_readable_frame = false;
        }
        Ok(())
    }

    /// Brings the exclusive target the presenter already has to the extent `want` and the content rectangle `rect`
    /// without making a new one, when it can hold the extent without being much larger than it
    /// ([`SceneGroup::holds`](crate::group::SceneGroup::holds)). Returns whether it did.
    fn refit_targets(
        &mut self,
        limits: &wgpu::Limits,
        rect: (u32, u32, u32, u32),
        want: GroupKey,
    ) -> Result<bool, RenderError> {
        let Some(targets) = self.targets.as_mut().filter(|targets| targets.exclusive && targets.look == self.look)
        else {
            return Ok(false);
        };
        let present_group = with_error_scopes(&self.device, "resizing renderer targets", || {
            let mut group = lock(&targets.group)?;
            if !group.holds(want) {
                return Ok(None);
            }
            group.refit(limits, want)?;
            Ok(Some(create_present_group(
                &self.device,
                &self.present_layout,
                &self.present_sampler,
                &group.color_view,
                rect,
                &self.look,
            )))
        })?;
        let Some(present_group) = present_group else { return Ok(false) };
        targets.present_group = present_group;
        (targets.key, targets.want, targets.rect) = (want, want, rect);
        self.stage = None;
        self.stage_shown = false;
        self.has_readable_frame = false;
        Ok(true)
    }

    /// Looks again for a larger scene to share when a group was made since this presenter looked (it shares scenes).
    pub(crate) fn refresh_groups(&mut self) -> Result<(), RenderError> {
        if self.share_scene && self.seen_groups != self.groups.made() { self.resize_targets() } else { Ok(()) }
    }

    /// Makes the stage of the current targets, with its depth target when `depth` (the interface has draws of its own).
    pub(crate) fn ensure_stage(&mut self, depth: bool) -> Result<(), RenderError> {
        let targets = self.targets.as_ref().ok_or_else(|| RenderError("a stage needs a scene target".into()))?;
        if self.stage.is_none() {
            let source = match &targets.smaa {
                Some(smaa) => smaa.output().clone(),
                None => lock(&targets.group)?.color_view.clone(),
            };
            self.stage = Some(Stage::new(
                &self.device,
                &self.present_layout,
                &self.present_sampler,
                &source,
                targets.rect(),
                &targets.look,
            )?);
        }
        if depth && let Some(stage) = self.stage.as_mut() {
            let (_, _, width, height) = targets.rect();
            stage.ensure_depth(&self.device, self.depth_format, (width, height));
        }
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
/// present pass's bind group, which samples the group's colour target and knows where the content rectangle lies in the
/// surface.
pub(crate) struct RenderTargets {
    pub(crate) group: Group,
    /// What the group was made for. Its extent is the scene target's, which is the content rectangle's for a presenter at
    /// full scale and its own size.
    pub(crate) key: GroupKey,
    /// What this presenter asked for; `key` is that, or a larger group it shares ([`GroupKey::serves`]).
    pub(crate) want: GroupKey,
    pub(crate) present_group: wgpu::BindGroup,
    /// The SMAA passes and targets of the look, when it asks for SMAA: the present pass reads their output in place of
    /// the scene target.
    pub(crate) smaa: Option<SmaaTargets>,
    /// Content rectangle within the surface.
    rect: (u32, u32, u32, u32),
    look: PresentLook,
    /// The group is this presenter's alone and its texture may be larger than `key`: a resize of the window that the
    /// texture holds ([`SceneGroup::holds`](crate::group::SceneGroup::holds)) only moves the viewport the scene is drawn
    /// with. Only for a view the present pass copies as it is.
    exclusive: bool,
}

impl RenderTargets {
    pub(crate) fn rect(&self) -> (u32, u32, u32, u32) {
        self.rect
    }

    /// How the scene target relates to the content rectangle: the present pass stretches it up, averages it down or
    /// copies it.
    pub(crate) fn resampling(&self) -> Resampling {
        // SMAA resamples the view itself: what the present pass reads is the rectangle's size.
        if self.smaa.is_some() {
            Resampling::Exact
        } else {
            Resampling::of((self.key.width, self.key.height), (self.rect.2, self.rect.3))
        }
    }

    pub(crate) fn scene_kind(&self) -> PresentKind {
        self.look.kind(self.resampling())
    }

    /// Whether the frame is composed in the stage (offscreen draws and readback) rather than read straight from the
    /// scene target: the present pass changes it, or SMAA made another image of it.
    pub(crate) fn needs_stage(&self) -> bool {
        self.smaa.is_some() || self.scene_kind() != PresentKind::Copy
    }
}

#[cfg(test)]
mod tests {
    //! `graphics.render_scale` and `wallpaper.share_scene`: what a presenter shows when its scene target is not as large as its
    //! content rectangle.

    use super::*;

    use crate::tests::catalog;
    use openosaka_scene::overlay::menu::{MenuScene, MenuView, source_scale as menu_source_scale};
    use openosaka_scene::scene::{PreparedScene, SceneAssets};

    use crate::GpuContext;
    use crate::tests::{content, digest, headless, with_prepared_scene};

    const FULL: RenderOptions = RenderOptions {
        scale_milli: 1000,
        brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
        ui_brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
        upscale_filter: UpscaleFilter::Linear,
        post_aa: PostAa::Off,
        sharpen_percent: DEFAULT_SHARPEN_PERCENT,
        gamma_milli: DEFAULT_GAMMA_MILLI,
        contrast_percent: DEFAULT_CONTRAST_PERCENT,
        saturation_percent: DEFAULT_SATURATION_PERCENT,
        share_scene: false,
        own_scene: false,
        latency: DEFAULT_FRAME_LATENCY,
    };

    /// [`FULL`] for a presenter that owns its scene.
    const OWN: RenderOptions = RenderOptions { own_scene: true, ..FULL };

    fn scaled(scale_milli: u32) -> RenderOptions {
        RenderOptions { scale_milli, ..FULL }
    }

    /// Above one the scene target is larger than the rectangle and averaged down, with the interface left out of it; the
    /// presenter reports the scale it draws at.
    #[test]
    fn a_scale_above_one_draws_a_larger_target_and_averages_it_down() {
        use crate::pipelines::PresentKind;
        let (_context, mut presenter) = headless((64, 48));
        let table = [
            (1000, (64, 48), PresentKind::Copy, false),
            (2000, (128, 96), PresentKind::Process, true),
            (1500, (96, 72), PresentKind::Process, true),
            (500, (32, 24), PresentKind::Resample, true),
            (1001, (64, 48), PresentKind::Copy, true),
            (1000, (64, 48), PresentKind::Copy, false),
        ];
        for (scale, extent, kind, world_only) in table {
            presenter.set_render_options(scaled(scale)).unwrap();
            let targets = presenter.targets.as_ref().unwrap();
            assert_eq!(
                ((targets.key.width, targets.key.height), targets.scene_kind(), targets.key.world_only),
                (extent, kind, world_only),
                "scale {scale}"
            );
            assert_eq!(presenter.render_scale_milli(), scale);
            assert_eq!(presenter.take_scale_warning(), None);
        }
    }

    /// The SMAA targets exist only while the look asks for SMAA, follow the content rectangle and the render scale, and
    /// take the interface out of the scene target as every processed look does. Changing the look drops the stage and the
    /// readable frame of the old one; asking for the same look again keeps them.
    #[test]
    fn smaa_targets_live_and_follow_the_look_the_rectangle_and_the_scale() {
        use crate::pipelines::PresentKind;
        let (context, mut presenter) = headless((64, 48));
        let state = |presenter: &Presenter| {
            let targets = presenter.targets.as_ref().unwrap();
            let smaa = targets.smaa.as_ref();
            let output = smaa.map(|smaa| {
                let size = smaa.output().texture().size();
                (size.width, size.height)
            });
            (output, smaa.and_then(SmaaTargets::view_kind), targets.scene_kind(), targets.key.world_only)
        };
        let options = |post_aa, scale_milli| RenderOptions { post_aa, scale_milli, ..FULL };
        let table = [
            ("off", options(PostAa::Off, 1000), (64, 48), (None, None, PresentKind::Copy, false)),
            ("smaa", options(PostAa::Smaa, 1000), (64, 48), (Some((64, 48)), None, PresentKind::Copy, true)),
            (
                "smaa, a smaller scene is stretched first",
                options(PostAa::Smaa, 500),
                (64, 48),
                (Some((64, 48)), Some(PresentKind::Resample), PresentKind::Copy, true),
            ),
            (
                "smaa, a larger scene is averaged down first",
                options(PostAa::Smaa, 2000),
                (64, 48),
                (Some((64, 48)), Some(PresentKind::Process), PresentKind::Copy, true),
            ),
            ("fxaa", options(PostAa::Fxaa, 1000), (64, 48), (None, None, PresentKind::Process, true)),
            ("smaa again", options(PostAa::Smaa, 1000), (64, 48), (Some((64, 48)), None, PresentKind::Copy, true)),
            (
                "smaa in a larger rectangle",
                options(PostAa::Smaa, 1000),
                (80, 60),
                (Some((80, 60)), None, PresentKind::Copy, true),
            ),
            ("off again", options(PostAa::Off, 1000), (80, 60), (None, None, PresentKind::Copy, false)),
        ];
        for (name, options, (width, height), expected) in table {
            let changes = presenter.look != options.look()
                || presenter.requested_scale_milli != options.scale_milli.clamp(1, MAX_RENDER_SCALE_MILLI)
                || (presenter.width, presenter.height) != (width, height);
            presenter.has_readable_frame = true;
            presenter.ensure_stage(false).unwrap();
            presenter.resize(width, height).unwrap();
            presenter.set_canvas((width, height)).unwrap();
            presenter.set_render_options(options).unwrap();
            assert_eq!(state(&presenter), expected, "{name}");
            assert_eq!(
                (presenter.has_readable_frame, presenter.stage.is_some()),
                (!changes, !changes),
                "{name}: a change of look or rectangle drops the frame and the stage, the same ask keeps them"
            );
        }
        assert_eq!(context.take_uncaptured_error(), None);
    }

    /// A scale whose scene target the device cannot hold is lowered to the largest that fits and reported; it is back as
    /// asked once the content rectangle is small enough.
    #[test]
    fn a_scale_the_device_cannot_hold_is_lowered_to_the_largest_that_fits() {
        let (context, mut presenter) = headless((64, 48));
        let limit = context.device.limits().max_texture_dimension_2d;
        // A thin rectangle, so that only its width reaches the limit: 2.0 of it does, 1.5 of it does not.
        let size = (limit * 2 / 3 + 1, 6);
        presenter.resize(size.0, size.1).unwrap();
        presenter.set_canvas(size).unwrap();
        presenter.set_render_options(scaled(2000)).unwrap();
        let scale = presenter.render_scale_milli();
        assert!((1000..2000).contains(&scale), "lowered, but still supersampling: {scale}");
        assert!(scene_extent(size, scale).0 <= limit, "the target fits");
        assert!(scene_extent(size, scale + 1).0 > limit, "the largest that does");
        let targets = presenter.targets.as_ref().unwrap();
        assert_eq!((targets.key.width, targets.key.height), scene_extent(size, scale));
        let warning = presenter.take_scale_warning().unwrap();
        assert!(
            warning.contains("2.000") && warning.contains(&format!("{:.3}", f64::from(scale) / 1000.0)),
            "{warning}"
        );
        assert_eq!(presenter.take_scale_warning(), None, "the same clamp is reported once");
        presenter.resize(64, 48).unwrap();
        presenter.set_canvas((64, 48)).unwrap();
        assert_eq!(
            (presenter.render_scale_milli(), presenter.take_scale_warning()),
            (2000, None),
            "a small rectangle fits"
        );
        presenter.resize(size.0, 6).unwrap();
        presenter.set_canvas(size).unwrap();
        assert!(presenter.take_scale_warning().is_some(), "a clamp after a restore is reported again");
    }

    /// A presenter that supersamples shares only a scene of its own extent: at a scale above one two outputs of one shape
    /// each keep their own group, while at full scale the smaller takes the larger one's group.
    #[test]
    fn a_supersampling_output_does_not_share_a_larger_scene() {
        let (context, mut small) = headless((64, 48));
        let mut large = Presenter::offscreen(&context, (128, 96)).unwrap();
        let options = |scale_milli| RenderOptions { scale_milli, share_scene: true, sharpen_percent: 10, ..FULL };
        let table = [(1000, true), (2000, false)];
        for (scale, shared) in table {
            large.set_render_options(options(scale)).unwrap();
            small.set_render_options(options(scale)).unwrap();
            let (large_targets, small_targets) = (large.targets.as_ref().unwrap(), small.targets.as_ref().unwrap());
            assert_eq!(
                Arc::ptr_eq(&large_targets.group, &small_targets.group),
                shared,
                "scale {scale}: the smaller output shares the larger scene"
            );
            let extent = |targets: &RenderTargets| (targets.key.width, targets.key.height);
            assert_eq!(
                extent(small_targets),
                if shared { extent(large_targets) } else { scene_extent((64, 48), scale) }
            );
            assert_eq!(
                extent(large_targets),
                scene_extent((128, 96), scale),
                "scale {scale}: the larger keeps its own"
            );
        }
    }

    /// A presenter that nothing is shared with and that copies its view keeps its scene target through the sizes it holds
    /// and makes a larger one only when it must; the extent, the rectangle and the readback follow every size.
    #[test]
    fn a_resize_that_the_target_holds_keeps_the_target() {
        let (context, mut presenter) = headless((64, 48));
        presenter.set_render_options(OWN).unwrap();
        // (size of the window and canvas, whether the target is the one before)
        let table = [
            ((80, 60), true),
            ((127, 95), true),
            ((128, 128), true),
            ((129, 100), false),
            ((200, 120), true),
            ((256, 128), true),
            ((40, 30), true),
            ((257, 128), false),
        ];
        for ((width, height), kept) in table {
            let before = Arc::clone(&presenter.targets.as_ref().unwrap().group);
            presenter.set_canvas((width, height)).unwrap();
            presenter.resize(width, height).unwrap();
            let targets = presenter.targets.as_ref().unwrap();
            assert_eq!(Arc::ptr_eq(&before, &targets.group), kept, "{width}x{height}");
            assert_eq!(
                ((targets.key.width, targets.key.height), targets.rect()),
                ((width, height), (0, 0, width, height))
            );
            let group = lock(&targets.group).unwrap();
            assert!(group.capacity.0 >= width && group.capacity.1 >= height, "{width}x{height}: the target holds it");
            assert_eq!(
                group.readback_size,
                u64::from(group.padded_bytes_per_row) * u64::from(height),
                "{width}x{height}"
            );
        }
        assert_eq!(context.take_uncaptured_error(), None);
    }

    /// Only a view copied as it is, with nothing shared, is drawn into a target of its own that may be larger: a shared
    /// scene, a render scale and every look that processes the view keep the target of exactly the extent.
    #[test]
    fn a_target_is_larger_than_its_extent_only_for_an_exclusive_copied_view() {
        let table = [
            ("copied", OWN, true),
            ("not a window being resized", FULL, false),
            ("shared", RenderOptions { share_scene: true, ..OWN }, false),
            ("scaled", RenderOptions { scale_milli: 1500, ..OWN }, false),
            ("smaa", RenderOptions { post_aa: PostAa::Smaa, ..OWN }, false),
            ("fxaa", RenderOptions { post_aa: PostAa::Fxaa, ..OWN }, false),
            ("dimmed interface", RenderOptions { ui_brightness_percent: 50, ..OWN }, false),
        ];
        for (name, options, exclusive) in table {
            let (_context, mut presenter) = headless((100, 75));
            presenter.set_render_options(options).unwrap();
            let targets = presenter.targets.as_ref().unwrap();
            let capacity = lock(&targets.group).unwrap().capacity;
            let extent = (targets.key.width, targets.key.height);
            assert_eq!(capacity != extent, exclusive, "{name}: capacity {capacity:?} for extent {extent:?}");
            assert_eq!(targets.exclusive, exclusive, "{name}");
        }
    }

    /// A target larger than the extent shows the picture a target of exactly the extent shows, whatever sizes the window
    /// passed through before: the scene is rasterized into the corner with a viewport and the present pass copies it.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn a_resize_inside_a_larger_target_shows_the_picture_of_a_target_of_that_size() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = headless((1000, 750));
            presenter.set_render_options(OWN).unwrap();
            context.draw(&mut presenter, assets, scene, None).unwrap();
            let group = Arc::clone(&presenter.targets.as_ref().unwrap().group);
            for size in [(960, 720), (1024, 768), (800, 600), (1000, 750)] {
                presenter.set_canvas(size).unwrap();
                presenter.resize(size.0, size.1).unwrap();
                assert!(
                    Arc::ptr_eq(&group, &presenter.targets.as_ref().unwrap().group),
                    "{size:?}: the target is kept"
                );
                context.draw(&mut presenter, assets, scene, None).unwrap();
                let image = context.readback_rgba(&mut presenter).unwrap();
                let (fresh, _) = shown(size, FULL, assets, scene);
                assert!(image == fresh, "{size:?}: {:016x} against {:016x}", digest(&image), digest(&fresh));
            }
            assert_eq!(context.take_uncaptured_error(), None);
        });
    }

    /// The image a presenter of `size` (surface and canvas) shows with `options`, and the extent of its scene target.
    fn shown(
        size: (u32, u32),
        options: RenderOptions,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
    ) -> (Vec<u8>, (u32, u32)) {
        let (mut context, mut presenter) = headless(size);
        presenter.set_render_options(options).unwrap();
        context.draw(&mut presenter, assets, scene, None).unwrap();
        let key = presenter.targets.as_ref().unwrap().key;
        (context.readback_rgba(&mut presenter).unwrap(), (key.width, key.height))
    }

    /// Peak signal to noise ratio of two RGBA8 images of one size, in dB (colour channels only); infinite when equal.
    fn psnr(a: &[u8], b: &[u8]) -> f64 {
        assert_eq!(a.len(), b.len());
        let (mut sum, mut count) = (0.0_f64, 0.0_f64);
        for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
            for channel in 0..3 {
                let gap = f64::from(a[channel]) - f64::from(b[channel]);
                sum += gap * gap;
                count += 1.0;
            }
        }
        if sum == 0.0 { f64::INFINITY } else { 10.0 * (255.0 * 255.0 / (sum / count)).log10() }
    }

    /// The view drawn at a fraction of the size is shown over the whole rectangle: the same picture, softer, and the nearer the
    /// fraction is to one the nearer it is to the picture drawn in full. The default scale is the picture it always was.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn a_scaled_view_is_drawn_smaller_and_shown_over_the_whole_rectangle() {
        with_prepared_scene(false, |assets, scene| {
            let size = (1024, 768);
            let (full, extent) = shown(size, FULL, assets, scene);
            assert_eq!(extent, size, "the scene target is the rectangle at full scale");
            let (default, _) = shown(size, RenderOptions::default(), assets, scene);
            assert!(default == full, "the default options draw the picture of full scale");

            let (half, extent) = shown(size, scaled(500), assets, scene);
            assert_eq!(extent, (512, 384));
            let (three_quarters, extent) = shown(size, scaled(750), assets, scene);
            assert_eq!(extent, (768, 576));
            assert_eq!((half.len(), three_quarters.len()), (full.len(), full.len()), "the image is the surface's");
            assert!(half != full && three_quarters != full, "fewer pixels are another picture");

            let (to_half, to_three_quarters) = (psnr(&half, &full), psnr(&three_quarters, &full));
            eprintln!("SCALE psnr against full scale: 0.5 {to_half:.2} dB, 0.75 {to_three_quarters:.2} dB");
            assert!(to_half > 20.0, "the same room: {to_half} dB");
            assert!(to_three_quarters > to_half, "nearer to full: {to_three_quarters} dB against {to_half} dB");

            let (again, _) = shown(size, scaled(500), assets, scene);
            assert!(again == half, "the same scale draws the same picture");
            eprintln!("SCALE digests: full {:016x} half {:016x}", digest(&full), digest(&half));
        });
    }

    /// A scale other than one never leaves the bars: the image is the surface's, black around the rectangle.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn a_scaled_view_keeps_the_bars_of_a_surface_of_another_shape() {
        with_prepared_scene(false, |assets, scene| {
            for scale in [500, 2000] {
                let (mut context, mut presenter) = headless((1024, 768));
                // A wider surface than the 4:3 canvas: bars at both sides.
                presenter.resize(1280, 768).unwrap();
                presenter.set_render_options(scaled(scale)).unwrap();
                context.draw(&mut presenter, assets, scene, None).unwrap();
                let image = context.readback_rgba(&mut presenter).unwrap();
                assert_eq!(image.len(), 1280 * 768 * 4, "scale {scale}");
                let pixel = |x: usize, y: usize| &image[(y * 1280 + x) * 4..(y * 1280 + x) * 4 + 4];
                assert_eq!(pixel(0, 0), [0, 0, 0, 255], "scale {scale}");
                assert_eq!(pixel(1279, 767), [0, 0, 0, 255], "scale {scale}");
                assert_ne!(pixel(640, 384), [0, 0, 0, 255], "scale {scale}: the picture is in the middle");
                assert_eq!(presenter.targets.as_ref().unwrap().rect(), (128, 0, 1024, 768), "scale {scale}");
            }
        });
    }

    /// The pixels `with` shows differently from `without` (what a layer drawn over the picture covers), and the fraction of
    /// them that `other` has exactly as `with` has.
    fn covered_as(with: &[u8], without: &[u8], other: &[u8]) -> (usize, f64) {
        let mut covered = 0;
        let mut same = 0;
        let (with, without, other) = (with.as_chunks::<4>().0, without.as_chunks::<4>().0, other.as_chunks::<4>().0);
        for ((with, without), other) in with.iter().zip(without).zip(other) {
            if with != without {
                covered += 1;
                same += usize::from(other == with);
            }
        }
        (covered, same as f64 / covered as f64)
    }

    /// `image` with each 2x2 block of pixels replaced by its mean: what a layer drawn at half the size and stretched looks like.
    fn softened(image: &[u8], width: usize, height: usize) -> Vec<u8> {
        let mut out = image.to_vec();
        for y in (0..height).step_by(2) {
            for x in (0..width).step_by(2) {
                for channel in 0..4 {
                    let at = |dx: usize, dy: usize| ((y + dy) * width + x + dx) * 4 + channel;
                    let block = [(0, 0), (1, 0), (0, 1), (1, 1)];
                    let sum: u32 = block.iter().map(|&(dx, dy)| u32::from(image[at(dx, dy)])).sum();
                    for (dx, dy) in block {
                        out[at(dx, dy)] = (sum / 4) as u8;
                    }
                }
            }
        }
        out
    }

    /// The 2D interface is drawn at the full size over a view drawn smaller or larger than it is shown: where the interface
    /// covers the picture the scaled image is the full one, and the interface is not the softened picture that drawing it
    /// into a small target would make.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn the_interface_is_drawn_at_the_full_size_over_a_scaled_view() {
        with_prepared_scene(true, |assets, scene| {
            let size = (1024, 768);
            let start = scene.interface_start().expect("the shop overlay is up");
            let (full, _) = shown(size, FULL, assets, scene);
            let drawn: Vec<_> = [(500, (512, 384)), (2000, (2048, 1536))]
                .into_iter()
                .map(|(scale, expected)| {
                    let (image, extent) = shown(size, scaled(scale), assets, scene);
                    assert_eq!(extent, expected, "scale {scale}");
                    (scale, image)
                })
                .collect();
            let draws = scene.draws.len();
            scene.draws.make_mut().truncate(start);
            let (view_only, _) = shown(size, FULL, assets, scene);
            assert!(draws > start && view_only != full, "the interface changes the picture");

            let (_, soft) = covered_as(&full, &view_only, &softened(&full, size.0 as usize, size.1 as usize));
            for (scale, image) in &drawn {
                let (covered, sharp) = covered_as(&full, &view_only, image);
                eprintln!(
                    "SCALE interface: {covered} covered pixels, {sharp:.3} of them as at full scale at {scale}, {soft:.3} if softened"
                );
                assert!(covered > 10_000, "the shop panel is a large part of the picture");
                assert!(sharp > 0.99, "scale {scale}: the interface is the full-size one, pixel for pixel: {sharp}");
                assert!(
                    sharp > soft,
                    "scale {scale}: which softening the picture would not give: {sharp} against {soft}"
                );
            }
        });
    }

    /// Menu and 3D brightness are independent, including at zero, and do not change alpha.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn scene_and_menu_brightness_are_independent() {
        let menu_assets = SceneAssets::resolve(content(), catalog(), catalog().menu_models()).unwrap();
        with_prepared_scene(false, |assets, scene| {
            let size = (1024, 768);
            let mut menu = MenuScene::new(catalog(), &menu_assets).unwrap();
            let view = MenuView {
                viewport: size,
                resolution: 2,
                shape: 1,
                fix: false,
                topmost: false,
                camera: true,
                hirahira: true,
                sound: false,
                balance: 50_000,
                progress: 12.0,
                hover: None,
                keyboard_focus: false,
                dialog: None,
                scale: menu_source_scale(catalog(), size),
                offset_x: 0.0,
            };
            let panel = menu.prepare(&view).unwrap();
            let overlay = Some((&menu_assets, panel));
            let (mut context, mut presenter) = headless(size);
            let mut draw = |options: RenderOptions, overlay| {
                presenter.set_render_options(options).unwrap();
                context.draw(&mut presenter, assets, scene, overlay).unwrap();
                context.readback_rgba(&mut presenter).unwrap()
            };
            let with_menu = draw(FULL, overlay);
            let without = draw(FULL, None);
            assert!(with_menu != without, "the menu is drawn over the picture");

            for (name, options) in [
                ("scaled", scaled(500)),
                ("dimmed", RenderOptions { brightness_percent: 50, ..FULL }),
                ("scaled and dimmed", RenderOptions { brightness_percent: 50, ..scaled(500) }),
            ] {
                let actual = draw(options, overlay);
                assert!(actual != with_menu, "{name}: the view behind the menu changes");
                let (covered, unchanged) = covered_as(&with_menu, &without, &actual);
                assert!(covered > 10_000, "the panel covers a large part of the view");
                assert!(unchanged > 0.99, "{name}: the menu itself is unchanged: {unchanged}");
            }

            let dark_scene = RenderOptions { brightness_percent: 0, ..FULL };
            let dark_menu = RenderOptions { ui_brightness_percent: 0, ..dark_scene };
            let bright_menu = RenderOptions { ui_brightness_percent: 200, ..dark_scene };
            let black_view = draw(dark_scene, None);
            let unchanged_menu = draw(dark_scene, overlay);
            let zero = draw(dark_menu, overlay);
            let bright = draw(bright_menu, overlay);
            let black = |pixel: &[u8; 4]| pixel[..3] == [0; 3];
            assert!(black_view.as_chunks::<4>().0.iter().all(black), "zero scene brightness makes the view black");
            assert!(zero.as_chunks::<4>().0.iter().all(black), "zero UI brightness makes its colours black");
            let mut brighter = false;
            for ((neutral, zero), bright) in
                unchanged_menu.as_chunks::<4>().0.iter().zip(zero.as_chunks::<4>().0).zip(bright.as_chunks::<4>().0)
            {
                assert_eq!(neutral[3], zero[3], "zero UI brightness preserves alpha");
                assert_eq!(neutral[3], bright[3], "higher UI brightness preserves alpha");
                brighter |= (0..3).any(|channel| bright[channel] > neutral[channel]);
            }
            assert!(brighter, "raising only UI brightness brightens the menu over the black view");
        });
    }

    /// The stage a frame with an interface was drawn into is the next frame's too: a frame without one, drawn after it, shows
    /// the scaled view alone, as it does on a presenter that never had an interface.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn a_stage_that_held_an_interface_does_not_leak_into_the_next_frame() {
        with_prepared_scene(true, |assets, scene| {
            for scale in [500, 2000] {
                let (mut context, mut presenter) = headless((640, 480));
                presenter.set_render_options(scaled(scale)).unwrap();
                let drawn = context.draw(&mut presenter, assets, scene, None).unwrap();
                assert_eq!(
                    drawn.source_draw_count,
                    scene.draws.len(),
                    "scale {scale}: the whole frame is drawn, in two sizes"
                );
                let with_interface = context.readback_rgba(&mut presenter).unwrap();
                let start = scene.interface_start().unwrap();
                let kept = scene.draws.clone();
                scene.draws.make_mut().truncate(start);
                scene.revision += 1;
                let drawn = context.draw(&mut presenter, assets, scene, None).unwrap();
                assert_eq!(drawn.source_draw_count, start, "scale {scale}");
                let without = context.readback_rgba(&mut presenter).unwrap();
                assert!(without != with_interface, "scale {scale}: the frame changed");
                let (fresh, _) = shown((640, 480), scaled(scale), assets, scene);
                assert!(
                    without == fresh,
                    "scale {scale}: a stage that held an interface does not leak into the next frame"
                );
                scene.draws = kept;
                scene.revision += 1;
            }
        });
    }

    /// Presenters of one context whose scenes have the same shape share the larger one when they ask to (`share_scene`): the
    /// larger draws the frame, the smaller shows it shrunk; without the option each draws its own. A presenter of another shape
    /// shares nothing.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn outputs_of_the_same_shape_share_the_larger_scene_when_they_ask_to() {
        with_prepared_scene(false, |assets, scene| {
            let (small_size, large_size) = ((640, 480), (1024, 768));
            let make = |context: &GpuContext, size: (u32, u32), share: bool| {
                let mut presenter = Presenter::offscreen(context, size).unwrap();
                presenter.set_render_options(RenderOptions { share_scene: share, ..FULL }).unwrap();
                presenter
            };
            let (mut context, first) = headless(small_size);
            let mut small = first;
            small.set_render_options(RenderOptions { share_scene: true, ..FULL }).unwrap();
            let mut large = make(&context, large_size, true);

            // Both ask: the larger presents first and draws, the smaller finds the larger group at its next frame.
            let large_drawn = context.draw_shared(&mut large, assets, scene, None).unwrap();
            let small_drawn = context.draw_shared(&mut small, assets, scene, None).unwrap();
            assert!(large_drawn.source_draw_count > 0, "the larger scene is drawn");
            assert_eq!(small_drawn.source_draw_count, 0, "the smaller output only shows it");
            let image = context.readback_rgba(&mut small).unwrap();
            assert_eq!(image.len(), 640 * 480 * 4);
            let (mut alone, mut own) = headless(small_size);
            alone.draw(&mut own, assets, scene, None).unwrap();
            let native = alone.readback_rgba(&mut own).unwrap();
            let likeness = psnr(&image, &native);
            eprintln!("SHARE smaller output against its own scene: {likeness:.2} dB");
            assert!(image != native && likeness > 20.0, "the same room, shrunk: {likeness} dB");
            assert!(context.readback_rgba(&mut large).is_ok(), "the larger output is the group's frame");

            // A new revision is drawn once, whichever output presents first.
            scene.revision += 1;
            let first = context.draw_shared(&mut small, assets, scene, None).unwrap();
            let second = context.draw_shared(&mut large, assets, scene, None).unwrap();
            assert!(first.source_draw_count > 0 && second.source_draw_count == 0, "{first:?} {second:?}");

            // Without the option each size draws its own scene, and the images are what each draws alone.
            let (mut context, first) = headless(small_size);
            let mut small = first;
            let mut large = make(&context, large_size, false);
            let drawn = [
                context.draw_shared(&mut large, assets, scene, None).unwrap().source_draw_count,
                context.draw_shared(&mut small, assets, scene, None).unwrap().source_draw_count,
            ];
            assert!(drawn[0] > 0 && drawn[1] > 0, "each size draws its own scene: {drawn:?}");
            assert!(context.readback_rgba(&mut small).unwrap() == native);

            // Another shape is another scene, and so is a larger one than twice: nothing is shared with the first.
            let (mut context, first) = headless(small_size);
            let mut small = first;
            small.set_render_options(RenderOptions { share_scene: true, ..FULL }).unwrap();
            let mut wide = make(&context, (1280, 720), true);
            let mut huge = make(&context, (1400, 1050), true);
            let drawn = [
                context.draw_shared(&mut wide, assets, scene, None).unwrap().source_draw_count,
                context.draw_shared(&mut huge, assets, scene, None).unwrap().source_draw_count,
                context.draw_shared(&mut small, assets, scene, None).unwrap().source_draw_count,
            ];
            assert!(drawn.iter().all(|&count| count > 0), "other shapes and sizes draw their own: {drawn:?}");
        });
    }

    /// SMAA over the real scene: the same room as without it at every scale, with sharpening, and for a presenter that
    /// shows a larger output's shared scene; the readback is the anti-aliased frame.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn smaa_shows_the_scene_anti_aliased_at_any_scale_and_over_a_shared_scene() {
        with_prepared_scene(false, |assets, scene| {
            let size = (640, 480);
            let (plain, _) = shown(size, FULL, assets, scene);
            let smaa = |scale_milli, sharpen_percent| RenderOptions {
                post_aa: PostAa::Smaa,
                scale_milli,
                sharpen_percent,
                ..FULL
            };
            let (smooth, extent) = shown(size, smaa(1000, 0), assets, scene);
            let likeness = psnr(&smooth, &plain);
            eprintln!("SMAA against no anti-aliasing: {likeness:.2} dB");
            assert_eq!(extent, size, "the scene target is the rectangle's");
            assert!(smooth != plain && likeness > 25.0, "the same room with its edges changed: {likeness} dB");
            for (name, options) in [("0.5", smaa(500, 0)), ("2.0", smaa(2000, 0)), ("sharpened", smaa(1000, 40))] {
                let (image, _) = shown(size, options, assets, scene);
                assert_eq!(image.len(), plain.len(), "{name}");
                assert!(image != plain && psnr(&image, &plain) > 20.0, "{name}: {} dB", psnr(&image, &plain));
            }

            let (mut context, mut small) = headless((320, 240));
            let mut large = Presenter::offscreen(&context, size).unwrap();
            large.set_render_options(RenderOptions { share_scene: true, ..smaa(1000, 0) }).unwrap();
            small.set_render_options(RenderOptions { share_scene: true, ..smaa(1000, 0) }).unwrap();
            context.draw_shared(&mut large, assets, scene, None).unwrap();
            let drawn = context.draw_shared(&mut small, assets, scene, None).unwrap();
            assert_eq!(drawn.source_draw_count, 0, "the smaller output only shows the larger scene");
            let image = context.readback_rgba(&mut small).unwrap();
            assert_eq!(image.len(), 320 * 240 * 4);
            assert!(context.readback_rgba(&mut large).is_ok(), "the larger output still reads its frame");
            let (mut alone, mut own) = headless((320, 240));
            own.set_render_options(RenderOptions { share_scene: true, ..smaa(1000, 0) }).unwrap();
            alone.draw_shared(&mut own, assets, scene, None).unwrap();
            let own_image = alone.readback_rgba(&mut own).unwrap();
            assert!(
                psnr(&image, &own_image) > 20.0,
                "the shared scene is the same room: {} dB",
                psnr(&image, &own_image)
            );

            // Switching the look at run time drops the targets without losing the next frame.
            small.set_render_options(RenderOptions { share_scene: true, ..FULL }).unwrap();
            assert!(small.targets.as_ref().is_some_and(|targets| targets.smaa.is_none()));
            assert!(context.readback_rgba(&mut small).is_err(), "the frame of the old look is not readable");
            context.draw_shared(&mut small, assets, scene, None).unwrap();
            assert_eq!(context.readback_rgba(&mut small).unwrap().len(), 320 * 240 * 4);
        });
    }

    /// One output: the extent of its surface and the virtual canvas whose aspect the scene keeps.
    type Output = ((u32, u32), (u32, u32));

    /// Four outputs: two alike, one whose surface is wider than the canvas (the same content rectangle as the first two, in
    /// another surface), and a larger one (another content rectangle). The test scene is projected for a 4:3 canvas.
    const OUTPUTS: [Output; 4] =
        [((640, 480), (640, 480)), ((640, 480), (640, 480)), ((800, 480), (640, 480)), ((1024, 768), (1024, 768))];

    /// The presenter of `output` in `context`.
    fn presenter(context: &GpuContext, (surface, canvas): Output) -> Presenter {
        let mut presenter = Presenter::offscreen(context, surface).unwrap();
        presenter.set_canvas(canvas).unwrap();
        presenter
    }

    /// The image `output` shows when it is the only one: a context of its own.
    fn alone(output: Output, assets: &SceneAssets, scene: &PreparedScene<'_, '_>) -> Vec<u8> {
        let (mut context, mut presenter) = headless(output.0);
        presenter.set_canvas(output.1).unwrap();
        context.draw(&mut presenter, assets, scene, None).unwrap();
        context.readback_rgba(&mut presenter).unwrap()
    }

    /// Draws `scene` to every presenter in order, as a wallpaper does for the outputs of one frame; the number of source draws
    /// each presenter's call issued.
    fn draw_all(
        context: &mut GpuContext,
        presenters: &mut [Presenter],
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
        shared: bool,
    ) -> Vec<usize> {
        presenters
            .iter_mut()
            .map(|presenter| {
                let drawn = if shared {
                    context.draw_shared(presenter, assets, scene, None)
                } else {
                    context.draw(presenter, assets, scene, None)
                };
                drawn.unwrap().source_draw_count
            })
            .collect()
    }

    /// The presenters of `OUTPUTS` in one context.
    fn presenters(context: &GpuContext, first: Presenter) -> Vec<Presenter> {
        let mut presenters = vec![first];
        presenters.extend(OUTPUTS[1..].iter().map(|&output| presenter(context, output)));
        presenters
    }

    /// Outputs of one context draw what each draws alone, whether their content rectangles match or not, and whether each
    /// draws the scene itself or the outputs share it.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn outputs_of_one_context_draw_the_images_they_draw_alone() {
        with_prepared_scene(false, |assets, scene| {
            let expected: Vec<_> = OUTPUTS.iter().map(|&output| alone(output, assets, scene)).collect();
            assert!(expected[0] == expected[1], "two alike outputs show the same image");
            for shared in [false, true] {
                let (mut context, first) = headless(OUTPUTS[0].0);
                let mut presenters = presenters(&context, first);
                for (index, (presenter, expected)) in presenters.iter_mut().zip(&expected).enumerate() {
                    // Read right after the draw: presenters of one rectangle draw into one target, so a later draw of
                    // another replaces the frame this one showed.
                    if shared {
                        context.draw_shared(presenter, assets, scene, None).unwrap();
                    } else {
                        context.draw(presenter, assets, scene, None).unwrap();
                    }
                    let image = context.readback_rgba(presenter).unwrap();
                    assert!(
                        &image == expected,
                        "output {index} (shared {shared}) draws another image than it does alone"
                    );
                }
            }
        });
    }

    /// Outputs with the same content rectangle (the first three: the third has a wider surface) draw a frame once between
    /// them, the larger fourth draws it for itself, and a new revision is drawn again, once. A frame is readable from its
    /// presenter only while the group's target still holds it, and a plain `draw` leaves nothing for the others to reuse.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
    fn outputs_with_one_content_rectangle_draw_a_frame_once() {
        with_prepared_scene(false, |assets, scene| {
            let expected: Vec<_> = OUTPUTS.iter().map(|&output| alone(output, assets, scene)).collect();
            let (mut context, first) = headless(OUTPUTS[0].0);
            let mut presenters = presenters(&context, first);
            let drawn = draw_all(&mut context, &mut presenters, assets, scene, true);
            assert!(drawn[0] > 0 && drawn[3] > 0, "the first of each group draws the scene: {drawn:?}");
            assert_eq!((drawn[1], drawn[2]), (0, 0), "the others of the group only present it: {drawn:?}");

            scene.revision += 1;
            let order = [2, 0, 3, 1];
            let drawn: Vec<_> = order
                .map(|index| {
                    context.draw_shared(&mut presenters[index], assets, scene, None).unwrap().source_draw_count
                })
                .to_vec();
            assert!(
                drawn[0] > 0 && drawn[2] > 0 && drawn[1] == 0 && drawn[3] == 0,
                "a new revision is drawn once: {drawn:?}"
            );
            for (index, presenter) in presenters.iter_mut().enumerate() {
                assert!(context.readback_rgba(presenter).unwrap() == expected[index], "output {index}");
            }

            scene.revision += 1;
            context.draw_shared(&mut presenters[0], assets, scene, None).unwrap();
            assert!(
                context.readback_rgba(&mut presenters[1]).is_err(),
                "output 1's frame is no longer in the group's target"
            );
            assert!(context.readback_rgba(&mut presenters[0]).unwrap() == expected[0]);
            assert_eq!(context.draw_shared(&mut presenters[1], assets, scene, None).unwrap().source_draw_count, 0);
            assert!(context.readback_rgba(&mut presenters[1]).unwrap() == expected[1]);

            let plain = context.draw(&mut presenters[0], assets, scene, None).unwrap().source_draw_count;
            let after = context.draw_shared(&mut presenters[1], assets, scene, None).unwrap().source_draw_count;
            assert!(plain > 0 && after > 0, "a plain draw is not a frame to reuse: {plain} {after}");
        });
    }
}
