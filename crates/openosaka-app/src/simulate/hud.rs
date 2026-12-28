use std::time::Instant;

use openosaka_config::{Change, LOGICAL_VIEWPORT_HEIGHT, Publication, SettingsWriteError, UiScale};
use openosaka_render::{Cut, Presenter, present_rect, ui_pixel};
use openosaka_runtime::{ClipMask, MenuCommand, clip_mask, window_size_for};
use openosaka_scene::overlay::menu::{MenuScene, MenuSetting, source_scale as menu_source_scale};
use openosaka_scene::scene::SceneAssets;
use winit::{
    dpi::PhysicalSize,
    window::{Fullscreen as WinitFullscreen, Window, WindowLevel},
};

use crate::menu::{Action, Layout, Menu, Outcome};
use crate::shape::{self, Shaping};

use super::window::App;
use super::{QUIT_DELAY, TITLE, can_place_window};

/// Cuts `window` to `mask` over the `canvas` it presents. A see-through window is cut by its `presenter`; without one
/// yet, the cut is made when the renderer is.
pub(super) fn cut(
    window: &Window,
    mask: &ClipMask,
    canvas: (u32, u32),
    presenter: Option<&mut Presenter>,
) -> Result<(), String> {
    let shaping =
        shape::shaping(window).ok_or_else(|| "Window&Clip is not supported by this window system".to_owned())?;
    let size = window.inner_size();
    let (x, y, width, height) = present_rect(canvas, (size.width, size.height))
        .ok_or_else(|| "window shape needs a nonzero canvas and surface".to_owned())?;
    let mut rectangles = mask.rectangles((width, height));
    for (rect_x, rect_y, _, _) in &mut rectangles {
        *rect_x += x;
        *rect_y += y;
    }
    match shaping {
        Shaping::Native => shape::set(window, Some(&rectangles)),
        Shaping::SeeThrough => {
            window.set_transparent(true);
            let Some(presenter) = presenter else { return Ok(()) };
            presenter
                .set_cutout(Some(Cut { size: (size.width, size.height), visible: &rectangles }))
                .map_err(|error| error.to_string())
        }
    }
}

/// The optional original panel and everything its controls need besides the menu state.
pub(super) struct Hud<'s> {
    pub(super) scene: MenuScene<'s>,
    pub(super) assets: &'s SceneAssets,
    pub(super) menu: Menu,
    /// Newest pause request id; acknowledgements of older ids are stale.
    pub(super) pause_request: Option<u64>,
    /// A control sent to the pass thread, committed when its acknowledgement arrives.
    pub(super) pending: Option<(u64, MenuSetting)>,
    /// Quit confirmed: the panel is gone, the process closes at this instant.
    pub(super) quit_at: Option<Instant>,
    /// The press that the panel consumed must not reach the camera or shop through its release.
    pub(super) swallow_release: bool,
}

/// Outcome of a failed settings write: what the file holds is told, never flattened into one error string.
pub(super) enum Persist {
    /// The previous file is untouched.
    Rejected(String),
    /// The new content is in place; only a follow-up step (directory sync, stage cleanup) failed.
    Published(String),
    /// The replace outcome is unknown (Windows); never retried.
    Unverified(String),
}

impl From<SettingsWriteError> for Persist {
    fn from(error: SettingsWriteError) -> Self {
        let message = error.to_string();
        match error {
            SettingsWriteError::Io { publication: Publication::Published, .. } => Self::Published(message),
            SettingsWriteError::Io { publication: Publication::StateUnverified, .. } => Self::Unverified(message),
            _ => Self::Rejected(message),
        }
    }
}

impl std::fmt::Display for Persist {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Rejected(message) | Self::Published(message) | Self::Unverified(message)) = self;
        f.write_str(message)
    }
}

