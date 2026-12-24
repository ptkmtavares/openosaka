//! Per-output state and the present scheduler.

use super::cover::Cover;
use super::pointer::Pointing;
use super::{
    Anchor, Arc, CompositorState, Display, Duration, Frame, GpuPool, Instant, KeyboardInteractivity, Layer, LayerShell,
    LayerSurface, OutputSettings, OutputState, Pacer, Presenter, QueueHandle, Region, RegistryState, SceneAssets,
    Shared, Stats, Surface, WaylandSurface, WpFractionalScaleManagerV1, WpFractionalScaleV1, WpViewport, WpViewporter,
    canvas_region, output_selected, scene_layout, wl_output, wl_surface,
};
use crate::pause::PauseReason;
use crate::presenters::draw;
use crate::throttle::{PauseChange, Throttle};
use openosaka_config::RENDER_SCALE_UNIT;
use openosaka_render::scene_extent;
use openosaka_runtime::power::Power;
use smithay_client_toolkit::reexports::client::Proxy;
use smithay_client_toolkit::seat::SeatState;

/// Fractional-scale units per logical pixel: the `wp_fractional_scale` numerator is over 120.
pub(super) const SCALE_UNITS: u32 = 120;

/// Delay before retrying a draw that produced no frame (surface occluded or acquire timeout).
const RETRY: Duration = Duration::from_millis(100);

/// Size in physical pixels of a `logical` layer surface at the given scale. `scale120` is the
/// fractional-scale numerator over 120 (`round(logical * scale / 120)` as in the protocol).
pub(super) fn physical_size(logical: (u32, u32), scale120: u32) -> (u32, u32) {
    let scale = |v: u32| {
        let pixels = (u64::from(v) * u64::from(scale120) + u64::from(SCALE_UNITS / 2)) / u64::from(SCALE_UNITS);
        u32::try_from(pixels).unwrap_or(u32::MAX)
    };
    (scale(logical.0), scale(logical.1))
}

/// The protocol starts each surface at scale 1, even when the scale request is unavailable.
fn needs_buffer_scale(previous: Option<u32>, requested: u32) -> bool {
    previous.unwrap_or(1) != requested
}

/// Surfaces before version 3 cannot change the protocol's default buffer scale of one.
fn buffer_scale(version: u32, requested: u32) -> u32 {
    if version < 3 { 1 } else { requested }
}

impl Drop for Out {
    fn drop(&mut self) {
        // The presenter (wgpu surface) goes first, then the protocol objects that depend on the surface.
        self.presenter.take();
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        if let Some(fractional) = self._fractional.take() {
            fractional.destroy();
        }
    }
}

pub(super) struct Out {
    // Fields drop in order: the presenter (and its wgpu surface) before the layer surface.
    pub(super) presenter: Option<Presenter>,
    /// Index into `Wall::contexts` of the context `presenter` belongs to.
    pub(super) context: usize,
    pub(super) wl_output: wl_output::WlOutput,
    pub(super) name: String,
    pub(super) layer: LayerSurface,
    /// Kept alive so preferred-scale events keep coming.
    pub(super) _fractional: Option<WpFractionalScaleV1>,
    pub(super) viewport: Option<WpViewport>,
    /// Surface size from the last configure (surface-local units).
    pub(super) logical: (u32, u32),
    /// wp_fractional_scale preferred scale in 120ths; `None` = integer scale.
    pub(super) scale120: Option<u32>,
    pub(super) int_scale: u32,
    pub(super) configured: bool,
    /// A frame callback arrived (or nothing was drawn yet): the next present may happen.
    pub(super) ready: bool,
    /// The wait for this output's frame callback and what its length says about whether the surface is shown. Never
    /// request a second callback before the outstanding one fires.
    pub(super) cover: Cover,
    pub(super) retry_at: Option<Instant>,
    /// Physical size the presenter and the surface scale currently use.
    pub(super) applied: (u32, u32),
    /// Surface mapping last applied, independently of the rounded physical size.
    pub(super) applied_mapping: Option<((u32, u32), Option<u32>, u32)>,
    pub(super) pacer: Pacer,
    /// `(producer_id, revision)` of the frame last presented here.
    pub(super) shown: Option<(u64, u64)>,
    /// A frame was presented here at least once: the layer surface holds a buffer a pause can leave on screen.
    pub(super) drawn_once: bool,
}

impl Out {
    pub(super) fn scale120(&self) -> u32 {
        self.scale120.unwrap_or_else(|| {
            buffer_scale(self.layer.wl_surface().version(), self.int_scale).saturating_mul(SCALE_UNITS)
        })
    }
}

