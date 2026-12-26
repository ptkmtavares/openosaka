//! The X11 wallpaper, for a session that has no Wayland compositor: one borderless winit window per selected monitor,
//! typed `_NET_WM_WINDOW_TYPE_DESKTOP`, asked to stay below every other window and, unless the control bindings use the
//! mouse, transparent to the pointer. The window manager can treat it as the desktop background. Modules: `clients` (the
//! applications' windows), `idle` (the X server's idle clock), `monitors` (RandR: the monitors and their changes).
//! Drawing, the frame cap and the pause are `crate::presentation`; the event loop is `winit_loop`.
mod clients;
mod idle;
mod monitors;

use std::{
    error::Error,
    sync::Arc,
    time::{Duration, Instant},
};

use openosaka_config::MouseButton as Button;
use openosaka_input::Spot;
use openosaka_runtime::{CameraPointer, power::Power};
use winit::{
    dpi::PhysicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle},
    platform::x11::{EventLoopBuilderExtX11, WindowAttributesExtX11, WindowType},
    window::{Window, WindowLevel},
};

use self::{
    clients::Clients,
    idle::Idle,
    monitors::{Monitor, Notice, Randr},
};
use super::{
    unix,
    winit_loop::{self, Proxy, UserEvent, WindowOutput, WindowPresentation, WindowSystem},
};
use crate::cli::Run;
use crate::presentation::{Event, Observers, mouse, mouse_banner, pause::Windows, selection::Selection};

/// How often idleness is read, for which the X server sends no event; the only wake-up of the X11 wallpaper's own
/// while presentation is paused.
const IDLE_POLL: Duration = Duration::from_secs(2);

/// How long the monitor layout stays unchanged before it is read: one plug makes several RandR events.
const LAYOUT_SETTLE: Duration = Duration::from_millis(250);

/// How long the applications' windows stay unchanged before they are read: a window being dragged moves all the time.
const WINDOWS_SETTLE: Duration = Duration::from_millis(100);

/// The title and the `WM_CLASS` of the wallpaper windows, which a window manager rule can match.
const WINDOW_NAME: &str = "openosaka-wallpaper";

/// Runs the wallpaper on the X server `$DISPLAY` names; `true` when the user asked to switch to the game window.
pub(super) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    // The signal handlers write to this wake pipe, so it outlives the event loop; the loop reads `unix::stopped`.
    let wake = unix::Wake::new()?;
    wake.stop_on_signals()?;
    let pointer = Arc::new(CameraPointer::default());
    run.with_world(&pointer, |input| {
        let event_loop = EventLoop::<UserEvent<Notice>>::with_user_event().with_x11().build()?;
        let proxy = Proxy::new(&event_loop);
        let randr = Arc::new(Randr::connect()?);
        randr.follow(proxy.clone())?;
        let mouse = mouse(run, Arc::clone(&pointer));
        let interactive = mouse.is_some();
        if interactive {
            println!("{}", mouse_banner(&run.settings.wallpaper_controls()));
        }
        let power = Some(run.sysfs_root.clone().map_or_else(Power::system, Power::at));
        winit_loop::run(run, input, event_loop, &proxy, Observers { mouse, power, gpu: None }, |display| {
            X11::new(run, display, randr, proxy.clone(), interactive)
        })
    })
}

struct X11 {
    display: OwnedDisplayHandle,
    randr: Arc<Randr>,
    selection: Selection,
    /// The windows take the pointer where they are the topmost window.
    interactive: bool,
    /// `wallpaper.idle_pause_s` and the X server's idle clock; `None` when idleness never pauses or the server has no
    /// clock.
    idle: Option<(Duration, Idle)>,
    idle_due: Instant,
    /// When the monitor layout is read next: set by a RandR notice, `None` while nothing changed.
    layout_due: Option<Instant>,
    /// The monitors the outputs were made for.
    monitors: Vec<Monitor>,
    /// Wakes the loop for the window thread started on demand.
    proxy: Proxy<Notice>,
    /// The applications' windows, watched once a `wallpaper.on_*` window action asks for them.
    clients: Option<Arc<Clients>>,
    /// The server refused to say what the windows do; not asked again.
    clients_refused: bool,
    /// When the windows are read next: set by a change, `None` while nothing changed.
    windows_due: Option<Instant>,
    /// What the windows do on each monitor, kept to read without allocating.
    windows: Vec<Windows>,
}