impl App<'_, '_> {
    /// Writes `changes` to the modern settings file (source or default path) and adopts the result with the CLI
    /// overrides on top. Nothing is written when the whole document would be invalid.
    pub(super) fn persist(&mut self, changes: &[(&str, &str)]) -> Result<(), Persist> {
        let edits: Vec<Change<'_>> = changes.iter().map(|(key, value)| Change::Set(key, value)).collect();
        let written = self.settings.update(&edits, &self.protected).map_err(Persist::from)?;
        // The file is already published here; the overrides were validated at startup, so this only fails when the
        // new file makes them collide (a cross-key rule), and the session keeps its previous settings.
        self.settings =
            written.with_overrides(&self.overrides).map_err(|error| Persist::Published(error.to_string()))?;
        if let Some(reload) = self.reload.as_mut() {
            reload.observe_write(&self.settings, changes);
        }
        Ok(())
    }

    /// A visible failure or notice: stderr and the window title (no text renderer exists in the original panel).
    pub(super) fn report(&self, message: &str) {
        openosaka_runtime::warning!("window", "{message}");
        if let Some(window) = &self.window {
            window.set_title(&format!("{TITLE} - {message}"));
        }
    }

    /// Holds or releases the game. Modern: an acknowledged request to the pass thread; original: local. Game input
    /// is dropped either way.
    pub(super) fn set_paused(&mut self, paused: bool) {
        self.pointer.drain();
        if let Some(world) = self.world.as_deref_mut() {
            self.paused = paused;
            #[cfg(feature = "audio")]
            world.set_audio_paused(paused);
            if paused {
                if let Some(hud) = self.hud.as_mut() {
                    hud.menu.values = Some(world.menu_values());
                }
            } else {
                self.awaiting_present = false;
            }
            return;
        }
        let id = self.shared.request_pause(paused);
        if let Some(host) = self.menu.as_mut() {
            host.pause_request = Some(id);
        }
        if let Some(hud) = self.hud.as_mut() {
            hud.pause_request = Some(id);
            if paused {
                // The numbers are read at the acknowledged boundary; until then they are unknown.
                hud.menu.values = None;
            }
        }
    }

    /// Sends a menu sound cue (audible while paused). A full queue only loses the sound.
    pub(super) fn cue(&mut self, key: &'static str) {
        self.send_menu_sound(MenuCommand::Cue(key));
    }

    pub(super) fn interface_cue(&mut self, name: &'static str) {
        self.send_menu_sound(MenuCommand::InterfaceCue(name));
    }

    fn send_menu_sound(&mut self, command: MenuCommand) {
        match self.world.as_deref_mut() {
            Some(world) => {
                let _ = world.apply_menu(command);
            }
            None => {
                let _ = self.shared.send_command(command);
            }
        }
    }

    pub(super) fn open_menu(&mut self) {
        let Some(hud) = self.hud.as_mut() else { return };
        let outcome = hud.menu.open();
        self.set_paused(true);
        self.cursor.rotating = false;
        self.refresh_cursor();
        self.handle(outcome);
    }

    pub(super) fn resume(&mut self) {
        let Some(hud) = self.hud.as_mut() else { return };
        hud.menu.close();
        self.set_paused(false);
        self.refresh_cursor();
        self.redraw_now();
    }

    pub(super) fn handle(&mut self, outcome: Outcome) {
        if let Some(cue) = outcome.cue {
            self.cue(cue);
        }
        match outcome.action {
            Some(Action::Apply(setting)) => self.apply_setting(setting),
            Some(Action::Resume) => self.resume(),
            Some(Action::Quit) => {
                if let Some(hud) = self.hud.as_mut() {
                    hud.menu.close();
                    hud.quit_at = Some(Instant::now() + QUIT_DELAY);
                }
            }
            Some(Action::Initialize) => match self.persist(&[("game.initialize", "on")]) {
                Ok(()) => {
                    let message = "Initialize queued: the next start begins from the original fresh state";
                    eprintln!("openosaka: {message}");
                    if let Some(window) = &self.window {
                        window.set_title(&format!("{TITLE} - {message}"));
                    }
                }
                Err(error @ Persist::Published(_)) => self
                    .report(&format!("Initialize is queued (written), but the write was not fully durable: {error}")),
                Err(error @ Persist::Unverified(_)) => self.report(&format!(
                    "Initialize: whether it was queued is unknown (not retried; check the settings file): {error}"
                )),
                Err(error @ Persist::Rejected(_)) => self.report(&format!("Initialize was not queued: {error}")),
            },
            None => {}
        }
        if outcome.redraw {
            self.redraw_now();
        }
    }

