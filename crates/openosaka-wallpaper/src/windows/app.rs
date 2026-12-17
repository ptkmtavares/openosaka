//! Event loop of the Windows wallpaper frontend: one borderless window per monitor, attached to the shell's wallpaper
//! host. Presentation, the pass thread, the frame cap and the pause are `presentation::Presentation`; this module
//! creates and places the windows, follows the monitors and the Explorer, and turns the shell and power notices into the
//! conditions that pause it. NOT native-verified.
use std::{
    error::Error,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use openosaka_runtime::{CameraPointer, WorldInput};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, DeviceEvents, EventLoop},
    platform::windows::WindowAttributesExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};

use super::{
    ffi,
    logic::{
        Hwnd, Layout, Monitor, Notice, POLL_INTERVAL, PauseInputs, Rect, attach_wake, button_of, choose_layout,
        fullscreen_hides, fullscreen_hides_all, is_fullscreen_state, locate, names_match, retry_delay, select_monitors,
    },
};
use crate::presentation::{Event, Presentation, Surface, host, proxy};
use crate::run::{Run, STATS_PERIOD, UnpluggedNotice, unplugged_outputs};
use openosaka_input::{Mouse, Spot};

/// Placement corrections per output before the window is left where the shell put it.
const MAX_PLACEMENT_CORRECTIONS: u8 = 4;

pub(crate) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    crate::run::check_mode(&run.settings)?;
    let pointer = Arc::new(CameraPointer::default());
    run.with_world(&pointer, |input| wallpaper(run, input, Arc::clone(&pointer)))
}

fn wallpaper(run: &Run, input: WorldInput<'_>, pointer: Arc<CameraPointer>) -> Result<bool, Box<dyn Error>> {
    let event_loop = EventLoop::<Event<Notice>>::with_user_event().build()?;
    let proxy = proxy(&event_loop);
    let notice_proxy = proxy.clone();
    let _helper = ffi::Helper::create(move |notice| {
        if let Ok(proxy) = notice_proxy.lock() {
            let _ = proxy.send_event(Event::Notice(notice));
        }
    })?;
    let canvas = input.viewport;
    let controls = run.settings.wallpaper_controls();
    let mouse = controls.pointer_bound().then(|| {
        let mut mouse = Mouse::new(pointer, run.settings.fit, controls.clone());
        mouse.set_canvas(canvas, run.settings.visual.ui_viewport(canvas));
        println!("{}", crate::run::mouse_banner(&controls));
        mouse
    });
    host(run, input, event_loop, proxy, |presentation, event_loop| {
        let mut app = App::new(run, presentation, mouse);
        event_loop.run_app(&mut app)?;
        Ok(app.presentation.outcome())
    })
}

/// One wallpaper window on one monitor.
struct Output {
    surface: Surface,
    monitor: Monitor,
    hwnd: Hwnd,
    /// Consecutive corrective placements; reset once the rectangle matches.
    replaced: u8,
}

impl AsMut<Surface> for Output {
    fn as_mut(&mut self) -> &mut Surface {
        &mut self.surface
    }
}

struct App<'a, 's> {
    /// Declared before `presentation`: every presenter drops before the GPU pool whose device it uses.
    outputs: Vec<Output>,
    presentation: Presentation<'a, 's, Notice>,
    started: bool,
    wanted: Option<String>,
    /// The outputs `wanted` lists that are not connected, as last said.
    unplugged: UnpluggedNotice,
    pause: Pause,
    desktop: Desktop,
    windows_build: u32,
    /// The mouse (the camera, zoom and shop bindings); `None` leaves the desktop to the system and winit's device events as they were.
    mouse: Option<Mouse>,
    /// What the loop was last told to listen to (`None`: winit's default of the focused window only), so the call is
    /// made on a change only.
    listening: Option<bool>,
    /// Raw device events delivered since `events_since`: each one wakes the loop, so the rate is the cost of the mouse.
    device_events: u64,
    events_since: Instant,
}

/// What the shell and the power notices say, and when it is next read.
struct Pause {
    inputs: PauseInputs,
    idle_after: Option<Duration>,
    poll_due: Instant,
}

struct Desktop {
    layout: Option<Layout>,
    layout_logged: Option<Layout>,
    /// Next attach attempt and the number of failures so far.
    attach_retry: Option<(Instant, u32)>,
    placement_dirty: bool,
    rescan: bool,
    /// At most one shell probe is running; the flag invalidates results from a previous Explorer.
    probe: Option<(JoinHandle<super::logic::Probe>, bool)>,
}