impl X11 {
    fn new(run: &Run, display: OwnedDisplayHandle, randr: Arc<Randr>, proxy: Proxy<Notice>, interactive: bool) -> Self {
        let idle_after = (run.settings.wallpaper.idle_pause_s > 0)
            .then(|| Duration::from_secs(u64::from(run.settings.wallpaper.idle_pause_s)));
        let idle = idle_after.and_then(|after| match Idle::connect() {
            Ok(idle) => Some((after, idle)),
            Err(error) => {
                openosaka_runtime::warning!("startup", "wallpaper.idle_pause_s has no effect: {error}");
                None
            }
        });
        Self {
            display,
            randr,
            selection: Selection::new(run.settings.wallpaper.output.as_deref(), |wanted, name| wanted == name),
            interactive,
            idle,
            idle_due: Instant::now(),
            layout_due: None,
            monitors: Vec::new(),
            proxy,
            clients: None,
            clients_refused: false,
            windows_due: None,
            windows: Vec::new(),
        }
    }

    /// Starts watching the applications' windows once an action asks for them, and writes what they do to the outputs
    /// when they changed.
    fn observe_windows(&mut self, presentation: &mut WindowPresentation<'_, '_, Monitor>, now: Instant) {
        let wanted = presentation.policy().needs_windows();
        if wanted && self.clients.is_none() && !self.clients_refused {
            let started = Clients::connect().map(Arc::new).and_then(|clients| {
                clients.follow(self.proxy.clone())?;
                Ok(clients)
            });
            match started {
                Ok(clients) => {
                    self.clients = Some(clients);
                    self.windows_due = Some(now);
                }
                Err(error) => {
                    self.clients_refused = true;
                    openosaka_runtime::warning!(
                        "startup",
                        "wallpaper.on_focused, on_maximized and on_fullscreen see less: {error}"
                    );
                }
            }
        }
        if self.windows_due.is_none_or(|due| now < due) {
            return;
        }
        self.windows_due = None;
        let Some(clients) = &self.clients else { return };
        clients.read(&self.monitors, &mut self.windows);
        for (screen, windows) in presentation.screens().iter_mut().zip(&self.windows) {
            screen.windows = *windows;
        }
    }

    fn scan(&mut self) -> Result<Vec<Monitor>, String> {
        let all = self.randr.monitors()?;
        self.selection.choose(all, |monitor| &monitor.name)
    }

    /// Creates an output and its window for every monitor in `monitors`.
    fn open(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut WindowPresentation<'_, '_, Monitor>,
        monitors: Vec<Monitor>,
    ) -> Result<(), String> {
        for monitor in &monitors {
            let mut output = WindowOutput::new(self.display.clone(), monitor.clone());
            output.open(self.window(event_loop, monitor)?);
            presentation.add(monitor.name.clone(), output);
        }
        self.monitors = monitors;
        self.windows_due = self.clients.as_ref().map(|_| Instant::now());
        Ok(())
    }

    fn window(&self, event_loop: &ActiveEventLoop, monitor: &Monitor) -> Result<Window, String> {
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
        // Without the mouse the desktop background never takes a click: it reaches whatever is under it (a desktop icon
        // manager). With it, the window hears the pointer where it is the topmost window, which is the visible desktop.
        if !self.interactive
            && let Err(error) = window.set_cursor_hittest(false)
        {
            openosaka_runtime::warning!(
                "startup",
                "the wallpaper window on {} still receives pointer input: {error}",
                monitor.name
            );
        }
        eprintln!(
            "wallpaper window on {} {}x{} at ({}, {})",
            monitor.name, monitor.size.width, monitor.size.height, monitor.position.x, monitor.position.y
        );
        Ok(window)
    }

    /// Re-reads the monitors and rebuilds the windows when they changed.
    fn rescan(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut WindowPresentation<'_, '_, Monitor>,
    ) -> Result<(), String> {
        match self.scan() {
            Ok(monitors) if monitors == self.monitors => Ok(()),
            Ok(monitors) => {
                eprintln!("monitor layout changed: {} output(s)", monitors.len());
                presentation.clear();
                self.open(event_loop, presentation, monitors)
            }
            Err(error) => {
                if !self.monitors.is_empty() {
                    openosaka_runtime::warning!("startup", "{error}; waiting for a monitor");
                    presentation.clear();
                    self.monitors.clear();
                }
                Ok(())
            }
        }
    }

