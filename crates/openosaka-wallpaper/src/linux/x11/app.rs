//! Event loop of the X11 wallpaper frontend: pass thread and one-slot mailbox exactly as `openosaka play`, presentation
//! capped by `wallpaper.fps` on the nominal frame grid of the runtime's `Pacer` with `ControlFlow::WaitUntil` (no busy
//! loop), paused (never the simulation) by idleness, power state and covered monitors.
use std::{
    error::Error,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use openosaka_desktop::tray::{Action, Frontend, Tray};
use openosaka_render::{
    GpuPool, OutputSettings, PresentModeRequest, Presenter, RenderOptions, TextureSampling, canvas_region, scene_layout,
};
use openosaka_runtime::background::Level;
use openosaka_runtime::{
    FinishOnUnwind, Frame, Shared, Wake, WorldInput, end_passes, pacer::Pacer, power::Power, spawn_passes,
};
use openosaka_scene::scene::SceneAssets;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::x11::{EventLoopBuilderExtX11, WindowAttributesExtX11, WindowType},
    window::{Window, WindowId, WindowLevel},
};

use super::{
    idle::Idle,
    outputs::{self, Monitor},
};
use crate::common::{FrameCap, Run, Stats};
use crate::linux::sys;
use crate::pause::{Conditions, PauseReason, Policy};

/// How often power, idleness and the monitor layout are read: the only wake-up while presentation is paused. The X
/// server sends no event for any of them.
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// The title and the `WM_CLASS` of the wallpaper windows, which a window manager rule can match.
const WINDOW_NAME: &str = "openosaka-wallpaper";

/// Everything that wakes the event loop.
enum Event {
    Pass,
    Failed(String),
    Stop { switch: bool },
}

/// Runs the wallpaper until the user quits, switches to the window or a signal arrives.
pub(super) fn wallpaper(run: &Run, input: WorldInput<'_>) -> Result<bool, Box<dyn Error>> {
    let event_loop = EventLoop::<Event>::with_user_event().with_x11().build()?;
    // The proxy is `Send` only; the mutex makes the shared closures `Sync`.
    let proxy = Arc::new(Mutex::new(event_loop.create_proxy()));
    let shared = Shared::new(false);
    shared.set_speed_milli(run.settings.speed_milli);
    shared.set_present_interval(run.min_interval());
    let start = Instant::now();
    let (assets, viewport) = (input.assets, input.viewport);
    thread::scope(|scope| -> Result<bool, Box<dyn Error>> {
        let tray_proxy = run.settings.tray.then(|| Arc::clone(&proxy));
        let _unwind = FinishOnUnwind(&shared);
        let notify = move |wake: Wake| {
            let event = match wake {
                Wake::Pass => Event::Pass,
                Wake::PauseApplied { .. } | Wake::CommandApplied { .. } => return true,
                Wake::Failed(error) => Event::Failed(error),
            };
            proxy.lock().is_ok_and(|proxy| proxy.send_event(event).is_ok())
        };
        let pass = spawn_passes(scope, input, &shared, notify, start, None, Level::Background)?;
        let mut app = App::new(run, event_loop.owned_display_handle(), &shared, start, assets, viewport, tray_proxy);
        let result = event_loop.run_app(&mut app);
        let frontend: Result<(), Box<dyn Error>> =
            result.map_err(Into::into).and_then(|()| app.failure.take().map_or(Ok(()), |error| Err(error.into())));
        // Stops the pass thread (it saves on a normal end) and returns its result after the join.
        end_passes(&shared, pass, frontend)?;
        Ok(app.switch_requested)
    })
}

/// One wallpaper window on one monitor. The presenter drops before the window.
struct Output {
    monitor: Monitor,
    presenter: Option<Presenter>,
    /// Index into `App::pool` of the context `presenter` belongs to.
    context: usize,
    window: Option<Arc<Window>>,
    /// Another window hides the whole monitor (the X server reports `VisibilityFullyObscured`).
    covered: bool,
}

