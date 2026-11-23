//! The resolved settings: [`Settings`] and its defaults, the command-line [`Overrides`], loading and first-run creation
//! of the file, the parser, and the warning for the old flat format.

use crate::defaults::{
    DEFAULT_AUTOBUY_WINDUP_MS, DEFAULT_BATTERY_FPS, DEFAULT_BRIGHTNESS_PERCENT, DEFAULT_JOURNAL, DEFAULT_JOURNAL_KEEP,
    DEFAULT_MAX_FPS, DEFAULT_MUTE_WHEN_HIDDEN, DEFAULT_REPORT_KEY, DEFAULT_SHARE_SCENE, DEFAULT_SPEED_KEY,
    DEFAULT_STARTUP_HUD_MS, DEFAULT_WALLPAPER_FPS, DEFAULT_WALLPAPER_IDLE_PAUSE_S, DEFAULT_WALLPAPER_PAUSE, MAX_VOLUME,
    RENDER_SCALE_UNIT, SPEED_SCALE,
};
use crate::error::SettingsError;
use crate::options::{Backend, Fit, Fullscreen, Mode, Pacing, SplashSource, TextureCompression, VisualOptions};
use crate::paths::{SaveName, default_path};
use crate::{keys, presets, write};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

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
    /// Register a system tray icon when a desktop frontend starts.
    pub tray: bool,
    /// Frame pacing mode.
    pub pacing: Pacing,
    /// Startup-only presentation options.
    pub visual: VisualOptions,
    /// Minimum startup-window time in ms from the start of loading; 0 = none.
    pub startup_hud_ms: u32,
    /// `window.splash`: what the startup window shows.
    pub splash: SplashSource,
    /// Initial physical client size (width, height).
    pub size: Option<(u32, u32)>,
    /// Menu "resolution" = original `WindowConfig` (canvas 640x480 / 800x600 / 1280x1024); `None` = the shipped
    /// default ([`DEFAULT_WINDOW_CONFIG`](crate::DEFAULT_WINDOW_CONFIG)).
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
    /// `display.texture_compression`: whether scene textures may be kept compressed on the GPU (BC7).
    pub texture_compression: TextureCompression,
    /// Window or borderless placement.
    pub fullscreen: Fullscreen,
    /// `display.render_scale` in thousandths: the 3D view is drawn at this fraction of the size it is shown at
    /// (`RENDER_SCALE_UNIT` = every pixel).
    pub render_scale_milli: u32,
    /// `display.brightness` in percent: scales the 3D picture without changing the 2D interface.
    pub brightness_percent: u16,
    /// `display.ui_brightness` in percent: scales only the in-game interface's RGB.
    pub ui_brightness_percent: u16,
    /// `game.speed` in thousandths (modern pacing only).
    pub speed_milli: u32,
    /// `game.speed_presets` in thousandths.
    pub speed_presets: Vec<u32>,
    /// `wallpaper.share_scene`: outputs of the same shape and different sizes draw one scene, at the largest.
    pub wallpaper_share_scene: bool,
    /// Canonical key name (`F9`, `Q`, `5`); `None` = no keybind.
    pub speed_key: Option<String>,
    /// Present interpolated states between game updates (window, modern pacing).
    pub interpolation: bool,
    /// Buy the shop offer automatically once the windup elapses.
    pub autobuy: bool,
    /// Milliseconds the offer stays open before autobuy clicks.
    pub autobuy_windup_ms: u32,
    /// Wait for vertical blank before presenting.
    pub vsync: bool,
    /// `None` = uncapped presentation.
    pub max_fps: Option<u32>,
    /// `display.battery_fps`: the frame cap while the computer runs on battery or in the power-saving mode; `0` = none.
    pub battery_fps: u32,
    /// Explicit modern override; `None` = [`DEFAULT_AUDIO`](crate::DEFAULT_AUDIO) (on, the shipped original
    /// `SoundMode` 1).
    pub audio: Option<bool>,
    /// Master volume percent, 0..=100.
    pub volume: u8,
    /// `audio.mute_when_hidden`: the game is silent while its window is hidden or the wallpaper is paused.
    pub mute_when_hidden: bool,
    /// Frontend selector; openosaka runs windowed and rejects `Wallpaper` (plugin only).
    pub mode: Mode,
    /// Wallpaper output name; `None` = all outputs.
    pub wallpaper_output: Option<String>,
    /// Wallpaper frame cap; `0` = display rate.
    pub wallpaper_fps: u32,
    /// Seconds without user input before the wallpaper stops presenting (`0` = never).
    pub wallpaper_idle_pause: u32,
    /// `wallpaper.pause_on_battery`: the wallpaper stops drawing while the computer runs on battery.
    pub wallpaper_pause_on_battery: bool,
    /// `wallpaper.pause_on_power_saver`: the wallpaper stops drawing while the system's power-saving mode is on.
    pub wallpaper_pause_on_power_saver: bool,
    /// `wallpaper.pause_on_fullscreen`: the wallpaper stops drawing while another application runs full screen.
    pub wallpaper_pause_on_fullscreen: bool,
    /// File `game.persistence`; `None` = default (on for ordinary runs, off for headless/capture).
    pub persistence: Option<bool>,
    /// File `paths.saves`, resolved against the file's directory; `None` = `saves` in the default state directory.
    pub saves: Option<PathBuf>,
    /// `game.save`: the save that plays, a folder of the saves directory.
    pub save: SaveName,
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
            fit: Fit::ExpandBoth,
            tray: true,
            pacing: Pacing::Modern,
            visual: VisualOptions::default(),
            startup_hud_ms: DEFAULT_STARTUP_HUD_MS,
            splash: SplashSource::default(),
            size: None,
            resolution: None,
            camera_auto: None,
            hirahira: None,
            fix_position: None,
            topmost: None,
            render_scale_milli: RENDER_SCALE_UNIT,
            brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            ui_brightness_percent: DEFAULT_BRIGHTNESS_PERCENT,
            initialize: false,
            wallpaper_share_scene: DEFAULT_SHARE_SCENE,
            window_clip: false,
            mipmaps: false,
            texture_compression: TextureCompression::Auto,
            fullscreen: Fullscreen::Windowed,
            speed_milli: SPEED_SCALE,
            speed_presets: vec![500, 1000, 2000, 4000, 10000],
            speed_key: Some(DEFAULT_SPEED_KEY.to_owned()),
            interpolation: true,
            autobuy: false,
            autobuy_windup_ms: DEFAULT_AUTOBUY_WINDUP_MS,
            vsync: true,
            max_fps: DEFAULT_MAX_FPS.into(),
            battery_fps: DEFAULT_BATTERY_FPS,
            audio: None,
            volume: MAX_VOLUME,
            mute_when_hidden: DEFAULT_MUTE_WHEN_HIDDEN,
            mode: Mode::Window,
            wallpaper_output: None,
            wallpaper_fps: DEFAULT_WALLPAPER_FPS,
            wallpaper_idle_pause: DEFAULT_WALLPAPER_IDLE_PAUSE_S,
            wallpaper_pause_on_battery: DEFAULT_WALLPAPER_PAUSE,
            wallpaper_pause_on_power_saver: DEFAULT_WALLPAPER_PAUSE,
            wallpaper_pause_on_fullscreen: DEFAULT_WALLPAPER_PAUSE,
            persistence: None,
            saves: None,
            save: SaveName::default(),
            seed: None,
            report_key: Some(DEFAULT_REPORT_KEY.to_owned()),
            journal: DEFAULT_JOURNAL,
            journal_keep: DEFAULT_JOURNAL_KEEP,
        }
    }
}