    fn poll_idle(&mut self, presentation: &mut WindowPresentation<'_, '_, Monitor>) {
        let Some((after, idle)) = &self.idle else { return };
        match idle.since_input() {
            Ok(since) => presentation.conditions().idle = since >= *after,
            Err(error) => {
                openosaka_runtime::warning!("startup", "wallpaper.idle_pause_s stops having effect: {error}");
                presentation.conditions().idle = false;
                self.idle = None;
            }
        }
    }
}

impl WindowSystem for X11 {
    type Notice = Notice;
    type Data = Monitor;

    fn start(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut WindowPresentation<'_, '_, Monitor>,
    ) -> Result<(), String> {
        let monitors = self.scan()?;
        self.open(event_loop, presentation, monitors)
    }

    fn turn(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut WindowPresentation<'_, '_, Monitor>,
        now: Instant,
    ) -> Result<Option<Instant>, String> {
        // A SIGINT or SIGTERM only sets a flag: the loop sees it at the latest after one idle poll.
        if unix::stopped() {
            presentation.handle(Event::Stop { switch: false });
        }
        if self.idle.is_some() && now >= self.idle_due {
            self.idle_due = now + IDLE_POLL;
            self.poll_idle(presentation);
        }
        if self.layout_due.is_some_and(|due| now >= due) {
            self.layout_due = None;
            self.rescan(event_loop, presentation)?;
        }
        self.observe_windows(presentation, now);
        // Also the wake-up that notices a signal.
        let signal_due = self.idle.is_none().then(|| now + IDLE_POLL);
        let idle_due = self.idle.as_ref().map(|_| self.idle_due);
        Ok([idle_due, signal_due, self.layout_due, self.windows_due].into_iter().flatten().min())
    }

    fn notice(&mut self, notice: Notice, _presentation: &mut WindowPresentation<'_, '_, Monitor>) {
        match notice {
            Notice::Monitors => self.layout_due = Some(Instant::now() + LAYOUT_SETTLE),
            Notice::Windows => {
                self.windows_due.get_or_insert(Instant::now() + WINDOWS_SETTLE);
            }
        }
    }

    fn window_event(
        &mut self,
        index: usize,
        event: WindowEvent,
        presentation: &mut WindowPresentation<'_, '_, Monitor>,
    ) {
        match event {
            WindowEvent::Occluded(covered) => {
                if let Some(screen) = presentation.screens().get_mut(index) {
                    screen.native.covered = covered;
                    // An uncovered X window has lost what it showed.
                    if !covered {
                        screen.invalidate();
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { mut inner_size_writer, .. } => {
                // The window covers its monitor in physical pixels, whatever the scale factor.
                if let Some(screen) = presentation.screens().get_mut(index) {
                    let PhysicalSize { width, height } = screen.native.data.size;
                    let _ = inner_size_writer.request_inner_size(PhysicalSize::new(width, height));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let Some(screen) = presentation.screens().get_mut(index) else { return };
                // The window covers its monitor in physical pixels (see `ScaleFactorChanged`); asking the X server for
                // its size would be one blocking request per pointer event.
                let PhysicalSize { width, height } = screen.native.data.size;
                if let Some(mouse) = presentation.mouse() {
                    mouse.at(Spot { output: index, surface: (width, height), position: (position.x, position.y) });
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(mouse) = presentation.mouse() {
                    mouse.lost();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    _ => return,
                };
                if let Some(mouse) = presentation.mouse() {
                    match state {
                        ElementState::Pressed => mouse.press_at_cursor(button),
                        ElementState::Released => mouse.release(button),
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scale = presentation
                    .screens()
                    .get(index)
                    .and_then(|screen| screen.native.window.as_ref())
                    .map_or(1.0, |window| window.scale_factor());
                if let Some(mouse) = presentation.mouse() {
                    match delta {
                        MouseScrollDelta::LineDelta(_, notches) => mouse.wheel(f64::from(notches)),
                        MouseScrollDelta::PixelDelta(position) => mouse.scroll_pixels(position.y / scale),
                    }
                }
            }
            _ => {}
        }
    }
}
