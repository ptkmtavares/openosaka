//! The Wayland wallpaper: one background layer surface (wlr-layer-shell) per selected `wl_output`. A surface takes a
//! frame once the compositor answers its `wl_surface.frame` callback, and a callback that goes unanswered says a window
//! covers it. The loop blocks in `poll(2)` on the Wayland socket and a wake socket. Modules: `handlers` (the globals and
//! protocol events), `output` (a surface and its scale), `pointer`, `idle` (`ext-idle-notify-v1`), `cover` (covered or
//! shown, from the callbacks), `toplevels` (the applications' windows), `surface` (the raw handles the renderer takes).
//! Drawing, the frame cap and the pause are `crate::presentation`.
mod cover;
mod handlers;
mod idle;
mod output;
mod pointer;
mod surface;
mod toplevels;

use std::{
    error::Error,
    os::fd::AsRawFd,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use openosaka_runtime::{CameraPointer, power::Power};
use smithay_client_toolkit::{
    compositor::CompositorState,
    output::OutputState,
    reexports::{
        client::{
            ConnectError, Connection, EventQueue, QueueHandle,
            backend::WaylandError,
            globals::{GlobalList, registry_queue_init},
            protocol::{wl_output::WlOutput, wl_surface::WlSurface},
        },
        protocols::wp::{
            fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
            viewporter::client::wp_viewporter::WpViewporter,
        },
    },
    registry::RegistryState,
    seat::{SeatState, pointer::PointerEventKind},
    shell::{WaylandSurface, wlr_layer::LayerShell},
};

use self::{
    handlers::{Seen, State},
    idle::Idle,
    output::Output,
    pointer::{Pointing, button_of},
    surface::Display,
    toplevels::Toplevels,
};
use super::unix;
use crate::cli::Run;
use crate::presentation::{
    Event, Observers, Presentation, Screen, Sender, Turn, host, mouse, mouse_banner, selection::Selection,
};

/// The connection to the compositor `$WAYLAND_DISPLAY` or `$WAYLAND_SOCKET` names.
pub(super) fn connect() -> Result<Connection, ConnectError> {
    Connection::connect_to_env()
}

/// The events other threads queued for the loop.
type Inbox = Arc<Mutex<Vec<Event>>>;

/// Runs the wallpaper on `connection`; `true` when the user asked to switch to the game window.
pub(super) fn run(run: &Run, connection: Connection) -> Result<bool, Box<dyn Error>> {
    let (globals, mut queue) =
        registry_queue_init::<State>(&connection).map_err(|error| format!("reading the Wayland registry: {error}"))?;
    let qh = queue.handle();
    let mut state = bind(&globals, &qh, run)?;
    let display = Display::new(&connection)?;
    let wake = Arc::new(unix::Wake::new()?);
    wake.stop_on_signals()?;
    let inbox = Inbox::default();
    let send: Sender = {
        let (inbox, wake) = (Arc::clone(&inbox), Arc::clone(&wake));
        Arc::new(move |event| {
            // A published frame is in the mailbox already: the wake is all it takes.
            if !matches!(event, Event::Frame) {
                inbox.lock().unwrap_or_else(PoisonError::into_inner).push(event);
            }
            wake.notify();
            true
        })
    };
    let pointer = Arc::new(CameraPointer::default());
    let globals = &globals;
    run.with_world(&pointer, |input| {
        let observers = Observers {
            mouse: state.pointing.as_ref().and_then(|_| mouse(run, Arc::clone(&pointer))),
            power: Some(run.sysfs_root.clone().map_or_else(Power::system, Power::at)),
            gpu: None,
        };
        host(run, input, Arc::clone(&send), observers, |presentation| {
            Session {
                run,
                globals,
                connection: &connection,
                queue: &mut queue,
                state: &mut state,
                display: &display,
                wake: &wake,
                inbox: &inbox,
                selection: Selection::new(run.settings.wallpaper.output.as_deref(), |wanted, name| wanted == name),
                windows_refused: false,
                windows_warned: false,
                presentation,
            }
            .run()
        })
    })
}

/// Binds the globals the wallpaper needs.
fn bind(globals: &GlobalList, qh: &QueueHandle<State>, run: &Run) -> Result<State, Box<dyn Error>> {
    let layer_shell = LayerShell::bind(globals, qh).map_err(|error| {
        format!("the compositor does not provide zwlr_layer_shell_v1 ({error}); wallpaper mode needs a layer-shell compositor and never falls back to a window")
    })?;
    let compositor =
        CompositorState::bind(globals, qh).map_err(|error| format!("wl_compositor is not available: {error}"))?;
    let pointer_bound = run.settings.wallpaper_controls().pointer_bound();
    Ok(State {
        registry: RegistryState::new(globals),
        outputs: OutputState::new(globals, qh),
        compositor,
        layer_shell,
        fractional: globals.bind::<WpFractionalScaleManagerV1, _, _>(qh, 1..=1, ()).ok(),
        viewporter: globals.bind::<WpViewporter, _, _>(qh, 1..=1, ()).ok(),
        seat: SeatState::new(globals, qh),
        idle: None,
        toplevels: None,
        pointing: pointer_bound.then(|| Pointing::bind(globals, qh)).flatten(),
        seen: Vec::new(),
    })
}

/// One run of the event loop, over one world.
struct Session<'r, 'a, 's> {
    run: &'r Run,
    globals: &'r GlobalList,
    connection: &'r Connection,
    queue: &'r mut EventQueue<State>,
    state: &'r mut State,
    display: &'r Display,
    wake: &'r unix::Wake,
    inbox: &'r Inbox,
    selection: Selection,
    /// The compositor lacks the window list; it was said once.
    windows_refused: bool,
    windows_warned: bool,
    presentation: Presentation<'a, 's, Output>,
}