impl<'a, 's> App<'a, 's> {
    fn new(run: &Run, presentation: Presentation<'a, 's, Notice>, mouse: Option<Mouse>) -> Self {
        Self {
            outputs: Vec::new(),
            presentation,
            mouse,
            listening: None,
            device_events: 0,
            events_since: Instant::now(),
            started: false,
            windows_build: ffi::windows_build(),
            wanted: run.settings.wallpaper.output.clone(),
            unplugged: UnpluggedNotice::default(),
            pause: Pause {
                inputs: PauseInputs::default(),
                idle_after: (run.settings.wallpaper.idle_pause_s > 0)
                    .then(|| Duration::from_secs(u64::from(run.settings.wallpaper.idle_pause_s))),
                poll_due: Instant::now(),
            },
            desktop: Desktop {
                layout: None,
                layout_logged: None,
                attach_retry: None,
                placement_dirty: false,
                rescan: false,
                probe: None,
            },
        }
    }

    fn scan(&mut self, event_loop: &ActiveEventLoop) -> Result<Vec<Monitor>, String> {
        let all = event_loop.available_monitors().map(|monitor| {
            let (position, size) = (monitor.position(), monitor.size());
            Monitor {
                name: monitor.name().unwrap_or_default(),
                rect: Rect::at(position.x, position.y, size.width, size.height),
            }
        });
        let all: Vec<Monitor> = all.collect();
        let selected = select_monitors(all.clone(), self.wanted.as_deref())?;
        let names: Vec<&str> = all.iter().map(|monitor| monitor.name.as_str()).collect();
        let missing = unplugged_outputs(self.wanted.as_deref(), &names, names_match);
        if let Some(line) = self.unplugged.update(missing) {
            openosaka_runtime::warning!("startup", "{line}");
        }
        Ok(selected)
    }

    fn set_outputs(&mut self, monitors: Vec<Monitor>) {
        self.outputs = monitors
            .into_iter()
            .map(|monitor| Output { surface: Surface::new(monitor.name.clone()), monitor, hwnd: 0, replaced: 0 })
            .collect();
        if let Some(mouse) = self.mouse.as_mut() {
            mouse.lost();
        }
        self.presentation.outputs_rebuilt();
    }

    /// Creates and attaches a window for every output that has none.
    fn attach_missing(&mut self, event_loop: &ActiveEventLoop, probe: &super::logic::Probe) -> Result<(), String> {
        let layout = choose_layout(probe, self.windows_build)?;
        if self.desktop.layout_logged != Some(layout) {
            eprintln!("desktop layout: {layout:?} (windows build {})", self.windows_build);
            self.desktop.layout_logged = Some(layout);
        }
        self.desktop.layout = Some(layout);
        for output in self.outputs.iter_mut().filter(|output| output.surface.window.is_none()) {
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
            output.surface.window = Some(Arc::new(window));
        }
        self.presentation.want_redraw();
        Ok(())
    }

    fn ensure_outputs(&mut self, event_loop: &ActiveEventLoop, now: Instant) {
        if !self.started || self.outputs.iter().all(|output| output.surface.window.is_some()) {
            return;
        }
        let tries = match self.desktop.attach_retry {
            Some((due, _)) if now < due => return,
            Some((_, tries)) => tries,
            None => 0,
        };
        if self.desktop.probe.as_ref().is_some_and(|(thread, _)| !thread.is_finished()) {
            return;
        }
        let probe = if let Some((thread, valid)) = self.desktop.probe.take() {
            let result = thread.join();
            if !valid {
                self.desktop.attach_retry = Some((Instant::now(), tries));
                return;
            }
            match result {
                Ok(probe) => probe,
                Err(_) => {
                    self.presentation.fail(event_loop, "desktop probe thread panicked".to_owned());
                    return;
                }
            }
        } else {
            match thread::Builder::new().name("desktop-probe".to_owned()).spawn(ffi::probe) {
                Ok(thread) => self.desktop.probe = Some((thread, true)),
                Err(error) => self.presentation.fail(event_loop, format!("cannot start desktop probe: {error}")),
            }
            return;
        };
        match self.attach_missing(event_loop, &probe) {
            Ok(()) => self.desktop.attach_retry = None,
            Err(error) => match retry_delay(tries) {
                Some(delay) => {
                    openosaka_runtime::warning!(
                        "startup",
                        "attach failed (attempt {}): {error}; retrying in {delay:?}",
                        tries + 1
                    );
                    self.desktop.attach_retry = Some((Instant::now() + delay, tries + 1));
                }
                None => self.presentation.fail(event_loop, format!("cannot attach to the desktop: {error}")),
            },
        }
    }

