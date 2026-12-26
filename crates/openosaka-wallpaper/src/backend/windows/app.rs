//! The Windows side of the shared winit loop: one borderless window per monitor, attached to the shell's wallpaper
//! host. It creates and places the windows, follows the monitors and Explorer, and turns the shell and power notices
//! into the conditions that pause the wallpaper. NOT native-verified.
use std::{
    error::Error,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use openosaka_input::{Mouse, Spot};
use openosaka_runtime::CameraPointer;
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, ElementState, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, DeviceEvents, EventLoop, OwnedDisplayHandle},
    platform::windows::WindowAttributesExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use super::{
    ffi, gpu_check,
    logic::{
        Hwnd, Layout, Monitor, Notice, POLL_INTERVAL, PauseInputs, Probe, Rect, WINDOW_POLL_INTERVAL, attach_wake,
        button_of, choose_layout, fullscreen_hides, is_fullscreen_state, locate, names_match, retry_delay, windows_on,
    },
};
use crate::backend::winit_loop::{self, Proxy, UserEvent, WindowOutput, WindowPresentation, WindowSystem};
use crate::cli::Run;
use crate::presentation::{Observers, mouse, mouse_banner, pause::Windows, selection::Selection};

/// Placement corrections per output before the window is left where the shell put it.
const MAX_PLACEMENT_CORRECTIONS: u8 = 4;

/// How often the raw mouse events delivered are counted and reported.
const DEVICE_EVENT_PERIOD: Duration = Duration::from_secs(10);

pub(crate) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    let gpu = gpu_check::find(run)?;
    let pointer = Arc::new(CameraPointer::default());
    run.with_world(&pointer, |input| {
        let event_loop = EventLoop::<UserEvent<Notice>>::with_user_event().build()?;
        let proxy = Proxy::new(&event_loop);
        let notices = proxy.clone();
        let _helper = ffi::Helper::create(move |notice| {
            notices.notice(notice);
        })?;
        let mouse = mouse(run, Arc::clone(&pointer));
        if mouse.is_some() {
            println!("{}", mouse_banner(&run.settings.wallpaper_controls()));
        }
        // The power state arrives as notices, so nothing is polled.
        let observers = Observers { mouse, power: None, gpu: Some(gpu.clone()) };
        winit_loop::run(run, input, event_loop, &proxy, observers, |display| Win32::new(run, display))
    })
}

/// Creates a window over `rect` and attaches it to the shell's wallpaper host; `show` also maps it.
pub(super) fn open_window(
    event_loop: &ActiveEventLoop,
    layout: &Layout,
    rect: Rect,
    show: bool,
) -> Result<(Window, Hwnd), String> {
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
    let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|error| error.to_string())?.as_raw() else {
        return Err("winit did not return a Win32 window handle".to_owned());
    };
    let hwnd = handle.hwnd.get();
    ffi::attach(hwnd, layout, rect, show)?;
    Ok((window, hwnd))
}

/// What an output's window needs to stay on its monitor.
struct Placement {
    monitor: Monitor,
    hwnd: Hwnd,
    /// Consecutive corrective placements; reset once the rectangle matches.
    replaced: u8,
}

type Presentation<'a, 's> = WindowPresentation<'a, 's, Placement>;

struct Win32 {
    display: OwnedDisplayHandle,
    selection: Selection,
    /// The monitors the outputs were made for.
    monitors: Vec<Monitor>,
    /// What the shell and the power notices say.
    inputs: PauseInputs,
    idle_after: Option<Duration>,
    poll_due: Instant,
    /// The maximized windows of the last poll, kept to read without allocating.
    maximized: Vec<Rect>,
    layout: Option<Layout>,
    layout_logged: Option<Layout>,
    /// Next attach attempt and the number of failures so far.
    attach_retry: Option<(Instant, u32)>,
    placement_dirty: bool,
    rescan: bool,
    /// At most one shell probe is running; the flag invalidates results from a previous Explorer.
    probe: Option<(JoinHandle<Probe>, bool)>,
    windows_build: u32,
    /// What the loop was last told to listen to (`None`: winit's default of the focused window only), so the call is
    /// made on a change only.
    listening: Option<bool>,
    /// Raw device events delivered since `events_since`: each one wakes the loop, so the rate is the cost of the mouse.
    device_events: u64,
    events_since: Instant,
}