impl Session<'_, '_, '_> {
    fn run(mut self) -> Result<bool, Box<dyn Error>> {
        self.start()?;
        loop {
            self.queue.dispatch_pending(self.state)?;
            self.apply_seen()?;
            let events = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(PoisonError::into_inner));
            for event in events {
                self.presentation.handle(event);
            }
            self.observe_windows();
            if unix::stopped() {
                println!("stopping on signal");
                self.presentation.handle(Event::Stop { switch: false });
            }
            let wake_at = match self.presentation.turn(Instant::now())? {
                Turn::Exit { switch } => return Ok(switch),
                Turn::Sleep(wake_at) => wake_at,
            };
            self.wait(wake_at)?;
        }
    }

    /// Adds the outputs the compositor has and reports what the wallpaper got.
    fn start(&mut self) -> Result<(), Box<dyn Error>> {
        // A world started again finds the outputs already announced.
        let known: Vec<Seen> = self.state.outputs.outputs().map(Seen::Output).collect();
        self.state.seen.extend(known);
        // Outputs and their names arrive within two roundtrips.
        for _ in 0..2 {
            self.queue.roundtrip(self.state).map_err(|error| format!("Wayland roundtrip: {error}"))?;
        }
        self.apply_seen()?;
        if self.presentation.screens().is_empty() {
            let outputs = &self.state.outputs;
            let names: Vec<String> = outputs.outputs().filter_map(|output| outputs.info(&output)?.name).collect();
            return Err(format!(
                "no output matches wallpaper.output={:?}; available outputs: {}",
                self.selection.wanted(),
                names.join(", ")
            )
            .into());
        }
        println!(
            "wallpaper: fractional scale {}, fps cap {}, output {}",
            if self.state.fractional.is_some() && self.state.viewporter.is_some() {
                "available"
            } else {
                "unavailable (integer scale)"
            },
            self.run.settings.frame.max_fps.unwrap_or(0),
            self.selection.wanted(),
        );
        let idle_after = self.run.settings.wallpaper.idle_pause_s;
        if idle_after > 0 && self.state.idle.is_none() {
            let qh = self.queue.handle();
            self.state.idle = Idle::bind(self.globals, &qh, idle_after, &self.state.seat);
        }
        // A world started again inherits the idle watch, which only reports changes.
        if let Some(idle) = &self.state.idle {
            self.presentation.conditions().idle = idle.all_idle();
        }
        match &self.state.pointing {
            Some(pointing) if pointing.has_pointer() => {
                println!("{}", mouse_banner(&self.run.settings.wallpaper_controls()));
            }
            Some(_) => openosaka_runtime::warning!(
                "startup",
                "wallpaper mouse: no seat has a pointer yet; the mouse works once one appears"
            ),
            None => {}
        }
        self.presentation.start_tray();
        Ok(())
    }

    /// Applies what the compositor said to the outputs, the pause conditions and the mouse.
    fn apply_seen(&mut self) -> Result<(), Box<dyn Error>> {
        // Taken and put back, so that the list keeps its capacity: a frame callback arrives with every present.
        let mut seen = std::mem::take(&mut self.state.seen);
        let mut windows_changed = false;
        for event in seen.drain(..) {
            windows_changed |= matches!(event, Seen::Toplevels);
            self.apply(event)?;
        }
        self.state.seen = seen;
        // Once the whole batch is in: a focus that moves deactivates one window before it activates the next.
        if windows_changed && let Some(toplevels) = &mut self.state.toplevels {
            toplevels.tracker.settle();
        }
        Ok(())
    }

    /// Binds the window list once an action asks for it, and writes what the windows do to the outputs.
    fn observe_windows(&mut self) {
        let policy = self.presentation.policy();
        if policy.needs_windows() && self.state.toplevels.is_none() && !self.windows_refused {
            let qh = self.queue.handle();
            self.state.toplevels = Toplevels::bind(self.globals, &qh);
            self.windows_refused = self.state.toplevels.is_none();
        }
        // Also when a reload is what first asks for the list the compositor does not have.
        if self.windows_refused && policy.needs_window_list() && !std::mem::replace(&mut self.windows_warned, true) {
            openosaka_runtime::warning!(
                "startup",
                "wallpaper.on_focused and on_maximized have no effect: compositor lacks \
                 zwlr_foreign_toplevel_manager_v1"
            );
        }
        let Some(toplevels) = &self.state.toplevels else { return };
        for screen in self.presentation.screens() {
            screen.windows = toplevels.tracker.windows(&screen.native.wl_output);
        }
    }

    fn apply(&mut self, seen: Seen) -> Result<(), Box<dyn Error>> {
        match seen {
            Seen::Output(output) => self.add_output(output)?,
            Seen::OutputGone(output) => {
                self.remove_output("removed", |native| native.wl_output == output);
            }
            Seen::LayerClosed(layer) => {
                self.remove_output("layer surface closed by the compositor", |native| native.layer == layer);
            }
            Seen::Configure(layer, size) => {
                let outputs = &self.state.outputs;
                if let Some(screen) = self.presentation.screens().iter_mut().find(|screen| screen.native.layer == layer)
                {
                    let fallback = outputs
                        .info(&screen.native.wl_output)
                        .and_then(|info| info.logical_size)
                        .map_or((0, 0), |(width, height)| (width.max(0) as u32, height.max(0) as u32));
                    screen.native.configure(size, fallback);
                    screen.invalidate();
                }
            }
            Seen::BufferScale(surface, factor) => {
                if let Some(screen) = self.screen_of(&surface) {
                    screen.native.int_scale = factor;
                    screen.invalidate();
                }
            }
            Seen::FractionalScale(surface, scale) => {
                if let Some(screen) = self.screen_of(&surface) {
                    screen.native.scale120 = Some(scale);
                    screen.invalidate();
                }
            }
            Seen::FrameDone(surface, at) => {
                if let Some(screen) = self.screen_of(&surface) {
                    screen.native.ready = true;
                    screen.native.cover.answered(at);
                }
            }
            Seen::Pointer(event) => {
                let screens = self.presentation.screens();
                let Some(index) = screens.iter().position(|screen| screen.native.layer.wl_surface() == &event.surface)
                else {
                    return Ok(());
                };
                let spot = screens[index].native.spot(index, event.position);
                let Some(mouse) = self.presentation.mouse() else { return Ok(()) };
                match event.kind {
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => mouse.at(spot),
                    PointerEventKind::Leave { .. } => mouse.lost(),
                    PointerEventKind::Press { button, .. } => {
                        if let Some(button) = button_of(button) {
                            mouse.press(button, spot);
                        }
                    }
                    PointerEventKind::Release { button, .. } => {
                        if let Some(button) = button_of(button) {
                            mouse.release(button);
                        }
                    }
                    PointerEventKind::Axis { vertical, .. } => {
                        if vertical.discrete != 0 {
                            mouse.wheel(-f64::from(vertical.discrete));
                        } else {
                            mouse.scroll_pixels(-vertical.absolute);
                        }
                    }
                }
            }
            Seen::PointerLost => {
                if let Some(mouse) = self.presentation.mouse() {
                    mouse.lost();
                }
            }
            Seen::Idle(idle) => self.presentation.conditions().idle = idle,
            // `apply_seen` settles the batch.
            Seen::Toplevels => {}
        }
        Ok(())
    }

    /// Creates the surface of `output` when it is selected and has none yet, or names it once its name arrives.
    fn add_output(&mut self, output: WlOutput) -> Result<(), Box<dyn Error>> {
        /// The name of an output the compositor has not named (yet).
        const UNNAMED: &str = "(unnamed)";
        let info = self.state.outputs.info(&output);
        let name = info.as_ref().and_then(|info| info.name.clone());
        if let Some(screen) = self.presentation.screens().iter_mut().find(|screen| screen.native.wl_output == output) {
            if screen.name() == UNNAMED
                && let Some(name) = name
            {
                screen.rename(name);
            }
            return Ok(());
        }
        if !self.selection.includes(name.as_deref().unwrap_or(UNNAMED)) {
            return Ok(());
        }
        let qh = self.queue.handle();
        let native = Output::new(self.state, &qh, self.display.clone(), output, info.as_ref())?;
        self.presentation.add(name.unwrap_or_else(|| UNNAMED.to_owned()), native);
        Ok(())
    }

    fn remove_output(&mut self, why: &str, gone: impl Fn(&Output) -> bool) {
        let screens = self.presentation.screens();
        if let Some(index) = screens.iter().position(|screen| gone(&screen.native)) {
            println!("output {}: {why}", screens[index].name());
            self.presentation.remove(index);
        }
    }

    fn screen_of(&mut self, surface: &WlSurface) -> Option<&mut Screen<Output>> {
        self.presentation.screens().iter_mut().find(|screen| screen.native.layer.wl_surface() == surface)
    }

    /// Sleeps until the compositor or another thread has something to say, or until `wake_at`.
    fn wait(&mut self, wake_at: Option<Instant>) -> Result<(), Box<dyn Error>> {
        self.connection.flush()?;
        // Another thread (the Vulkan WSI) may already have queued events for us.
        let Some(guard) = self.queue.prepare_read() else { return Ok(()) };
        let timeout = wake_at.map(|at| at.saturating_duration_since(Instant::now()));
        let [socket, woken] = unix::wait([guard.connection_fd().as_raw_fd(), self.wake.fd()], timeout);
        if socket {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        if woken {
            self.wake.drain();
        }
        Ok(())
    }
}