struct Pause {
    conditions: Conditions,
    policy: Policy,
    power: Power,
    /// `wallpaper.idle_pause_s` and the X server's idle clock; `None` when idleness never pauses or the server has no clock.
    idle: Option<(Duration, Idle)>,
    /// A pause can begin only after the first frame has been presented.
    warm: bool,
    logged: Option<PauseReason>,
    poll_due: Instant,
}

struct App<'a, 's> {
    outputs: Vec<Output>,
    /// Declared after `outputs`: every presenter drops before the context whose device it uses.
    pool: GpuPool,
    started: bool,
    tray_proxy: Option<Arc<Mutex<EventLoopProxy<Event>>>>,
    switch_available: bool,
    switch_requested: bool,
    settings_path: Option<PathBuf>,
    tray: Option<Tray>,
    display: winit::event_loop::OwnedDisplayHandle,
    assets: &'s SceneAssets,
    shared: &'a Shared<'s>,
    /// The pass clock's origin (`present_due_us` is relative to it).
    start: Instant,
    /// The frame drawn last; redrawn after a resize or a resume until a newer one is published.
    frame: Option<Frame<'s>>,
    output: OutputSettings,
    wanted: Option<String>,
    pacer: Pacer,
    /// The frame cap: `wallpaper.fps`, lowered to `display.battery_fps` while power is saved (`apply_cap`).
    cap: FrameCap,
    redraw_due: Option<Instant>,
    /// A redraw of `frame` is needed even without a new frame (resize, resume).
    dirty: bool,
    pause: Pause,
    stats: Stats,
    failure: Option<String>,
}

impl<'a, 's> App<'a, 's> {
    fn new(
        run: &Run,
        display: winit::event_loop::OwnedDisplayHandle,
        shared: &'a Shared<'s>,
        start: Instant,
        assets: &'s SceneAssets,
        viewport: (u32, u32),
        tray_proxy: Option<Arc<Mutex<EventLoopProxy<Event>>>>,
    ) -> Self {
        let idle_after = (run.settings.wallpaper_idle_pause > 0)
            .then(|| Duration::from_secs(u64::from(run.settings.wallpaper_idle_pause)));
        let idle = idle_after.and_then(|after| match Idle::connect() {
            Ok(idle) => Some((after, idle)),
            Err(error) => {
                eprintln!("warning: wallpaper.idle_pause_s has no effect: {error}");
                None
            }
        });
        Self {
            outputs: Vec::new(),
            started: false,
            tray_proxy,
            switch_available: run.window.is_some(),
            switch_requested: false,
            settings_path: run.settings.source.clone(),
            tray: None,
            display,
            assets,
            output: OutputSettings {
                canvas: viewport,
                fit: run.settings.fit,
                backend: run.settings.backend,
                sampling: TextureSampling {
                    mipmaps: run.settings.mipmaps,
                    compression: run.settings.texture_compression,
                },
                present: PresentModeRequest::Vsync,
                render: RenderOptions {
                    scale_milli: run.settings.render_scale_milli,
                    brightness_percent: run.settings.brightness_percent,
                    ui_brightness_percent: run.settings.ui_brightness_percent,
                    share_scene: run.settings.wallpaper_share_scene,
                },
            },
            shared,
            start,
            frame: None,
            pool: GpuPool::new(),
            wanted: run.settings.wallpaper_output.clone(),
            pacer: Pacer::new(run.min_interval()),
            cap: FrameCap::from_settings(&run.settings),
            redraw_due: None,
            dirty: false,
            pause: Pause {
                conditions: Conditions::default(),
                policy: Policy::from_settings(&run.settings),
                power: run.sysfs_root.clone().map_or_else(Power::system, Power::at),
                idle,
                warm: false,
                logged: None,
                poll_due: Instant::now(),
            },
            stats: Stats::new(),
            failure: None,
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.failure.get_or_insert(message);
        event_loop.exit();
    }

    fn scan(&self, event_loop: &ActiveEventLoop) -> Result<Vec<Monitor>, String> {
        let all = event_loop
            .available_monitors()
            .map(|monitor| Monitor {
                name: monitor.name().unwrap_or_default(),
                position: monitor.position(),
                size: monitor.size(),
            })
            .collect();
        outputs::select(all, self.wanted.as_deref())
    }

    fn set_outputs(&mut self, monitors: Vec<Monitor>) {
        self.outputs = monitors
            .into_iter()
            .map(|monitor| Output { monitor, presenter: None, context: 0, window: None, covered: false })
            .collect();
        self.pause.warm = false;
        self.dirty = true;
    }

    /// Creates the window of every output that has none.
    fn open_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        for output in self.outputs.iter_mut().filter(|output| output.window.is_none()) {
            let monitor = &output.monitor;
            let attributes = Window::default_attributes()
                .with_title(WINDOW_NAME)
                .with_name(WINDOW_NAME, WINDOW_NAME)
                .with_x11_window_type(vec![WindowType::Desktop])
                .with_window_level(WindowLevel::AlwaysOnBottom)
                .with_decorations(false)
                .with_resizable(false)
                .with_active(false)
                .with_position(monitor.position)
                .with_inner_size(monitor.size);
            let window = event_loop.create_window(attributes).map_err(|error| format!("creating window: {error}"))?;
            // The desktop background never takes a click: it reaches whatever is under it (a desktop icon manager).
            if let Err(error) = window.set_cursor_hittest(false) {
                eprintln!("warning: the wallpaper window on {} still receives pointer input: {error}", monitor.name);
            }
            eprintln!(
                "wallpaper window on {} {}x{} at ({}, {})",
                monitor.name, monitor.size.width, monitor.size.height, monitor.position.x, monitor.position.y
            );
            output.window = Some(Arc::new(window));
        }
        self.dirty = true;
        Ok(())
    }

