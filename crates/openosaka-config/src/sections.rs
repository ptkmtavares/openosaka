//! The settings of the sections that group several fields: `[window]`, `[interface]`, `[game]`, `[audio]`,
//! `[wallpaper]`, `[debug]`, `[graphics]`, `[color]`, `[frame]`, `[drag]` and `[controls]`. A section of the file with
//! more than one field of its own is one struct of [`Settings`](crate::Settings), so a new setting of a section is one
//! field here, one entry in `keys/<section>.rs` and nothing else in the registry.

use crate::defaults::{
    DEFAULT_AUTOBUY_WINDUP_MS, DEFAULT_BACK_KEY, DEFAULT_BATTERY_FPS, DEFAULT_BRIGHTNESS_PERCENT, DEFAULT_CAMERA_KEY,
    DEFAULT_CONTRAST_PERCENT, DEFAULT_EXIT_KEY, DEFAULT_FRAME_LATENCY, DEFAULT_GAMMA_MILLI, DEFAULT_JOURNAL,
    DEFAULT_JOURNAL_KEEP, DEFAULT_MAX_FPS, DEFAULT_MENU_DIM_PERCENT, DEFAULT_MENU_KEY, DEFAULT_MIPMAP_BIAS_MILLI,
    DEFAULT_MUTE_WHEN_HIDDEN, DEFAULT_PEEK_KEY, DEFAULT_REPORT_KEY, DEFAULT_SATURATION_PERCENT, DEFAULT_SEARCH_KEY,
    DEFAULT_SHARPEN_PERCENT, DEFAULT_SHIFT_KEY, DEFAULT_SHOP_KEY, DEFAULT_SPEED_KEY, DEFAULT_SPEED_PRESETS_MILLI,
    DEFAULT_STARTUP_HUD_MS, DEFAULT_TEXT_SIZE_PERCENT, DEFAULT_VOLUME, DEFAULT_WALLPAPER_IDLE_PAUSE_S,
    DEFAULT_ZOOM_KEY, MAX_ANISOTROPY, MILLI, RENDER_SCALE_UNIT,
};
use crate::error::SettingsError;
use crate::{
    Antialiasing, Backend, Binding, BoundKey, CameraSensitivity, Fullscreen, Gpu, MenuKind, MenuMotion, MenuTheme,
    Mode, Pacing, PostAa, PresentMode, SaveName, SplashSource, TextureCompression, Trigger, UpscaleFilter, keys,
};

/// `[window]`: the startup window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSettings {
    /// `window.width` and `window.height`: the initial physical client size; `None` = the canvas size.
    pub size: Option<(u32, u32)>,
    /// `window.fullscreen`: window or borderless placement.
    pub fullscreen: Fullscreen,
    /// `window.clip`: the "speech bubble" shape (`WindowMode` 0, `Window&Clip`), the square canvas shaped by the
    /// original's clipper mask; X11 only. The wallpaper ignores it.
    pub clip: bool,
    /// `window.fix_position`: menu "fix window position" (`FixMode`), window mode; X11 or Windows only. `None` = the
    /// shipped default (off).
    pub fix_position: Option<bool>,
    /// `window.topmost`: keep the window above other windows (`TopmostMode`); `None` = the shipped default (off).
    pub topmost: Option<bool>,
    /// `window.splash`: what the startup window shows.
    pub splash: SplashSource,
    /// `window.menu`: which in-game menu opens.
    pub menu: MenuKind,
    /// `window.startup_hud_ms`: minimum startup-window time in ms from the start of loading; 0 = none.
    pub startup_hud_ms: u32,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            size: None,
            fullscreen: Fullscreen::Windowed,
            clip: false,
            fix_position: None,
            topmost: None,
            splash: SplashSource::default(),
            menu: MenuKind::default(),
            startup_hud_ms: DEFAULT_STARTUP_HUD_MS,
        }
    }
}