pub(super) struct Wall {
    pub(super) registry: RegistryState,
    pub(super) outputs: OutputState,
    pub(super) compositor: CompositorState,
    pub(super) layer_shell: LayerShell,
    pub(super) fractional: Option<WpFractionalScaleManagerV1>,
    pub(super) viewporter: Option<WpViewporter>,
    pub(super) display: Display,
    pub(super) outs: Vec<Out>,
    /// Declared after `outs`: every presenter drops before the context whose device it uses.
    pub(super) pool: GpuPool,
    pub(super) filter: Option<String>,
    pub(super) pacing: Pacing,
    /// What every output shares; `canvas` is set once the world is loaded.
    pub(super) output: OutputSettings,
    pub(super) visual: openosaka_config::VisualOptions,
    pub(super) stats: Stats,
    pub(super) failure: Option<String>,
    /// The pause and the frame cap; the conditions in it are observed from the compositor and the power source.
    pub(super) throttle: Throttle,
    pub(super) power: Power,
    /// `service` skipped an output whose frame was already shown: wake the loop when a new one is published.
    pub(super) awaiting_frame: bool,
    /// Every seat; only `pointing` asks any of them for a pointer.
    pub(super) seat: SeatState,
    pub(super) idle: Option<super::idle::Idle>,
    /// The mouse (`controls.camera_key`, `controls.zoom_key`, `controls.shop_key`); `None` leaves every surface with an
    /// empty input region.
    pub(super) pointing: Option<Pointing>,
}

/// What the pass thread has not been told yet.
pub(super) struct Pacing {
    /// Changes handed to the pass thread.
    pub(super) pending_interval: Option<Option<Duration>>,
    pub(super) pending_due: Option<u64>,
}

impl Drop for Wall {
    fn drop(&mut self) {
        // Drop every surface before any Out releases its renderer resources.
        for out in &mut self.outs {
            if let Some(presenter) = out.presenter.as_mut() {
                presenter.release_surface();
            }
        }
    }
}

impl Wall {
    /// Drops every presenter and GPU context. The layer surfaces keep the last committed buffer, so the compositor
    /// keeps showing the final frame; `service` builds a context and presenter again, uploading the scene afresh, on
    /// the first present after the pause. Presenters go first: they borrow their context's device.
    pub(super) fn release_gpu(&mut self) {
        for out in &mut self.outs {
            if let Some(mut presenter) = out.presenter.take() {
                presenter.release_surface();
            }
            out.shown = None;
            out.applied = (0, 0);
        }
        self.pool.clear();
    }

    /// Draws every output again: the frames on screen were drawn under settings that no longer hold.
    pub(super) fn redraw_outputs(&mut self) {
        for out in &mut self.outs {
            out.shown = None;
            out.ready = true;
        }
    }

    /// Whether a pause may begin: every configured output has shown a frame. A wallpaper that starts on battery draws
    /// its first frame and then pauses on it, instead of pausing before it ever showed anything.
    fn warm(&self) -> bool {
        self.outs.iter().any(|out| out.drawn_once)
            && self.outs.iter().filter(|out| out.configured).all(|out| out.drawn_once)
    }

    /// Applies what the conditions ask for. A change is logged and handed to the pass thread (`pending_due`), which
    /// batches its updates while presentation is paused and builds frames again at the resume; a pause that
    /// `releases_gpu` (not on a software adapter) also drops the presenters and the context.
    pub(super) fn update_pause(&mut self) {
        let (warm, software) = (self.warm(), self.pool.has_software_adapter());
        let Some(change) = self.throttle.update_pause(warm, software) else { return };
        println!("{change}");
        match change {
            PauseChange::Paused { release_gpu, .. } => {
                if let Some(pointing) = self.pointing.as_mut() {
                    pointing.mouse.set_active(false);
                }
                if release_gpu {
                    self.release_gpu();
                }
                self.pacing.pending_due = Some(u64::MAX);
            }
            PauseChange::Resumed => {
                if let Some(pointing) = self.pointing.as_mut() {
                    pointing.mouse.set_active(true);
                }
                self.pacing.pending_due = Some(0);
                for out in &mut self.outs {
                    out.ready = true;
                }
            }
        }
    }

    /// Reads the power state the policy and the frame cap care about from sysfs and applies it.
    pub(super) fn poll_power(&mut self) {
        self.throttle.poll_power(&self.power);
        self.update_pause();
        self.apply_cap();
    }