impl Win32 {
    fn new(run: &Run, display: OwnedDisplayHandle) -> Self {
        Self {
            display,
            selection: Selection::new(run.settings.wallpaper.output.as_deref(), names_match),
            monitors: Vec::new(),
            inputs: PauseInputs::default(),
            idle_after: (run.settings.wallpaper.idle_pause_s > 0)
                .then(|| Duration::from_secs(u64::from(run.settings.wallpaper.idle_pause_s))),
            poll_due: Instant::now(),
            maximized: Vec::new(),
            layout: None,
            layout_logged: None,
            attach_retry: None,
            placement_dirty: false,
            rescan: false,
            probe: None,
            windows_build: ffi::windows_build(),
            listening: None,
            device_events: 0,
            events_since: Instant::now(),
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
        self.selection.choose(all.collect(), |monitor| &monitor.name)
    }

    /// Adds an output for every monitor in `monitors`; the windows follow once the shell is probed.
    fn add(&mut self, presentation: &mut Presentation<'_, '_>, monitors: Vec<Monitor>) {
        for monitor in &monitors {
            let placement = Placement { monitor: monitor.clone(), hwnd: 0, replaced: 0 };
            presentation.add(monitor.name.clone(), WindowOutput::new(self.display.clone(), placement));
        }
        self.monitors = monitors;
    }

    /// Creates and attaches a window for every output that has none.
    fn attach_missing(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut Presentation<'_, '_>,
        probe: &Probe,
    ) -> Result<(), String> {
        let layout = choose_layout(probe, self.windows_build)?;
        if self.layout_logged != Some(layout) {
            eprintln!("desktop layout: {layout:?} (windows build {})", self.windows_build);
            self.layout_logged = Some(layout);
        }
        self.layout = Some(layout);
        for screen in presentation.screens().iter_mut().filter(|screen| screen.native.window.is_none()) {
            let monitor = &screen.native.data.monitor;
            let rect = monitor.rect;
            let (window, hwnd) = open_window(event_loop, &layout, rect, true)?;
            eprintln!(
                "wallpaper window on {} {}x{} at ({}, {})",
                monitor.name,
                rect.width(),
                rect.height(),
                rect.left,
                rect.top
            );
            screen.native.data.hwnd = hwnd;
            screen.native.open(window);
        }
        Ok(())
    }

    /// Probes the shell on its own thread and attaches the missing windows once it answered.
    fn ensure_windows(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut Presentation<'_, '_>,
        now: Instant,
    ) -> Result<(), String> {
        if presentation.screens().iter().all(|screen| screen.native.window.is_some()) {
            return Ok(());
        }
        let tries = match self.attach_retry {
            Some((due, _)) if now < due => return Ok(()),
            Some((_, tries)) => tries,
            None => 0,
        };
        if self.probe.as_ref().is_some_and(|(thread, _)| !thread.is_finished()) {
            return Ok(());
        }
        let Some((thread, valid)) = self.probe.take() else {
            let thread = thread::Builder::new()
                .name("desktop-probe".to_owned())
                .spawn(ffi::probe)
                .map_err(|error| format!("cannot start desktop probe: {error}"))?;
            self.probe = Some((thread, true));
            return Ok(());
        };
        let result = thread.join();
        if !valid {
            self.attach_retry = Some((Instant::now(), tries));
            return Ok(());
        }
        let probe = result.map_err(|_| "desktop probe thread panicked".to_owned())?;
        match self.attach_missing(event_loop, presentation, &probe) {
            Ok(()) => self.attach_retry = None,
            Err(error) => {
                let delay = retry_delay(tries).ok_or_else(|| format!("cannot attach to the desktop: {error}"))?;
                openosaka_runtime::warning!(
                    "startup",
                    "attach failed (attempt {}): {error}; retrying in {delay:?}",
                    tries + 1
                );
                self.attach_retry = Some((Instant::now() + delay, tries + 1));
            }
        }
        Ok(())
    }

    /// Re-reads the monitors and rebuilds the outputs when they changed.
    fn rescan(&mut self, event_loop: &ActiveEventLoop, presentation: &mut Presentation<'_, '_>) {
        match self.scan(event_loop) {
            Ok(monitors) if monitors == self.monitors => self.placement_dirty = true,
            Ok(monitors) => {
                eprintln!("monitor topology changed: {} output(s)", monitors.len());
                drop_windows(presentation);
                presentation.clear();
                self.add(presentation, monitors);
            }
            Err(error) => {
                // `poll_state` rescans while no output exists.
                if !self.monitors.is_empty() {
                    openosaka_runtime::warning!("startup", "{error}; waiting for the monitor to return");
                    drop_windows(presentation);
                    presentation.clear();
                    self.monitors.clear();
                }
            }
        }
    }

    /// Re-applies the monitor rectangle where winit's DPI and size handling or the shell moved a window.
    fn check_placement(&mut self, presentation: &mut Presentation<'_, '_>) {
        let Some(layout) = self.layout else { return };
        for screen in presentation.screens().iter_mut().filter(|screen| screen.native.window.is_some()) {
            let placement = &mut screen.native.data;
            if ffi::window_rect(placement.hwnd) == Some(placement.monitor.rect) {
                placement.replaced = 0;
            } else if placement.replaced < MAX_PLACEMENT_CORRECTIONS {
                placement.replaced += 1;
                if let Err(error) = ffi::place(placement.hwnd, &layout, placement.monitor.rect, true) {
                    openosaka_runtime::warning!("startup", "placement failed: {error}");
                }
            } else if placement.replaced == MAX_PLACEMENT_CORRECTIONS {
                placement.replaced += 1;
                openosaka_runtime::warning!(
                    "startup",
                    "window on {} keeps drifting from its monitor rectangle; giving up corrections",
                    placement.monitor.name
                );
            }
        }
    }

    /// Reads what the shell reports: the monitors a full-screen application hides, the focused and maximized windows
    /// and the user's idleness.
    fn poll_state(&mut self, presentation: &mut Presentation<'_, '_>, now: Instant) {
        let listed = presentation.policy().needs_window_list();
        let urgent = listed && !presentation.frozen_for_all();
        self.poll_due = now + if urgent { WINDOW_POLL_INTERVAL } else { POLL_INTERVAL };
        let focused = listed.then(ffi::focused_window).flatten();
        if listed {
            ffi::maximized_windows(&mut self.maximized);
        } else {
            self.maximized.clear();
        }
        for screen in presentation.screens() {
            screen.windows = if listed {
                windows_on(screen.native.data.monitor.rect, &self.maximized, focused)
            } else {
                Windows::default()
            };
        }
        let shell = ffi::shell_notification_state();
        self.inputs.shell = shell;
        let foreground = is_fullscreen_state(shell).then(ffi::foreground_rect).flatten();
        // Each monitor the application hides is left undrawn; one that shows again is drawn again at once.
        for screen in presentation.screens() {
            let covered = fullscreen_hides(foreground, screen.native.data.monitor.rect);
            if std::mem::replace(&mut screen.native.covered, covered) && !covered {
                screen.invalidate();
            }
        }
        self.inputs.idle = self.idle_after.is_some_and(|after| ffi::last_input_age().is_some_and(|age| age >= after));
        self.rescan |= self.monitors.is_empty();
        *presentation.conditions() = self.inputs.conditions();
    }

    /// The cursor over one of the outputs, with the screen point it is at.
    fn cursor_spot(presentation: &mut Presentation<'_, '_>) -> Option<(Spot, (i32, i32))> {
        let point = ffi::cursor_position()?;
        let screens = presentation.screens();
        let (index, position) = locate(screens.iter().map(|screen| screen.native.data.monitor.rect), point)?;
        let screen = screens.get(index)?;
        screen.native.window.as_ref()?;
        let rect = screen.native.data.monitor.rect;
        Some((Spot { output: index, surface: (rect.width(), rect.height()), position }, point))
    }

    /// The cursor, when it is over the visible desktop of one of the outputs: no application, taskbar or menu on top.
    fn desktop_spot(presentation: &mut Presentation<'_, '_>) -> Option<Spot> {
        let (spot, point) = Self::cursor_spot(presentation)?;
        ffi::root_is_desktop_at(point).then_some(spot)
    }
}

/// Lets go of every window and what draws on it, keeping the outputs.
fn drop_windows(presentation: &mut Presentation<'_, '_>) {
    presentation.release_gpu();
    for screen in presentation.screens() {
        screen.lose_window();
        screen.native.window = None;
    }
    if let Some(mouse) = presentation.mouse() {
        mouse.lost();
    }
}

impl WindowSystem for Win32 {
    type Notice = Notice;
    type Data = Placement;