/// `[interface]`: how the OpenOsaka in-game menu looks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceSettings {
    /// `interface.menu_theme`: the colours of the menu.
    pub menu_theme: MenuTheme,
    /// `interface.menu_motion`: how much the menu moves.
    pub menu_motion: MenuMotion,
    /// `interface.menu_dim`: percent the room darkens behind the menu, 0..=60.
    pub menu_dim: u8,
    /// `interface.text_size`: percent of the menu's text size, 55..=130.
    pub text_size: u8,
    /// `interface.key_hints`: show the key hints at the foot of the menu.
    pub key_hints: bool,
    /// `interface.item_stickers`: show the pictures of the shop's items that OpenOsaka ships.
    pub item_stickers: bool,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self {
            menu_theme: MenuTheme::default(),
            menu_motion: MenuMotion::default(),
            menu_dim: DEFAULT_MENU_DIM_PERCENT,
            text_size: DEFAULT_TEXT_SIZE_PERCENT,
            key_hints: true,
            item_stickers: true,
        }
    }
}

/// `[game]`: the simulation, the original menu's settings and the save that plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSettings {
    /// `game.seed`; `None` = a fresh random seed per launch.
    pub seed: Option<u32>,
    /// `game.pacing`: frame pacing mode.
    pub pacing: Pacing,
    /// `game.speed` in thousandths (modern pacing only).
    pub speed_milli: u32,
    /// `game.speed_presets` in thousandths.
    pub speed_presets: Vec<u32>,
    /// `game.autobuy`: buy the shop offer automatically once the windup elapses.
    pub autobuy: bool,
    /// `game.autobuy_windup_ms`: milliseconds the offer stays open before autobuy clicks.
    pub autobuy_windup_ms: u32,
    /// `game.initialize`: menu Initialize confirmed. The next window startup begins from the original fresh state (the
    /// original's one-shot `ClearMode`, `00459712`) instead of the saved progression, then this key is written back
    /// `off`.
    pub initialize: bool,
    /// `game.hirahira`: menu "Hirahira" = `HirahiraMode`; `None` = the shipped default (on).
    pub hirahira: Option<bool>,
    /// `game.camera`: menu "auto camera" = `CameraMode`; `None` = the shipped default (auto).
    pub camera_auto: Option<bool>,
    /// `game.hidden_content`: Osaka also uses content the original stores and never reaches.
    pub hidden_content: bool,
    /// `game.persistence`; `None` = default (on for ordinary runs, off for headless/capture).
    pub persistence: Option<bool>,
    /// `game.save`: the save that plays, a folder of the saves directory.
    pub save: SaveName,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            seed: None,
            pacing: Pacing::Modern,
            speed_milli: MILLI,
            speed_presets: DEFAULT_SPEED_PRESETS_MILLI.to_vec(),
            autobuy: false,
            autobuy_windup_ms: DEFAULT_AUTOBUY_WINDUP_MS,
            initialize: false,
            hirahira: None,
            camera_auto: None,
            hidden_content: true,
            persistence: None,
            save: SaveName::default(),
        }
    }
}

/// `[audio]`: whether and how loudly the game sounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSettings {
    /// `audio.enabled`: explicit modern override; `None` = [`DEFAULT_AUDIO`](crate::DEFAULT_AUDIO) (on, the shipped
    /// original `SoundMode` 1).
    pub enabled: Option<bool>,
    /// `audio.volume`: master volume percent, 0..=100.
    pub volume: u8,
    /// `audio.mute_when_hidden`: the game is silent while its window is hidden or the wallpaper is paused.
    pub mute_when_hidden: bool,
    /// `audio.device`: the output device the sound plays through, by name; `None` is the system's default.
    pub device: Option<String>,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self { enabled: None, volume: DEFAULT_VOLUME, mute_when_hidden: DEFAULT_MUTE_WHEN_HIDDEN, device: None }
    }
}

/// The output names a `wallpaper.output` text lists: one, or several separated by commas, without the spaces around
/// them. A comma that belongs to a name is written `\,`; every other backslash is the name's own (`\\.\DISPLAY1`).
pub fn output_names(spec: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut name = String::new();
    let mut chars = spec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&',') => {
                name.push(',');
                chars.next();
            }
            ',' => names.push(std::mem::take(&mut name)),
            c => name.push(c),
        }
    }
    names.push(name);
    names.into_iter().map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()).collect()
}