    /// Re-reads the monitors and rebuilds the windows when they changed.
    fn rescan(&mut self, event_loop: &ActiveEventLoop) {
        match self.scan(event_loop) {
            Ok(monitors) if monitors.iter().eq(self.outputs.iter().map(|output| &output.monitor)) => {}
            Ok(monitors) => {
                eprintln!("monitor layout changed: {} output(s)", monitors.len());
                self.release_gpu();
                self.set_outputs(monitors);
            }
            Err(error) if !self.outputs.is_empty() => {
                eprintln!("{error}; waiting for a monitor");
                self.release_gpu();
                self.outputs.clear();
            }
            Err(_) => {}
        }
    }

    /// Drops every presenter and the GPU context, keeping the windows. The window keeps its last frame; the first
    /// present after the pause builds a context and presenters again.
    fn release_gpu(&mut self) {
        for output in &mut self.outputs {
            output.presenter = None;
        }
        self.pool.clear();
    }

    /// Reads what the X server and sysfs report and applies it.
    fn poll_state(&mut self, now: Instant) {
        self.pause.poll_due = now + POLL_INTERVAL;
        if self.pause.policy.on_battery || self.cap.adapts() {
            self.pause.conditions.on_battery = self.pause.power.on_battery();
        }
        if self.pause.policy.power_saver || self.cap.adapts() {
            self.pause.conditions.power_saver = self.pause.power.power_saver();
        }
        if let Some((after, idle)) = &self.pause.idle {
            match idle.since_input() {
                Ok(since) => self.pause.conditions.idle = since >= *after,
                Err(error) => {
                    eprintln!("warning: wallpaper.idle_pause_s stops having effect: {error}");
                    self.pause.conditions.idle = false;
                    self.pause.idle = None;
                }
            }
        }
    }

    /// Whether another window hides every monitor the wallpaper covers.
    fn all_covered(&self) -> bool {
        !self.outputs.is_empty() && self.outputs.iter().all(|output| output.covered)
    }

