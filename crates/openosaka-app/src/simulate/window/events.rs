#[cfg(any(target_os = "linux", windows))]
use openosaka_desktop::tray::{Action, Frontend, Tray};

use super::{
    ActiveEventLoop, App, ApplicationHandler, ControlFlow, DeviceEvent, DeviceId, ElementState, Event, Instant,
    KeyCode, MouseButton, MouseScrollDelta, PhysicalKey, Region, Wake, WindowEvent, WindowId, ui_click,
};
impl ApplicationHandler<Event> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(proxy) = self.tray.proxy.take() {
            let proxy = std::sync::Mutex::new(proxy);
            self.tray.icon = Tray::start(
                true,
                Frontend::Game,
                self.settings.source.clone(),
                self.tray.switch_available,
                move |action| {
                    if let Ok(proxy) = proxy.lock() {
                        let _ = proxy.send_event(Event::Tray(action));
                    }
                },
            );
        }
        if self.window.is_some() || self.splash.active.as_ref().is_some_and(|splash| splash.window.is_some()) {
            return;
        }
        // Loading already spent the whole startup time: the window would only flash.
        if self.splash.active.as_ref().is_some_and(|splash| splash.until.is_some_and(|until| Instant::now() < until)) {
            match self.open_splash(event_loop) {
                Ok(()) => return,
                Err(error) => {
                    eprintln!("warning: window.splash: the startup image is not shown ({error}); starting without it")
                }
            }
        }
        self.finish_startup(event_loop);
    }

    /// Reads the power state when it is due, paces the presentation (`App::pace`), and wakes for the next read.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.follow_power();
        self.pace(event_loop);
        self.wake_for_power(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let wake = match event {
            Event::World(wake) => wake,
            #[cfg(any(target_os = "linux", windows))]
            Event::Tray(Action::Quit) => return event_loop.exit(),
            #[cfg(any(target_os = "linux", windows))]
            Event::Tray(Action::Switch) => {
                self.switch_requested = true;
                return event_loop.exit();
            }
            #[cfg(any(target_os = "linux", windows))]
            Event::Tray(Action::Show) => {
                let splash = self.splash.active.as_ref().and_then(|splash| splash.window.as_ref());
                if let Some(window) = self.window.as_ref().or(splash) {
                    show_window(window);
                }
                return;
            }
        };
        match wake {
            Wake::Pass => {
                self.request_present();
                self.sync_presentation();
            }
            Wake::PauseApplied { request, paused } => {
                if let Some(hud) = self.hud.as_mut() {
                    // An acknowledgement of a superseded request says nothing about the panel; only the newest
                    // pause (or the startup pause, which has no request of ours) carries the numbers.
                    if paused && hud.pause_request.is_none_or(|latest| latest == request) {
                        hud.menu.values = self.shared.menu_values();
                    }
                }
                self.redraw_now();
            }
            Wake::CommandApplied { id, error } => {
                // A resolution change re-lays out the frames: nothing of the old canvas may be blended in.
                self.presentation.from = None;
                if let Some(to) = self.shared.take_reprojection()
                    && let Some(frame) = self.presentation.frame.as_mut()
                {
                    frame.scene.reproject(&to);
                }
                let pending = self.hud.as_mut().and_then(|hud| hud.pending.take_if(|(pending, _)| *pending == id));
                match (pending, error) {
                    (Some((_, setting)), None) => self.commit(setting),
                    (Some(_), Some(error)) => self.report(&error),
                    (None, Some(error)) => self.report(&error),
                    (None, None) => {}
                }
                if let Some(hud) = self.hud.as_mut()
                    && hud.menu.visible
                {
                    hud.menu.values = self.shared.menu_values().or(hud.menu.values);
                }
                self.redraw_now();
            }
            Wake::Failed(error) => self.fail(event_loop, error),
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.renderer.take();
        self.window.take();
    }

    /// Raw relative mouse motion while the window has focus: the `P` deltas that the source reads.
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device_id: DeviceId, event: DeviceEvent) {
        if self.menu_visible() {
            return;
        }
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            self.pointer.motion(dx, dy);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        if self.splash_event(event_loop, window_id, &event) {
            return;
        }
        if self.window.as_ref().is_some_and(|window| window.id() != window_id) {
            return;
        }
        let menu_visible = self.menu_visible();
        match event {
            // Native close works from every panel and dialog state: the normal exit path saves.
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer.position(position.x, position.y);
                self.refresh_cursor();
                if menu_visible {
                    let canvas = self.canvas_position((position.x, position.y));
                    let layout = self.layout();
                    if self.hud.as_mut().is_some_and(|hud| hud.menu.accepts_input() && hud.menu.hover(layout, canvas)) {
                        self.redraw_now();
                    }
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.left_button(state == ElementState::Pressed, menu_visible);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. }
                if !menu_visible && self.hud.is_some() =>
            {
                self.open_menu()
            }
            WindowEvent::MouseWheel { delta: MouseScrollDelta::LineDelta(_, lines), .. } if !menu_visible => {
                self.pointer.wheel(lines.round() as i32);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key {
                    if matches!(code, KeyCode::ShiftLeft | KeyCode::ShiftRight) {
                        self.shift = pressed;
                        if !menu_visible {
                            self.pointer.shift(pressed);
                        }
                    } else if pressed {
                        if code == KeyCode::Escape {
                            return event_loop.exit();
                        }
                        self.key_pressed(code, event.repeat, menu_visible);
                    }
                }
            }
            WindowEvent::Focused(true) => {
                // Restoring a minimized X11 window focuses it: the first chance to notice that it shows again.
                self.sync_presentation();
                self.request_present();
            }
            WindowEvent::Focused(false) => {
                self.pointer.release();
                self.cursor.rotating = false;
            }
            WindowEvent::Moved(position) => {
                // Fix: the window goes back where it was pinned.
                if let (Some(window), Some(fixed)) = (&self.window, self.fixed)
                    && position != fixed
                {
                    window.set_outer_position(fixed);
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.set_occluded(occluded);
                if !occluded {
                    self.request_present();
                }
            }
            WindowEvent::Resized(size) => self.resize(event_loop, size),
            WindowEvent::RedrawRequested => {
                self.redraw_received();
                let result = self.redraw(event_loop);
                self.awaiting_present = false;
                if let Err(error) = result {
                    self.fail(event_loop, error);
                }
            }
            _ => {}
        }
    }
}