/// The `wallpaper.output` text that lists `names`: [`output_names`] reads it back.
pub fn output_spec<S: AsRef<str>>(names: &[S]) -> String {
    let escaped: Vec<String> = names.iter().map(|name| name.as_ref().replace(',', "\\,")).collect();
    escaped.join(",")
}

/// What the wallpaper does while one of the `wallpaper.on_*` conditions holds, from the mildest to the strongest: with
/// several conditions true, the strongest one decides the picture. The game goes on under every action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConditionAction {
    /// Run as if the condition did not hold.
    Keep,
    /// Keep drawing, silent.
    Mute,
    /// Freeze the picture and keep what draws it loaded.
    Pause,
    /// Freeze the picture and free the GPU memory.
    Stop,
}

/// `[wallpaper]`: the keys of the wallpaper frontend itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperSettings {
    /// `wallpaper.output`: the output (monitor) names, separated by commas (see [`output_names`]); `None` = all outputs.
    pub output: Option<String>,
    /// `wallpaper.idle_pause_s`: seconds without user input before the wallpaper stops presenting (`0` = never).
    pub idle_pause_s: u32,
    /// `wallpaper.on_focused`: while another application's window is focused.
    pub on_focused: ConditionAction,
    /// `wallpaper.on_maximized`: while a window is maximized.
    pub on_maximized: ConditionAction,
    /// `wallpaper.on_fullscreen`: while another application is full screen or a window covers the output.
    pub on_fullscreen: ConditionAction,
    /// `wallpaper.on_audio`: while another application plays sound.
    pub on_audio: ConditionAction,
    /// `wallpaper.per_monitor`: a window condition applies to the output it happens on, not to all of them.
    pub per_monitor: bool,
    /// `wallpaper.on_battery`: while the computer runs on battery.
    pub on_battery: ConditionAction,
    /// `wallpaper.on_power_saver`: while the system's power-saving mode is on.
    pub on_power_saver: ConditionAction,
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        Self {
            output: None,
            idle_pause_s: DEFAULT_WALLPAPER_IDLE_PAUSE_S,
            on_focused: ConditionAction::Keep,
            on_maximized: ConditionAction::Pause,
            on_fullscreen: ConditionAction::Pause,
            on_audio: ConditionAction::Mute,
            per_monitor: true,
            on_battery: ConditionAction::Stop,
            on_power_saver: ConditionAction::Stop,
        }
    }
}

/// `[debug]`: the session journal and diagnostic capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugSettings {
    /// `debug.journal`: record every play session.
    pub journal: bool,
    /// `debug.journal_keep`: how many recent session journals to keep.
    pub journal_keep: u32,
    /// `debug.capture_log`: write a local diagnostic log when starting the game.
    pub capture_log: bool,
}

impl Default for DebugSettings {
    fn default() -> Self {
        Self { journal: DEFAULT_JOURNAL, journal_keep: DEFAULT_JOURNAL_KEEP, capture_log: false }
    }
}