    /// Applies a control to its real owner. A failure leaves the star where it was and is reported.
    pub(super) fn apply_setting(&mut self, setting: MenuSetting) {
        match self.try_apply(setting) {
            Ok(true) => self.commit(setting),
            Ok(false) => {}
            Err(message) => self.report(&message),
        }
    }

    /// `Ok(true)`: applied now; `Ok(false)`: queued for the pass thread, committed on its acknowledgement.
    pub(super) fn try_apply(&mut self, setting: MenuSetting) -> Result<bool, String> {
        let window = self.window.clone().ok_or("there is no window")?;
        let placeable = || {
            if can_place_window(&window) {
                Ok(())
            } else {
                Err("this window system does not let a client place or raise its window (it needs X11 or Windows)"
                    .to_owned())
            }
        };
        if self.settings_in_flight && matches!(setting, MenuSetting::Shape(_) | MenuSetting::Resolution(_)) {
            return Err("the previous change is still being applied".into());
        }
        match setting {
            MenuSetting::Resolution(value) => self.queue(MenuCommand::Resolution(value), setting),
            // Window changes happen only once the owner accepted the change (`commit`); nothing is touched here.
            MenuSetting::Shape(0) => {
                if self.busy() {
                    return Err("the previous change is still being applied".into());
                }
                if !self.can_clip(&window) {
                    return Err("Window&Clip is not supported by this window system".into());
                }
                // The content must hold the mask of the target canvas before anything changes.
                let canvas = window_size_for(i32::from(self.config), true).map_err(|error| error.to_string())?;
                clip_mask(self.content, canvas).map_err(|error| error.to_string())?;
                self.queue(MenuCommand::Clip(true), setting)
            }
            MenuSetting::Shape(_) => {
                if self.busy() {
                    return Err("the previous change is still being applied".into());
                }
                if self.clip { self.queue(MenuCommand::Clip(false), setting) } else { Ok(true) }
            }
            MenuSetting::Fix(on) => {
                if on {
                    placeable()?;
                    let position =
                        window.outer_position().map_err(|error| format!("reading the window position: {error}"))?;
                    self.fixed = Some(position);
                } else {
                    self.fixed = None;
                }
                Ok(true)
            }
            MenuSetting::Topmost(on) => {
                placeable()?;
                window.set_window_level(if on { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
                self.topmost = on;
                Ok(true)
            }
            MenuSetting::Camera(on) => self.queue(MenuCommand::Camera(on), setting),
            MenuSetting::Hirahira(on) => self.queue(MenuCommand::Hirahira(on), setting),
            MenuSetting::Sound(on) => self.queue(MenuCommand::Sound(on), setting),
        }
    }

    /// Whether a control is still waiting for the pass thread's acknowledgement (modern pacing only).
    pub(super) fn busy(&self) -> bool {
        self.settings_in_flight || self.hud.as_ref().is_some_and(|hud| hud.pending.is_some())
    }

    pub(super) fn queue(&mut self, command: MenuCommand, setting: MenuSetting) -> Result<bool, String> {
        if let Some(world) = self.world.as_deref_mut() {
            world.apply_menu(command).map_err(|error| error.to_string())?;
            if matches!(command, MenuCommand::Resolution(_) | MenuCommand::Clip(_)) {
                let to = world.canvas_move().map_err(|error| error.to_string())?;
                if let Some(frame) = self.presentation.frame.as_mut() {
                    to.apply(frame);
                }
            }
            return Ok(true);
        }
        if self.busy() {
            return Err("the previous change is still being applied".into());
        }
        let hud = self.hud.as_mut().ok_or("no menu")?;
        let id = self.shared.send_command(command).map_err(|error| error.to_string())?;
        hud.pending = Some((id, setting));
        Ok(false)
    }

    /// The runtime already switched `WindowConfig` / `Window&Clip`: follow with the presentation canvas, the UI
    /// viewport, the window's client size (not fullscreen, as the original resizes its window) and the shape.
    pub(super) fn sync_canvas(&mut self, config: u8, clip: bool) -> Result<(), String> {
        let canvas = window_size_for(i32::from(config), clip).map_err(|error| error.to_string())?;
        self.apply_canvas_clip(canvas, clip)?;
        if let Some((_, presenter)) = self.renderer.as_mut() {
            if let Err(error) = presenter.set_canvas(canvas) {
                let error = format!("canvas {}x{}: {error}", canvas.0, canvas.1);
                if let Err(restore) = presenter.set_canvas(self.viewport) {
                    openosaka_runtime::warning!("window", "restoring the canvas: {restore}");
                }
                if let Err(restore) = self.apply_canvas_clip(self.viewport, self.clip) {
                    openosaka_runtime::warning!("window", "restoring the window shape: {restore}");
                }
                return Err(error);
            }
            if let Some(warning) = presenter.take_scale_warning() {
                openosaka_runtime::warning!("window", "{warning}");
            }
        }
        (self.config, self.clip) = (config, clip);
        self.viewport = canvas;
        self.ui_viewport = self.visual.ui_viewport(canvas);
        if let Some(window) = self.window.as_ref().filter(|window| window.fullscreen().is_none())
            && window.request_inner_size(PhysicalSize::new(canvas.0, canvas.1)).is_some()
        {
            // Applied at once, as on Wayland: no `Resized` follows, so the next redraw follows the size itself.
            self.resize_pending = true;
        }
        Ok(())
    }

    /// Loads and installs the clipper mask, or removes a shape this run installed and restores decorations.
    /// On enable, shaping uses the undecorated client origin and restores decorations if shape installation fails.
    pub(super) fn apply_clip(&mut self) -> Result<(), String> {
        self.apply_canvas_clip(self.viewport, self.clip)
    }

    fn apply_canvas_clip(&mut self, canvas: (u32, u32), clipped: bool) -> Result<(), String> {
        let Some(window) = self.window.clone() else { return Ok(()) };
        if !clipped {
            if self.shaped {
                self.uncut(&window)?;
            }
            self.shaped = false;
            self.clip_mask = None;
            window.set_decorations(true);
            return Ok(());
        }
        let mask = clip_mask(self.content, canvas).map_err(|error| error.to_string())?;
        let was_decorated = window.is_decorated();
        window.set_decorations(false);
        let presenter = self.renderer.as_mut().map(|(_, presenter)| presenter);
        if let Err(error) = cut(&window, &mask, canvas, presenter) {
            window.set_decorations(was_decorated);
            return Err(error);
        }
        self.clip_mask = Some(mask);
        self.shaped = true;
        Ok(())
    }

    /// Installs the mask scaled to the window's current client size (also after every resize).
    pub(super) fn reshape(&mut self) -> Result<(), String> {
        let (Some(window), Some(mask)) = (self.window.as_ref(), self.clip_mask.as_ref()) else { return Ok(()) };
        let presenter = self.renderer.as_mut().map(|(_, presenter)| presenter);
        cut(window, mask, self.viewport, presenter)?;
        self.shaped = true;
        Ok(())
    }

    /// Whether `window` can be cut to the clip mask: the window system shapes it, or the renderer can make it
    /// see-through, which only one that exists can deny.
    pub(super) fn can_clip(&self, window: &Window) -> bool {
        match shape::shaping(window) {
            Some(Shaping::Native) => true,
            Some(Shaping::SeeThrough) => {
                self.renderer.as_ref().is_none_or(|(_, presenter)| presenter.can_see_through())
            }
            None => false,
        }
    }

    /// Gives `window` its whole rectangle back.
    fn uncut(&mut self, window: &Window) -> Result<(), String> {
        match shape::shaping(window) {
            Some(Shaping::SeeThrough) => {
                if let Some((_, presenter)) = self.renderer.as_mut() {
                    presenter.set_cutout(None).map_err(|error| error.to_string())?;
                }
                window.set_transparent(false);
                Ok(())
            }
            Some(Shaping::Native) | None => shape::set(window, None),
        }
    }

    /// The owner accepted `setting`: move the star and write it to the modern settings file. A write failure is
    /// reported; the session keeps the applied value.
    pub(super) fn commit(&mut self, setting: MenuSetting) {
        if let Some(hud) = self.hud.as_mut() {
            hud.menu.commit(setting);
        }
        // The owner accepted the change: only now does the real window follow (fullscreen before the canvas resize).
        if let (MenuSetting::Shape(mode), Some(window)) = (setting, self.window.as_ref()) {
            window.set_fullscreen((mode == 2).then_some(WinitFullscreen::Borderless(None)));
        }
        let canvas = match setting {
            MenuSetting::Resolution(value) => Some((value, self.clip)),
            MenuSetting::Shape(mode) if (mode == 0) != self.clip => Some((self.config, mode == 0)),
            _ => None,
        };
        if let Some((config, clip)) = canvas
            && let Err(error) = self.sync_canvas(config, clip)
        {
            self.report(&format!("{setting:?} applied by the game but not presented: {error}"));
        }
        let on = |value: bool| if value { "on" } else { "off" };
        let pairs: Vec<(&str, &str)> = match setting {
            MenuSetting::Resolution(value) => {
                let Some(name) = ["small", "medium", "big"].get(usize::from(value)) else {
                    self.report(&format!("unknown resolution {value}"));
                    return;
                };
                vec![("display.resolution", name)]
            }
            MenuSetting::Shape(mode) => match openosaka_config::WindowMode::try_from(mode) {
                Ok(mode) => mode.pairs().to_vec(),
                Err(error) => {
                    self.report(&error.to_string());
                    return;
                }
            },
            MenuSetting::Fix(value) => vec![("window.fix_position", on(value))],
            MenuSetting::Topmost(value) => vec![("window.topmost", on(value))],
            MenuSetting::Camera(value) => vec![("game.camera", if value { "auto" } else { "manual" })],
            MenuSetting::Hirahira(value) => vec![("game.hirahira", on(value))],
            MenuSetting::Sound(value) => vec![("audio.enabled", on(value))],
        };
        if let Err(error) = self.persist(&pairs) {
            let what = match &error {
                Persist::Published(_) => "applied and written, but the write was not fully durable",
                Persist::Unverified(_) => "applied; whether it was saved is unknown (not retried)",
                Persist::Rejected(_) => "applied for this session but not saved",
            };
            self.report(&format!("{setting:?} {what}: {error}"));
        }
        self.redraw_now();
    }

    /// Applies the fix/topmost settings once the window exists. Unsupported on this window system: reported, and
    /// the controls stay off.
    pub(super) fn apply_startup_window_settings(&mut self) {
        for (wanted, setting) in
            [(self.startup_fix, MenuSetting::Fix(true)), (self.startup_topmost, MenuSetting::Topmost(true))]
        {
            if !wanted {
                continue;
            }
            match self.try_apply(setting) {
                Ok(_) => {
                    if let Some(hud) = self.hud.as_mut() {
                        hud.menu.commit(setting);
                    }
                }
                Err(message) => {
                    self.report(&format!("{setting:?} requested by the settings but unavailable: {message}"))
                }
            }
        }
    }

    /// Pixel of the UI viewport under a window-physical position.
    pub(super) fn canvas_position(&self, position: (f64, f64)) -> Option<(i32, i32)> {
        let surface = self.window.as_ref().map_or((0, 0), |window| window.inner_size().into());
        ui_pixel(self.ui_viewport, self.viewport, surface, self.fit, position)
    }

    /// The panel's UI viewport and model-unit scale. The original lays it out by canvas width (`0042a8b0`);
    /// the proportional UI fits the panel to the 480-high reference, so the scale is its height over 480. In a clipped
    /// window that would leave the panel's corners outside the bubble, and the original's own scale keeps them inside.
    pub(super) fn layout(&self) -> Layout {
        let scale = match self.visual.ui_scale {
            UiScale::Proportional if !self.clip => self.ui_viewport.1 as f32 / LOGICAL_VIEWPORT_HEIGHT as f32,
            UiScale::Proportional | UiScale::Original => menu_source_scale(self.catalog, self.ui_viewport),
        };
        Layout { viewport: self.ui_viewport, scale }
    }

    pub(super) fn menu_visible(&self) -> bool {
        self.hud.as_ref().is_some_and(|hud| hud.menu.visible || hud.quit_at.is_some()) || self.openosaka_menu_shown()
    }
}
