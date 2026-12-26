#[cfg(any(target_os = "linux", windows))]
use openosaka_desktop::tray::{Action, Tray};

use super::pacing::wake_by;
use super::{
    ActiveEventLoop, App, ApplicationHandler, ControlFlow, DeviceEvent, DeviceId, ElementState, Event, Instant,
    MouseButton, MouseScrollDelta, PhysicalKey, Region, Wake, WindowEvent, WindowId,
};
use crate::simulate::input::bound_key;
use openosaka_config::reload::{Change, Group, WorldSetting};
use openosaka_config::{CameraSensitivity, Modifiers, MouseButton as Button, Trigger};
use openosaka_input::Action as Input;
use openosaka_render::scene_layout;
use winit::event::TouchPhase;

/// One scene width uses the source camera's motion scale at its 800-pixel reference width.
const CAMERA_REFERENCE_WIDTH: f64 = 800.0;
/// One scene height uses the source camera's motion scale at its 600-pixel reference height.
const CAMERA_REFERENCE_HEIGHT: f64 = 600.0;
/// Pointer displacement tolerated before a press becomes a drag, in logical pixels.
const CLICK_SLOP: f64 = 8.0;
impl ApplicationHandler<Event> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some((proxy, options)) = self.tray.start.take() {
            let proxy = std::sync::Mutex::new(proxy);
            self.tray.icon = Tray::start(options, move |action| {
                if let Ok(proxy) = proxy.lock() {
                    let _ = proxy.send_event(Event::Tray(action));
                }
            });
        }
        if self.window.is_some() || self.splash.active.as_ref().is_some_and(|splash| splash.window.is_some()) {
            return;
        }
        // Loading already spent the whole startup time: the window would only flash.
        if self.splash.active.as_ref().is_some_and(|splash| Instant::now() < splash.until) {
            match self.open_splash(event_loop) {
                Ok(()) => return,
                Err(error) => {
                    openosaka_runtime::warning!(
                        "window",
                        "window.splash: the startup image is not shown ({error}); starting without it"
                    )
                }
            }
        }
        self.finish_startup(event_loop);
    }

    /// Reads the power state when it is due, opens the menu a resting finger asked for, paces the presentation
    /// (`App::pace`), and wakes for the next of the first two.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.follow_power();
        if self.touch.take_menu_hold(Instant::now()) && !self.menu_visible() {
            self.start(Input::Menu);
        }
        self.pace(event_loop);
        self.wake_for_power(event_loop);
        if let Some(due) = self.touch.menu_due() {
            wake_by(event_loop, due);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let wake = match event {
            Event::World(wake) => wake,
            Event::Close => return event_loop.exit(),
            Event::MenuReply(reply) => {
                // The answer came from a worker thread: no input follows it, so it is drawn here.
                self.reply(reply);
                self.menu_requests(event_loop);
                self.redraw_now();
                return;
            }
            Event::SettingsChanged => {
                if self.window.is_none() || self.busy() {
                    self.reload_pending = true;
                } else {
                    self.reload_settings();
                }
                return;
            }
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
            // Only the wallpaper's tray offers a pause.
            #[cfg(any(target_os = "linux", windows))]
            Event::Tray(Action::Pause(_)) => return,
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
                if paused {
                    self.menu_paused(request);
                }
                self.redraw_now();
            }
            Wake::CommandApplied { id, error } => {
                // A resolution change re-lays out the frames: nothing of the old canvas may be blended in.
                self.presentation.from = None;
                if let Some(to) = self.shared.take_reprojection()
                    && let Some(frame) = self.presentation.frame.as_mut()
                {
                    to.apply(frame);
                }
                let pending = self.hud.as_mut().and_then(|hud| hud.pending.take_if(|(pending, _)| *pending == id));
                match (pending, error) {
                    (Some((_, setting)), None) => self.commit(setting),
                    (_, Some(error)) => self.report(&error),
                    (None, None) => {}
                }
                if let Some(hud) = self.hud.as_mut()
                    && hud.menu.visible
                {
                    hud.menu.values = self.shared.menu_values().or(hud.menu.values);
                }
                if self.reload_pending && !self.busy() {
                    self.reload_pending = false;
                    self.reload_settings();
                }
                self.redraw_now();
            }
            Wake::SettingsApplied(changes) => {
                self.settings_in_flight = false;
                self.settings_applied(changes);
                if self.reload_pending && !self.busy() {
                    self.reload_pending = false;
                    self.reload_settings();
                }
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
        if !self.camera_held
            || self.menu_visible()
            || self.touch.active()
            || self.settings.controls.camera_sensitivity != CameraSensitivity::Original
        {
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
        if self.menu_event(event_loop, &event) {
            return;
        }
        let menu_visible = self.menu_visible();
        match event {
            // Native close works from every panel and dialog state: the normal exit path saves.
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some((_, start, moved)) = self.pending_click.as_mut() {
                    let scale = self.window.as_ref().map_or(1.0, |window| window.scale_factor());
                    *moved |= (position.x - start.0).hypot(position.y - start.1) > CLICK_SLOP * scale;
                }
                if self.settings.controls.camera_sensitivity == CameraSensitivity::Relative
                    && self.camera_held
                    && !menu_visible
                    && !self.touch.active()
                    && let (Some(previous), Some(window)) = (self.pointer.last_position(), self.window.as_ref())
                {
                    let surface = window.inner_size().into();
                    if let Some(((.., width, height), _)) = scene_layout(self.viewport, surface, self.fit) {
                        self.pointer.motion(
                            (position.x - previous.0) * CAMERA_REFERENCE_WIDTH / f64::from(width),
                            (position.y - previous.1) * CAMERA_REFERENCE_HEIGHT / f64::from(height),
                        );
                    }
                }
                self.pointer.position(position.x, position.y);
                self.refresh_cursor();
                if menu_visible {
                    let canvas = self.canvas_position((position.x, position.y));
                    let (catalog, layout) = (self.catalog, self.layout());
                    if self
                        .hud
                        .as_mut()
                        .is_some_and(|hud| hud.menu.accepts_input() && hud.menu.hover(catalog, layout, canvas))
                    {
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
                if self.touch.active() {
                    return;
                }
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    _ => return,
                };
                self.trigger(event_loop, Trigger::Button(button), state == ElementState::Pressed, false, menu_visible);
            }
            WindowEvent::MouseWheel { delta, .. } if !menu_visible => {
                if let Some(direction) = self.router.zoom().map(openosaka_input::ZoomDirection::sign) {
                    match delta {
                        MouseScrollDelta::LineDelta(_, lines) => {
                            if self.settings.controls.camera_sensitivity == CameraSensitivity::Original {
                                let whole = self.notches.push(direction * f64::from(lines));
                                if whole != 0 {
                                    self.pointer.wheel(whole);
                                }
                            } else {
                                self.pointer.wheel_units(direction * f64::from(lines) * 120.0);
                            }
                        }
                        MouseScrollDelta::PixelDelta(delta) => {
                            let scale = self.window.as_ref().map_or(1.0, |window| window.scale_factor());
                            self.pointer.wheel_units(direction * delta.y / scale);
                        }
                    }
                }
            }
            WindowEvent::Touch(touch) => self.touch_event(touch, menu_visible),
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
                self.pending_click = None;
                self.camera_held = false;
                self.touch.cancel();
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
    pub(in crate::simulate) fn reload_settings(&mut self) {
        let Some(reload) = self.reload.as_mut() else { return };
        let pacing =
            if self.world.is_some() { openosaka_config::Pacing::Original } else { openosaka_config::Pacing::Modern };
        let Some(reloaded) = self.shared.read_settings(reload, pacing) else { return };
        #[cfg(any(target_os = "linux", windows))]
        if let (Some(milli), Some(icon)) = (reloaded.speed, &self.tray.icon) {
            icon.set_speed(milli);
        }
        let mut changes = reloaded.changes;
        let settings = changes.settings.clone();
        if changes.touches(Group::Render) {
            let render = openosaka_render::RenderOptions {
                own_scene: true,
                ..openosaka_render::RenderOptions::from_settings(&settings)
            };
            let result = self.renderer.as_mut().map_or(Ok(()), |(_, presenter)| {
                let result = presenter.set_render_options(render);
                if let Some(warning) = presenter.take_scale_warning() {
                    openosaka_runtime::warning!("window", "{warning}");
                }
                result
            });
            match result {
                Ok(()) => {
                    self.render = render;
                    Change::announce(&changes.take(Group::Render));
                }
                Err(error) => openosaka_runtime::warning!("window", "render settings not reloaded: {error}"),
            }
        }
        if changes.touches(Group::PresentMode) {
            let mode = settings.frame.present_mode;
            let requested = openosaka_render::PresentModeRequest::from(mode);
            let result = self.renderer.as_mut().map(|(_, presenter)| presenter.set_present_mode(requested));
            match result {
                Some(Ok(effective)) => {
                    self.present_mode = mode;
                    let requested_name = format!("{requested:?}").to_lowercase();
                    let effective_name = format!("{effective:?}").to_lowercase();
                    if requested_name == effective_name {
                        Change::announce(&changes.take(Group::PresentMode));
                    } else {
                        openosaka_runtime::warning!(
                            "window",
                            "frame.present_mode {requested_name:?} requested, {effective_name} in effect"
                        );
                    }
                }
                Some(Err(error)) => openosaka_runtime::warning!("window", "present mode not reloaded: {error}"),
                None => self.present_mode = mode,
            }
        }
        if changes.touches(Group::Layout) {
            let result = self.renderer.as_mut().map_or(Ok(()), |(_, presenter)| presenter.set_fit(settings.fit));
            match result {
                Ok(()) if self.fit != settings.fit => {
                    self.fit = settings.fit;
                    Change::announce(&changes.take(Group::Layout));
                }
                Ok(()) => {}
                Err(error) => openosaka_runtime::warning!("window", "display.fit not reloaded: {error}"),
            }
        }
        if changes.touches(Group::Input) {
            self.end(Input::Camera);
            self.end(Input::Shift);
            self.touch.cancel();
            self.pending_click = None;
            self.router.set_controls(settings.controls.clone());
            self.settings.controls = settings.controls.clone();
            self.settings.drag = settings.drag;
            Change::announce(&changes.take(Group::Input));
        }
        if changes.touches(Group::Cadence) {
            let frame = &settings.frame;
            self.power.battery = super::follows(pacing, false, frame.battery_fps).then(|| {
                let power = self.sysfs_root.clone().map_or_else(super::Power::system, super::Power::at);
                super::BatteryCap::new(power, frame.max_fps, frame.battery_fps, Instant::now())
            });
            let cap = self.power.battery.as_ref().map_or(frame.max_fps, super::BatteryCap::cap);
            self.pacing.pacer.set_interval(super::interval(cap.unwrap_or(0)));
            self.pacing.redraw_due = None;
            self.shared.set_present_interval(self.pacing.pacer.interval());
            self.presentation.interpolate = settings.interpolation;
            self.presentation.from = None;
            self.shared.set_publish_span(if settings.interpolation { super::MAX_BLEND_TICKS as u32 } else { 0 });
            Change::announce(&changes.take(Group::Cadence));
        }
        let fullscreen_changed = changes.frontend.iter().any(|change| change.name == "window.fullscreen");
        if !settings.window.clip {
            self.retry_clip = None;
        } else if fullscreen_changed
            && !self.clip
            && !changes.world.iter().any(|change| change.world() == Some(WorldSetting::Clip))
            && let Some(change) = self.retry_clip.take()
        {
            changes.world.push(change);
        }
        let mut window_applied = Vec::new();
        for change in changes.take(Group::Window) {
            use openosaka_scene::overlay::menu::MenuSetting;
            let setting = match change.name {
                "window.fix_position" => {
                    let on = settings.window.fix_position.unwrap_or(openosaka_config::DEFAULT_FIX_POSITION);
                    (on != self.fixed.is_some()).then_some(MenuSetting::Fix(on))
                }
                "window.topmost" => {
                    let on = settings.window.topmost.unwrap_or(openosaka_config::DEFAULT_TOPMOST);
                    (on != self.topmost).then_some(MenuSetting::Topmost(on))
                }
                "window.fullscreen" => {
                    self.pending_fullscreen = None;
                    let borderless = settings.window.fullscreen == openosaka_config::Fullscreen::Borderless;
                    let current = self.window.as_ref().is_some_and(|window| window.fullscreen().is_some());
                    if borderless
                        && self.clip
                        && !settings.window.clip
                        && changes.world.iter().any(|change| change.world() == Some(WorldSetting::Clip))
                    {
                        self.pending_fullscreen = Some(change);
                    } else if borderless && (self.clip || settings.window.clip) {
                        self.pending_fullscreen = Some(change);
                        openosaka_runtime::warning!(
                            "window",
                            "setting window.fullscreen not reloaded: borderless fullscreen cannot be clipped"
                        );
                    } else if borderless != current
                        && let Some(window) = self.window.as_ref()
                    {
                        window.set_fullscreen(borderless.then_some(super::WinitFullscreen::Borderless(None)));
                        self.fullscreen = settings.window.fullscreen;
                        if let Some(hud) = self.hud.as_mut() {
                            hud.menu.commit(MenuSetting::Shape(if borderless { 2 } else { 1 }));
                        }
                        window_applied.push(change);
                    }
                    continue;
                }
                _ => continue,
            };
            if let Some(setting) = setting {
                match self.try_apply(setting) {
                    Ok(true) => {
                        if let Some(hud) = self.hud.as_mut() {
                            hud.menu.commit(setting);
                        }
                        window_applied.push(change);
                    }
                    Ok(false) => {
                        openosaka_runtime::warning!("window", "setting {} not reloaded: change is pending", change.name)
                    }
                    Err(error) => {
                        openosaka_runtime::warning!("window", "setting {} not reloaded: {error}", change.name)
                    }
                }
            }
        }
        Change::announce(&window_applied);
        Change::announce(&changes.take(Group::Menu));
        let clip_change = changes.world.iter().any(|change| change.world() == Some(WorldSetting::Clip));
        let resolution_change = changes.world.iter().any(|change| change.world() == Some(WorldSetting::Resolution));
        let target_clip = if clip_change { settings.window.clip } else { self.clip };
        let preflight = if target_clip && (clip_change || resolution_change) {
            self.window.as_ref().ok_or_else(|| "there is no window".to_owned()).and_then(|window| {
                // What the settings ask for, not what the window reports: leaving full screen takes a while.
                if clip_change && settings.window.fullscreen == openosaka_config::Fullscreen::Borderless {
                    return Err("borderless fullscreen cannot be clipped".to_owned());
                }
                if clip_change && !self.can_clip(window) {
                    return Err("Window&Clip is not supported by this window system".to_owned());
                }
                let config = if resolution_change {
                    settings.resolution.unwrap_or(openosaka_config::DEFAULT_WINDOW_CONFIG)
                } else {
                    self.config
                };
                let canvas =
                    openosaka_runtime::window_size_for(i32::from(config), true).map_err(|error| error.to_string())?;
                openosaka_runtime::clip_mask(self.content, canvas).map(|_| ()).map_err(|error| error.to_string())
            })
        } else {
            Ok(())
        };
        if let Err(error) = preflight {
            let reject_resolution = self.clip || !clip_change;
            changes.world.retain(|change| {
                if change.world() == Some(WorldSetting::Clip)
                    || (reject_resolution && change.world() == Some(WorldSetting::Resolution))
                {
                    openosaka_runtime::warning!("window", "setting {} not reloaded: {error}", change.name);
                    if change.world() == Some(WorldSetting::Clip) {
                        self.retry_clip = Some(change.clone());
                    }
                    false
                } else {
                    true
                }
            });
        }
        if clip_change && changes.world.iter().any(|change| change.world() == Some(WorldSetting::Clip)) {
            self.retry_clip = None;
        }
        let world_changed = !changes.world.is_empty();
        if world_changed {
            if let Some(world) = self.world.as_deref_mut() {
                let applied = self.shared.apply_settings(
                    world,
                    openosaka_runtime::Applied { settings: Box::new(changes.settings), changes: changes.world },
                );
                self.settings_applied(applied);
            } else {
                self.settings_in_flight = true;
                if let Err(error) = self.shared.send_settings(changes.settings, changes.world) {
                    self.settings_in_flight = false;
                    self.pending_fullscreen = None;
                    openosaka_runtime::warning!("window", "world settings not reloaded: {error}");
                }
            }
        }
        if !world_changed {
            self.menu_applied(&settings);
        }
        self.redraw_now();
    }

    fn settings_applied(&mut self, applied: openosaka_runtime::Applied) {
        let mut canvas_presented = true;
        let resolution = applied.changes.iter().any(|change| change.world() == Some(WorldSetting::Resolution));
        let clip = applied.changes.iter().any(|change| change.world() == Some(WorldSetting::Clip));
        if resolution || clip {
            self.presentation.from = None;
            if let Some(to) = self.shared.take_reprojection()
                && let Some(frame) = self.presentation.frame.as_mut()
            {
                to.apply(frame);
            }
            let config = if resolution {
                applied.settings.resolution.unwrap_or(openosaka_config::DEFAULT_WINDOW_CONFIG)
            } else {
                self.config
            };
            let clipped = if clip { applied.settings.window.clip } else { self.clip };
            let presented = match self.sync_canvas(config, clipped) {
                Ok(()) => true,
                Err(error) => {
                    openosaka_runtime::warning!(
                        "window",
                        "canvas settings applied by the game but not presented: {error}"
                    );
                    false
                }
            };
            canvas_presented = presented;
            if presented && let Some(hud) = self.hud.as_mut() {
                if resolution {
                    hud.menu.commit(openosaka_scene::overlay::menu::MenuSetting::Resolution(config));
                }
                if clip {
                    let fullscreen = self.window.as_ref().is_some_and(|window| window.fullscreen().is_some());
                    hud.menu.commit(openosaka_scene::overlay::menu::MenuSetting::Shape(if clipped {
                        0
                    } else if fullscreen {
                        2
                    } else {
                        1
                    }));
                }
            }
        }
        if clip
            && !applied.settings.window.clip
            && canvas_presented
            && !self.clip
            && let Some(window) = self.window.as_ref()
            && let Some(change) = self.pending_fullscreen.take()
        {
            window.set_fullscreen(Some(super::WinitFullscreen::Borderless(None)));
            self.fullscreen = openosaka_config::Fullscreen::Borderless;
            if let Some(hud) = self.hud.as_mut() {
                hud.menu.commit(openosaka_scene::overlay::menu::MenuSetting::Shape(2));
            }
            Change::announce(&[change]);
        }
        for change in applied.changes {
            let setting = match change.world() {
                Some(WorldSetting::Camera) => Some(openosaka_scene::overlay::menu::MenuSetting::Camera(
                    applied.settings.game.camera_auto.unwrap_or(openosaka_config::DEFAULT_CAMERA_AUTO),
                )),
                Some(WorldSetting::Hirahira) => Some(openosaka_scene::overlay::menu::MenuSetting::Hirahira(
                    applied.settings.game.hirahira.unwrap_or(openosaka_config::DEFAULT_HIRAHIRA),
                )),
                Some(WorldSetting::Sound) => Some(openosaka_scene::overlay::menu::MenuSetting::Sound(
                    applied.settings.audio.enabled.unwrap_or(openosaka_config::DEFAULT_AUDIO),
                )),
                _ => None,
            };
            if let Some(setting) = setting
                && let Some(hud) = self.hud.as_mut()
            {
                hud.menu.commit(setting);
            }
        }
        self.menu_applied(&applied.settings);
        self.redraw_now();
    }

    /// A tap is committed only after the gesture has ended; a finger that rests opens the menu (`about_to_wait`).
    fn touch_event(&mut self, touch: winit::event::Touch, menu_visible: bool) {
        let Some(window) = self.window.as_ref() else { return };
        let surface: (u32, u32) = window.inner_size().into();
        let scale = window.scale_factor();
        if touch.phase == TouchPhase::Cancelled {
            self.touch.cancel();
            self.pointer.release();
            return;
        }
        let Some(((x, y, width, height), _)) = scene_layout(self.viewport, surface, self.fit) else { return };
        if touch.phase == TouchPhase::Started
            && !self.touch.active()
            && !(touch.location.x >= f64::from(x)
                && touch.location.y >= f64::from(y)
                && touch.location.x < f64::from(x + width)
                && touch.location.y < f64::from(y + height))
        {
            return;
        }
        let at = (touch.location.x, touch.location.y);
        let gesture = self.touch.event(touch.id, touch.phase, at, scale, Instant::now());
        if menu_visible {
            if let Some((start, end)) = gesture.tap
                && self.canvas_position(start).is_some()
                && self.canvas_position(end).is_some()
            {
                self.pointer.position(end.0, end.1);
                if self.region() != Region::Window {
                    self.panel_press();
                    if let Some(hud) = self.hud.as_mut() {
                        hud.swallow_release = false;
                    }
                }
            }
            return;
        }
        if self.settings.drag.camera_rotation {
            if let Some(hold) = gesture.hold {
                self.pointer.hold(hold);
            }
            if let Some((dx, dy)) = gesture.motion {
                self.pointer.motion(
                    dx * CAMERA_REFERENCE_WIDTH / f64::from(width),
                    dy * CAMERA_REFERENCE_HEIGHT / f64::from(height),
                );
            }
        }
        self.pointer.wheel_units(gesture.zoom);
        if let Some((start, end)) = gesture.tap
            && let (Some(start), Some(end)) = (self.canvas_position(start), self.canvas_position(end))
        {
            self.click_without_drag(start, end);
        }
    }

    /// A press and release of the game that stayed put: the TV shop takes one inside its screen, and the world tests
    /// every one against the actor.
    fn click_without_drag(&self, start: (i32, i32), end: (i32, i32)) {
        if openosaka_sim::shop::Shop::hit_test(start, self.ui_viewport)
            && openosaka_sim::shop::Shop::hit_test(end, self.ui_viewport)
        {
            self.pointer.scripted_click(end.0, end.1);
        }
        self.pointer.tap(end.0, end.1);
    }

    /// Runs the game at `milli` thousandths of the original's speed and marks it in the tray menu.
    pub(in crate::simulate) fn set_speed(&mut self, milli: u32) {
        self.shared.set_speed_milli(milli);
        eprintln!("speed {}", openosaka_desktop::speed_label(milli));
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
            openosaka_runtime::warning!("window", "window.splash: {error}; starting without it");
            splash.until = Instant::now();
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
            if self.pending_click.as_ref().is_some_and(|(key, _, _)| *key == trigger)
                && let Some((_, start, moved)) = self.pending_click.take()
                && !moved
                && !menu_visible
                && let (Some(start), Some(end)) = (self.canvas_position(start), self.pointer_canvas())
            {
                self.click_without_drag(start, end);
            }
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
                if input == Input::Shop {
                    if self.region() != Region::Window
                        && let Some(position) = self.pointer.last_position()
                    {
                        self.pending_click = Some((trigger, position, false));
                    }
                } else {
                    self.start(input);
                }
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
            let (catalog, layout) = (self.catalog, self.layout());
            let outcome = self.hud.as_mut().map(|hud| hud.menu.press(catalog, layout, position)).unwrap_or_default();
            self.handle(outcome);
        }
    }

    /// An input of the game starts, with the menu closed.
    fn start(&mut self, input: Input) {
        match input {
            // Handled before any other input of the same trigger.
            Input::Exit => {}
            Input::Menu => {
                self.touch.cancel();
                self.pending_click = None;
                self.camera_held = false;
                if self.hud.is_some() {
                    self.open_menu();
                } else if self.menu.is_some() {
                    self.open_openosaka_menu();
                }
            }
            Input::Camera => {
                let region = self.region();
                if region == Region::Window {
                    self.drag_window();
                    return;
                }
                if !self.settings.drag.camera_rotation {
                    return;
                }
                self.cursor.rotating = region == Region::Camera;
                self.camera_held = true;
                self.pointer.hold(true);
                self.refresh_cursor();
            }
            Input::Shop => {}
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
                self.camera_held = false;
                self.cursor.rotating = false;
                self.pointer.hold(false);
                self.refresh_cursor();
            }
            Input::Shift => self.pointer.shift(false),
            Input::Exit | Input::Menu | Input::Shop | Input::Speed | Input::Report => {}
        }
    }

    /// The window moves with the pointer (not while Fix pins it).
    pub(super) fn drag_window(&self) {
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
            self.redraw_now();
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