    /// Why presentation is paused. Nothing pauses before the first frame is on screen.
    fn paused(&self) -> Option<PauseReason> {
        let conditions = Conditions { fullscreen: self.all_covered(), ..self.pause.conditions };
        self.pause.policy.reason(&conditions).filter(|_| self.pause.warm)
    }

    /// Applies a change of the pause: logs it, tells the pass thread, and drops the GPU when the reason asks for it (not
    /// on a software adapter).
    fn apply_pause(&mut self) {
        let reason = self.paused();
        if reason == self.pause.logged {
            return;
        }
        match reason {
            Some(reason) => {
                if reason.releases_gpu(self.pool.has_software_adapter()) {
                    self.release_gpu();
                }
                eprintln!("presentation paused: {reason} (simulation keeps running)");
                self.shared.set_present_due_us(u64::MAX);
            }
            None => {
                eprintln!("presentation resumed");
                self.shared.set_present_due_us(0);
                self.dirty = true;
            }
        }
        self.pause.logged = reason;
    }

    /// Applies the frame cap the power state asks for: `wallpaper.fps` on mains, lowered to `display.battery_fps` on
    /// battery or in the power-saving mode (a wallpaper whose pause for the condition is on is paused then). The pass
    /// thread learns the new cap; lifting it asks for a frame at every pass again.
    fn apply_cap(&mut self) {
        let interval = self.cap.interval(self.pause.conditions.saving_power());
        if interval == self.pacer.interval() {
            return;
        }
        self.pacer.set_interval(interval);
        self.shared.set_present_interval(interval);
        if interval.is_none() && self.paused().is_none() {
            self.shared.set_present_due_us(0);
        }
        match interval {
            Some(interval) => eprintln!("frame cap: {:.0} fps", 1.0 / interval.as_secs_f64()),
            None => eprintln!("frame cap: the display rate"),
        }
    }

    /// Requests a present of the newest frame, at most one per grid step of the `wallpaper.fps` cap.
    fn request_present(&mut self, event_loop: &ActiveEventLoop) {
        if self.paused().is_some() || self.redraw_due.is_some() {
            return;
        }
        match self.pacer.wait_until(Instant::now()) {
            None => self.present(event_loop),
            Some(at) => self.redraw_due = Some(at),
        }
    }

    fn present(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.draw() {
            self.fail(event_loop, error);
        }
    }

    /// Draws the newest published frame on every output that shows; skips when nothing changed.
    fn draw(&mut self) -> Result<(), String> {
        let fresh = self.shared.take();
        let changed = fresh.is_some() || self.dirty;
        if let Some(frame) = fresh {
            self.stats.updates(frame.updates);
            self.frame = Some(frame);
        }
        let Some(frame) = self.frame.as_ref().filter(|_| changed) else { return Ok(()) };
        let skip_covered = self.pause.policy.fullscreen;
        let mut presented = false;
        for output in &mut self.outputs {
            let Some(window) = output.window.clone() else { continue };
            let size = window.inner_size();
            if size.width == 0 || size.height == 0 || (output.covered && skip_covered) {
                continue;
            }
            if output.presenter.is_none() {
                let surface = (size.width, size.height);
                let pooled = self
                    .pool
                    .attach(window, self.display.clone(), surface, &self.output)
                    .map_err(|error| error.to_string())?;
                let context = self.pool.context(pooled.context);
                println!(
                    "renderer {:?} on {} for {}: present effective {:?}, surface {}x{}, fit {:?}, scene {:?}, canvas region {:?}, canvas {}x{}",
                    context.backend(),
                    context.device_name(),
                    output.monitor.name,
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
                    output.monitor.name,
                    if pooled.shared { "shared" } else { "new" },
                    pooled.context
                );
                output.presenter = Some(pooled.presenter);
                output.context = pooled.context;
            }
            let Some(presenter) = output.presenter.as_mut() else { continue };
            let context = self.pool.context_mut(output.context);
            let mut drawn = context
                .draw_shared(presenter, self.assets, &frame.scene, None)
                .map_err(|error| format!("drawing frame: {error}"))?;
            if drawn.skipped_outdated {
                drawn = context
                    .draw_shared(presenter, self.assets, &frame.scene, None)
                    .map_err(|error| format!("drawing frame: {error}"))?;
            }
            if drawn.submitted && !drawn.presented && !(drawn.skipped_occluded || drawn.skipped_timeout) {
                return Err("renderer submitted a frame that was not presented".into());
            }
            presented |= drawn.presented;
        }
        self.dirty = false;
        if presented {
            self.pause.warm = true;
            self.pacer.presented(Instant::now());
            self.shared.presented.fetch_add(1, Ordering::Relaxed);
            self.stats.present();
        }
        Ok(())
    }
}

