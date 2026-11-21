//! Event loop of the Windows wallpaper frontend: pass thread + one-slot mailbox exactly as
//! `openosaka play`, presentation capped by `wallpaper.fps` on the nominal frame grid of the runtime's `Pacer` (the
//! Linux frontend's and the window's pacing) with `ControlFlow::WaitUntil` (no busy loop), paused (never the simulation) by
//! shell/session/power state. NOT native-verified.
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
    CameraPointer, FinishOnUnwind, Frame, Shared, Wake, WorldInput, end_passes, pacer::Pacer, spawn_passes,
};
use openosaka_scene::scene::SceneAssets;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::windows::WindowAttributesExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};

use super::{
    ffi,
    logic::{
        Hwnd, Layout, Monitor, Notice, POLL_INTERVAL, PauseInputs, Rect, choose_layout, retry_delay, select_monitors,
    },
};
use crate::common::{FrameCap, Run, Stats};
use crate::pause::{PauseReason, Policy};

/// Placement corrections per output before the window is left where the shell put it.
const MAX_PLACEMENT_CORRECTIONS: u8 = 4;

/// Everything that wakes the event loop.
enum Event {
    Pass,
    Failed(String),
    Notice(Notice),
    Stop { switch: bool },
}

pub(crate) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    crate::common::check_mode(&run.settings)?;
    let pointer = CameraPointer::default();
    run.with_world(&pointer, |input| wallpaper(run, input))
}

fn wallpaper(run: &Run, input: WorldInput<'_>) -> Result<bool, Box<dyn Error>> {
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    // The proxy is `Send` only; the mutex makes the shared closures `Sync`.
    let proxy = Arc::new(Mutex::new(event_loop.create_proxy()));
    let notice_proxy = proxy.clone();
    let _helper = ffi::Helper::create(move |notice| {
        if let Ok(proxy) = notice_proxy.lock() {
            let _ = proxy.send_event(Event::Notice(notice));
        }
    })?;
    let shared = Shared::new(false);
    shared.set_speed_milli(run.settings.speed_milli);
    shared.set_present_interval(run.min_interval());
    let start = Instant::now();
    let (assets, viewport) = (input.assets, input.viewport);
    thread::scope(|scope| -> Result<bool, Box<dyn Error>> {
        let tray_proxy = run.settings.tray.then(|| Arc::clone(&proxy));
        let _unwind = FinishOnUnwind(&shared);
        let pass_shared = &shared;
        let notify = move |wake: Wake| {
            let event = match wake {
                Wake::Pass => Event::Pass,
                Wake::PauseApplied { .. } | Wake::CommandApplied { .. } => return true,
                Wake::Failed(error) => Event::Failed(error),
            };
            proxy.lock().is_ok_and(|proxy| proxy.send_event(event).is_ok())
        };
        let pass = spawn_passes(scope, input, pass_shared, notify, start, None, Level::Background)?;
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
    /// Index into `App::contexts` of the context `presenter` belongs to.
    context: usize,
    window: Option<Arc<Window>>,
    hwnd: Hwnd,
    /// Consecutive corrective placements; reset once the rectangle matches.
    replaced: u8,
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
    /// The frame drawn last; redrawn after resize/resume until a newer one is published.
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
    desktop: Desktop,
    stats: Stats,
    failure: Option<String>,
}

struct Pause {
    inputs: PauseInputs,
    policy: Policy,
    idle_after: Option<Duration>,
    /// A pause can begin only after the first frame has been presented.
    warm: bool,
    logged: Option<PauseReason>,
    poll_due: Instant,
}

struct Desktop {
    layout: Option<Layout>,
    layout_logged: Option<Layout>,
    /// Next attach attempt and the number of failures so far.
    attach_retry: Option<(Instant, u32)>,
    placement_dirty: bool,
    rescan: bool,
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
                inputs: PauseInputs::default(),
                policy: Policy::from_settings(&run.settings),
                idle_after: (run.settings.wallpaper_idle_pause > 0)
                    .then(|| Duration::from_secs(u64::from(run.settings.wallpaper_idle_pause))),
                warm: false,
                logged: None,
                poll_due: Instant::now(),
            },
            desktop: Desktop {
                layout: None,
                layout_logged: None,
                attach_retry: None,
                placement_dirty: false,
                rescan: false,
            },
            stats: Stats::new(),
            failure: None,
        }
    }
}

