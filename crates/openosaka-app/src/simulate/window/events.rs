#[cfg(any(target_os = "linux", windows))]
use openosaka_desktop::tray::{Action, Frontend, Options as TrayOptions, SpeedMenu, Tray};

use super::{
    ActiveEventLoop, App, ApplicationHandler, ControlFlow, DeviceEvent, DeviceId, ElementState, Event, Instant,
    MouseButton, MouseScrollDelta, PhysicalKey, Region, Wake, WindowEvent, WindowId,
};
use crate::simulate::input::bound_key;
use openosaka_config::{Modifiers, MouseButton as Button, Trigger};
use openosaka_input::Action as Input;
use openosaka_render::ui_pixel;
impl ApplicationHandler<Event> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(proxy) = self.tray.proxy.take() {
            let proxy = std::sync::Mutex::new(proxy);
            self.tray.icon = Tray::start(
                TrayOptions {
                    enabled: true,
                    frontend: Frontend::Game,
                    settings: self.settings.source.clone(),
                    saves_dir: self.tray.saves_dir.clone(),
                    reports_dir: self.tray.reports_dir.clone(),
                    switch_available: self.tray.switch_available,
                    speed: self
                        .tray
                        .speed_presets
                        .clone()
                        .map(|presets| SpeedMenu { presets, current: self.shared.speed_milli() }),
                },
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
            Event::Tray(Action::Speed(milli)) => {
                self.set_speed(milli);
                return;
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
            WindowEvent::ModifiersChanged(modifiers) => {
                let held = modifiers.state();
                self.router.set_modifiers(Modifiers {
                    shift: held.shift_key(),
                    ctrl: held.control_key(),
                    alt: held.alt_key(),
                });
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    _ => return,
                };
                self.trigger(event_loop, Trigger::Button(button), state == ElementState::Pressed, false, menu_visible);
            }
            WindowEvent::MouseWheel { delta: MouseScrollDelta::LineDelta(_, lines), .. } if !menu_visible => {
                if let Some(direction) = self.router.zoom() {
                    let whole = self.notches.push(direction * f64::from(lines));
                    if whole != 0 {
                        self.pointer.wheel(whole);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let pressed = event.state == ElementState::Pressed;
                    if let Some(key) = bound_key(code) {
                        self.trigger(event_loop, Trigger::Key(key), pressed, event.repeat, menu_visible);
                    }
                    if pressed && menu_visible {
                        self.menu_key_pressed(code, event.repeat);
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
                self.router.set_modifiers(Modifiers::NONE);
                self.notches.clear();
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
    /// Runs the game at `milli` thousandths of the original's speed and marks it in the tray menu.
    pub(in crate::simulate) fn set_speed(&mut self, milli: u32) {
        self.shared.set_speed_milli(milli);
        println!("speed x{}", f64::from(milli) / 1000.0);
        #[cfg(any(target_os = "linux", windows))]
        if let Some(icon) = &self.tray.icon {
            icon.set_speed(milli);
        }
    }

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

    /// A key or a mouse button went down or up. Exit works in every state, the menu panel owns the left button while it
    /// is open, and with the menu closed the inputs `[controls]` bind to the trigger start (or, on a release, end).
    fn trigger(
        &mut self,
        event_loop: &ActiveEventLoop,
        trigger: Trigger,
        pressed: bool,
        repeat: bool,
        menu_visible: bool,
    ) {
        let left = trigger == Trigger::Button(Button::Left);
        if !pressed {
            // The release of the press that closed the panel belongs to the panel, and so does one while it is open.
            let swallowed = left && self.hud.as_mut().is_some_and(|hud| std::mem::take(&mut hud.swallow_release));
            if !swallowed && !menu_visible {
                for input in self.router.released(trigger).iter() {
                    self.end(input);
                }
            }
            return;
        }
        let inputs = self.router.pressed(trigger);
        if inputs.contains(Input::Exit) {
            return event_loop.exit();
        }
        if menu_visible {
            if left {
                self.panel_press();
            }
        } else if !repeat {
            for input in inputs.iter() {
                self.start(input);
            }
        }
    }

    /// A left press with the menu open: the panel owns it (and its release), neither reaches the camera or the shop.
    /// Outside the panel it still moves the window.
    fn panel_press(&mut self) {
        if self.region() == Region::Window {
            self.drag_window();
            return;
        }
        if let Some(hud) = self.hud.as_mut() {
            hud.swallow_release = true;
        }
        if self.hud.as_ref().is_some_and(|hud| hud.menu.accepts_input()) {
            let position = self.pointer_canvas();
            let layout = self.layout();
            let outcome = self.hud.as_mut().map(|hud| hud.menu.press(layout, position)).unwrap_or_default();
            self.handle(outcome);
        }
    }

    /// An input of the game starts, with the menu closed.
    fn start(&mut self, input: Input) {
        match input {
            // Handled before any other input of the same trigger.
            Input::Exit => {}
            Input::Menu => {
                if self.hud.is_some() {
                    self.open_menu();
                }
            }
            Input::Camera => {
                let region = self.region();
                if region == Region::Window {
                    self.drag_window();
                    return;
                }
                self.cursor.rotating = region == Region::Camera;
                self.pointer.hold(true);
                self.refresh_cursor();
            }
            Input::Shop => {
                // A press in the window's move area is a drag of the window, never a click.
                if self.region() != Region::Window {
                    let surface = self.window.as_ref().map_or((0, 0), |window| window.inner_size().into());
                    self.pointer
                        .click(|position| ui_pixel(self.ui_viewport, self.viewport, surface, self.fit, position));
                }
            }
            Input::Shift => self.pointer.shift(true),
            Input::Speed => {
                if self.world.is_none() {
                    self.cycle_speed();
                }
            }
            Input::Report => {
                if self.journal.is_some() {
                    self.pending_mark = true;
                    // The mark is taken by the next present, which must not wait for the next game update.
                    self.redraw_now();
                }
            }
        }
    }

    /// A held input of the game ends.
    fn end(&mut self, input: Input) {
        match input {
            Input::Camera => {
                self.cursor.rotating = false;
                self.pointer.hold(false);
                self.refresh_cursor();
            }
            Input::Shift => self.pointer.shift(false),
            Input::Exit | Input::Menu | Input::Shop | Input::Speed | Input::Report => {}
        }
    }

    /// The window moves with the pointer (not while Fix pins it).
    fn drag_window(&self) {
        if let (None, Some(window)) = (self.fixed, &self.window) {
            let _ = window.drag_window();
        }
    }

    /// A size change only marks the window: the presenter follows once, with the final size, at the next redraw, however
    /// many size changes a border drag sent since the previous frame.
    fn resize(&mut self, event_loop: &ActiveEventLoop, size: super::PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            self.pacing.redraw_due = None;
            event_loop.set_control_flow(ControlFlow::Wait);
        } else {
            self.resize_pending = true;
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