impl ApplicationHandler<Event> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        let opened = self.scan(event_loop).map(|monitors| self.set_outputs(monitors));
        if let Err(error) = opened.and_then(|()| self.open_windows(event_loop)) {
            return self.fail(event_loop, error);
        }
        self.started = true;
        if let Some(proxy) = self.tray_proxy.take() {
            self.tray = Tray::start(
                true,
                Frontend::Wallpaper,
                self.settings_path.take(),
                self.switch_available,
                move |action| {
                    let switch = match action {
                        Action::Quit => false,
                        Action::Switch => true,
                        Action::Show => return,
                    };
                    if let Ok(proxy) = proxy.lock() {
                        let _ = proxy.send_event(Event::Stop { switch });
                    }
                },
            );
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // A SIGINT or SIGTERM only sets a flag: the loop sees it at the latest after one poll period.
        if sys::stopped() {
            return event_loop.exit();
        }
        let now = Instant::now();
        if now >= self.pause.poll_due {
            self.poll_state(now);
            self.rescan(event_loop);
        }
        if let Err(error) = self.open_windows(event_loop) {
            return self.fail(event_loop, error);
        }
        self.apply_pause();
        self.apply_cap();
        if self.redraw_due.is_some_and(|at| at <= now) {
            self.redraw_due = None;
            if self.paused().is_none() {
                self.present(event_loop);
            }
        } else if self.dirty && self.redraw_due.is_none() && self.paused().is_none() {
            self.request_present(event_loop);
        }
        if let Some(line) = self.stats.line(now) {
            println!("{line}");
        }
        // Tell the pass thread when the next frame is due so it builds one only for the pass that ends there.
        if let Some(due) = self.pacer.due().filter(|due| *due > now)
            && self.paused().is_none()
        {
            let micros = due.saturating_duration_since(self.start).as_micros();
            self.shared.set_present_due_us(u64::try_from(micros).unwrap_or(u64::MAX));
        }
        let next = [Some(self.pause.poll_due), self.redraw_due].into_iter().flatten().min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Pass => self.request_present(event_loop),
            Event::Failed(error) => self.fail(event_loop, error),
            Event::Stop { switch } => {
                self.switch_requested = switch;
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        let Some(output) =
            self.outputs.iter_mut().find(|output| output.window.as_ref().is_some_and(|w| w.id() == window_id))
        else {
            return;
        };
        match event {
            WindowEvent::Resized(size) if size.width != 0 && size.height != 0 => {
                if let Some(Err(error)) =
                    output.presenter.as_mut().map(|presenter| presenter.resize(size.width, size.height))
                {
                    eprintln!("resizing renderer: {error}");
                }
                self.dirty = true;
            }
            WindowEvent::Occluded(covered) => {
                output.covered = covered;
                self.dirty |= !covered;
            }
            WindowEvent::ScaleFactorChanged { mut inner_size_writer, .. } => {
                // The window covers its monitor in physical pixels, whatever the scale factor.
                let PhysicalSize { width, height } = output.monitor.size;
                let _ = inner_size_writer.request_inner_size(PhysicalSize::new(width, height));
            }
            _ => {}
        }
    }
}