/// `[graphics]`: the renderer and the quality of the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicsSettings {
    /// `graphics.backend`: renderer backend preference.
    pub backend: Backend,
    /// `graphics.gpu`: which GPU renders (the frontend's preference, a power preference, or an adapter by name).
    pub gpu: Gpu,
    /// `graphics.mipmaps`: scene textures upload and sample their whole mip chain (off: level 0 only, the original's
    /// one-level footprint).
    pub mipmaps: bool,
    /// `graphics.room_shadows`: soft shadows from the room and its contents, and ambient occlusion of the fixed room.
    pub room_shadows: bool,
    /// `graphics.mod_shaders`: whether mods' WGSL material and screen effects are drawn.
    pub mod_shaders: bool,
    /// `graphics.texture_compression`: whether scene textures may be kept compressed on the GPU (BC7).
    pub texture_compression: TextureCompression,
    /// `graphics.antialiasing`: multisampling of the 3D view's edges.
    pub antialiasing: Antialiasing,
    /// `graphics.post_aa`: post-process anti-aliasing of the 3D view (FXAA in the present pass, SMAA in passes of its own
    /// before it).
    pub post_aa: PostAa,
    /// `graphics.anisotropy`: the scene sampler's anisotropic filtering level, 1 (off) to 16; it applies only with
    /// `mipmaps`.
    pub anisotropy: u8,
    /// `graphics.mipmap_bias` in thousandths of a mip level, added to the level the sampler picks; it applies only
    /// with `mipmaps`.
    pub mipmap_bias_milli: i32,
    /// `graphics.render_scale` in thousandths: the 3D view is drawn at this multiple of the size it is shown at
    /// ([`RENDER_SCALE_UNIT`] = every pixel, more supersamples).
    pub render_scale_milli: u32,
    /// `graphics.upscale_filter`: how the 3D view is stretched up when it is drawn smaller than it is shown.
    pub upscale_filter: UpscaleFilter,
    /// `graphics.sharpen` in percent: strength of the 3D view's sharpening in the present pass (0 = off).
    pub sharpen_percent: u8,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            backend: Backend::Auto,
            gpu: Gpu::Auto,
            mipmaps: false,
            room_shadows: false,
            mod_shaders: true,
            texture_compression: TextureCompression::Auto,
            antialiasing: Antialiasing::Off,
            post_aa: PostAa::Off,
            anisotropy: MAX_ANISOTROPY,
            mipmap_bias_milli: DEFAULT_MIPMAP_BIAS_MILLI,
            render_scale_milli: RENDER_SCALE_UNIT,
            upscale_filter: UpscaleFilter::Linear,
            sharpen_percent: DEFAULT_SHARPEN_PERCENT,
        }
    }
}

/// `[color]`: brightness and grading of the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorSettings {
    /// `color.brightness` in percent: scales the 3D picture without changing the 2D interface.
    pub brightness_percent: u16,
    /// `color.ui_brightness` in percent: scales only the in-game interface's RGB.
    pub ui_brightness_percent: u16,
    /// `color.gamma` in thousandths: the 3D picture's RGB is raised to `1 / gamma` ([`DEFAULT_GAMMA_MILLI`] = unchanged).
    pub gamma_milli: u16,
    /// `color.contrast` in percent: scales the 3D picture's distance from mid grey (100 = unchanged).
    pub contrast_percent: u16,
    /// `color.saturation` in percent: scales the 3D picture's distance from its luma (100 = unchanged).
    pub saturation_percent: u16,
}

impl Default for ColorSettings {
    fn default() -> Self {
        Self {
            brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            ui_brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            gamma_milli: DEFAULT_GAMMA_MILLI,
            contrast_percent: DEFAULT_CONTRAST_PERCENT,
            saturation_percent: DEFAULT_SATURATION_PERCENT,
        }
    }
}

/// `[frame]`: frame pacing and presentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameSettings {
    /// `frame.present_mode`: how a frame reaches the display (the renderer falls back when the surface lacks a mode).
    pub present_mode: PresentMode,
    /// `frame.latency`: the frames the GPU may queue ahead, 1 to 3.
    pub latency: u8,
    /// `frame.max_fps`: the presentation frame cap; `None` = uncapped.
    pub max_fps: Option<u32>,
    /// `frame.battery_fps`: the frame cap while the computer runs on battery or in the power-saving mode; `0` = none.
    pub battery_fps: u32,
}

impl Default for FrameSettings {
    fn default() -> Self {
        Self {
            present_mode: PresentMode::Fifo,
            latency: DEFAULT_FRAME_LATENCY,
            max_fps: Some(DEFAULT_MAX_FPS),
            battery_fps: DEFAULT_BATTERY_FPS,
        }
    }
}

/// `[drag]`: what a pointer drag on the game does. The original splits the window in two (a circle that turns the
/// camera, the rest that moves the window); each half can be turned off, and the one left takes the whole surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragSettings {
    /// `drag.camera_rotation`: a drag turns the camera. Shared: the wallpaper has no window to move, so there it only
    /// switches the camera binding.
    pub camera_rotation: bool,
    /// `drag.window_move`: a drag moves the window. Window only.
    pub window_move: bool,
}