impl App<'_, '_> {
    fn splash_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: &WindowEvent) -> bool {
        let Some(splash) = self
            .splash
            .active
            .as_mut()
            .filter(|splash| splash.window.as_ref().is_some_and(|window| window.id() == window_id))
        else {
            return false;
        };
        let result = match (event, splash.renderer.as_mut()) {
            (WindowEvent::CloseRequested, _) => {
                event_loop.exit();
                return true;
            }
            (WindowEvent::Resized(size), Some(renderer)) => renderer.resize(size.width, size.height),
            (WindowEvent::RedrawRequested, Some(renderer)) => renderer.draw(),
            _ => Ok(()),
        };
        if let Err(error) = result {
            eprintln!("warning: window.splash: {error}; starting without it");
            splash.until = Some(Instant::now());
        }
        true
    }

    fn left_button(&mut self, pressed: bool, menu_visible: bool) {
        let region = self.region();
        if pressed && region == Region::Window {
            if let (None, Some(window)) = (self.fixed, &self.window) {
                let _ = window.drag_window();
            }
            return;
        }
        if menu_visible {
            // The panel owns the click and its release; neither reaches the camera or the shop.
            if let Some(hud) = self.hud.as_mut() {
                hud.swallow_release = pressed;
            }
            if pressed && self.hud.as_ref().is_some_and(|hud| hud.menu.accepts_input()) {
                let position = self.pointer_canvas();
                let layout = self.layout();
                let outcome = self.hud.as_mut().map(|hud| hud.menu.press(layout, position)).unwrap_or_default();
                self.handle(outcome);
            }
        } else if !pressed && self.hud.as_mut().is_some_and(|hud| std::mem::take(&mut hud.swallow_release)) {
            // The release of the press that closed the panel.
        } else {
            self.cursor.rotating = pressed && region == Region::Camera;
            let surface = self.window.as_ref().map_or((0, 0), |window| window.inner_size().into());
            self.pointer
                .button(pressed, |position| ui_click(self.ui_viewport, self.viewport, surface, self.fit, position));
            self.refresh_cursor();
        }
    }

    fn resize(&mut self, event_loop: &ActiveEventLoop, size: super::PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            self.pacing.redraw_due = None;
            event_loop.set_control_flow(ControlFlow::Wait);
        } else {
            if let Some((_, presenter)) = &mut self.renderer {
                if let Err(error) = presenter.resize(size.width, size.height) {
                    return self.fail(event_loop, format!("resizing renderer: {error}"));
                }
                if let Some(warning) = presenter.take_scale_warning() {
                    eprintln!("warning: {warning}");
                }
            }
            if self.clip_mask.is_some()
                && let Err(error) = self.reshape()
            {
                self.report(&format!("window shape: {error}"));
            }
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
fn show_window(window: &winit::window::Window) {
    #[cfg(target_os = "linux")]
    {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if window.window_handle().is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_))) {
            // Wayland does not grant a client direct focus control. Ask the compositor to activate the surface.
            window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
            return;
        }
    }
    window.set_minimized(false);
    window.focus_window();
}
