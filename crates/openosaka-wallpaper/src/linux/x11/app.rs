//! Event loop of the X11 wallpaper frontend: one desktop-type window per monitor. Presentation, the pass thread, the
//! frame cap and the pause are `presentation::Presentation`; this module creates the windows, follows the monitors and
//! observes idleness, power and covered outputs.
use std::{
    error::Error,
    sync::Arc,
    time::{Duration, Instant},
};

use openosaka_config::MouseButton as Button;
use openosaka_runtime::{CameraPointer, WorldInput, power::Power};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    platform::x11::{EventLoopBuilderExtX11, WindowAttributesExtX11, WindowType},
    window::{Window, WindowId, WindowLevel},
};

use super::{
    idle::Idle,
    monitors::{Notice, Randr},
    outputs::{self, Monitor},
};
use crate::linux::sys;
use crate::presentation::{Event, Presentation, Surface, host, proxy};
use crate::run::{Run, UnpluggedNotice, unplugged_outputs};
use openosaka_input::{Mouse, Spot};

/// How often power and idleness are read: the only wake-up while presentation is paused. The X server sends no event for
/// either.
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// How long the monitor layout stays unchanged before it is read: one plug makes several RandR events.
const LAYOUT_SETTLE: Duration = Duration::from_millis(250);

/// The title and the `WM_CLASS` of the wallpaper windows, which a window manager rule can match.
const WINDOW_NAME: &str = "openosaka-wallpaper";

/// Runs the wallpaper until the user quits, switches to the window or a signal arrives.
pub(super) fn wallpaper(run: &Run, input: WorldInput<'_>, pointer: Arc<CameraPointer>) -> Result<bool, Box<dyn Error>> {
    let event_loop = EventLoop::<Event<Notice>>::with_user_event().with_x11().build()?;
    let proxy = proxy(&event_loop);
    let randr = Arc::new(Randr::connect()?);
    randr.follow(Arc::clone(&proxy))?;
    let canvas = input.viewport;
    let controls = run.settings.wallpaper_controls();
    let mouse = controls.pointer_bound().then(|| {
        let mut mouse = Mouse::new(pointer, run.settings.fit, controls.clone());
        mouse.set_canvas(canvas, run.settings.visual.ui_viewport(canvas));
        println!("{}", crate::run::mouse_banner(&controls));
        mouse
    });
    host(run, input, event_loop, proxy, |presentation, event_loop| {
        let mut app = App::new(run, presentation, mouse, randr);
        event_loop.run_app(&mut app)?;
        Ok(app.presentation.outcome())
    })
}

/// One monitor and its wallpaper window.
struct Output {
    surface: Surface,
    monitor: Monitor,
}

impl AsMut<Surface> for Output {
    fn as_mut(&mut self) -> &mut Surface {
        &mut self.surface
    }
}

/// Whether other windows hide every monitor the wallpaper covers.
fn all_covered(outputs: &[Output]) -> bool {
    !outputs.is_empty() && outputs.iter().all(|output| output.surface.covered)
}

struct App<'a, 's> {
    /// Declared before `presentation`: every presenter drops before the GPU pool whose device it uses.
    outputs: Vec<Output>,
    presentation: Presentation<'a, 's, Notice>,
    started: bool,
    randr: Arc<Randr>,
    wanted: Option<String>,
    /// The outputs `wanted` lists that are not connected, as last said.
    unplugged: UnpluggedNotice,
    power: Power,
    /// `wallpaper.idle_pause_s` and the X server's idle clock; `None` when idleness never pauses or the server has no clock.
    idle: Option<(Duration, Idle)>,
    poll_due: Instant,
    /// When the monitor layout is read next: set by a RandR notice, `None` while nothing changed.
    layout_due: Option<Instant>,
    /// The mouse (the camera, zoom and shop bindings); `None` leaves the windows transparent to the pointer.
    mouse: Option<Mouse>,
}

