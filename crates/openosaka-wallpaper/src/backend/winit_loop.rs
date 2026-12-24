//! The winit event loop of the window systems that give each monitor a window (X11 and Windows): their surfaces and the
//! loop over the presentation. A [`WindowSystem`] creates and places the windows, follows the monitors and observes
//! what pauses the wallpaper.

use std::{
    error::Error,
    sync::{Arc, Mutex},
    time::Instant,
};

use openosaka_runtime::WorldInput;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    window::{Window, WindowId},
};

use crate::cli::Run;
use crate::presentation::{Event, Native, Observers, Presentation, Screen, Sender, Turn, host};

/// What wakes a winit loop: what every window system gets, and the notices `N` of one of them.
pub(super) enum UserEvent<N> {
    Shared(Event),
    Notice(N),
}

/// The loop's proxy. It is `Send` only; the mutex lets the threads that hold it share it.
pub(super) struct Proxy<N: 'static>(Arc<Mutex<EventLoopProxy<UserEvent<N>>>>);

impl<N> Clone for Proxy<N> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<N: Send + 'static> Proxy<N> {
    pub(super) fn new(event_loop: &EventLoop<UserEvent<N>>) -> Self {
        Self(Arc::new(Mutex::new(event_loop.create_proxy())))
    }

    /// Wakes the loop with `event`; `false` once the loop is gone.
    fn send(&self, event: UserEvent<N>) -> bool {
        self.0.lock().is_ok_and(|proxy| proxy.send_event(event).is_ok())
    }

    pub(super) fn notice(&self, notice: N) -> bool {
        self.send(UserEvent::Notice(notice))
    }
}

/// An output of a winit window system: its window, and what the window system keeps about it (`data`).
pub(super) struct WindowOutput<D> {
    pub(super) window: Option<Arc<Window>>,
    /// The window's size in physical pixels, from its creation and its `Resized` events: asking an X11 window for it is
    /// a round trip to the server, too much for every frame.
    size: PhysicalSize<u32>,
    /// Another window hides the whole monitor.
    pub(super) covered: bool,
    display: OwnedDisplayHandle,
    pub(super) data: D,
}

impl<D> WindowOutput<D> {
    pub(super) fn new(display: OwnedDisplayHandle, data: D) -> Self {
        Self { window: None, size: PhysicalSize::new(0, 0), covered: false, display, data }
    }

    /// Gives the output its window.
    pub(super) fn open(&mut self, window: Window) {
        self.size = window.inner_size();
        self.window = Some(Arc::new(window));
    }

    /// Whether `id` is this output's window.
    fn is(&self, id: WindowId) -> bool {
        self.window.as_ref().is_some_and(|window| window.id() == id)
    }
}

impl<D> Native for WindowOutput<D> {
    type Surface = Window;
    type Display = OwnedDisplayHandle;

    fn surface(&self) -> Option<(Arc<Window>, OwnedDisplayHandle)> {
        self.window.as_ref().map(|window| (Arc::clone(window), self.display.clone()))
    }

    fn size(&self) -> (u32, u32) {
        match self.window {
            Some(_) => (self.size.width, self.size.height),
            None => (0, 0),
        }
    }

    fn covered(&self) -> bool {
        self.covered
    }
}

/// The presentation over winit windows.
pub(super) type WindowPresentation<'a, 's, D> = Presentation<'a, 's, WindowOutput<D>>;

/// What a winit window system does around the shared loop.
pub(super) trait WindowSystem {
    /// What its own threads and windows tell the loop.
    type Notice: Send + 'static;
    /// What it keeps about one output.
    type Data;

    /// Creates the outputs, once the loop runs.
    fn start(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut WindowPresentation<'_, '_, Self::Data>,
    ) -> Result<(), String>;

    /// Observes and updates the outputs before the presentation's turn; returns when it wants the next one.
    fn turn(
        &mut self,
        event_loop: &ActiveEventLoop,
        presentation: &mut WindowPresentation<'_, '_, Self::Data>,
        now: Instant,
    ) -> Result<Option<Instant>, String>;

    /// Follows what the presentation decided in its turn.
    fn after_turn(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _presentation: &mut WindowPresentation<'_, '_, Self::Data>,
    ) {
    }

    fn notice(&mut self, notice: Self::Notice, presentation: &mut WindowPresentation<'_, '_, Self::Data>);

    /// An event of the window of the output at `index`; a new size is already recorded.
    fn window_event(
        &mut self,
        index: usize,
        event: WindowEvent,
        presentation: &mut WindowPresentation<'_, '_, Self::Data>,
    );

    fn device_event(&mut self, _event: DeviceEvent, _presentation: &mut WindowPresentation<'_, '_, Self::Data>) {}
}

/// Runs the wallpaper on `event_loop` for `system`, which is made with the loop's display handle. Returns whether the
/// user asked for the game window.
pub(super) fn run<S: WindowSystem>(
    run: &Run,
    input: WorldInput<'_>,
    event_loop: EventLoop<UserEvent<S::Notice>>,
    proxy: &Proxy<S::Notice>,
    observers: Observers,
    system: impl FnOnce(OwnedDisplayHandle) -> S,
) -> Result<bool, Box<dyn Error>> {
    let shared = proxy.clone();
    let send: Sender = Arc::new(move |event| shared.send(UserEvent::Shared(event)));
    host(run, input, send, observers, |presentation| {
        let system = system(event_loop.owned_display_handle());
        let mut app = App { presentation, system, started: false, outcome: Ok(false) };
        event_loop.run_app(&mut app)?;
        Ok(app.outcome?)
    })
}

struct App<'a, 's, S: WindowSystem> {
    /// Declared before `system`: the outputs drop before whatever the window system holds for them.
    presentation: WindowPresentation<'a, 's, S::Data>,
    system: S,
    started: bool,
    /// Whether the user asked for the game window, or why the wallpaper failed.
    outcome: Result<bool, String>,
}

impl<S: WindowSystem> ApplicationHandler<UserEvent<S::Notice>> for App<'_, '_, S> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        match self.system.start(event_loop, &mut self.presentation) {
            Ok(()) => {
                self.started = true;
                self.presentation.start_tray();
            }
            Err(error) => self.presentation.fail(error),
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent<S::Notice>) {
        match event {
            UserEvent::Shared(event) => self.presentation.handle(event),
            UserEvent::Notice(notice) => self.system.notice(notice, &mut self.presentation),
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        let screens = self.presentation.screens();
        let Some(index) = screens.iter().position(|screen| screen.native.is(window_id)) else { return };
        if let WindowEvent::Resized(size) = event
            && let Some(Screen { native, .. }) = screens.get_mut(index)
        {
            native.size = size;
        }
        self.system.window_event(index, event, &mut self.presentation);
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        self.system.device_event(event, &mut self.presentation);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let own = match self.system.turn(event_loop, &mut self.presentation, now) {
            Ok(own) => own,
            Err(error) => {
                self.presentation.fail(error);
                None
            }
        };
        match self.presentation.turn(now) {
            Ok(Turn::Sleep(wake)) => {
                let wake = [wake, own].into_iter().flatten().min();
                event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
                self.system.after_turn(event_loop, &mut self.presentation);
            }
            Ok(Turn::Exit { switch }) => {
                self.outcome = Ok(switch);
                event_loop.exit();
            }
            Err(error) => {
                self.outcome = Err(error);
                event_loop.exit();
            }
        }
    }
}
