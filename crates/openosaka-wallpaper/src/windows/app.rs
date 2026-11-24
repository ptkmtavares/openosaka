//! Event loop of the Windows wallpaper frontend: one borderless window per monitor, attached to the shell's wallpaper
//! host. Presentation, the pass thread, the frame cap and the pause are `presentation::Presentation`; this module
//! creates and places the windows, follows the monitors and the Explorer, and turns the shell and power notices into the
//! conditions that pause it. NOT native-verified.
use std::{
    error::Error,
    sync::Arc,
    time::{Duration, Instant},
};

use openosaka_runtime::WorldInput;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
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
use crate::common::Run;
use crate::presentation::{Event, Presentation, Surface, host, proxy};

/// Placement corrections per output before the window is left where the shell put it.
const MAX_PLACEMENT_CORRECTIONS: u8 = 4;

pub(crate) fn run(run: &Run) -> Result<bool, Box<dyn Error>> {
    crate::common::check_mode(&run.settings)?;
    let pointer = openosaka_runtime::CameraPointer::default();
    run.with_world(&pointer, |input| wallpaper(run, input))
}

fn wallpaper(run: &Run, input: WorldInput<'_>) -> Result<bool, Box<dyn Error>> {
    let event_loop = EventLoop::<Event<Notice>>::with_user_event().build()?;
    let proxy = proxy(&event_loop);
    let notice_proxy = proxy.clone();
    let _helper = ffi::Helper::create(move |notice| {
        if let Ok(proxy) = notice_proxy.lock() {
            let _ = proxy.send_event(Event::Notice(notice));
        }
    })?;
    host(run, input, event_loop, proxy, |presentation, event_loop| {
        let mut app = App::new(run, presentation);
        event_loop.run_app(&mut app)?;
        Ok(app.presentation.into_outcome())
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
    pause: Pause,
    desktop: Desktop,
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
}

impl<'a, 's> App<'a, 's> {
    fn new(run: &Run, presentation: Presentation<'a, 's, Notice>) -> Self {
        Self {
            outputs: Vec::new(),
            presentation,
            started: false,
            wanted: run.settings.wallpaper_output.clone(),
            pause: Pause {
                inputs: PauseInputs::default(),
                idle_after: (run.settings.wallpaper_idle_pause > 0)
                    .then(|| Duration::from_secs(u64::from(run.settings.wallpaper_idle_pause))),
                poll_due: Instant::now(),
            },
            desktop: Desktop {
                layout: None,
                layout_logged: None,
                attach_retry: None,
                placement_dirty: false,
                rescan: false,
            },
        }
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
            .map(|monitor| Output { surface: Surface::new(monitor.name.clone()), monitor, hwnd: 0, replaced: 0 })
            .collect();
        self.presentation.warm = false;
        self.presentation.dirty = true;
    }

    /// Creates and attaches a window for every output that has none.
    fn attach_missing(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let layout = choose_layout(&ffi::probe(), ffi::windows_build())?;
        if self.desktop.layout_logged != Some(layout) {
            eprintln!("desktop layout: {layout:?} (windows build {})", ffi::windows_build());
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
        self.presentation.dirty = true;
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
        match self.attach_missing(event_loop) {
            Ok(()) => self.desktop.attach_retry = None,
            Err(error) => match retry_delay(tries) {
                Some(delay) => {
                    eprintln!("attach failed (attempt {}): {error}; retrying in {delay:?}", tries + 1);
                    self.desktop.attach_retry = Some((now + delay, tries + 1));
                }
                None => self.presentation.fail(event_loop, format!("cannot attach to the desktop: {error}")),
            },
        }
    }

    fn drop_windows(&mut self) {
        self.presentation.release_gpu(&mut self.outputs);
        for output in &mut self.outputs {
            output.surface.window = None;
        }
        self.presentation.warm = false;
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
        self.sync_conditions();
    }

    /// Hands what the shell and the power notices say to the pause and the frame cap.
    fn sync_conditions(&mut self) {
        self.presentation.throttle.conditions = self.pause.inputs.conditions();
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
        let drawable = self.outputs.iter().any(|output| output.surface.window.is_some());
        let wake_at = [Some(self.pause.poll_due), self.desktop.attach_retry.map(|(at, _)| at)];
        self.presentation.cycle(event_loop, now, &mut self.outputs, drawable, wake_at);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event<Notice>) {
        let Some(notice) = self.presentation.handle(event_loop, event, &mut self.outputs) else { return };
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
            }
            Notice::DisplayChange => self.desktop.rescan = true,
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
                self.presentation.warm = false;
                self.desktop.attach_retry.get_or_insert((Instant::now() + Duration::from_millis(500), 0));
            }
            _ => {}
        }
    }
}
