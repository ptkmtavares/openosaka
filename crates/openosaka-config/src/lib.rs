//! Project settings file, CLI primitives and the shared `Backend`/`Fit`/`Mode`/`Pacing` enums, used by every frontend.
//! Modules: `keys` (the settings registry), `cli` (argument helpers), `write` (settings writer), `test_scratch`
//! (test-support feature). Depends on no other `osaka-*` crate. Modern project settings. Not the original
//! 11-integer `tsu_han.cfg`; never written. `Settings::update` (see `write`) is the only writer of the modern file.
//!
//! The file is TOML in sections (`[paths]`, `[game]`, `[display]`, `[window]`, `[audio]`, `[modern]`, `[wallpaper]`,
//! `[controls]`, `[debug]`). Every setting is one [`keys::Key`] of the registry in `keys`: its name (`display.vsync`),
//! accepted values, default, documentation, the cargo feature it needs and the code that validates a value and moves
//! it between the file and [`Settings`]. The parser, the writer, `--set KEY=VALUE`, the generated default file
//! ([`default_settings_text`]) and the `config` commands all read that one table. Unknown sections, unknown keys,
//! duplicate keys and values of the wrong type are errors that name the key.
//!
//! The keys in [`MODERN_KEYS`] take effect only in a build with the `modern-visuals` / `modern-physics` feature; set to
//! `true` in a build without it they are listed in [`Settings::modern_on`] and reported as unavailable (the run goes
//! on without them). `display.width` and `display.height` are set together or not at all. Relative `paths.*` values
//! resolve against the settings file's parent directory. `openosaka import` writes the original `tsu_han.cfg` values
//! into the keys; unset keys use the shipped `tsu_han.cfg` defaults.
//!
//! Precedence: defaults < file < `--set` < `--content` ([`Overrides`]). Default file:
//! `$XDG_CONFIG_HOME/openosaka/settings.toml`, else `$HOME/.config/openosaka/settings.toml` (Windows:
//! `%APPDATA%/OpenOsaka/settings.toml`); an absent default file means defaults, an explicit `--config` file must
//! exist for [`Settings::load`]. [`Settings::load_or_create`] (the game and the wallpaper) first writes
//! [`default_settings_text`], every key commented out with its default, to a file that does not exist yet, and never
//! overwrites one. A `settings.conf` of the old flat format is not read: it only produces a warning.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub mod cli;
pub mod keys;
#[cfg(any(test, feature = "test-support"))]
pub mod test_scratch;
mod write;
pub use keys::default_settings_text;
pub use write::{Change, Publication, SettingsWriteError};

/// Pacing modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pacing {
    /// The game runs at its own fixed rate (times `game.speed`), independent of presentation.
    Modern,
    /// The game is bound to the frame rate: no internal limiter, each pass runs one callback and waits for the
    /// previous pass's frame to be presented, so game speed follows vsync / `max_fps`.
    Original,
}

/// How the 2D interface (shop, ending credits, menu) is laid out on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiScale {
    /// Logical UI viewport of height 480 with the canvas aspect: the same panel/TV physical size at every
    /// `WindowConfig` for the same canvas height (a deliberate modern-presentation choice; the 3D viewport and camera are untouched).
    Proportional,
    /// The original: the UI is laid out in the actual canvas pixels (`tsu_han.cfg` WindowConfig sizes).
    Original,
}

impl std::str::FromStr for UiScale {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, ()> {
        match value {
            "proportional" => Ok(Self::Proportional),
            "original" => Ok(Self::Original),
            _ => Err(()),
        }
    }
}

/// Startup-only presentation choices; original fixtures explicitly opt out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualOptions {
    /// Smooth screen transitions; only builds with `modern-visuals` honor it.
    pub smooth_transitions: bool,
    /// Smooth lighting; only builds with `modern-visuals` honor it.
    pub smooth_lighting: bool,
    /// UI scale of the presentation.
    pub ui_scale: UiScale,
    /// The modern secondary motion: one solver with weight, air drag and inertia for the hair and the dress, over the
    /// analytic body and room volumes; only effective in builds with `modern-physics`; never changes gameplay state.
    pub secondary_physics: bool,
}

impl VisualOptions {
    /// The original presentation: every option off and the original UI scale.
    pub const fn original() -> Self {
        Self {
            smooth_transitions: false,
            smooth_lighting: false,
            ui_scale: UiScale::Original,
            secondary_physics: false,
        }
    }

    /// Logical viewport the 2D interface (shop roots/overlay/clicks, ending credits, menu) is laid out in for an
    /// actual `canvas`. `Original`: the canvas itself. `Proportional`: height 480 and the canvas aspect, rounded
    /// (640x480 and 800x600 -> 640x480, 1280x1024 -> 600x480). Simulation window size, 3D projection and camera
    /// always use the real canvas. A pointer maps canvas -> UI by `ui / canvas` of the fractional canvas coordinate.
    pub const fn ui_viewport(&self, canvas: (u32, u32)) -> (u32, u32) {
        match self.ui_scale {
            UiScale::Original => canvas,
            UiScale::Proportional => {
                let width = (canvas.0 as u64 * LOGICAL_VIEWPORT_HEIGHT as u64 + canvas.1 as u64 / 2) / canvas.1 as u64;
                (width as u32, LOGICAL_VIEWPORT_HEIGHT)
            }
        }
    }
}