impl<'a, 's> App<'a, 's> {
    fn new(run: &Run, presentation: Presentation<'a, 's, Notice>, mouse: Option<Mouse>, randr: Arc<Randr>) -> Self {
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
            outputs: Vec::new(),
            presentation,
            started: false,
            randr,
            wanted: run.settings.wallpaper.output.clone(),
            unplugged: UnpluggedNotice::default(),
            power: run.sysfs_root.clone().map_or_else(Power::system, Power::at),
            idle,
            poll_due: Instant::now(),
            layout_due: None,
            mouse,
        }
    }

    fn scan(&mut self) -> Result<Vec<Monitor>, String> {
        let all = self.randr.monitors()?;
        let selected = outputs::select(all.clone(), self.wanted.as_deref())?;
        let names: Vec<&str> = all.iter().map(|monitor| monitor.name.as_str()).collect();
        let missing = unplugged_outputs(self.wanted.as_deref(), &names, |wanted, name| wanted == name);
        if let Some(line) = self.unplugged.update(missing) {
            openosaka_runtime::warning!("startup", "{line}");
        }
        Ok(selected)
    }

    fn set_outputs(&mut self, monitors: Vec<Monitor>) {
        self.outputs = monitors
            .into_iter()
            .map(|monitor| Output { surface: Surface::new(monitor.name.clone()), monitor })
            .collect();
        if let Some(mouse) = self.mouse.as_mut() {
            mouse.lost();
        }
        self.presentation.outputs_rebuilt();
    }

    /// Creates the window of every output that has none.
    fn open_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let interactive = self.mouse.is_some();
        for output in self.outputs.iter_mut().filter(|output| output.surface.window.is_none()) {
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
            // Without the mouse the desktop background never takes a click: it reaches whatever is under it (a desktop icon
            // manager). With it, the window hears the pointer where it is the topmost window, which is the visible desktop.
            if !interactive && let Err(error) = window.set_cursor_hittest(false) {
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
            output.surface.open(window);
            // Asked for only here: the loop runs this on every turn, and a redraw on each would present the same frame
            // again at the display's rate.
            self.presentation.want_redraw();
        }
        Ok(())
    }

    /// Re-reads the monitors and rebuilds the windows when they changed.
    fn rescan(&mut self) {
        match self.scan() {
            Ok(monitors) if monitors.iter().eq(self.outputs.iter().map(|output| &output.monitor)) => {}
            Ok(monitors) => {
                eprintln!("monitor layout changed: {} output(s)", monitors.len());
                self.presentation.release_gpu(&mut self.outputs);
                self.set_outputs(monitors);
            }
            Err(error) if !self.outputs.is_empty() => {
                openosaka_runtime::warning!("startup", "{error}; waiting for a monitor");
                self.presentation.release_gpu(&mut self.outputs);
                self.outputs.clear();
                if let Some(mouse) = self.mouse.as_mut() {
                    mouse.lost();
                }
            }
            Err(_) => {}
        }
    }

    /// Reads what the X server and sysfs report.
    fn poll_state(&mut self, now: Instant) {
        self.poll_due = now + POLL_INTERVAL;
        self.presentation.throttle.poll_power(&self.power);
        if let Some((after, idle)) = &self.idle {
            match idle.since_input() {
                Ok(since) => self.presentation.throttle.conditions.idle = since >= *after,
                Err(error) => {
                    openosaka_runtime::warning!("startup", "wallpaper.idle_pause_s stops having effect: {error}");
                    self.presentation.throttle.conditions.idle = false;
                    self.idle = None;
                }
            }
        }
    }
}

impl ApplicationHandler<Event<Notice>> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        let opened = self.scan().map(|monitors| self.set_outputs(monitors));
        if let Err(error) = opened.and_then(|()| self.open_windows(event_loop)) {
            return self.presentation.fail(event_loop, error);
        }
        self.started = true;
        self.presentation.start_tray();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // A SIGINT or SIGTERM only sets a flag: the loop sees it at the latest after one poll period.
        if sys::stopped() {
            return event_loop.exit();
        }
        let now = Instant::now();
        if now >= self.poll_due {
            self.poll_state(now);
        }
        if self.layout_due.is_some_and(|due| now >= due) {
            self.layout_due = None;
            self.rescan();
        }
        if let Err(error) = self.open_windows(event_loop) {
            return self.presentation.fail(event_loop, error);
        }
        // Cached for the pause: `Occluded` events and a changed output list both land here, on the next turn.
        self.presentation.throttle.conditions.fullscreen = all_covered(&self.outputs);
        self.presentation.cycle(event_loop, now, &mut self.outputs, [Some(self.poll_due), self.layout_due]);
        if let Some(mouse) = self.mouse.as_mut() {
            mouse.set_active(!self.presentation.is_paused());
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event<Notice>) {
        let settings_changed = matches!(event, Event::SettingsChanged);
        if let Some(Notice::Monitors) =
            self.presentation.handle(event_loop, event, &mut self.outputs, self.mouse.as_mut())
        {
            self.layout_due = Some(Instant::now() + LAYOUT_SETTLE);
        }
        if settings_changed {
            self.poll_state(Instant::now());
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        let Some(index) =
            self.outputs.iter().position(|output| output.surface.window.as_ref().is_some_and(|w| w.id() == window_id))
        else {
            return;
        };
        let output = &mut self.outputs[index];
        match event {
            WindowEvent::Resized(size) => self.presentation.resized(&mut output.surface, size),
            WindowEvent::Occluded(covered) => {
                output.surface.covered = covered;
                if !covered {
                    self.presentation.want_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { mut inner_size_writer, .. } => {
                // The window covers its monitor in physical pixels, whatever the scale factor.
                let PhysicalSize { width, height } = output.monitor.size;
                let _ = inner_size_writer.request_inner_size(PhysicalSize::new(width, height));
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(mouse) = self.mouse.as_mut() {
                    // The window covers its monitor in physical pixels (see `ScaleFactorChanged`); asking the X
                    // server for its size would be one blocking request per pointer event.
                    let PhysicalSize { width, height } = output.monitor.size;
                    mouse.at(Spot { output: index, surface: (width, height), position: (position.x, position.y) });
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(mouse) = self.mouse.as_mut() {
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
                if let Some(mouse) = self.mouse.as_mut() {
                    match state {
                        ElementState::Pressed => mouse.press_at_cursor(button),
                        ElementState::Released => mouse.release(button),
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(mouse) = self.mouse.as_mut() {
                    match delta {
                        MouseScrollDelta::LineDelta(_, notches) => mouse.wheel(f64::from(notches)),
                        MouseScrollDelta::PixelDelta(position) => {
                            if let Some(window) = output.surface.window.as_ref() {
                                mouse.scroll_pixels(position.y / window.scale_factor());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