    fn start(&mut self, event_loop: &ActiveEventLoop, presentation: &mut Presentation<'_, '_>) -> Result<(), String> {
        let monitors = self.scan(event_loop)?;
        self.add(presentation, monitors);
        Ok(())
    }

    fn turn(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut Presentation<'_, '_>,
        now: Instant,
    ) -> Result<Option<Instant>, String> {
        if std::mem::take(&mut self.rescan) {
            self.rescan(event_loop, presentation);
        }
        if self.monitors.is_empty()
            && self.probe.as_ref().is_some_and(|(thread, _)| thread.is_finished())
            && let Some((thread, _)) = self.probe.take()
        {
            let _ = thread.join();
        }
        self.ensure_windows(event_loop, presentation, now)?;
        let now = Instant::now();
        if std::mem::take(&mut self.placement_dirty) {
            self.check_placement(presentation);
        }
        if now >= self.poll_due {
            self.poll_state(presentation, now);
        }
        let attach_due = attach_wake(self.attach_retry.map(|(at, _)| at), self.probe.is_some(), now);
        Ok([Some(self.poll_due), attach_due].into_iter().flatten().min())
    }

    /// Listens to raw input system-wide while the wallpaper draws; a paused one listens to nothing, so it wakes for no
    /// mouse event. Says how many events came in, every `DEVICE_EVENT_PERIOD`.
    fn after_turn(&mut self, event_loop: &ActiveEventLoop, presentation: &mut Presentation<'_, '_>) {
        if presentation.mouse().is_none() {
            return;
        }
        let listen = !presentation.is_paused();
        if self.listening != Some(listen) {
            self.listening = Some(listen);
            self.device_events = 0;
            self.events_since = Instant::now();
            event_loop.listen_device_events(if listen { DeviceEvents::Always } else { DeviceEvents::Never });
        } else if listen && self.events_since.elapsed() >= DEVICE_EVENT_PERIOD {
            let seconds = self.events_since.elapsed().as_secs_f64();
            println!("wallpaper mouse: {:.0} device events/s", self.device_events as f64 / seconds);
            self.device_events = 0;
            self.events_since = Instant::now();
        }
    }