impl App<'_, '_> {
    fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.failure.get_or_insert(message);
        event_loop.exit();
    }

    fn scan(&self, event_loop: &ActiveEventLoop) -> Result<Vec<Monitor>, String> {
        let all = event_loop.available_monitors().map(|monitor| {
            let (position, size) = (monitor.position(), monitor.size());
            Monitor {
                name: monitor.name().unwrap_or_default(),
                rect: Rect::at(position.x, position.y, size.width, size.height),
            }
        });
        select_monitors(all.collect(), self.wanted.as_deref())
    }

    fn set_outputs(&mut self, monitors: Vec<Monitor>) {
        self.outputs = monitors
            .into_iter()
            .map(|monitor| Output { monitor, presenter: None, context: 0, window: None, hwnd: 0, replaced: 0 })
            .collect();
        self.pause.warm = false;
        self.dirty = true;
    }

    /// Creates and attaches a window for every output that has none.
    fn attach_missing(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let layout = choose_layout(&ffi::probe(), ffi::windows_build())?;
        if self.desktop.layout_logged != Some(layout) {
            eprintln!("desktop layout: {layout:?} (windows build {})", ffi::windows_build());
            self.desktop.layout_logged = Some(layout);
        }
        self.desktop.layout = Some(layout);
        for output in self.outputs.iter_mut().filter(|output| output.window.is_none()) {
            let rect = output.monitor.rect;
            let attributes = Window::default_attributes()
                .with_title("OpenOsaka wallpaper")
                .with_decorations(false)
                .with_resizable(false)
                .with_active(false)
                .with_visible(false)
                .with_skip_taskbar(true)
                .with_position(PhysicalPosition::new(rect.left, rect.top))
                .with_inner_size(PhysicalSize::new(rect.width(), rect.height()));
            let window = event_loop.create_window(attributes).map_err(|error| format!("creating window: {error}"))?;
            let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|error| error.to_string())?.as_raw()
            else {
                return Err("winit did not return a Win32 window handle".to_owned());
            };
            let hwnd = handle.hwnd.get();
            ffi::attach(hwnd, &layout, rect)?;
            eprintln!(
                "wallpaper window on {} {}x{} at ({}, {})",
                output.monitor.name,
                rect.width(),
                rect.height(),
                rect.left,
                rect.top
            );
            output.hwnd = hwnd;
            output.window = Some(Arc::new(window));
        }
        self.dirty = true;
        Ok(())
    }

    fn ensure_outputs(&mut self, event_loop: &ActiveEventLoop, now: Instant) {
        if !self.started || self.outputs.iter().all(|output| output.window.is_some()) {
            return;
        }
        let tries = match self.desktop.attach_retry {
            Some((due, _)) if now < due => return,
            Some((_, tries)) => tries,
            None => 0,
        };
        match self.attach_missing(event_loop) {
            Ok(()) => self.desktop.attach_retry = None,
            Err(error) => match retry_delay(tries) {
                Some(delay) => {
                    eprintln!("attach failed (attempt {}): {error}; retrying in {delay:?}", tries + 1);
                    self.desktop.attach_retry = Some((now + delay, tries + 1));
                }
                None => self.fail(event_loop, format!("cannot attach to the desktop: {error}")),
            },
        }
    }

    fn drop_windows(&mut self) {
        self.release_gpu();
        for output in &mut self.outputs {
            output.window = None;
        }
        self.pause.warm = false;
    }

    /// Drops every presenter and the GPU context, keeping the windows. The window keeps the last presented frame
    /// (UNKNOWN on a native Windows run); the first present after the pause builds a context and presenters again.
    /// A new shell session gets a fresh device, as each output's renderer did before contexts were shared.
    fn release_gpu(&mut self) {
        for output in &mut self.outputs {
            output.presenter = None;
        }
        self.pool.clear();
    }

    /// Re-applies the monitor rectangle where winit's DPI/size handling or the shell moved a window.
    fn check_placement(&mut self) {
        let Some(layout) = self.desktop.layout else { return };
        for output in self.outputs.iter_mut().filter(|output| output.window.is_some()) {
            if ffi::window_rect(output.hwnd) == Some(output.monitor.rect) {
                output.replaced = 0;
            } else if output.replaced < MAX_PLACEMENT_CORRECTIONS {
                output.replaced += 1;
                if let Err(error) = ffi::place(output.hwnd, &layout, output.monitor.rect, true) {
                    eprintln!("placement failed: {error}");
                }
            } else if output.replaced == MAX_PLACEMENT_CORRECTIONS {
                output.replaced += 1;
                eprintln!(
                    "window on {} keeps drifting from its monitor rectangle; giving up corrections",
                    output.monitor.name
                );
            }
        }
    }

    fn poll_state(&mut self, now: Instant) {
        self.pause.poll_due = now + POLL_INTERVAL;
        self.pause.inputs.shell = ffi::shell_notification_state();
        self.pause.inputs.idle =
            self.pause.idle_after.is_some_and(|after| ffi::last_input_age().is_some_and(|age| age >= after));
        self.desktop.rescan |= self.started && self.outputs.is_empty();
    }

    /// Why presentation is paused. Nothing pauses before the first frame is on screen.
    fn paused(&self) -> Option<PauseReason> {
        self.pause.policy.reason(&self.pause.inputs.conditions()).filter(|_| self.pause.warm)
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

    /// Applies the frame cap the power notices ask for: `wallpaper.fps` on mains, lowered to `display.battery_fps` on
    /// battery or in the power-saving mode (a wallpaper whose pause for the condition is on is paused then). The pass
    /// thread learns the new cap; lifting it asks for a frame at every pass again.
    fn apply_cap(&mut self) {
        let interval = self.cap.interval(self.pause.inputs.conditions().saving_power());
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

    /// Draws the newest published frame on every attached output; skips when nothing changed.
    fn draw(&mut self) -> Result<(), String> {
        let fresh = self.shared.take();
        let changed = fresh.is_some() || self.dirty;
        if let Some(frame) = fresh {
            self.stats.updates(frame.updates);
            self.frame = Some(frame);
        }
        let Some(frame) = self.frame.as_ref().filter(|_| changed) else { return Ok(()) };
        let mut presented = false;
        for output in &mut self.outputs {
            let Some(window) = output.window.clone() else { continue };
            let size = window.inner_size();
            if size.width == 0 || size.height == 0 {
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
        match self.scan(event_loop) {
            Ok(monitors) => {
                self.set_outputs(monitors);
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
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.desktop.rescan {
            self.desktop.rescan = false;
            match self.scan(event_loop) {
                Ok(monitors)
                    if monitors
                        .iter()
                        .map(|m| (&m.name, m.rect))
                        .eq(self.outputs.iter().map(|o| (&o.monitor.name, o.monitor.rect))) =>
                {
                    self.desktop.placement_dirty = true;
                }
                Ok(monitors) => {
                    eprintln!("monitor topology changed: {} output(s)", monitors.len());
                    self.drop_windows();
                    self.set_outputs(monitors);
                }
                Err(error) => {
                    eprintln!("{error}; waiting for the monitor to return");
                    self.drop_windows();
                    self.outputs.clear();
                    // poll_state rescans while no output exists.
                }
            }
        }
        self.ensure_outputs(event_loop, now);
        if std::mem::take(&mut self.desktop.placement_dirty) {
            self.check_placement();
        }
        if now >= self.pause.poll_due {
            self.poll_state(now);
        }
        self.apply_pause();
        self.apply_cap();
        if self.redraw_due.is_some_and(|at| at <= now) {
            self.redraw_due = None;
            if self.paused().is_none() {
                self.present(event_loop);
            }
        } else if self.dirty
            && self.redraw_due.is_none()
            && self.paused().is_none()
            && self.outputs.iter().any(|o| o.window.is_some())
        {
            self.request_present(event_loop);
        }
        if let Some(line) = self.stats.line(now) {
            println!("{line}");
        }
        // Tell the pass thread when the next frame is due so it builds one only for the pass that ends there.
        if let Some(due) = self.pacer.due().filter(|due| *due > now)
            && self.paused().is_none()
        {
            self.shared.set_present_due_us(due.saturating_duration_since(self.start).as_micros() as u64);
        }
        let next = [Some(self.pause.poll_due), self.redraw_due, self.desktop.attach_retry.map(|(at, _)| at)]
            .into_iter()
            .flatten()
            .min();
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
            Event::Notice(notice) => {
                if self.pause.inputs.apply(notice) {
                    self.pause.poll_due = Instant::now();
                    return;
                }
                match notice {
                    Notice::ExplorerRestarted => {
                        eprintln!("TaskbarCreated: Explorer restarted, re-attaching");
                        self.drop_windows();
                        self.desktop.attach_retry = None;
                    }
                    Notice::DisplayChange => self.desktop.rescan = true,
                    _ => {}
                }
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
            WindowEvent::Resized(size) => {
                if size.width != 0 && size.height != 0 {
                    if let Some(Err(error)) =
                        output.presenter.as_mut().map(|presenter| presenter.resize(size.width, size.height))
                    {
                        eprintln!("resizing renderer: {error}");
                    }
                    self.dirty = true;
                }
                self.desktop.placement_dirty = true;
            }
            WindowEvent::Moved(_) => self.desktop.placement_dirty = true,
            WindowEvent::ScaleFactorChanged { mut inner_size_writer, .. } => {
                // Keep the monitor rectangle instead of winit's DPI-suggested size.
                let rect = output.monitor.rect;
                let _ = inner_size_writer.request_inner_size(PhysicalSize::new(rect.width(), rect.height()));
                self.desktop.placement_dirty = true;
            }
            WindowEvent::Destroyed => {
                // The parent (Explorer) went away and took the child with it; recreate on retry/TaskbarCreated.
                output.presenter = None;
                output.window = None;
                self.pause.warm = false;
                self.desktop.attach_retry.get_or_insert((Instant::now() + Duration::from_millis(500), 0));
            }
            _ => {}
        }
    }
}