impl Default for VisualOptions {
    fn default() -> Self {
        Self {
            smooth_transitions: true,
            smooth_lighting: true,
            ui_scale: UiScale::Proportional,
            // On with the other modern options since its gates passed; `original()`
            // stays off, byte for byte the original's motion.
            secondary_physics: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Window placement on the display.
pub enum Fullscreen {
    /// A normal window on the desktop.
    Windowed,
    /// A window covering the display, without decorations.
    Borderless,
}

/// Renderer backend preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Best available backend.
    Auto,
    /// Vulkan.
    Vulkan,
    /// OpenGL.
    OpenGl,
}

impl std::str::FromStr for Backend {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, ()> {
        match value {
            "auto" => Ok(Self::Auto),
            "vulkan" => Ok(Self::Vulkan),
            "opengl" => Ok(Self::OpenGl),
            _ => Err(()),
        }
    }
}

/// How the canvas fills a surface of another aspect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// The canvas-aspect content rectangle on black bars (`present_rect`).
    Bars,
    /// On a surface wider than the canvas the scene target is the whole surface and the 3D view widens
    /// horizontally at the same vertical FOV; overlays stay laid out for the canvas, centred (the
    /// `present_rect` region). A surface that is not wider falls back to [`Fit::Bars`].
    Expand,
}

impl std::str::FromStr for Fit {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, ()> {
        match value {
            "bars" => Ok(Self::Bars),
            "expand" => Ok(Self::Expand),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Frontend that runs the game.
pub enum Mode {
    /// Ordinary windowed frontend (`openosaka-app`).
    Window,
    /// Desktop wallpaper (plugin only).
    Wallpaper,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Every key of the settings file, resolved; [`Settings::default`] is the shipped configuration.
pub struct Settings {
    /// File the values came from; `None` = defaults only.
    pub source: Option<PathBuf>,
    /// File `content`, resolved against the file's directory; `None` = `content` next to the settings file
    /// ([`Settings::content_dir`]).
    pub content: Option<PathBuf>,
    /// File `mods`, resolved against the file's directory; `None` = `mods` next to the content directory
    /// ([`Settings::mods_dir`]).
    pub mods: Option<PathBuf>,
    /// Renderer backend preference.
    pub backend: Backend,
    /// How the canvas fills a surface of another aspect.
    pub fit: Fit,
    /// Frame pacing mode.
    pub pacing: Pacing,
    /// Startup-only presentation options.
    pub visual: VisualOptions,
    /// Minimum startup-window time in ms from the start of loading; 0 = none.
    pub startup_hud_ms: u32,
    /// Initial physical client size (width, height).
    pub size: Option<(u32, u32)>,
    /// Menu "resolution" = original `WindowConfig` (canvas 640x480 / 800x600 / 1280x1024); `None` = the shipped
    /// default ([`DEFAULT_WINDOW_CONFIG`]).
    pub resolution: Option<u8>,
    /// Menu "auto camera" = `CameraMode`; `None` = the shipped default (auto).
    pub camera_auto: Option<bool>,
    /// Menu "Hirahira" = `HirahiraMode`; `None` = the shipped default (on).
    pub hirahira: Option<bool>,
    /// Menu "fix window position" / "always on top" (`FixMode`, `TopmostMode`), window mode; X11 or Windows only.
    /// `None` = the shipped default (off).
    pub fix_position: Option<bool>,
    /// Keep the window above other windows (`TopmostMode`).
    pub topmost: Option<bool>,
    /// Menu Initialize confirmed: the next window startup begins from the original fresh state (the original's
    /// one-shot `ClearMode`, `00459712`) instead of the saved progression, then this key is written back `off`.
    pub initialize: bool,
    /// Menu Shape "speech bubble" (`WindowMode` 0, `Window&Clip`): the square canvas shaped by the original's clipper
    /// mask; X11 only for now. The wallpaper ignores it.
    pub window_clip: bool,
    /// `mipmaps=on|off`: scene textures upload and sample their whole mip chain (`off`: level 0 only, the original's
    /// one-level footprint).
    pub mipmaps: bool,
    /// Window or borderless placement.
    pub fullscreen: Fullscreen,
    /// `game.speed` in thousandths (modern pacing only).
    pub speed_milli: u32,
    /// `game.speed_presets` in thousandths.
    pub speed_presets: Vec<u32>,
    /// Canonical key name (`F9`, `Q`, `5`); `None` = no keybind.
    pub speed_key: Option<String>,
    /// Present interpolated states between game updates (window, modern pacing).
    pub interpolation: bool,
    /// The [`MODERN_KEYS`] the file or `--set` set to `true`, in [`MODERN_KEYS`] order; unset keys are not listed. A
    /// build compiled without the matching `modern-*` feature reports exactly these
    /// (`openosaka_runtime::warn_compiled_out`).
    pub modern_on: Vec<&'static str>,
    /// Buy the shop offer automatically once the windup elapses.
    pub autobuy: bool,
    /// Milliseconds the offer stays open before autobuy clicks.
    pub autobuy_windup_ms: u32,
    /// Wait for vertical blank before presenting.
    pub vsync: bool,
    /// `None` = uncapped presentation.
    pub max_fps: Option<u32>,
    /// Explicit modern override; `None` = [`DEFAULT_AUDIO`] (on, the shipped original `SoundMode` 1).
    pub audio: Option<bool>,
    /// Master volume percent, 0..=100.
    pub volume: u8,
    /// Frontend selector; openosaka runs windowed and rejects `Wallpaper` (plugin only).
    pub mode: Mode,
    /// Wallpaper output name; `None` = all outputs.
    pub wallpaper_output: Option<String>,
    /// Wallpaper frame cap; `0` = display rate.
    pub wallpaper_fps: u32,
    /// Seconds without user input before the wallpaper stops presenting (`0` = never).
    pub wallpaper_idle_pause: u32,
    /// File `game.persistence`; `None` = default (on for ordinary runs, off for headless/capture).
    pub persistence: Option<bool>,
    /// File `paths.save_dir`, resolved against the file's directory; `None` = the default state directory.
    pub save_dir: Option<PathBuf>,
    /// File `seed`; `None` = a fresh random seed per launch.
    pub seed: Option<u32>,
    /// `controls.report_key`: the key that marks a bug moment; `None` = no keybind.
    pub report_key: Option<String>,
    /// `debug.journal`: record every play session.
    pub journal: bool,
    /// `debug.journal_keep`: how many recent session journals to keep.
    pub journal_keep: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: None,
            content: None,
            mods: None,
            backend: Backend::Auto,
            fit: Fit::Expand,
            pacing: Pacing::Modern,
            visual: VisualOptions::default(),
            startup_hud_ms: DEFAULT_STARTUP_HUD_MS,
            size: None,
            resolution: None,
            camera_auto: None,
            hirahira: None,
            fix_position: None,
            topmost: None,
            initialize: false,
            window_clip: false,
            mipmaps: false,
            fullscreen: Fullscreen::Windowed,
            speed_milli: SPEED_SCALE,
            speed_presets: vec![500, 1000, 2000, 4000, 10000],
            speed_key: Some(DEFAULT_SPEED_KEY.to_owned()),
            interpolation: true,
            modern_on: Vec::new(),
            autobuy: false,
            autobuy_windup_ms: DEFAULT_AUTOBUY_WINDUP_MS,
            vsync: true,
            max_fps: DEFAULT_MAX_FPS.into(),
            audio: None,
            volume: MAX_VOLUME,
            mode: Mode::Window,
            wallpaper_output: None,
            wallpaper_fps: DEFAULT_WALLPAPER_FPS,
            wallpaper_idle_pause: DEFAULT_WALLPAPER_IDLE_PAUSE_S,
            persistence: None,
            save_dir: None,
            seed: None,
            report_key: Some(DEFAULT_REPORT_KEY.to_owned()),
            journal: DEFAULT_JOURNAL,
            journal_keep: DEFAULT_JOURNAL_KEEP,
        }
    }
}

/// The command-line values that win over the settings file: `--content` and every `--set KEY=VALUE`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    /// `--content`: the imported content directory; wins over `paths.content` and `--set paths.content=`.
    pub content: Option<PathBuf>,
    /// `--set` pairs `(section.key, text)` in command-line order, validated by [`keys::Key::parse_cli`].
    pub set: Vec<(String, String)>,
}

impl Settings {
    /// Load the explicit file (must exist) or the default-location file (absent = defaults). Without an explicit file, an
    /// old `settings.conf` next to the missing default `settings.toml` is reported once with a `warning:` (it is not read).
    pub fn load(explicit: Option<&Path>) -> io::Result<Self> {
        let (path, required) = match explicit {
            Some(path) => (Some(path.to_path_buf()), true),
            None => (default_path(|key| std::env::var_os(key), cfg!(windows)), false),
        };
        let Some(path) = path else { return Ok(Self::default()) };
        if explicit.is_none() {
            warn_old_format(&path);
        }
        let text = match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes)
                .map_err(|_| invalid(format!("settings file {}: not valid UTF-8", path.display())))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !required => return Ok(Self::default()),
            Err(error) => {
                return Err(io::Error::new(error.kind(), format!("reading settings file {}: {error}", path.display())));
            }
        };
        parse(&text, path.parent().unwrap_or(Path::new("")))
            .map(|mut settings| {
                settings.source = Some(path.clone());
                settings
            })
            .map_err(|message| invalid(format!("settings file {}: {message}", path.display())))
    }