    fn drop_windows(&mut self) {
        self.presentation.release_gpu(&mut self.outputs);
        if let Some(mouse) = self.mouse.as_mut() {
            mouse.lost();
        }
        for output in &mut self.outputs {
            output.surface.window = None;
        }
        self.presentation.cool();
    }

    /// Re-applies the monitor rectangle where winit's DPI/size handling or the shell moved a window.
    fn check_placement(&mut self) {
        let Some(layout) = self.desktop.layout else { return };
        for output in self.outputs.iter_mut().filter(|output| output.surface.window.is_some()) {
            if ffi::window_rect(output.hwnd) == Some(output.monitor.rect) {
                output.replaced = 0;
            } else if output.replaced < MAX_PLACEMENT_CORRECTIONS {
                output.replaced += 1;
                if let Err(error) = ffi::place(output.hwnd, &layout, output.monitor.rect, true) {
                    openosaka_runtime::warning!("startup", "placement failed: {error}");
                }
            } else if output.replaced == MAX_PLACEMENT_CORRECTIONS {
                output.replaced += 1;
                openosaka_runtime::warning!(
                    "startup",
                    "window on {} keeps drifting from its monitor rectangle; giving up corrections",
                    output.monitor.name
                );
            }
        }
    }

    fn poll_state(&mut self, now: Instant) {
        self.pause.poll_due = now + POLL_INTERVAL;
        let shell = ffi::shell_notification_state();
        self.pause.inputs.shell = shell;
        let foreground = is_fullscreen_state(shell).then(ffi::foreground_rect).flatten();
        // Each monitor the application hides is left undrawn; one that shows again is drawn again at once.
        for output in &mut self.outputs {
            let covered = fullscreen_hides(foreground, output.monitor.rect);
            if output.surface.covered && !covered {
                self.presentation.want_redraw();
            }
            output.surface.covered = covered;
        }
        self.pause.inputs.fullscreen =
            fullscreen_hides_all(foreground, self.outputs.iter().map(|output| output.monitor.rect));
        self.pause.inputs.idle =
            self.pause.idle_after.is_some_and(|after| ffi::last_input_age().is_some_and(|age| age >= after));
        self.desktop.rescan |= self.started && self.outputs.is_empty();
        self.sync_conditions();
    }

    /// Hands what the shell and the power notices say to the pause and the frame cap.
    fn sync_conditions(&mut self) {
        self.presentation.throttle.conditions = self.pause.inputs.conditions();
    }

    /// Follows the pause: an unpaused wallpaper takes the mouse and listens to raw input system-wide; a paused one
    /// listens to nothing, so it wakes for no mouse event. Says how many events came in, every `STATS_PERIOD`.
    fn sync_mouse(&mut self, event_loop: &ActiveEventLoop) {
        let Some(mouse) = self.mouse.as_mut() else { return };
        let listen = !self.presentation.is_paused();
        mouse.set_active(listen);
        if self.listening != Some(listen) {
            self.listening = Some(listen);
            self.device_events = 0;
            self.events_since = Instant::now();
            event_loop.listen_device_events(if listen { DeviceEvents::Always } else { DeviceEvents::Never });
        } else if listen && self.events_since.elapsed() >= STATS_PERIOD {
            let seconds = self.events_since.elapsed().as_secs_f64();
            println!("wallpaper mouse: {:.0} device events/s", self.device_events as f64 / seconds);
            self.device_events = 0;
            self.events_since = Instant::now();
        }
    }

    /// The cursor over one of the outputs, with the screen point it is at.
    fn cursor_spot(&self) -> Option<(Spot, (i32, i32))> {
        let point = ffi::cursor_position()?;
        let (index, position) = locate(self.outputs.iter().map(|output| output.monitor.rect), point)?;
        let output = &self.outputs[index];
        output.surface.window.as_ref()?;
        let surface = (output.monitor.rect.width(), output.monitor.rect.height());
        Some((Spot { output: index, surface, position }, point))
    }

    /// The cursor, when it is over the visible desktop of one of the outputs: no application, taskbar or menu on top.
    fn desktop_spot(&self) -> Option<Spot> {
        let (spot, point) = self.cursor_spot()?;
        ffi::root_is_desktop_at(point).then_some(spot)
    }
}