impl Default for DragSettings {
    fn default() -> Self {
        Self { camera_rotation: true, window_move: false }
    }
}

/// `[controls]`: what drives each input of the game. `None` is `off`: the input does nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlSettings {
    /// `controls.exit_key`: closes the window and saves.
    pub exit: Option<Binding>,
    /// `controls.menu_key`: opens the in-game menu.
    pub menu: Option<Binding>,
    /// `controls.camera_key`: held, a drag turns the camera (and moves the window in its move area).
    pub camera: Option<Binding>,
    /// `controls.camera_sensitivity`: how pointer motion scales camera orbit.
    pub camera_sensitivity: CameraSensitivity,
    /// `controls.shop_key`: buys the TV shop offer under the cursor.
    pub shop: Option<Binding>,
    /// `controls.zoom_key`: zooms the camera; always the wheel, optionally with modifiers.
    pub zoom: Option<Binding>,
    /// `controls.zoom_invert`: the wheel zooms the other way.
    pub zoom_inverted: bool,
    /// `controls.shift_key`: while held, the camera's shift state.
    pub shift: Option<Binding>,
    /// `controls.speed_key`: jumps to the next speed preset (modern pacing only).
    pub speed: Option<Binding>,
    /// `controls.report_key`: marks a bug moment in the session journal.
    pub report: Option<Binding>,
    /// `controls.back_key`: goes back in the in-game menu.
    pub back: Option<Binding>,
    /// `controls.peek_key`: held, the in-game menu fades.
    pub peek: Option<Binding>,
    /// `controls.search_key`: moves the in-game menu's focus to its search field.
    pub search: Option<Binding>,
}

impl Default for ControlSettings {
    fn default() -> Self {
        Self {
            exit: Some(DEFAULT_EXIT_KEY),
            menu: Some(DEFAULT_MENU_KEY),
            camera: Some(DEFAULT_CAMERA_KEY),
            camera_sensitivity: CameraSensitivity::Relative,
            shop: Some(DEFAULT_SHOP_KEY),
            zoom: Some(DEFAULT_ZOOM_KEY),
            zoom_inverted: false,
            shift: Some(DEFAULT_SHIFT_KEY),
            speed: Some(DEFAULT_SPEED_KEY),
            report: Some(DEFAULT_REPORT_KEY),
            back: Some(DEFAULT_BACK_KEY),
            peek: Some(DEFAULT_PEEK_KEY),
            search: Some(DEFAULT_SEARCH_KEY),
        }
    }
}

/// The keys of the menu panel's fixed navigation: no `controls.*` binding the panel or the exit reads may take one, or it
/// would shadow the panel's own use of it. The app's menu reads exactly these keys.
pub const MENU_NAVIGATION_KEYS: [BoundKey; 7] = [
    BoundKey::Tab,
    BoundKey::Enter,
    BoundKey::Space,
    BoundKey::ArrowUp,
    BoundKey::ArrowDown,
    BoundKey::ArrowLeft,
    BoundKey::ArrowRight,
];

/// Whether two `controls.*` keys may name the same binding: the camera and the shop may share a button (where the
/// cursor is decides which a press means), a key of the menu panel may be a key of the game (the panel is modal, so
/// only one of them is read at a time) and may be the menu key (which wins: it closes the menu). The last rule keeps a
/// settings file that moves the menu key onto a default of the panel loading.
pub fn bindings_may_share(first: &str, second: &str) -> bool {
    let pair = |a: &str, b: &str| (first == a && second == b) || (first == b && second == a);
    let panel = |key: &str| PANEL_KEYS.contains(&key);
    pair("controls.camera_key", "controls.shop_key")
        || (panel(first) && (GAME_KEYS.contains(&second) || second == "controls.menu_key"))
        || (panel(second) && (GAME_KEYS.contains(&first) || first == "controls.menu_key"))
}