    fn notice(&mut self, notice: Notice, presentation: &mut Presentation<'_, '_>) {
        if self.inputs.apply(notice) {
            self.poll_due = Instant::now();
            *presentation.conditions() = self.inputs.conditions();
            return;
        }
        match notice {
            Notice::ExplorerRestarted => {
                eprintln!("TaskbarCreated: Explorer restarted, re-attaching");
                drop_windows(presentation);
                self.attach_retry = None;
                if let Some((_, valid)) = &mut self.probe {
                    *valid = false;
                }
            }
            Notice::DisplayChange => self.rescan = true,
            _ => {}
        }
    }

    fn window_event(&mut self, index: usize, event: WindowEvent, presentation: &mut Presentation<'_, '_>) {
        match event {
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => self.placement_dirty = true,
            WindowEvent::ScaleFactorChanged { mut inner_size_writer, .. } => {
                // Keep the monitor rectangle instead of winit's DPI-suggested size.
                if let Some(screen) = presentation.screens().get_mut(index) {
                    let rect = screen.native.data.monitor.rect;
                    let _ = inner_size_writer.request_inner_size(PhysicalSize::new(rect.width(), rect.height()));
                    self.placement_dirty = true;
                }
            }
            WindowEvent::Destroyed => {
                // The parent (Explorer) went away and took the child with it; recreate on retry or TaskbarCreated.
                if let Some(screen) = presentation.screens().get_mut(index) {
                    screen.lose_window();
                    screen.native.window = None;
                }
                if let Some(mouse) = presentation.mouse() {
                    mouse.lost();
                }
                self.attach_retry.get_or_insert((Instant::now() + Duration::from_millis(500), 0));
            }
            _ => {}
        }
    }

    /// Raw mouse input, while `after_turn` listens to it: the desktop gets no mouse message of its own for a wallpaper
    /// behind the icons. Only state is written, never a message into a window, so nothing here can hold the mouse
    /// capture of the desktop.
    fn device_event(&mut self, event: DeviceEvent, presentation: &mut Presentation<'_, '_>) {
        if presentation.mouse().is_none() {
            return;
        }
        self.device_events += 1;
        match event {
            // The drag follows the cursor, not the event's delta: a device that reports absolute positions (remote
            // desktop, tablet) delivers its coordinates as that delta.
            DeviceEvent::MouseMotion { .. } => {
                if presentation.mouse().is_some_and(|mouse| Mouse::tracking(mouse))
                    && let Some((spot, _)) = Self::cursor_spot(presentation)
                    && let Some(mouse) = presentation.mouse()
                {
                    mouse.at(spot);
                }
            }
            DeviceEvent::Button { button, state } => {
                let Some(button) = button_of(button, ffi::buttons_swapped()) else { return };
                let spot = Self::desktop_spot(presentation);
                let Some(mouse) = presentation.mouse() else { return };
                match (state, spot) {
                    (ElementState::Pressed, Some(spot)) => mouse.press(button, spot),
                    (ElementState::Pressed, None) => {}
                    // The release of a taken press counts wherever the cursor is by now.
                    (ElementState::Released, Some(spot)) => {
                        mouse.at(spot);
                        mouse.release(button);
                    }
                    (ElementState::Released, None) => mouse.release_outside(button),
                }
            }
            DeviceEvent::MouseWheel { delta: MouseScrollDelta::LineDelta(_, notches) } => {
                if Self::desktop_spot(presentation).is_some()
                    && let Some(mouse) = presentation.mouse()
                {
                    mouse.wheel(f64::from(notches));
                }
            }
            _ => {}
        }
    }
}

impl Drop for Win32 {
    fn drop(&mut self) {
        if let Some((thread, _)) = self.probe.take() {
            let _ = thread.join();
        }
    }
}