impl ApplicationHandler<Event<Notice>> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        match self.scan(event_loop) {
            Ok(monitors) => {
                self.set_outputs(monitors);
                self.started = true;
                self.presentation.start_tray();
            }
            Err(error) => self.presentation.fail(event_loop, error),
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
                    openosaka_runtime::warning!("startup", "{error}; waiting for the monitor to return");
                    self.drop_windows();
                    self.outputs.clear();
                    // poll_state rescans while no output exists.
                }
            }
        }
        if self.outputs.is_empty()
            && self.desktop.probe.as_ref().is_some_and(|(thread, _)| thread.is_finished())
            && let Some((thread, _)) = self.desktop.probe.take()
        {
            let _ = thread.join();
        }
        self.ensure_outputs(event_loop, now);
        let now = Instant::now();
        if std::mem::take(&mut self.desktop.placement_dirty) {
            self.check_placement();
        }
        if now >= self.pause.poll_due {
            self.poll_state(now);
        }
        let attach_due = attach_wake(self.desktop.attach_retry.map(|(at, _)| at), self.desktop.probe.is_some(), now);
        let wake_at = [Some(self.pause.poll_due), attach_due];
        self.presentation.cycle(event_loop, now, &mut self.outputs, wake_at);
        self.sync_mouse(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event<Notice>) {
        let Some(notice) = self.presentation.handle(event_loop, event, &mut self.outputs, self.mouse.as_mut()) else {
            return;
        };
        if self.pause.inputs.apply(notice) {
            self.pause.poll_due = Instant::now();
            self.sync_conditions();
            return;
        }
        match notice {
            Notice::ExplorerRestarted => {
                eprintln!("TaskbarCreated: Explorer restarted, re-attaching");
                self.drop_windows();
                self.desktop.attach_retry = None;
                if let Some((_, valid)) = &mut self.desktop.probe {
                    *valid = false;
                }
            }
            Notice::DisplayChange => self.desktop.rescan = true,
            _ => {}
        }
    }

    /// Raw mouse input, while `sync_mouse` listens to it: the desktop gets no mouse message of its own for a wallpaper
    /// behind the icons. Only state is written, never a message into a window, so nothing here can hold the mouse
    /// capture of the desktop.
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        if self.mouse.is_none() {
            return;
        }
        self.device_events += 1;
        match event {
            // The drag follows the cursor, not the event's delta: a device that reports absolute positions (remote
            // desktop, tablet) delivers its coordinates as that delta.
            DeviceEvent::MouseMotion { .. } => {
                if self.mouse.as_ref().is_some_and(Mouse::tracking)
                    && let Some((spot, _)) = self.cursor_spot()
                    && let Some(mouse) = self.mouse.as_mut()
                {
                    mouse.at(spot);
                }
            }
            DeviceEvent::Button { button, state } => {
                let Some(button) = button_of(button, ffi::buttons_swapped()) else { return };
                match state {
                    ElementState::Pressed => {
                        if let Some(spot) = self.desktop_spot()
                            && let Some(mouse) = self.mouse.as_mut()
                        {
                            mouse.press(button, spot);
                        }
                    }
                    // The release of a taken press counts wherever the cursor is by now.
                    ElementState::Released => {
                        let spot = self.desktop_spot();
                        if let Some(mouse) = self.mouse.as_mut() {
                            if let Some(spot) = spot {
                                mouse.at(spot);
                                mouse.release(button);
                            } else {
                                mouse.release_outside(button);
                            }
                        }
                    }
                }
            }
            DeviceEvent::MouseWheel { delta: MouseScrollDelta::LineDelta(_, notches) } => {
                if self.desktop_spot().is_some()
                    && let Some(mouse) = self.mouse.as_mut()
                {
                    mouse.wheel(f64::from(notches));
                }
            }
            _ => {}
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        let Some(output) =
            self.outputs.iter_mut().find(|output| output.surface.window.as_ref().is_some_and(|w| w.id() == window_id))
        else {
            return;
        };
        match event {
            WindowEvent::Resized(size) => {
                self.presentation.resized(&mut output.surface, size);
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
                output.surface.presenter = None;
                output.surface.window = None;
                self.presentation.cool();
                if let Some(mouse) = self.mouse.as_mut() {
                    mouse.lost();
                }
                self.desktop.attach_retry.get_or_insert((Instant::now() + Duration::from_millis(500), 0));
            }
            _ => {}
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some((thread, _)) = self.probe.take() {
            let _ = thread.join();
        }
    }
}