    /// Applies the frame cap the power conditions ask for: `frame.max_fps` on mains, lowered to `frame.battery_fps` on
    /// battery or in the power-saving mode. A wallpaper whose pause for the condition is on is paused then and never
    /// draws at the lowered rate. The pacers change at once, the pass thread learns it in `hand_over`; lifting the cap
    /// asks the pass thread for a frame at every pass again.
    pub(super) fn apply_cap(&mut self) {
        let Some(change) = self.throttle.update_cap() else { return };
        for out in &mut self.outs {
            out.pacer.set_interval(change.interval);
        }
        self.pacing.pending_interval = Some(change.interval);
        if change.lifted {
            self.pacing.pending_due = Some(0);
        }
        println!("{change}");
    }

    /// Tells the pass thread about a change of the pause (`pending_due`) and of the frame cap, so it batches, builds
    /// frames or changes its cadence at once.
    pub(super) fn hand_over(&mut self, shared: &Shared<'_>) {
        if let Some(interval) = self.pacing.pending_interval.take() {
            shared.set_present_interval(interval);
        }
        if let Some(us) = self.pacing.pending_due.take() {
            shared.set_present_due_us(us);
        }
    }

    /// Judges from the frame callbacks whether a window covers each output, and applies it: when every output that has
    /// shown a frame is covered the `fullscreen` condition holds (`wallpaper.pause_on_fullscreen` lets it pause the
    /// wallpaper). Returns when to look again.
    pub(super) fn update_cover(&mut self, now: Instant) -> Option<Instant> {
        let next = self.outs.iter_mut().filter_map(|out| out.cover.tick(now)).min();
        let mut shown = self.outs.iter().filter(|out| out.configured && out.drawn_once).peekable();
        self.throttle.conditions.fullscreen = shown.peek().is_some() && shown.all(|out| out.cover.covered());
        self.update_pause();
        next
    }

    /// While the outputs are covered: asks each for a frame callback with an empty commit, which draws nothing and
    /// takes no swapchain image, and presents nothing until the compositor answers one promptly (`Cover::answered`).
    fn probe(&mut self, qh: &QueueHandle<Self>) {
        for out in self.outs.iter_mut().filter(|out| out.configured && !out.cover.pending()) {
            let surface = out.layer.wl_surface();
            surface.frame(qh, surface.clone());
            out.layer.commit();
            out.cover.requested(Instant::now());
        }
    }
}

