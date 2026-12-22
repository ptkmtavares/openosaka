//! What the winit wallpaper frontends (X11 and Windows) share: the pass thread and its mailbox, the frame the outputs
//! show, the frame cap and the pause (`throttle`), the GPU pool, drawing one frame on every output, the tray and the
//! event-loop events. A frontend keeps what depends on its window system: creating and placing the windows, finding
//! the monitors, and observing the conditions that pause it (it writes them into `Presentation::throttle`).
//!
//! `Presentation` and the frontend's output list are separate fields of the frontend's `App`, declared output list
//! first: every presenter drops before the GPU pool whose device it uses.
use std::{
    error::Error,
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use openosaka_config::reload::{Change, Group, Reload};
use openosaka_desktop::tray::{Action, Frontend, Options as TrayOptions, Tray};
use openosaka_desktop::watch::FileWatch;
use openosaka_render::{
    GpuPool, OutputSettings, PresentModeRequest, Presenter, RenderOptions, SceneQuality, canvas_region, scene_layout,
};
use openosaka_runtime::background::Level;
use openosaka_runtime::{FinishOnUnwind, Frame, Shared, Wake, WorldInput, end_passes, pacer::Pacer, spawn_passes};
use openosaka_scene::scene::SceneAssets;
use winit::{
    dpi::PhysicalSize,
    error::EventLoopError,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    window::Window,
};

use crate::pause::PauseReason;
use crate::run::{Run, Stats};
use crate::throttle::{PauseChange, Throttle};

/// How long past its due time the presenter may be before the pass thread is told to build a frame at every pass again.
/// The pass thread stops building frames for a presenter silent for 250 ms (`STALE_PRESENT_US`) and only the presenter's
/// due time wakes it; this is below that and above the jitter of a timer wake (Windows rounds waits to about 16 ms).
const STALL_GRACE: Duration = Duration::from_millis(100);

/// Whether a presenter whose next present was due at `due` has stalled at `now`.
fn stalled(due: Option<Instant>, now: Instant) -> bool {
    due.is_some_and(|due| now.saturating_duration_since(due) >= STALL_GRACE)
}

/// Updates the pass-thread hint when outputs disappear or return.
fn output_hint(drawable: bool, unavailable: &mut bool) -> Option<u64> {
    if !drawable {
        *unavailable = true;
        Some(u64::MAX)
    } else if std::mem::take(unavailable) {
        Some(0)
    } else {
        None
    }
}

/// Everything that wakes the event loop. `N` is what a frontend adds: the Windows shell notices, the X server's RandR ones.
pub(crate) enum Event<N> {
    /// The pass thread published a frame.
    Pass,
    /// The pass thread failed.
    Failed(String),
    /// The user quit, or asked to switch to the game window.
    Stop {
        switch: bool,
    },
    /// The user chose a speed in the tray menu, in thousandths of the original's.
    Speed(u32),
    SettingsChanged,
    SettingsApplied(openosaka_runtime::Applied),
    /// A notice of the frontend's own window system.
    #[cfg_attr(
        not(any(windows, target_os = "linux")),
        expect(dead_code, reason = "only the Windows and X11 frontends send notices")
    )]
    Notice(N),
}

/// The event loop's proxy, shared by the pass thread's notifier, the tray and the frontend. The proxy is `Send` only; the
/// mutex makes the closures that hold it `Sync`.
pub(crate) type Proxy<N> = Arc<Mutex<EventLoopProxy<Event<N>>>>;

/// The proxy of `event_loop`, in the form the notifier, the tray and the frontend share.
pub(crate) fn proxy<N: 'static>(event_loop: &EventLoop<Event<N>>) -> Proxy<N> {
    Arc::new(Mutex::new(event_loop.create_proxy()))
}

/// How the event loop ended, besides an error of the loop itself.
pub(crate) struct Outcome {
    failure: Option<String>,
    switch: bool,
}