    /// [`Settings::load`] for the frontends: a settings file that does not exist yet (the explicit one, else the
    /// default-location one) is first created from [`default_settings_text`], so the first run leaves a documented file to
    /// edit. An existing file is never touched. Failing to create it prints a `warning:` and the run goes on with the
    /// defaults.
    pub fn load_or_create(explicit: Option<&Path>) -> io::Result<Self> {
        let path = explicit.map(Path::to_path_buf).or_else(|| default_path(|key| std::env::var_os(key), cfg!(windows)));
        if explicit.is_none()
            && let Some(path) = &path
        {
            warn_old_format(path);
        }
        if let Some(path) =
            path.filter(|path| matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound))
        {
            match write::create_default(&path) {
                Ok(()) => eprintln!("settings file created: {}", path.display()),
                Err(error) => {
                    eprintln!(
                        "warning: could not create the settings file ({error}); running with the default settings"
                    );
                    return Ok(Self::default());
                }
            }
        }
        Self::load(explicit)
    }

    /// Apply the command-line values over the file values: every `--set` (registry-validated), then `--content`.
    pub fn with_overrides(mut self, overrides: &Overrides) -> Result<Self, String> {
        for (name, text) in &overrides.set {
            let key = keys::key(name).ok_or_else(|| keys::unknown_key(name))?;
            let value = key.parse_cli(text)?;
            key.apply(&mut self, &value, Path::new(""))?;
        }
        if let Some(content) = &overrides.content {
            self.content = Some(content.clone());
        }
        self.finish()?;
        Ok(self)
    }

    /// Cross-key rules, checked after every key is applied.
    fn finish(&self) -> Result<(), String> {
        if self.size.is_some_and(|(width, height)| width == 0 || height == 0) {
            return Err("display.width and display.height must be set together".to_owned());
        }
        if self.speed_key.is_some() && self.speed_key == self.report_key {
            return Err("controls.report_key and controls.speed_key must differ".to_owned());
        }
        Ok(())
    }

    /// Records that the modern key `name` was set to `on` (or off again), keeping [`MODERN_KEYS`] order.
    fn note_modern(&mut self, name: &'static str, on: bool) {
        self.modern_on.retain(|listed| *listed != name);
        if on {
            self.modern_on.push(name);
            self.modern_on.sort_by_key(|listed| MODERN_KEYS.iter().position(|key| key == listed));
        }
    }

    /// The content directory: the file's or CLI `content`, else `content` next to the settings file (the default
    /// settings location when no file was loaded).
    pub fn content_path(&self) -> PathBuf {
        self.content
            .clone()
            .or_else(|| self.source.as_deref().and_then(Path::parent).map(|dir| dir.join("content")))
            .or_else(|| {
                default_path(|key| std::env::var_os(key), cfg!(windows))
                    .and_then(|path| path.parent().map(|dir| dir.join("content")))
            })
            .unwrap_or_else(|| PathBuf::from("content"))
    }

    /// The mods directory: the file's `mods`, else `mods` next to [`Settings::content_path`]. It need not exist
    /// (no directory means no mods).
    pub fn mods_dir(&self) -> PathBuf {
        self.mods.clone().unwrap_or_else(|| {
            let content = self.content_path();
            match (content.file_name(), content.parent()) {
                (Some(_), Some(parent)) => parent.join("mods"),
                _ => content.join("../mods"),
            }
        })
    }

    /// [`Settings::content_path`] when it holds imported content (`base/content.toml`); otherwise the error that
    /// tells the user how to create it.
    pub fn content_dir(&self) -> Result<PathBuf, String> {
        let path = self.content_path();
        if path.join("base/content.toml").is_file() { Ok(path) } else { Err(missing_content(&path)) }
    }

    /// Requested (not renderer-resolved) values, one line per group.
    pub fn describe(&self) -> String {
        let path = |p: &Option<PathBuf>| p.as_ref().map_or("unset".to_owned(), |p| p.display().to_string());
        let size = self.size.map_or("auto".to_owned(), |(w, h)| format!("{w}x{h}"));
        let fps = self.max_fps.map_or("uncapped".to_owned(), |f| f.to_string());
        let on = |b: bool| if b { "on" } else { "off" };
        let audio = self.audio.map_or("default", on);
        format!(
            "settings: {}\nrequested: display.backend={} game.pacing={} display.fit={} display.size={} display.fullscreen={} display.vsync={} display.max_fps={} audio.enabled={} audio.volume={} display.mode={} wallpaper.output={} wallpaper.fps={} wallpaper.idle_pause_s={}\npaths: paths.content={}\npersistence: game.persistence={} paths.save_dir={}",
            self.source.as_ref().map_or("defaults".to_owned(), |p| p.display().to_string()),
            format!("{:?}", self.backend).to_lowercase(),
            format!("{:?}", self.pacing).to_lowercase(),
            format!("{:?}", self.fit).to_lowercase(),
            size,
            format!("{:?}", self.fullscreen).to_lowercase(),
            on(self.vsync),
            fps,
            audio,
            self.volume,
            format!("{:?}", self.mode).to_lowercase(),
            self.wallpaper_output.as_deref().unwrap_or("all"),
            self.wallpaper_fps,
            self.wallpaper_idle_pause,
            self.content_path().display(),
            self.persistence.map_or("default", on),
            path(&self.save_dir),
        )
    }
}

/// Whether the old-format warning was already printed by this process.
static OLD_FORMAT_WARNED: AtomicBool = AtomicBool::new(false);

/// The `warning:` line for an absent `settings` file (`settings.toml`) with a `settings.conf` next to it: the old
/// flat format is no longer read.
pub fn old_format_warning(settings: &Path) -> Option<String> {
    let old = settings.with_extension("conf");
    (!settings.exists() && old.is_file()).then(|| {
        format!(
            "warning: {} uses the old settings format and is no longer read; settings now live in {} (see `openosaka config explain`)",
            old.display(),
            settings.display()
        )
    })
}

/// Prints [`old_format_warning`] to stderr, once per process.
fn warn_old_format(settings: &Path) {
    if let Some(warning) = old_format_warning(settings)
        && !OLD_FORMAT_WARNED.swap(true, Ordering::Relaxed)
    {
        eprintln!("{warning}");
    }
}

/// Defaults of the settings that replace the original's `tsu_han.cfg`: the values of the distributed game's
/// `tsu_han.cfg` (`WindowConfig` 2, `TopmostMode` 0, `FixMode` 0, `SoundMode` 1, `CameraMode` 1, `HirahiraMode` 1),
/// what a run on the original corpus read before the content cutover. CONFIRMED by the shipped file's bytes;
/// `openosaka import` converts a game's own file into explicit keys.
pub const DEFAULT_WINDOW_CONFIG: u8 = RESOLUTION_BIG;
/// The shipped default of `topmost`.
pub const DEFAULT_TOPMOST: bool = false;
/// The shipped default of `fix_position`.
pub const DEFAULT_FIX_POSITION: bool = false;
/// The shipped default of `audio`.
pub const DEFAULT_AUDIO: bool = true;
/// The shipped default of `camera_auto`.
pub const DEFAULT_CAMERA_AUTO: bool = true;
/// The shipped default of `hirahira`.
pub const DEFAULT_HIRAHIRA: bool = true;