impl Wall {
    /// Creates the layer surface for `output` when it is selected and has none yet.
    pub(super) fn add_output(&mut self, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let info = self.outputs.info(&output);
        let name = info.as_ref().and_then(|info| info.name.clone());
        if let Some(existing) = self.outs.iter_mut().find(|out| out.wl_output == output) {
            if existing.name == "(unnamed)"
                && let Some(name) = name
            {
                existing.name = name;
            }
            return;
        }
        let selected = match &name {
            Some(name) => output_selected(self.filter.as_deref(), name),
            None => self.filter.is_none(),
        };
        if !selected {
            return;
        }
        let name = name.unwrap_or_else(|| "(unnamed)".to_owned());
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            Layer::Background,
            Some("openosaka-wallpaper"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // Without the mouse the surface is non-interactive: an empty input region lets every pointer event through.
        if self.pointing.is_none() {
            match Region::new(&self.compositor) {
                Ok(region) => layer.set_input_region(Some(region.wl_region())),
                Err(error) => {
                    self.failure.get_or_insert(format!("creating empty input region: {error}"));
                    return;
                }
            }
        }
        let (fractional, viewport) = match (&self.fractional, &self.viewporter) {
            (Some(manager), Some(viewporter)) => (
                Some(manager.get_fractional_scale(&surface, qh, surface.clone())),
                Some(viewporter.get_viewport(&surface, qh, ())),
            ),
            _ => (None, None),
        };
        layer.commit();
        let int_scale = info.map_or(1, |info| info.scale_factor.max(1)) as u32;
        self.outs.push(Out {
            presenter: None,
            context: 0,
            wl_output: output,
            name,
            layer,
            _fractional: fractional,
            viewport,
            logical: (0, 0),
            scale120: None,
            int_scale,
            configured: false,
            ready: true,
            cover: Cover::new(),
            retry_at: None,
            applied: (0, 0),
            applied_mapping: None,
            pacer: Pacer::new(self.throttle.interval()),
            shown: None,
            drawn_once: false,
        });
    }

    pub(super) fn out_for(&mut self, surface: &wl_surface::WlSurface) -> Option<&mut Out> {
        self.outs.iter_mut().find(|out| out.layer.wl_surface() == surface)
    }

    /// Presents every output that is ready and due; returns the earliest future deadline.
    pub(super) fn service(
        &mut self,
        qh: &QueueHandle<Self>,
        assets: &SceneAssets,
        frame: &Frame<'_>,
    ) -> Result<Option<Instant>, String> {
        let now = Instant::now();
        let mut deadline: Option<Instant> = None;
        self.awaiting_frame = false;
        match self.throttle.paused() {
            Some(PauseReason::Fullscreen) => {
                self.probe(qh);
                return Ok(None);
            }
            Some(_) => return Ok(None),
            None => {}
        }
        let key = (frame.scene.producer_id, frame.scene.revision);
        for out in &mut self.outs {
            if !out.configured || !out.ready {
                continue;
            }
            let wait = [out.pacer.wait_until(now), out.retry_at.filter(|at| *at > now)].into_iter().flatten().max();
            if let Some(at) = wait {
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
                continue;
            }
            // A covered output draws nothing: an empty commit only asks the compositor to say when it shows the
            // surface again (`Cover::answered`), while the other outputs keep their rate.
            if out.cover.covered() && self.throttle.pauses_when_covered() {
                if !out.cover.pending() {
                    let wl_surface = out.layer.wl_surface();
                    wl_surface.frame(qh, wl_surface.clone());
                    out.layer.commit();
                    out.cover.requested(Instant::now());
                }
                continue;
            }
            let version = out.layer.wl_surface().version();
            let integer = buffer_scale(version, out.int_scale);
            let scale120 = out.scale120();
            let physical = physical_size(out.logical, scale120);
            let mapping = (out.logical, out.scale120, out.int_scale);
            if physical.0 == 0 || physical.1 == 0 {
                continue;
            }
            // Nothing changed since the last present: no draw and no frame callback until a new frame arrives.
            if out.shown == Some(key) && physical == out.applied && out.applied_mapping == Some(mapping) {
                self.awaiting_frame = true;
                continue;
            }
            // Scale: the buffer is the physical size; the compositor maps it to the logical size.
            if out.applied_mapping != Some(mapping) {
                let previous =
                    out.applied_mapping.map(
                        |(_, fractional, integer)| {
                            if fractional.is_some() { 1 } else { buffer_scale(version, integer) }
                        },
                    );
                if out.scale120.is_none() && integer != out.int_scale {
                    openosaka_runtime::warning!(
                        "startup",
                        "output {}: compositor cannot set buffer scale; using logical resolution",
                        out.name
                    );
                }
                match &out.viewport {
                    Some(viewport) if out.scale120.is_some() => {
                        if needs_buffer_scale(previous, 1) {
                            out.layer
                                .set_buffer_scale(1)
                                .map_err(|error| format!("{}: resetting buffer scale: {error:?}", out.name))?;
                        }
                        let width = i32::try_from(out.logical.0)
                            .map_err(|_| format!("{}: logical width exceeds Wayland viewport limit", out.name))?;
                        let height = i32::try_from(out.logical.1)
                            .map_err(|_| format!("{}: logical height exceeds Wayland viewport limit", out.name))?;
                        viewport.set_destination(width, height)
                    }
                    _ if needs_buffer_scale(previous, integer) => {
                        out.layer
                            .set_buffer_scale(integer)
                            .map_err(|error| format!("{}: setting buffer scale: {error:?}", out.name))?;
                    }
                    _ => {}
                }
                out.applied_mapping = Some(mapping);
            }
            let rebuilt_from = out.presenter.is_none().then(Instant::now);
            if out.presenter.is_none() {
                let surface = Arc::new(Surface::new(out.layer.wl_surface().clone(), self.display.clone()));
                let mut pooled = self
                    .pool
                    .attach(surface, self.display.clone(), physical, &self.output)
                    .map_err(|error| format!("{}: {error}", out.name))?;
                let context = self.pool.context(pooled.context);
                if !pooled.shared {
                    for warning in context.warnings() {
                        openosaka_runtime::warning!("startup", "{warning}");
                    }
                }
                if let Some(warning) = pooled.presenter.take_scale_warning() {
                    openosaka_runtime::warning!("startup", "output {}: {warning}", out.name);
                }
                println!(
                    "output {}: {}x{} physical (logical {}x{}, scale {:.3}{}), fit {:?}, scene {:?}, canvas region {:?}, canvas {}x{}, renderer {:?} on {}",
                    out.name,
                    physical.0,
                    physical.1,
                    out.logical.0,
                    out.logical.1,
                    f64::from(out.scale120()) / f64::from(SCALE_UNITS),
                    if out.scale120.is_some() { " fractional" } else { " integer" },
                    self.output.fit,
                    scene_layout(self.output.canvas, physical, self.output.fit),
                    canvas_region(self.output.canvas, physical, self.output.fit),
                    self.output.canvas.0,
                    self.output.canvas.1,
                    context.backend(),
                    context.device_name(),
                );
                println!(
                    "output {}: {} GPU context {}",
                    out.name,
                    if pooled.shared { "shared" } else { "new" },
                    pooled.context
                );
                let scale_milli = pooled.presenter.render_scale_milli();
                if let Some((rect, _)) = scene_layout(self.output.canvas, physical, self.output.fit) {
                    let (width, height) = scene_extent((rect.2, rect.3), scale_milli);
                    println!(
                        "output {}: render scale {:.3}, scene target {width}x{height}, shares a larger output's scene when it has the shape",
                        out.name,
                        f64::from(scale_milli) / f64::from(RENDER_SCALE_UNIT),
                    );
                }
                out.presenter = Some(pooled.presenter);
                out.context = pooled.context;
            } else if physical != out.applied
                && let Some(presenter) = &mut out.presenter
            {
                presenter
                    .resize(physical.0, physical.1)
                    .map_err(|error| format!("{}: resizing renderer: {error}", out.name))?;
                if let Some(warning) = presenter.take_scale_warning() {
                    openosaka_runtime::warning!("startup", "output {}: {warning}", out.name);
                }
            }
            out.applied = physical;
            let Some(presenter) = &mut out.presenter else { continue };
            if presenter.canvas() != frame.canvas {
                presenter
                    .set_canvas(frame.canvas)
                    .map_err(|error| format!("{}: canvas {}x{}: {error}", out.name, frame.canvas.0, frame.canvas.1))?;
            }
            // The callback is requested before the draw's commit, so it fires for this frame.
            let wl_surface = out.layer.wl_surface();
            if !out.cover.pending() {
                wl_surface.frame(qh, wl_surface.clone());
                out.cover.requested(Instant::now());
            }
            let context = self.pool.context_mut(out.context);
            let drawn = draw(context, presenter, assets, &frame.scene)
                .map_err(|error| format!("{}: drawing frame: {error}", out.name))?;
            for warning in context.take_effect_warnings() {
                openosaka_runtime::warning!("graphics", "output {}: {warning}", out.name);
            }
            if drawn.presented {
                if let Some(started) = rebuilt_from {
                    println!(
                        "output {}: GPU context built and first frame presented in {:?}",
                        out.name,
                        started.elapsed()
                    );
                }
                out.ready = false;
                out.retry_at = None;
                out.shown = Some(key);
                out.drawn_once = true;
                out.pacer.presented(Instant::now());
                self.stats.present();
            } else {
                // Nothing was committed, so no callback will come: try again shortly.
                let at = Instant::now() + RETRY;
                out.retry_at = Some(at);
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
            }
        }
        Ok(deadline)
    }
}

#[cfg(test)]
mod tests {
    use super::{SCALE_UNITS, buffer_scale, needs_buffer_scale, physical_size};

    #[test]
    fn physical_size_rounds_like_the_protocol() {
        assert_eq!(physical_size((1920, 1080), 120), (1920, 1080));
        assert_eq!(physical_size((1920, 1080), 180), (2880, 1620));
        assert_eq!(physical_size((1366, 768), 150), (1708, 960));
        assert_eq!(physical_size((40_000_000, 1), 120), (40_000_000, 1));
        assert_eq!(physical_size((u32::MAX, 1), 240), (u32::MAX, 2));
        assert_eq!(physical_size((0, 0), 240), (0, 0));
    }

    #[test]
    fn old_surfaces_use_logical_pixels_when_integer_scaling_is_unavailable() {
        for (version, expected) in [(1, (800, 600)), (2, (800, 600)), (3, (1600, 1200))] {
            let scale = buffer_scale(version, 2);
            assert_eq!(physical_size((800, 600), scale * SCALE_UNITS), expected, "surface version {version}");
        }
    }

    #[test]
    fn buffer_scale_requests_follow_surface_state() {
        assert!(!needs_buffer_scale(None, 1));
        assert!(needs_buffer_scale(None, 2));
        assert!(needs_buffer_scale(Some(2), 1));
        assert!(!needs_buffer_scale(Some(2), 2));
    }
}