/// One output: the window a wallpaper frame is drawn in. The presenter drops before the window.
pub(crate) struct Surface {
    pub(crate) presenter: Option<Presenter>,
    /// Index into `Presentation::pool` of the context `presenter` belongs to.
    context: usize,
    pub(crate) window: Option<Arc<Window>>,
    /// The monitor name, for the log lines.
    name: String,
    /// Another window hides the whole output. The output is not drawn while `wallpaper.pause_on_fullscreen` is on.
    pub(crate) covered: bool,
}

impl Surface {
    pub(crate) fn new(name: String) -> Self {
        Self { presenter: None, context: 0, window: None, name, covered: false }
    }
}

/// What the tray needs to start once the event loop runs.
struct TrayConfig<N: 'static> {
    proxy: Proxy<N>,
    options: TrayOptions,
}

/// The shared state and decisions of a winit wallpaper frontend.
pub(crate) struct Presentation<'a, 's, N: 'static> {
    /// Started once the event loop runs.
    tray: Option<Tray>,
    tray_config: Option<TrayConfig<N>>,
    reload: Option<Reload>,
    _watch: Option<FileWatch>,
    /// Every presenter of the frontend's outputs drops before this.
    pool: GpuPool,
    /// The pause and the frame cap; the frontend writes the conditions it observes into `throttle.conditions`.
    pub(crate) throttle: Throttle,
    /// A pause can begin only after a frame has been presented: the frontend clears this when it rebuilds its outputs.
    warm: bool,
    /// A redraw of `frame` is needed even without a new frame (resize, resume).
    dirty: bool,
    display: OwnedDisplayHandle,
    assets: &'s SceneAssets,
    shared: &'a Shared<'s>,
    /// The pass clock's origin (`present_due_us` is relative to it).
    start: Instant,
    /// The frame drawn last; redrawn after a resize or a resume until a newer one is published.
    frame: Option<Frame<'s>>,
    output: OutputSettings,
    visual: openosaka_config::VisualOptions,
    pacer: Pacer,
    redraw_due: Option<Instant>,
    stats: Stats,
    failure: Option<String>,
    switch_requested: bool,
    /// The presenter stalled and the pass thread was told to build every frame again; cleared by the next present.
    recovering: bool,
    unavailable: bool,
}

/// Runs the world's pass thread beside the event loop. `frontend` builds the frontend's app around the `Presentation` it
/// is given, runs it on the event loop and returns how it ended; the pass thread is stopped (it saves on a normal end)
/// and joined after that. Returns whether the user asked to switch to the game window.
pub(crate) fn host<N: Send + 'static>(
    run: &Run,
    input: WorldInput<'_>,
    event_loop: EventLoop<Event<N>>,
    proxy: Proxy<N>,
    frontend: impl for<'a, 's> FnOnce(Presentation<'a, 's, N>, EventLoop<Event<N>>) -> Result<Outcome, EventLoopError>,
) -> Result<bool, Box<dyn Error>> {
    let shared = Shared::new(false);
    shared.set_speed_milli(run.settings.game.speed_milli);
    shared.set_present_interval(run.min_interval());
    let start = Instant::now();
    let (assets, viewport) = (input.assets, input.viewport);
    thread::scope(|scope| -> Result<bool, Box<dyn Error>> {
        let tray_config = run
            .settings
            .tray
            .then(|| TrayConfig { proxy: Arc::clone(&proxy), options: run.tray_options(Frontend::Wallpaper) });
        let _unwind = FinishOnUnwind(&shared);
        let reload = Reload::new(&run.settings, run.overrides.clone(), openosaka_config::Mode::Wallpaper);
        let watch_proxy = Arc::clone(&proxy);
        let watch = reload.as_ref().and_then(|reload| {
            FileWatch::start(reload.path(), move || {
                if let Ok(proxy) = watch_proxy.lock() {
                    let _ = proxy.send_event(Event::SettingsChanged);
                }
            })
        });
        let notify = move |wake: Wake| {
            let event = match wake {
                Wake::Pass => Event::Pass,
                Wake::PauseApplied { .. } | Wake::CommandApplied { .. } => return true,
                Wake::SettingsApplied(applied) => Event::SettingsApplied(applied),
                Wake::Failed(error) => Event::Failed(error),
            };
            proxy.lock().is_ok_and(|proxy| proxy.send_event(event).is_ok())
        };
        let pass = spawn_passes(scope, input, &shared, notify, start, None, Level::Background)?;
        let mut presentation =
            Presentation::new(run, event_loop.owned_display_handle(), &shared, start, assets, viewport, tray_config);
        presentation.reload = reload;
        presentation._watch = watch;
        let (switch, frontend): (bool, Result<(), Box<dyn Error>>) = match frontend(presentation, event_loop) {
            Ok(Outcome { failure, switch }) => (switch, failure.map_or(Ok(()), |error| Err(error.into()))),
            Err(error) => (false, Err(error.into())),
        };
        // Stops the pass thread (it saves on a normal end) and returns its result after the join.
        end_passes(&shared, pass, frontend)?;
        Ok(switch)
    })
}