/// Shipped `resolution` codes (the original's `WindowConfig`): canvas 640x480 / 800x600 / 1280x1024.
const RESOLUTION_SMALL: u8 = 0;
const RESOLUTION_MEDIUM: u8 = 1;
const RESOLUTION_BIG: u8 = 2;
/// Shipped `WindowMode` codes: clipped speech-bubble window and borderless fullscreen.
const WINDOW_MODE_CLIPPED: u8 = 0;
const WINDOW_MODE_BORDERLESS: u8 = 2;
/// Height of the logical 2D viewport for `ui_scale=proportional`.
pub const LOGICAL_VIEWPORT_HEIGHT: u32 = 480;
/// Speed multipliers are stored in thousandths: `1000` is the original rate.
const SPEED_SCALE: u32 = 1000;
/// Shipped `controls.speed_key`.
const DEFAULT_SPEED_KEY: &str = "F9";
/// Shipped `window.startup_hud_ms`.
const DEFAULT_STARTUP_HUD_MS: u32 = 5000;
/// Shipped `autobuy_windup`, in milliseconds.
const DEFAULT_AUTOBUY_WINDUP_MS: u32 = 3000;
/// Shipped `display.fps`.
const DEFAULT_MAX_FPS: u32 = 60;
/// Shipped `wallpaper.wallpaper_fps`.
const DEFAULT_WALLPAPER_FPS: u32 = 60;
/// Shipped `wallpaper.idle_pause_s`, in seconds.
const DEFAULT_WALLPAPER_IDLE_PAUSE_S: u32 = 300;
/// Highest `volume` percent, also the shipped volume.
const MAX_VOLUME: u8 = 100;
/// Highest function key `F<n>`.
const MAX_FUNCTION_KEY: u8 = 12;
/// Shipped `controls.report_key`: marks a bug moment in the session journal.
const DEFAULT_REPORT_KEY: &str = "F12";
/// Shipped `debug.journal`: every play session is recorded.
const DEFAULT_JOURNAL: bool = true;
/// Shipped `debug.journal_keep`: the number of recent session journals kept.
const DEFAULT_JOURNAL_KEEP: u32 = 10;

/// The presentation and physics keys that only a build with the `modern-physics` or `modern-visuals` feature honors,
/// in the order [`Settings::modern_on`] lists them.
pub const MODERN_KEYS: [&str; 4] =
    ["modern.smooth_transitions", "modern.smooth_lighting", "modern.secondary_physics", "modern.interpolation"];

/// Settings-file pairs of a `WindowMode` (0 = clipped window, 1 = plain window, 2 = borderless fullscreen): the
/// mapping of the in-game menu's `Shape` row, shared with `openosaka import`.
pub fn window_mode_pairs(mode: u8) -> [(&'static str, &'static str); 2] {
    [
        ("display.fullscreen", if mode == WINDOW_MODE_BORDERLESS { "borderless" } else { "windowed" }),
        ("window.clip", if mode == WINDOW_MODE_CLIPPED { "on" } else { "off" }),
    ]
}

/// The error for a content directory without imported content.
pub fn missing_content(path: &Path) -> String {
    format!(
        "content not found at {}; run: openosaka import --game <original-dir> --content {}",
        path.display(),
        path.display()
    )
}

/// Default settings file location; `env` looks up an environment variable.
pub fn default_path(env: impl Fn(&str) -> Option<OsString>, windows: bool) -> Option<PathBuf> {
    let set = |key: &str| env(key).filter(|value| !value.is_empty());
    if windows {
        return set("APPDATA").map(|dir| PathBuf::from(dir).join("OpenOsaka").join("settings.toml"));
    }
    let base = match set("XDG_CONFIG_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(set("HOME")?).join(".config"),
    };
    Some(base.join("openosaka").join("settings.toml"))
}

/// Default profile directory: absolute nonempty `$XDG_STATE_HOME/openosaka`, else
/// `$HOME/.local/state/openosaka` (relative or empty `XDG_STATE_HOME` is ignored per the XDG
/// rules); Windows `%LOCALAPPDATA%/OpenOsaka`. `None` when no base is available: the caller must
/// then require an explicit `save_dir`, never fall back to the current directory.
pub fn default_state_dir(env: impl Fn(&str) -> Option<OsString>, windows: bool) -> Option<PathBuf> {
    let set = |key: &str| env(key).filter(|value| !value.is_empty());
    if windows {
        return set("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("OpenOsaka"));
    }
    let base = match set("XDG_STATE_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute()) {
        Some(dir) => dir,
        None => PathBuf::from(set("HOME")?).join(".local").join("state"),
    };
    Some(base.join("openosaka"))
}

/// Persistence options of the command line (`--persistence on|off`, `--save-dir PATH`,
/// `--recover-backup`), shared by every frontend.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistenceCli {
    /// `--persistence` value; `None` when not given.
    pub mode: Option<bool>,
    /// `--save-dir` value.
    pub save_dir: Option<PathBuf>,
    /// `--recover-backup` was given.
    pub recover: bool,
}

/// A resolved, enabled profile: where it lives and the one-shot startup action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Persistence {
    /// Directory that holds the save files.
    pub dir: PathBuf,
    /// Explicitly restore the backup over a malformed or missing primary.
    pub recover: bool,
}