/// The command-line values that win over the settings file: `--content`, `--preset` and every `--set KEY=VALUE`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    /// `--content`: the imported content directory; wins over `paths.content` and `--set paths.content=`.
    pub content: Option<PathBuf>,
    /// `--preset`: the name of a preset ([`presets`]) applied over the file and under every `--set`.
    pub preset: Option<String>,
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
            Ok(bytes) => {
                String::from_utf8(bytes).map_err(|_| invalid(SettingsError::NotUtf8 { path: path.clone() }))?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && !required => return Ok(Self::default()),
            Err(source) => return Err(io::Error::new(source.kind(), SettingsError::Read { path, source })),
        };
        parse(&text, path.parent().unwrap_or(Path::new("")))
            .map(|mut settings| {
                settings.source = Some(path.clone());
                settings
            })
            .map_err(|source| invalid(SettingsError::File { path: path.clone(), source: Box::new(source) }))
    }

    /// [`Settings::load`] for the frontends: a settings file that does not exist yet (the explicit one, else the
    /// default-location one) is first created from [`default_settings_text`](crate::default_settings_text), so the
    /// first run leaves a documented file to edit. An existing file is never touched. Failing to create it prints a
    /// `warning:` and the run goes on with the defaults.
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

    /// Apply the command-line values over the file values: the preset, then every `--set` (registry-validated), then
    /// `--content`.
    pub fn with_overrides(mut self, overrides: &Overrides) -> Result<Self, SettingsError> {
        if let Some(name) = &overrides.preset {
            let preset = presets::load(name, &self.presets_dir())?;
            let base = self.config_dir().unwrap_or_default();
            preset.apply(&mut self, &base)?;
        }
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
    fn finish(&self) -> Result<(), SettingsError> {
        if self.size.is_some_and(|(width, height)| width == 0 || height == 0) {
            return Err(SettingsError::SizeNotPaired);
        }
        if self.speed_key.is_some() && self.speed_key == self.report_key {
            return Err(SettingsError::KeysCollide);
        }
        Ok(())
    }

    /// The directory of the settings file: the loaded file's, else the default location's; `None` when neither exists.
    /// Relative paths of a preset resolve against it, as the ones of the file do.
    pub fn config_dir(&self) -> Option<PathBuf> {
        self.source.as_deref().and_then(Path::parent).map(Path::to_path_buf).or_else(|| {
            default_path(|key| std::env::var_os(key), cfg!(windows))
                .and_then(|path| path.parent().map(Path::to_path_buf))
        })
    }

    /// The directory of the user's presets: `presets` next to the settings file. It need not exist.
    pub fn presets_dir(&self) -> PathBuf {
        self.config_dir().unwrap_or_default().join(presets::DIR)
    }

    /// The content directory: the file's or CLI `content`, else `content` next to the settings file (the default
    /// settings location when no file was loaded).
    pub fn content_path(&self) -> PathBuf {
        self.content
            .clone()
            .or_else(|| self.config_dir().map(|dir| dir.join("content")))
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
    pub fn content_dir(&self) -> Result<PathBuf, SettingsError> {
        let path = self.content_path();
        if path.join("base/content.toml").is_file() { Ok(path) } else { Err(SettingsError::ContentMissing { path }) }
    }

    /// Requested (not renderer-resolved) values, one line per group.
    pub fn describe(&self) -> String {
        let path = |p: &Option<PathBuf>| p.as_ref().map_or("unset".to_owned(), |p| p.display().to_string());
        let size = self.size.map_or("auto".to_owned(), |(w, h)| format!("{w}x{h}"));
        let fps = self.max_fps.map_or("uncapped".to_owned(), |f| f.to_string());
        let on = |b: bool| if b { "on" } else { "off" };
        let audio = self.audio.map_or("default", on);
        format!(
            "settings: {}\nrequested: display.backend={} game.pacing={} display.fit={} display.size={} display.fullscreen={} display.vsync={} display.max_fps={} display.battery_fps={} audio.enabled={} audio.volume={} audio.mute_when_hidden={} display.mode={} wallpaper.output={} wallpaper.fps={} wallpaper.idle_pause_s={}\npaths: paths.content={}\npersistence: game.persistence={} paths.saves={} game.save={}",
            self.source.as_ref().map_or("defaults".to_owned(), |p| p.display().to_string()),
            format!("{:?}", self.backend).to_lowercase(),
            format!("{:?}", self.pacing).to_lowercase(),
            self.fit.as_str(),
            size,
            format!("{:?}", self.fullscreen).to_lowercase(),
            on(self.vsync),
            fps,
            self.battery_fps,
            audio,
            self.volume,
            on(self.mute_when_hidden),
            format!("{:?}", self.mode).to_lowercase(),
            self.wallpaper_output.as_deref().unwrap_or("all"),
            self.wallpaper_fps,
            self.wallpaper_idle_pause,
            self.content_path().display(),
            self.persistence.map_or("default", on),
            path(&self.saves),
            self.save,
        )
    }
}

/// Whether the old-format warning was already printed by this process.
static OLD_FORMAT_WARNED: AtomicBool = AtomicBool::new(false);

/// Warns when `settings.toml` is absent and an unsupported flat `settings.conf` is present beside it.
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

fn invalid(error: SettingsError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

/// Every key a settings or preset table sets, with its value, in table order. A key outside a section, a section that
/// does not exist and a key that is not in the registry are errors that name them; values are not checked.
pub(crate) fn keyed_values(table: &toml::Table) -> Result<Vec<(&'static keys::Key, &toml::Value)>, SettingsError> {
    let mut found = Vec::new();
    for (section, item) in table {
        let Some(entries) = item.as_table() else {
            return Err(SettingsError::TopLevelKey { key: section.clone() });
        };
        if !keys::sections().contains(&section.as_str()) {
            return Err(SettingsError::UnknownSection { section: section.clone() });
        }
        for (name, value) in entries {
            let dotted = format!("{section}.{name}");
            let key = keys::key(&dotted).ok_or_else(|| keys::unknown_key(&dotted))?;
            found.push((key, value));
        }
    }
    Ok(found)
}

/// Parse file text; relative paths resolve against `base`. Errors name the offending key.
pub fn parse(text: &str, base: &Path) -> Result<Settings, SettingsError> {
    let table = text.parse::<toml::Table>().map_err(SettingsError::Syntax)?;
    let mut settings = Settings::default();
    for (key, value) in keyed_values(&table)? {
        key.apply(&mut settings, value, base)?;
    }
    settings.finish()?;
    Ok(settings)
}

/// The dotted keys (`section.key`) the file text sets, commented-out lines excluded; a key present with any value
/// counts as defined.
pub fn defined_keys(text: &str) -> Result<BTreeSet<String>, SettingsError> {
    let table = text.parse::<toml::Table>().map_err(SettingsError::Syntax)?;
    Ok(table
        .iter()
        .filter_map(|(section, item)| item.as_table().map(|entries| (section, entries)))
        .flat_map(|(section, entries)| entries.keys().map(move |name| format!("{section}.{name}")))
        .collect())
}