impl<'a, 's, N: Send + 'static> Presentation<'a, 's, N> {
    fn new(
        run: &Run,
        display: OwnedDisplayHandle,
        shared: &'a Shared<'s>,
        start: Instant,
        assets: &'s SceneAssets,
        viewport: (u32, u32),
        tray_config: Option<TrayConfig<N>>,
    ) -> Self {
        let throttle = Throttle::new(&run.settings);
        let pacer = Pacer::new(throttle.interval());
        Self {
            tray: None,
            tray_config,
            reload: None,
            _watch: None,
            pool: GpuPool::new(),
            throttle,
            warm: false,
            dirty: false,
            display,
            assets,
            shared,
            start,
            frame: None,
            output: OutputSettings {
                canvas: viewport,
                fit: run.settings.fit,
                backend: run.settings.graphics.backend,
                gpu: run.settings.graphics.gpu.clone(),
                quality: SceneQuality::from_settings(&run.settings),
                present: PresentModeRequest::Fifo,
                render: RenderOptions::for_wallpaper(&run.settings),
            },
            visual: run.settings.visual,
            pacer,
            redraw_due: None,
            stats: Stats::new(),
            failure: None,
            switch_requested: false,
            recovering: false,
            unavailable: false,
        }
    }

    /// What `frontend` returns to `host` once the event loop ended. Takes `&mut self` so the frontend, and the outputs
    /// it owns, drop in field order afterwards: every presenter before the GPU pool.
    pub(crate) fn outcome(&mut self) -> Outcome {
        Outcome { failure: self.failure.take(), switch: self.switch_requested }
    }

    /// Ends the event loop on a failure, which `host` returns after the pass thread is joined.
    pub(crate) fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.failure.get_or_insert(message);
        event_loop.exit();
    }

    /// Starts the tray, once, when the event loop runs.
    pub(crate) fn start_tray(&mut self) {
        let Some(TrayConfig { proxy, options }) = self.tray_config.take() else {
            return;
        };
        self.tray = Tray::start(options, move |action| {
            let event = match action {
                Action::Quit => Event::Stop { switch: false },
                Action::Switch => Event::Stop { switch: true },
                Action::Speed(milli) => Event::Speed(milli),
                Action::Show => return,
            };
            if let Ok(proxy) = proxy.lock() {
                let _ = proxy.send_event(event);
            }
        });
        if let Some(tray) = &self.tray {
            tray.set_speed(self.shared.speed_milli());
        }
    }

    /// Applies bindings only when the surface's pointer ownership can remain unchanged.
    pub(crate) fn apply_input(
        changes: &mut openosaka_config::reload::Changes,
        mouse: Option<&mut openosaka_input::Mouse>,
    ) {
        if !changes.touches(Group::Input) {
            return;
        }
        let controls = changes.settings.wallpaper_controls();
        let group = changes.take(Group::Input);
        if controls.pointer_bound() != mouse.is_some() {
            let names = group.iter().map(|change| change.name).collect::<Vec<_>>().join(", ");
            openosaka_runtime::warning!(
                "startup",
                "setting {names} not reloaded: needs a restart because the wallpaper would have to take or release the pointer"
            );
        } else if let Some(mouse) = mouse {
            mouse.set_controls(controls);
            Change::announce(&group);
        }
    }

    /// Handles an event of the event loop; a frontend's own notice is handed back.
    pub(crate) fn handle<O: AsMut<Surface>>(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: Event<N>,
        outputs: &mut [O],
        mut mouse: Option<&mut openosaka_input::Mouse>,
    ) -> Option<N> {
        match event {
            Event::Pass => self.request_present(event_loop, outputs),
            Event::Failed(error) => self.fail(event_loop, error),
            Event::Stop { switch } => {
                self.switch_requested = switch;
                event_loop.exit();
            }
            Event::Speed(milli) => {
                self.shared.set_speed_milli(milli);
                if let Some(tray) = &self.tray {
                    tray.set_speed(milli);
                }
            }
            Event::SettingsChanged => {
                if let Some(reload) = &mut self.reload
                    && let Some(reloaded) = self.shared.read_settings(reload, openosaka_config::Pacing::Modern)
                {
                    if let (Some(milli), Some(tray)) = (reloaded.speed, &self.tray) {
                        tray.set_speed(milli);
                    }
                    let mut changes = reloaded.changes;
                    if changes.touches(Group::Render) {
                        let options = RenderOptions::for_wallpaper(&changes.settings);
                        let mut applied = true;
                        for output in outputs.iter_mut() {
                            let surface = output.as_mut();
                            if let Some(presenter) = &mut surface.presenter {
                                if let Err(error) = presenter.set_render_options(options) {
                                    openosaka_runtime::warning!(
                                        "startup",
                                        "cannot apply renderer settings on {}: {error}",
                                        surface.name
                                    );
                                    applied = false;
                                } else if let Some(warning) = presenter.take_scale_warning() {
                                    openosaka_runtime::warning!("startup", "output {}: {warning}", surface.name);
                                }
                            }
                        }
                        self.output.render = options;
                        self.dirty = true;
                        let group = changes.take(Group::Render);
                        if applied {
                            Change::announce(&group);
                        }
                    }
                    if changes.touches(Group::Layout) {
                        let fit = changes.settings.fit;
                        let mut applied = true;
                        for output in outputs.iter_mut() {
                            let surface = output.as_mut();
                            if let Some(presenter) = &mut surface.presenter
                                && let Err(error) = presenter.set_fit(fit)
                            {
                                openosaka_runtime::warning!("startup", "cannot apply fit on {}: {error}", surface.name);
                                applied = false;
                            }
                        }
                        self.output.fit = fit;
                        if let Some(mouse) = mouse.as_deref_mut() {
                            mouse.set_fit(fit);
                        }
                        self.dirty = true;
                        let group = changes.take(Group::Layout);
                        if applied {
                            Change::announce(&group);
                        }
                    }
                    if changes.touches(Group::Cadence) {
                        self.throttle.set_cap(&changes.settings);
                        self.apply_cap();
                        Change::announce(&changes.take(Group::Cadence));
                    }
                    if changes.touches(Group::Policy) {
                        self.throttle.set_policy(&changes.settings);
                        self.apply_pause(outputs);
                        Change::announce(&changes.take(Group::Policy));
                    }
                    Self::apply_input(&mut changes, mouse.as_deref_mut());
                    if !changes.world.is_empty()
                        && let Err(error) = self.shared.send_settings(changes.settings, changes.world)
                    {
                        openosaka_runtime::warning!("startup", "cannot apply settings: {error}");
                    }
                }
            }
            Event::SettingsApplied(applied) => {
                if applied.changes.iter().any(|change| change.name == "display.resolution") {
                    if let Some(to) = self.shared.take_reprojection()
                        && let Some(frame) = self.frame.as_mut()
                    {
                        to.apply(frame);
                    }
                    match openosaka_runtime::window_size_for(
                        i32::from(applied.settings.resolution.unwrap_or(openosaka_config::DEFAULT_WINDOW_CONFIG)),
                        false,
                    ) {
                        Ok(canvas) => {
                            self.output.canvas = canvas;
                            if let Some(mouse) = mouse {
                                mouse.set_canvas(canvas, self.visual.ui_viewport(canvas));
                            }
                            for output in outputs.iter_mut() {
                                let surface = output.as_mut();
                                if let Some(presenter) = &mut surface.presenter
                                    && let Err(error) = presenter.set_canvas(canvas)
                                {
                                    openosaka_runtime::warning!(
                                        "startup",
                                        "cannot apply canvas on {}: {error}",
                                        surface.name
                                    );
                                }
                            }
                            self.dirty = true;
                        }
                        Err(error) => openosaka_runtime::warning!("startup", "cannot apply canvas: {error}"),
                    }
                }
            }
            Event::Notice(notice) => return Some(notice),
        }
        None
    }

    /// An output's window changed size: its presenter follows and the frame is drawn again.
    pub(crate) fn resized(&mut self, surface: &mut Surface, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        if let Some(presenter) = surface.presenter.as_mut() {
            if let Err(error) = presenter.resize(size.width, size.height) {
                openosaka_runtime::warning!("startup", "resizing renderer: {error}");
            } else if let Some(warning) = presenter.take_scale_warning() {
                openosaka_runtime::warning!("startup", "output {}: {warning}", surface.name);
            }
        }
        self.dirty = true;
    }

    /// The frontend rebuilt its outputs: nothing is on screen yet, so nothing may pause, and a frame is due.
    pub(crate) fn outputs_rebuilt(&mut self) {
        self.warm = false;
        self.dirty = true;
    }

    /// An output lost its window or its presenter: nothing may pause until a frame is on screen again.
    #[cfg(windows)]
    pub(crate) fn cool(&mut self) {
        self.warm = false;
    }

    /// A redraw of the last frame is needed (a window appeared or was uncovered).
    pub(crate) fn want_redraw(&mut self) {
        self.dirty = true;
    }

    /// Why presentation is paused right now. Nothing pauses before the first frame is on screen.
    fn paused(&self) -> Option<PauseReason> {
        self.throttle.reason(self.warm)
    }

    /// Whether presentation is paused right now: what the mouse over the wallpaper follows.
    pub(crate) fn is_paused(&self) -> bool {
        self.paused().is_some()
    }

    /// Drops every presenter and the GPU context, keeping the windows. The window keeps its last frame; the first
    /// present after the pause builds a context and presenters again.
    pub(crate) fn release_gpu<O: AsMut<Surface>>(&mut self, outputs: &mut [O]) {
        for output in outputs {
            output.as_mut().presenter = None;
        }
        self.pool.clear();
    }

    /// One turn of the loop, after the frontend observed what it observes and rebuilt its outputs: applies the pause and
    /// the frame cap, draws when a frame is due, prints the statistics and tells the pass thread when the next frame is
    /// due. The loop wakes at the earliest of `wake_at` (the frontend's own deadlines) and the next redraw.
    pub(crate) fn cycle<O: AsMut<Surface>>(
        &mut self,
        event_loop: &ActiveEventLoop,
        now: Instant,
        outputs: &mut [O],
        wake_at: impl IntoIterator<Item = Option<Instant>>,
    ) {
        let drawable = outputs.iter_mut().any(|output| output.as_mut().window.is_some());
        self.apply_pause(outputs);
        self.apply_cap();
        let paused = self.paused();
        if let Some(hint) = output_hint(drawable, &mut self.unavailable) {
            self.shared.set_present_due_us(if drawable && paused.is_some() { u64::MAX } else { hint });
            if drawable {
                self.dirty = true;
            } else {
                self.pacer = Pacer::new(self.pacer.interval());
                self.redraw_due = None;
                self.recovering = false;
            }
        }
        if self.redraw_due.is_some_and(|at| at <= now) {
            self.redraw_due = None;
            if paused.is_none() {
                self.present(event_loop, outputs);
            }
        } else if self.dirty && self.redraw_due.is_none() && paused.is_none() && drawable {
            self.request_present(event_loop, outputs);
        }
        if let Some(line) = self.stats.line(now) {
            println!("{line}");
        }
        // Tell the pass thread when the next frame is due so it builds one only for the pass that ends there.
        let mut stall_check = None;
        if drawable && self.paused().is_none() {
            match self.pacer.due() {
                Some(due) if due > now => {
                    let micros = due.saturating_duration_since(self.start).as_micros();
                    self.shared.set_present_due_us(u64::try_from(micros).unwrap_or(u64::MAX));
                }
                due if stalled(due, now) => self.recover_stall(now),
                _ => {}
            }
            stall_check = self.pacer.due().map(|due| due + STALL_GRACE).filter(|at| *at > now);
        }
        let next = wake_at.into_iter().chain([self.redraw_due, stall_check]).flatten().min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    /// The presenter missed its due time by `STALL_GRACE` (a blocked loop, a swapchain that did not hand out an image):
    /// the pass thread has stopped building frames for it and nothing else would wake it. Asks for a frame at every
    /// pass again; the next present re-arms the due time.
    fn recover_stall(&mut self, now: Instant) {
        if !self.recovering {
            self.recovering = true;
            let late = self.pacer.due().map_or(Duration::ZERO, |due| now.saturating_duration_since(due));
            openosaka_runtime::warning!(
                "startup",
                "wallpaper presentation stalled for {late:?}; building every frame until it presents again"
            );
        }
        self.shared.set_present_due_us(0);
    }

    /// Applies a change of the pause: logs it, tells the pass thread, and drops the GPU when the reason asks for it (not
    /// on a software adapter).
    fn apply_pause<O: AsMut<Surface>>(&mut self, outputs: &mut [O]) {
        let Some(change) = self.throttle.update_pause(self.warm, self.pool.has_software_adapter()) else { return };
        eprintln!("{change}");
        match change {
            PauseChange::Paused { release_gpu, .. } => {
                if release_gpu {
                    self.release_gpu(outputs);
                }
                self.shared.set_present_due_us(u64::MAX);
            }
            PauseChange::Resumed => {
                self.shared.set_present_due_us(0);
                self.dirty = true;
            }
        }
    }

    /// Applies the frame cap the power state asks for: `frame.max_fps` on mains, lowered to `frame.battery_fps` on
    /// battery or in the power-saving mode (a wallpaper whose pause for the condition is on is paused then). The pass
    /// thread learns the new cap; lifting it asks for a frame at every pass again.
    fn apply_cap(&mut self) {
        let Some(change) = self.throttle.update_cap() else { return };
        self.pacer.set_interval(change.interval);
        self.shared.set_present_interval(change.interval);
        if change.lifted {
            self.shared.set_present_due_us(0);
        }
        eprintln!("{change}");
    }

    /// Requests a present of the newest frame, at most one per grid step of the `frame.max_fps` cap.
    fn request_present<O: AsMut<Surface>>(&mut self, event_loop: &ActiveEventLoop, outputs: &mut [O]) {
        if self.paused().is_some() || self.redraw_due.is_some() {
            return;
        }
        match self.pacer.wait_until(Instant::now()) {
            None => self.present(event_loop, outputs),
            Some(at) => self.redraw_due = Some(at),
        }
    }

    fn present<O: AsMut<Surface>>(&mut self, event_loop: &ActiveEventLoop, outputs: &mut [O]) {
        if let Err(error) = self.draw(outputs) {
            self.fail(event_loop, error);
        }
    }

    /// Draws the newest published frame on every output that shows; skips when nothing changed.
    fn draw<O: AsMut<Surface>>(&mut self, outputs: &mut [O]) -> Result<(), String> {
        let fresh = self.shared.take();
        let changed = fresh.is_some() || self.dirty;
        if let Some(frame) = fresh {
            self.stats.updates(frame.updates);
            self.frame = Some(frame);
        }
        let Some(frame) = self.frame.as_ref().filter(|_| changed) else { return Ok(()) };
        let skip_covered = self.throttle.pauses_when_covered();
        let mut presented = false;
        for output in outputs {
            let output = output.as_mut();
            let Some(window) = output.window.as_ref() else { continue };
            let size = window.inner_size();
            if size.width == 0 || size.height == 0 || (output.covered && skip_covered) {
                continue;
            }
            if output.presenter.is_none() {
                let surface = (size.width, size.height);
                let mut pooled = self
                    .pool
                    .attach(window.clone(), self.display.clone(), surface, &self.output)
                    .map_err(|error| error.to_string())?;
                let context = self.pool.context(pooled.context);
                if !pooled.shared {
                    for warning in context.warnings() {
                        openosaka_runtime::warning!("startup", "{warning}");
                    }
                }
                if let Some(warning) = pooled.presenter.take_scale_warning() {
                    openosaka_runtime::warning!("startup", "output {}: {warning}", output.name);
                }
                println!(
                    "renderer {:?} on {} for {}: present effective {:?}, surface {}x{}, fit {:?}, scene {:?}, canvas region {:?}, canvas {}x{}",
                    context.backend(),
                    context.device_name(),
                    output.name,
                    pooled.present_mode,
                    surface.0,
                    surface.1,
                    self.output.fit,
                    scene_layout(self.output.canvas, surface, self.output.fit),
                    canvas_region(self.output.canvas, surface, self.output.fit),
                    self.output.canvas.0,
                    self.output.canvas.1
                );
                println!(
                    "output {}: {} GPU context {}",
                    output.name,
                    if pooled.shared { "shared" } else { "new" },
                    pooled.context
                );
                output.presenter = Some(pooled.presenter);
                output.context = pooled.context;
            }
            let Some(presenter) = output.presenter.as_mut() else { continue };
            if presenter.canvas() != frame.canvas {
                presenter
                    .set_canvas(frame.canvas)
                    .map_err(|error| format!("canvas {}x{}: {error}", frame.canvas.0, frame.canvas.1))?;
            }
            let context = self.pool.context_mut(output.context);
            let mut drawn = context
                .draw_shared(presenter, self.assets, &frame.scene, None)
                .map_err(|error| format!("drawing frame: {error}"))?;
            if drawn.skipped_outdated {
                drawn = context
                    .draw_shared(presenter, self.assets, &frame.scene, None)
                    .map_err(|error| format!("drawing frame: {error}"))?;
            }
            for warning in context.take_effect_warnings() {
                openosaka_runtime::warning!("graphics", "{warning}");
            }
            presented |= drawn.presented;
        }
        self.dirty = false;
        if presented {
            self.warm = true;
            self.recovering = false;
            self.pacer.presented(Instant::now());
            self.shared.presented.fetch_add(1, Ordering::Relaxed);
            self.stats.present();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(due_ago: Option<Duration>, stall: bool) {
        let now = Instant::now();
        assert_eq!(stalled(due_ago.map(|ago| now - ago), now), stall, "due {due_ago:?} ago");
    }

    #[test]
    fn a_presenter_stalls_once_its_due_time_is_missed_by_the_grace() {
        check(None, false);
        check(Some(Duration::ZERO), false);
        check(Some(STALL_GRACE - Duration::from_millis(1)), false);
        check(Some(STALL_GRACE), true);
        check(Some(Duration::from_secs(5)), true);
    }

    #[test]
    fn a_due_time_in_the_future_is_not_a_stall() {
        let now = Instant::now();
        assert!(!stalled(Some(now + Duration::from_secs(1)), now));
    }

    #[test]
    fn missing_outputs_suspend_builds_and_return_rearms_presentation() {
        let mut unavailable = false;
        assert_eq!(output_hint(true, &mut unavailable), None);
        assert_eq!(output_hint(false, &mut unavailable), Some(u64::MAX));
        assert_eq!(output_hint(false, &mut unavailable), Some(u64::MAX));
        assert_eq!(output_hint(true, &mut unavailable), Some(0));
        assert_eq!(output_hint(true, &mut unavailable), None);
    }
}