/// The keys the menu panel answers with a fixed meaning besides the navigation: `1`, `2` and `3` switch the tab.
/// Backspace also goes back, so only the back key may take it.
const PANEL_RESERVED_KEYS: [BoundKey; 3] = [BoundKey::Digit1, BoundKey::Digit2, BoundKey::Digit3];

/// The keys only the menu panel reads, while it is open.
const PANEL_KEYS: [&str; 3] = ["controls.back_key", "controls.peek_key", "controls.search_key"];
/// The keys only the game reads, while the menu panel is closed. The menu key is in neither list: it opens the panel and
/// closes it, and wins over a key of the panel.
const GAME_KEYS: [&str; 7] = [
    "controls.camera_key",
    "controls.exit_key",
    "controls.report_key",
    "controls.shift_key",
    "controls.shop_key",
    "controls.speed_key",
    "controls.zoom_key",
];

impl ControlSettings {
    /// Whether the mouse has anything to do on the wallpaper: the camera, the TV shop or the zoom is bound.
    pub fn pointer_bound(&self) -> bool {
        self.camera.is_some() || self.shop.is_some() || self.zoom.is_some()
    }

    /// Every binding with its `controls.*` key.
    fn bindings(&self) -> [(&'static str, Option<Binding>); 11] {
        [
            ("controls.back_key", self.back),
            ("controls.peek_key", self.peek),
            ("controls.search_key", self.search),
            ("controls.camera_key", self.camera),
            ("controls.exit_key", self.exit),
            ("controls.menu_key", self.menu),
            ("controls.report_key", self.report),
            ("controls.shift_key", self.shift),
            ("controls.shop_key", self.shop),
            ("controls.speed_key", self.speed),
            ("controls.zoom_key", self.zoom),
        ]
    }

    /// The rules between the bindings a frontend reads (the wallpaper does not read the menu or the exit, so its
    /// camera may take the button the window opens its menu with): the zoom is the wheel and only the zoom is; the
    /// exit and the keys of the menu panel do not take a key the panel navigates with, and the panel keys are keyboard
    /// keys; no two inputs share a binding, except the pairs of [`bindings_may_share`]. `surface` is the frontend; `None`
    /// checks them all.
    pub(crate) fn check(&self, surface: Option<Mode>) -> Result<(), SettingsError> {
        let read = |key: &str| surface.is_none_or(|mode| keys::key(key).is_some_and(|key| key.scope.reads(mode)));
        let bound: Vec<_> = self.bindings().into_iter().filter(|(key, _)| read(key)).collect();
        let is_wheel = |binding: Option<Binding>| binding.is_some_and(|binding| binding.trigger == Trigger::Wheel);
        if self.zoom.is_some() && !is_wheel(self.zoom) {
            return Err(SettingsError::ZoomNotWheel);
        }
        if let Some((key, _)) = bound.iter().find(|(key, binding)| *key != "controls.zoom_key" && is_wheel(*binding)) {
            return Err(SettingsError::WheelNotZoom { key });
        }
        for (key, binding) in &bound {
            let Some(binding) = binding else { continue };
            let panel = PANEL_KEYS.contains(key);
            if panel && !matches!(binding.trigger, Trigger::Key(_)) {
                return Err(SettingsError::PanelNeedsKey { key });
            }
            if let Trigger::Key(code) = binding.trigger
                && (MENU_NAVIGATION_KEYS.contains(&code)
                    || (panel && PANEL_RESERVED_KEYS.contains(&code))
                    || (panel && *key != "controls.back_key" && code == BoundKey::Backspace))
            {
                return Err(SettingsError::OnMenuKey { key });
            }
        }
        let shares = bindings_may_share;
        for (index, (first, binding)) in bound.iter().enumerate() {
            let Some(binding) = binding else { continue };
            if let Some((second, _)) =
                bound[index + 1..].iter().find(|(second, other)| *other == Some(*binding) && !shares(first, second))
            {
                return Err(SettingsError::BindingsCollide { first, second });
            }
        }
        Ok(())
    }
}