impl Settings {
    /// Resolves the effective profile. Ordinary (windowed/wallpaper) runs default to on; `stateless`
    /// (headless or capture) runs default to off and reach a profile only through an explicit CLI
    /// `--persistence on` together with an explicit CLI `--save-dir`: a file `persistence=on` alone is an
    /// error, never a silent skip or a user-profile access. `--recover-backup` needs an enabled profile.
    pub fn persistence(
        &self,
        cli: PersistenceCli,
        stateless: bool,
        env: impl Fn(&str) -> Option<OsString>,
        windows: bool,
    ) -> Result<Option<Persistence>, String> {
        let on = cli.mode.or(self.persistence).unwrap_or(!stateless);
        if !on {
            if cli.recover {
                return Err("--recover-backup requires persistence on".into());
            }
            return Ok(None);
        }
        if stateless && (cli.mode != Some(true) || cli.save_dir.is_none()) {
            return Err("headless and capture runs write a profile only with an explicit `--persistence on` and `--save-dir PATH` on the command line".into());
        }
        let dir = cli.save_dir.or_else(|| self.save_dir.clone()).or_else(|| default_state_dir(env, windows)).ok_or(
            "no default state directory (XDG_STATE_HOME/HOME, LOCALAPPDATA); pass --save-dir PATH or set paths.save_dir",
        )?;
        Ok(Some(Persistence { dir, recover: cli.recover }))
    }
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Parse file text; relative paths resolve against `base`. Errors name the offending key.
pub fn parse(text: &str, base: &Path) -> Result<Settings, String> {
    let table = text.parse::<toml::Table>().map_err(|error| error.to_string().trim_end().to_owned())?;
    let mut settings = Settings::default();
    for (section, item) in &table {
        let Some(entries) = item.as_table() else {
            return Err(format!("top-level key `{section}`: settings live in sections, e.g. [display]"));
        };
        if !keys::sections().contains(&section.as_str()) {
            return Err(format!("unknown section [{section}]; sections: {}", keys::sections().join(", ")));
        }
        for (name, value) in entries {
            let dotted = format!("{section}.{name}");
            let key = keys::key(&dotted).ok_or_else(|| keys::unknown_key(&dotted))?;
            key.apply(&mut settings, value, base)?;
        }
    }
    settings.finish()?;
    Ok(settings)
}

/// The dotted keys (`section.key`) the file text sets, commented-out lines excluded; a key present with any value
/// counts as defined.
pub fn defined_keys(text: &str) -> Result<BTreeSet<String>, String> {
    let table = text.parse::<toml::Table>().map_err(|error| error.to_string().trim_end().to_owned())?;
    Ok(table
        .iter()
        .filter_map(|(section, item)| item.as_table().map(|entries| (section, entries)))
        .flat_map(|(section, entries)| entries.keys().map(move |name| format!("{section}.{name}")))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> &'static Path {
        Path::new("/cfg dir")
    }

    fn parsed(text: &str) -> Settings {
        parse(text, base()).unwrap()
    }

    fn refused(text: &str) -> String {
        parse(text, base()).unwrap_err()
    }

    #[test]
    fn seed_key_is_optional_u32() {
        assert_eq!(parsed("").seed, None);
        assert_eq!(parsed("[game]\nseed = 4294967295\n").seed, Some(u32::MAX));
        for bad in ["seed = -1", "seed = 4294967296", "seed = \"abc\"", "seed = 1.5"] {
            assert!(parse(&format!("[game]\n{bad}\n"), base()).is_err(), "{bad:?}");
        }
        assert!(parse("[game]\nseed = 1\nseed = 2\n", base()).is_err());
    }

    #[test]
    fn speed_and_autobuy_keys_parse_and_reject() {
        let d = parsed("");
        assert_eq!(
            (d.speed_milli, d.speed_key.as_deref(), d.autobuy, d.autobuy_windup_ms),
            (1000, Some("F9"), false, 3000)
        );
        assert!(d.interpolation && !parsed("[modern]\ninterpolation = false\n").interpolation);
        assert!(parse("[modern]\ninterpolation = \"maybe\"\n", base()).is_err());
        let s = parsed(
            "[game]\nspeed = 1.5\nspeed_presets = [0.5, 3, 10000]\nautobuy = true\nautobuy_windup_ms = 0\n[controls]\nspeed_key = \"q\"\n",
        );
        assert_eq!(
            (s.speed_milli, s.speed_presets.as_slice(), s.speed_key.as_deref()),
            (1500, &[500, 3000, 10_000_000][..], Some("Q"))
        );
        assert!(s.autobuy && s.autobuy_windup_ms == 0);
        assert_eq!(parsed("[controls]\nspeed_key = \"off\"\n").speed_key, None);
        for bad in [
            "[game]\nspeed = 0",
            "[game]\nspeed = -1",
            "[game]\nspeed = \"x\"",
            "[game]\nspeed = inf",
            "[game]\nspeed = 0.0001",
            "[game]\nspeed_presets = [1, 2, \"x\"]",
            "[game]\nspeed_presets = []",
            "[game]\nspeed_presets = 2",
            "[controls]\nspeed_key = \"F13\"",
            "[controls]\nspeed_key = \"F0\"",
            "[controls]\nspeed_key = \"F+1\"",
            "[controls]\nspeed_key = \"ab\"",
            "[controls]\nspeed_key = 5",
            "[game]\nautobuy_windup_ms = -1",
        ] {
            assert!(parse(&format!("{bad}\n"), base()).is_err(), "{bad}");
        }
        assert_eq!(parsed("[controls]\nspeed_key = \"f11\"\n").speed_key.as_deref(), Some("F11"));
    }

    /// The report key defaults to F12, can be switched off, and may not share the speed key.
    #[test]
    fn report_key_and_journal_keys_default_parse_and_reject() {
        let d = parsed("");
        assert_eq!((d.report_key.as_deref(), d.journal, d.journal_keep), (Some("F12"), true, 10));
        let s = parsed("[controls]\nreport_key = \"f10\"\n[debug]\njournal = false\njournal_keep = 3\n");
        assert_eq!((s.report_key.as_deref(), s.journal, s.journal_keep), (Some("F10"), false, 3));
        assert_eq!(parsed("[controls]\nreport_key = \"off\"\n").report_key, None);
        for bad in ["[debug]\njournal_keep = 0", "[debug]\njournal_keep = 1001", "[debug]\njournal = \"on\""] {
            assert!(parse(&format!("{bad}\n"), base()).is_err(), "{bad}");
        }
        assert_eq!(
            refused("[controls]\nspeed_key = \"F12\"\n"),
            "controls.report_key and controls.speed_key must differ"
        );
        let moved = parsed("[controls]\nspeed_key = \"F12\"\nreport_key = \"F9\"\n");
        assert_eq!((moved.speed_key.as_deref(), moved.report_key.as_deref()), (Some("F12"), Some("F9")));
    }

    /// The modern secondary motion is on by default and off in `original()`; invalid values are refused and the
    /// removed flat keys are unknown.
    #[test]
    fn secondary_physics_key_defaults_on_and_the_original_stays_off() {
        assert!(VisualOptions::default().secondary_physics);
        assert!(!VisualOptions::original().secondary_physics);
        assert!(parsed("").visual.secondary_physics);
        assert!(parsed("[modern]\nsecondary_physics = true\n").visual.secondary_physics);
        assert!(!parsed("[modern]\nsecondary_physics = false\n").visual.secondary_physics);
        assert!(parse("[modern]\nsecondary_physics = \"maybe\"\n", base()).is_err());
        assert!(refused("[modern]\nhair_physics = true\n").starts_with("unknown key `modern.hair_physics`"));
        assert!(parse("[modern]\nsecondary_contacts = true\n", base()).is_err());
        assert!(parse("collisions = \"modern\"\n", base()).is_err());
    }

    /// Only keys the file sets to `true` are remembered as requests, in registry order; defaults and `false` are not.
    #[test]
    fn modern_keys_set_on_are_listed_in_registry_order() {
        assert!(parsed("").modern_on.is_empty());
        let text = "[modern]\ninterpolation = true\nsmooth_lighting = false\nsecondary_physics = true\n[display]\nmipmaps = true\n";
        assert_eq!(parsed(text).modern_on, ["modern.secondary_physics", "modern.interpolation"]);
        let flipped = parsed(text)
            .with_overrides(&Overrides {
                set: vec![
                    ("modern.interpolation".into(), "off".into()),
                    ("modern.smooth_transitions".into(), "on".into()),
                ],
                ..Overrides::default()
            })
            .unwrap();
        assert_eq!(flipped.modern_on, ["modern.smooth_transitions", "modern.secondary_physics"]);
    }

    /// First run: the missing explicit file is created from the registry and loads as the defaults.
    #[test]
    fn load_or_create_writes_the_documented_defaults_when_the_file_is_missing() {
        let scratch = crate::test_scratch::Scratch::new("first-run");
        let path = scratch.join("nested/openosaka-app.toml");
        let settings = Settings::load_or_create(Some(&path)).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), default_settings_text());
        assert_eq!(settings.source.as_deref(), Some(path.as_path()));
        let defaults = Settings { source: settings.source.clone(), ..Settings::default() };
        assert_eq!(settings, defaults);
    }

    /// An existing file is never rewritten; a file that cannot be created is a warning, not an error.
    #[test]
    fn load_or_create_keeps_an_existing_file_and_survives_a_write_failure() {
        let scratch = crate::test_scratch::Scratch::new("first-run-keep");
        let path = scratch.join("settings.toml");
        std::fs::write(&path, "[audio]\nvolume = 7\n").unwrap();
        assert_eq!(Settings::load_or_create(Some(&path)).unwrap().volume, 7);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[audio]\nvolume = 7\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = scratch.join("locked");
            std::fs::create_dir(&locked).unwrap();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
            let unwritable = locked.join("settings.toml");
            let loaded = Settings::load_or_create(Some(&unwritable)).unwrap();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(loaded.volume, Settings::default().volume);
            assert!(
                !unwritable.exists() || std::fs::read_to_string(&unwritable).unwrap() == default_settings_text(),
                "root may write anyway"
            );
        }
    }

    /// The old flat file is never read: a missing `settings.toml` next to a `settings.conf` only yields a warning.
    #[test]
    fn an_old_settings_conf_next_to_a_missing_toml_is_only_a_warning() {
        let scratch = crate::test_scratch::Scratch::new("old-format");
        let toml = scratch.join("settings.toml");
        assert_eq!(old_format_warning(&toml), None);
        std::fs::write(scratch.join("settings.conf"), "volume=7\n").unwrap();
        let warning = old_format_warning(&toml).unwrap();
        assert!(warning.starts_with("warning: ") && warning.contains("settings.conf uses the old settings format"));
        assert!(warning.contains(&format!("settings now live in {}", toml.display())), "{warning}");
        std::fs::write(&toml, "").unwrap();
        assert_eq!(old_format_warning(&toml), None, "an existing settings.toml silences it");
        assert_eq!(Settings::load(Some(&toml)).unwrap().volume, Settings::default().volume);
    }

    #[test]
    fn mipmaps_defaults_off_and_parses() {
        assert!(!Settings::default().mipmaps);
        assert!(!parsed("").mipmaps);
        assert!(parsed("[display]\nmipmaps = true\n").mipmaps);
        assert!(!parsed("[display]\nmipmaps = false\n").mipmaps);
    }

    #[test]
    fn mipmaps_rejects_garbage() {
        for bad in ["\"maybe\"", "\"\"", "1", "\"on\"", "\"true\""] {
            assert!(parse(&format!("[display]\nmipmaps = {bad}\n"), base()).is_err(), "{bad:?}");
        }
        assert!(parse("[display]\nmipmaps = true\nmipmaps = false\n", base()).is_err());
    }

    /// The proportional UI viewport is 480 high at the canvas aspect, so every `WindowConfig` canvas of the same
    /// height scales the UI by the same physical factor; `original` and the source fixtures keep the canvas.
    #[test]
    fn proportional_ui_viewport_normalizes_height_and_original_keeps_the_canvas() {
        let proportional = VisualOptions::default();
        assert_eq!(proportional.ui_scale, UiScale::Proportional);
        assert_eq!(
            [(640, 480), (800, 600), (1280, 1024)].map(|canvas| proportional.ui_viewport(canvas)),
            [(640, 480), (640, 480), (600, 480)],
        );
        let original = VisualOptions::original();
        assert_eq!(original.ui_viewport((1280, 1024)), (1280, 1024));
        assert_eq!(parsed("[display]\nui_scale = \"original\"\n").visual.ui_scale, UiScale::Original);
        assert!(parse("[display]\nui_scale = \"huge\"\n", base()).is_err());
    }

    #[test]
    fn comments_blank_lines_and_values() {
        let s = parsed(
            "# note\n\n[display]\n  backend = \"vulkan\" \nwidth = 1920\nheight = 1080\nfullscreen = \"borderless\"\nvsync = false\nmax_fps = 144\n[game]\npacing = \"original\"\n[audio]\nenabled = false\nvolume = 40\n",
        );
        assert_eq!(s.backend, Backend::Vulkan);
        assert_eq!(s.pacing, Pacing::Original);
        assert_eq!(s.size, Some((1920, 1080)));
        assert_eq!(s.fullscreen, Fullscreen::Borderless);
        assert!(!s.vsync && s.audio == Some(false));
        assert_eq!((s.max_fps, s.volume), (Some(144), 40));
    }

    #[test]
    fn wallpaper_keys_default_and_parse() {
        let d = parsed("");
        assert_eq!((d.mode, d.wallpaper_output.as_deref(), d.wallpaper_fps), (Mode::Window, None, 60));
        let s = parsed("[display]\nmode = \"wallpaper\"\n[wallpaper]\noutput = \"DP-1\"\nfps = 0\n");
        assert_eq!((s.mode, s.wallpaper_output.as_deref(), s.wallpaper_fps), (Mode::Wallpaper, Some("DP-1"), 0));
        let s = parsed("[display]\nmode = \"window\"\n[wallpaper]\noutput = \"all\"\nfps = 60\n");
        assert_eq!((s.mode, s.wallpaper_output, s.wallpaper_fps), (Mode::Window, None, 60));
        assert!(
            d.describe()
                .contains("display.mode=window wallpaper.output=all wallpaper.fps=60 wallpaper.idle_pause_s=300")
        );
        assert_eq!(d.wallpaper_idle_pause, 300);
        assert_eq!(parsed("[wallpaper]\nidle_pause_s = 0\n").wallpaper_idle_pause, 0);
        assert_eq!(parsed("[wallpaper]\nidle_pause_s = 600\n").wallpaper_idle_pause, 600);
    }

    #[test]
    fn wallpaper_keys_reject_invalid_and_duplicate() {
        assert!(refused("[display]\nmode = \"desktop\"\n").starts_with("`display.mode` must be"));
        assert!(refused("[wallpaper]\noutput = \"\"\n").starts_with("`wallpaper.output` must be"));
        assert!(refused("[wallpaper]\nfps = -1\n").starts_with("`wallpaper.fps` must be an integer"));
        assert!(parse("[wallpaper]\nfps = \"x\"\n", base()).is_err());
        assert!(refused("[wallpaper]\nidle_pause_s = -1\n").contains("`wallpaper.idle_pause_s` must be an integer"));
        assert!(parse("[wallpaper]\nidle_pause_s = \"x\"\n", base()).is_err());
        for duplicate in [
            "[wallpaper]\nidle_pause_s = 1\nidle_pause_s = 2\n",
            "[display]\nmode = \"window\"\nmode = \"wallpaper\"\n",
            "[wallpaper]\noutput = \"a\"\noutput = \"b\"\n",
            "[wallpaper]\nfps = 1\nfps = 2\n",
            "[wallpaper]\nfps = 1\n[wallpaper]\nfps = 2\n",
        ] {
            assert!(parse(duplicate, base()).is_err(), "{duplicate}");
        }
    }

    /// Errors name the key, the section or the expectation.
    #[test]
    fn errors_name_the_key() {
        assert_eq!(refused("[display]\nvsync = \"on\"\n"), "`display.vsync` must be true or false (found \"on\")");
        assert_eq!(
            refused("[display]\nbackend = \"metal\"\n"),
            "`display.backend` must be \"auto\", \"vulkan\" or \"opengl\" (found \"metal\")"
        );
        assert_eq!(refused("[audio]\nvolume = 101\n"), "`audio.volume` must be an integer 0..=100 (found 101)");
        assert_eq!(
            refused("[x]\na = 1\n"),
            "unknown section [x]; sections: paths, game, display, window, audio, modern, wallpaper, controls, debug"
        );
        assert_eq!(
            refused("[display]\nx = 1\n"),
            format!("unknown key `display.x`; keys of [display]: {}", keys::section_keys("display").join(", "))
        );
        assert!(refused("[display]\nx = 1\n").contains("keys of [display]: backend, resolution, fit"));
        assert_eq!(refused("x = 1\n"), "top-level key `x`: settings live in sections, e.g. [display]");
        assert_eq!(refused("vsync = true\n"), "top-level key `vsync`: settings live in sections, e.g. [display]");
        assert!(refused("[display]\nwidth = 0\nheight = 1\n").starts_with("`display.width` must be an integer 1..="));
        assert!(!refused("[game\n").is_empty(), "a malformed file is reported");
    }

    #[test]
    fn a_wrong_type_is_refused_with_the_key_even_for_nested_tables() {
        assert!(refused("[display.vsync]\nx = 1\n").starts_with("`display.vsync` must be true or false"));
    }

    #[test]
    fn visual_controls_reject_invalid_values_and_duplicates_instead_of_falling_back() {
        for (key, valid, invalid) in
            [("smooth_transitions", "false", "\"original\""), ("smooth_lighting", "false", "\"false\"")]
        {
            assert!(parse(&format!("[modern]\n{key} = {invalid}\n"), base()).is_err(), "{key} accepted {invalid}");
            assert!(
                parse(&format!("[modern]\n{key} = {valid}\n{key} = {valid}\n"), base()).is_err(),
                "{key} accepted a duplicate"
            );
        }
    }

    #[test]
    fn size_needs_both_extents() {
        assert_eq!(refused("[display]\nwidth = 800\n"), "display.width and display.height must be set together");
        assert_eq!(refused("[display]\nheight = 600\n"), "display.width and display.height must be set together");
        assert_eq!(parsed("[display]\nwidth = 800\nheight = 600\n").size, Some((800, 600)));
        let width_only = Overrides { set: vec![("display.width".into(), "640".into())], ..Overrides::default() };
        assert!(Settings::default().with_overrides(&width_only).unwrap_err().contains("must be set together"));
        let file = parsed("[display]\nwidth = 800\nheight = 600\n");
        assert_eq!(file.with_overrides(&width_only).unwrap().size, Some((640, 600)));
    }

    #[test]
    fn fit_defaults_to_expand_and_parses_bars() {
        let d = parsed("");
        assert_eq!(d.fit, Fit::Expand);
        assert!(d.describe().contains("game.pacing=modern display.fit=expand display.size=auto"));
        let s = parsed("[display]\nfit = \"bars\"\n");
        assert_eq!(s.fit, Fit::Bars);
        assert!(s.describe().contains("display.fit=bars"));
        assert_eq!(parsed("[display]\nfit = \"expand\"\n").fit, Fit::Expand);
    }

    #[test]
    fn fit_rejects_invalid_and_duplicate() {
        assert!(refused("[display]\nfit = \"cover\"\n").starts_with("`display.fit` must be"));
        assert!(refused("[display]\nfit = \"\"\n").starts_with("`display.fit` must be"));
        assert!(parse("[display]\nfit = \"bars\"\nfit = \"expand\"\n", base()).is_err());
    }

    #[test]
    fn max_fps_zero_is_uncapped_and_volume_is_bounded() {
        assert_eq!(parsed("[display]\nmax_fps = 0\n").max_fps, None);
        assert!(parse("[display]\nmax_fps = -1\n", base()).is_err());
        assert_eq!(parsed("[audio]\nvolume = 0\n").volume, 0);
        assert_eq!(parsed("[audio]\nvolume = 100\n").volume, 100);
        assert!(parse("[audio]\nvolume = 101\n", base()).is_err());
        assert!(parse("[audio]\nvolume = -1\n", base()).is_err());
    }

    #[test]
    fn relative_paths_use_file_dir_and_keep_spaces() {
        let s = parsed("[paths]\ncontent = \"my content/pack#1\"\nsave_dir = \"/abs path/state\"\n");
        assert_eq!(s.content, Some(PathBuf::from("/cfg dir/my content/pack#1")));
        assert_eq!(parsed("").content, None);
        assert!(parse("[paths]\ncontent = \"\"\n", base()).is_err());
        assert_eq!(s.save_dir, Some(PathBuf::from("/abs path/state")));
    }

    #[test]
    fn the_old_flat_assets_key_is_just_an_unknown_top_level_key() {
        assert_eq!(
            refused("assets = \"./native-assets\"\n"),
            "top-level key `assets`: settings live in sections, e.g. [display]"
        );
    }

    #[test]
    fn mods_default_next_to_content_and_the_key_overrides_it() {
        let settings = Settings { source: Some(PathBuf::from("/cfg dir/settings.toml")), ..Settings::default() };
        assert_eq!(settings.mods_dir(), PathBuf::from("/cfg dir/mods"));
        let moved = Settings { content: Some(PathBuf::from("/data/open content")), ..Settings::default() };
        assert_eq!(moved.mods_dir(), PathBuf::from("/data/mods"));
        let s = parsed("[paths]\nmods = \"my mods\"\n");
        assert_eq!(s.mods, Some(PathBuf::from("/cfg dir/my mods")));
        assert_eq!(s.mods_dir(), PathBuf::from("/cfg dir/my mods"));
        assert_eq!(parsed("").mods, None);
        assert!(parse("[paths]\nmods = \"\"\n", base()).is_err());
    }

    #[test]
    fn content_defaults_next_to_the_settings_file_and_missing_content_explains_the_import() {
        let settings = Settings { source: Some(PathBuf::from("/cfg dir/settings.toml")), ..Settings::default() };
        assert_eq!(settings.content_path(), PathBuf::from("/cfg dir/content"));
        let content = settings.content_path();
        assert_eq!(
            settings.content_dir().unwrap_err(),
            format!(
                "content not found at {}; run: openosaka import --game <original-dir> --content {}",
                content.display(),
                content.display()
            )
        );
    }

    /// Defaults < file < `--set` < `--content`.
    #[test]
    fn cli_overrides_file() {
        let file = parsed("[paths]\ncontent = \"a\"\n[display]\nbackend = \"vulkan\"\n[game]\npacing = \"original\"\n");
        let overrides = Overrides {
            content: Some("cli".into()),
            set: vec![
                ("display.backend".into(), "opengl".into()),
                ("paths.content".into(), "from-set".into()),
                ("audio.volume".into(), "40".into()),
            ],
        };
        let s = file.clone().with_overrides(&overrides).unwrap();
        assert_eq!(s.content, Some(PathBuf::from("cli")));
        assert_eq!((s.backend, s.pacing, s.volume), (Backend::OpenGl, Pacing::Original, 40));
        let set_only = Overrides { set: vec![("paths.content".into(), "from-set".into())], ..Overrides::default() };
        assert_eq!(file.with_overrides(&set_only).unwrap().content, Some(PathBuf::from("from-set")));
        assert_eq!(Settings::default().with_overrides(&Overrides::default()).unwrap(), Settings::default());
    }

    #[test]
    fn bad_overrides_are_refused_with_the_registry_message() {
        let one = |name: &str, text: &str| {
            Settings::default()
                .with_overrides(&Overrides { set: vec![(name.into(), text.into())], ..Overrides::default() })
                .unwrap_err()
        };
        assert_eq!(one("display.vsync", "maybe"), "`display.vsync` must be true or false (found \"maybe\")");
        assert!(one("display.nope", "1").starts_with("unknown key `display.nope`; keys of [display]: "));
        assert!(one("vsync", "on").starts_with("unknown key `vsync`; keys look like `section.key`"));
        assert_eq!(one("controls.speed_key", "F12"), "controls.report_key and controls.speed_key must differ");
    }

    #[test]
    fn defined_keys_lists_the_uncommented_dotted_keys() {
        let text = "# audio.volume stays a comment\n[audio]\n# volume = 5\nenabled = false\n[display]\nvsync = true\n";
        let keys: Vec<String> = defined_keys(text).unwrap().into_iter().collect();
        assert_eq!(keys, ["audio.enabled", "display.vsync"]);
        assert!(defined_keys("[audio\n").is_err());
        assert!(defined_keys(&default_settings_text()).unwrap().is_empty());
    }

    #[test]
    fn default_path_selection() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| OsString::from(v))
        };
        let tail = Path::new("openosaka").join("settings.toml");
        assert_eq!(
            default_path(env(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]), false),
            Some(Path::new("/x").join(&tail))
        );
        assert_eq!(
            default_path(env(&[("XDG_CONFIG_HOME", ""), ("HOME", "/h")]), false),
            Some(Path::new("/h/.config").join(&tail))
        );
        assert_eq!(default_path(env(&[]), false), None);
        assert_eq!(
            default_path(env(&[("APPDATA", "C:\\Users\\a"), ("HOME", "/h")]), true),
            Some(PathBuf::from("C:\\Users\\a").join("OpenOsaka").join("settings.toml"))
        );
        assert_eq!(default_path(env(&[("HOME", "/h")]), true), None);
    }

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn window_mode_pairs_use_the_dotted_keys() {
        assert_eq!(window_mode_pairs(0), [("display.fullscreen", "windowed"), ("window.clip", "on")]);
        assert_eq!(window_mode_pairs(2), [("display.fullscreen", "borderless"), ("window.clip", "off")]);
        for mode in 0..=2 {
            for (name, text) in window_mode_pairs(mode) {
                assert!(keys::key(name).is_some_and(|key| key.parse_cli(text).is_ok()), "{name}={text}");
            }
        }
    }

    #[test]
    fn persistence_keys_default_and_parse() {
        let d = parsed("");
        assert_eq!((d.persistence, d.save_dir), (None, None));
        let s = parsed("[game]\npersistence = false\n[paths]\nsave_dir = \"profile dir\"\n");
        assert_eq!((s.persistence, s.save_dir), (Some(false), Some(PathBuf::from("/cfg dir/profile dir"))));
        assert!(refused("[game]\npersistence = \"yes\"\n").starts_with("`game.persistence` must be true or false"));
        assert!(refused("[paths]\nsave_dir = \"\"\n").starts_with("`paths.save_dir` must be a non-empty string"));
        assert!(parse("[game]\npersistence = true\npersistence = false\n", base()).is_err());
    }

    /// An absolute directory on the host: the XDG rules ignore a relative `XDG_STATE_HOME`, and `/x` has no drive on Windows.
    const ABSOLUTE: &str = if cfg!(windows) { "C:\\x" } else { "/x" };

    #[test]
    fn state_dir_follows_the_xdg_and_windows_rules() {
        let tail = Path::new("openosaka");
        assert_eq!(
            default_state_dir(env(&[("XDG_STATE_HOME", ABSOLUTE), ("HOME", "/h")]), false),
            Some(Path::new(ABSOLUTE).join(tail))
        );
        for xdg in ["", "relative/state"] {
            assert_eq!(
                default_state_dir(env(&[("XDG_STATE_HOME", xdg), ("HOME", "/h")]), false),
                Some(Path::new("/h/.local/state").join(tail))
            );
        }
        assert_eq!(default_state_dir(env(&[]), false), None);
        assert_eq!(
            default_state_dir(env(&[("LOCALAPPDATA", "C:\\L"), ("HOME", "/h")]), true),
            Some(PathBuf::from("C:\\L").join("OpenOsaka"))
        );
        assert_eq!(default_state_dir(env(&[("HOME", "/h")]), true), None);
    }

    const STATE: &[(&str, &str)] = &[("XDG_STATE_HOME", ABSOLUTE)];

    fn resolve(
        file: &str,
        cli: PersistenceCli,
        stateless: bool,
        vars: &[(&str, &str)],
    ) -> Result<Option<Persistence>, String> {
        parsed(file).persistence(cli, stateless, env(vars), false)
    }

    #[test]
    fn ordinary_runs_default_on_with_the_state_root_and_explicit_off_wins() {
        let on = resolve("", PersistenceCli::default(), false, STATE).unwrap().unwrap();
        assert_eq!(on.dir, Path::new(ABSOLUTE).join("openosaka"));
        assert!(!on.recover);
        let file_dir =
            resolve("[paths]\nsave_dir = \"p\"\n", PersistenceCli::default(), false, STATE).unwrap().unwrap();
        assert_eq!(file_dir.dir, PathBuf::from("/cfg dir/p"));
        let cli_dir = PersistenceCli { save_dir: Some("c".into()), ..Default::default() };
        assert_eq!(
            resolve("[paths]\nsave_dir = \"p\"\n", cli_dir, false, STATE).unwrap().unwrap().dir,
            PathBuf::from("c")
        );
        assert!(resolve("[game]\npersistence = false\n", PersistenceCli::default(), false, STATE).unwrap().is_none());
        let cli_on = PersistenceCli { mode: Some(true), ..Default::default() };
        assert!(resolve("[game]\npersistence = false\n", cli_on, false, STATE).unwrap().is_some());
        let cli_off = PersistenceCli { mode: Some(false), ..Default::default() };
        assert!(resolve("", cli_off, false, STATE).unwrap().is_none());
        let error = resolve("", PersistenceCli::default(), false, &[]).unwrap_err();
        assert!(error.contains("--save-dir"), "{error}");
    }

    #[test]
    fn headless_and_capture_never_reach_a_profile_without_explicit_cli_on_and_save_dir() {
        assert!(resolve("", PersistenceCli::default(), true, STATE).unwrap().is_none());
        // An implicitly loaded `game.persistence = true` (file) is an error, with or without a file save_dir.
        for file in ["[game]\npersistence = true\n", "[game]\npersistence = true\n[paths]\nsave_dir = \"p\"\n"] {
            assert!(resolve(file, PersistenceCli::default(), true, STATE).unwrap_err().contains("--persistence on"));
            let dir_only = PersistenceCli { save_dir: Some("d".into()), ..Default::default() };
            assert!(resolve(file, dir_only, true, STATE).is_err());
            let on_only = PersistenceCli { mode: Some(true), ..Default::default() };
            assert!(resolve(file, on_only, true, STATE).is_err());
        }
        let explicit = PersistenceCli { mode: Some(true), save_dir: Some("d".into()), ..Default::default() };
        assert_eq!(resolve("", explicit, true, STATE).unwrap().unwrap().dir, PathBuf::from("d"));
        // An explicit off keeps the stateless behavior even over a file `true`.
        let off = PersistenceCli { mode: Some(false), ..Default::default() };
        assert!(resolve("[game]\npersistence = true\n", off, true, STATE).unwrap().is_none());
    }

    #[test]
    fn recover_needs_persistence_and_carries_through() {
        let recover = PersistenceCli { recover: true, ..Default::default() };
        let on = resolve("", recover.clone(), false, STATE).unwrap().unwrap();
        assert!(on.recover);
        assert!(
            resolve("[game]\npersistence = false\n", recover, false, STATE)
                .unwrap_err()
                .contains("requires persistence")
        );
    }
}
