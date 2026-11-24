//! The settings registry: the single source of truth for every key of `settings.toml`.
//!
//! A [`Key`] names one `section.key`, documents it, validates a TOML value for it and moves the value between the
//! file and [`Settings`]. The parser (`parse`), the writer (`Settings::update`), the generated default file
//! ([`default_settings_text`]), `--set KEY=VALUE` and the `config` commands all go through this table; adding a
//! setting means adding one entry here and its [`Settings`] field.
use std::path::Path;

use toml::Value;

use crate::defaults::{
    MAX_BRIGHTNESS_PERCENT, MAX_FUNCTION_KEY, MAX_VOLUME, MIN_RENDER_SCALE_MILLI, RENDER_SCALE_UNIT, RESOLUTION_BIG,
    RESOLUTION_MEDIUM, RESOLUTION_SMALL, SPEED_SCALE,
};
use crate::error::{Expectation, SettingsError};
use crate::{Backend, Fit, Fullscreen, Mode, Pacing, SaveName, Settings, SplashSource, TextureCompression, UiScale};

/// Highest `debug.journal_keep`.
const MAX_JOURNAL_KEEP: u64 = 1000;
/// Width of the comment lines of the generated default file.
const WRAP_COLUMNS: usize = 100;

/// What a key accepts.
#[derive(Debug, Clone, Copy)]
enum Kind {
    /// `true` or `false`.
    Bool,
    /// A number within the inclusive limits, in thousandths (resolution 0.001).
    Scale { min_milli: u32, max_milli: u32 },
    /// An integer within the inclusive limits.
    UInt { min: u64, max: u64 },
    /// A number > 0 (a speed multiplier, resolution 0.001).
    Float,
    /// A non-empty array of numbers > 0.
    FloatList,
    /// One of the listed strings.
    Enum(&'static [&'static str]),
    /// A non-empty path string.
    Path,
    /// A non-empty string.
    Text,
    /// `F1`..`F12`, `A`..`Z`, `0`..`9` (case-insensitive) or `off`.
    KeyName,
}

/// One setting of `settings.toml`.
#[derive(Debug)]
pub struct Key {
    /// `"section.key"`.
    pub name: &'static str,
    /// The accepted values in human words, e.g. `"auto" | "vulkan" | "opengl"`.
    pub values: &'static str,
    /// The default as a TOML literal; empty when the key is unset by default.
    pub default: &'static str,
    /// What the key does.
    pub doc: &'static str,
    kind: Kind,
    get: fn(&Settings) -> Option<Value>,
    set: fn(&mut Settings, &Value, &Path) -> Result<(), SettingsError>,
}

const fn entry(
    name: &'static str,
    kind: Kind,
    values: &'static str,
    default: &'static str,
    doc: &'static str,
    get: fn(&Settings) -> Option<Value>,
    set: fn(&mut Settings, &Value, &Path) -> Result<(), SettingsError>,
) -> Key {
    Key { name, values, default, doc, kind, get, set }
}

impl Key {
    /// The section of [`Key::name`].
    pub fn section(&self) -> &'static str {
        self.name.split_once('.').map_or(self.name, |(section, _)| section)
    }

    /// The key within its section.
    pub fn short_name(&self) -> &'static str {
        self.name.split_once('.').map_or(self.name, |(_, short)| short)
    }

    /// The current value of the key in `settings`; `None` when it is unset.
    pub fn get(&self, settings: &Settings) -> Option<Value> {
        (self.get)(settings)
    }

    /// The default as a TOML value; `None` when the key is unset by default.
    pub fn default_value(&self) -> Option<Value> {
        if self.default.is_empty() {
            return None;
        }
        // A bare TOML value is not a document: wrap it in one assignment.
        format!("value = {}", self.default).parse::<toml::Table>().ok()?.remove("value")
    }

    /// Whether `value` is acceptable for this key; the error names the key and the allowed values.
    pub fn check(&self, value: &Value) -> Result<(), SettingsError> {
        self.kind.check(self.name, value)
    }

    /// Validates `value` and stores it into `settings`; relative paths resolve against `base`.
    pub fn apply(&self, settings: &mut Settings, value: &Value, base: &Path) -> Result<(), SettingsError> {
        self.check(value)?;
        (self.set)(settings, value, base)
    }

    /// Turns command-line text (`--set KEY=VALUE`, `config set KEY VALUE`) into a validated TOML value. Booleans
    /// take `on|off|true|false`, numbers and lists their plain text, strings and paths the text unquoted.
    pub fn parse_cli(&self, text: &str) -> Result<Value, SettingsError> {
        let typed = match self.kind {
            Kind::Bool => match text {
                "on" | "true" => Some(Value::Boolean(true)),
                "off" | "false" => Some(Value::Boolean(false)),
                _ => None,
            },
            Kind::UInt { .. } => text.parse::<i64>().ok().map(Value::Integer),
            Kind::Float => text.parse::<f64>().ok().map(Value::Float),
            Kind::Scale { .. } => text.parse::<f64>().ok().map(Value::Float),
            Kind::FloatList => parse_list(text),
            Kind::Enum(_) | Kind::Path | Kind::Text | Kind::KeyName => None,
        };
        // Text that does not have the key's type stays a string, so `check` reports the type error.
        let value = typed.unwrap_or_else(|| Value::String(text.to_owned()));
        self.check(&value)?;
        Ok(value)
    }
}

impl Kind {
    fn check(self, name: &'static str, value: &Value) -> Result<(), SettingsError> {
        let fail = |expected: Expectation| Err(SettingsError::invalid(name, expected, value));
        match self {
            Kind::Bool => {
                if value.is_bool() {
                    Ok(())
                } else {
                    fail(Expectation::Bool)
                }
            }
            Kind::UInt { min, max } => match value.as_integer().and_then(|n| u64::try_from(n).ok()) {
                Some(n) if (min..=max).contains(&n) => Ok(()),
                _ => fail(Expectation::UInt { min, max }),
            },
            Kind::Float => {
                if as_float(value).ok().and_then(speed_milli).is_some() {
                    Ok(())
                } else {
                    fail(Expectation::Number)
                }
            }
            Kind::Scale { min_milli, max_milli } => {
                if as_float(value)
                    .ok()
                    .and_then(speed_milli)
                    .is_some_and(|milli| (min_milli..=max_milli).contains(&milli))
                {
                    Ok(())
                } else {
                    fail(Expectation::Scale { min_milli, max_milli })
                }
            }
            Kind::FloatList => match value.as_array() {
                Some(items)
                    if !items.is_empty()
                        && items.iter().all(|item| as_float(item).ok().and_then(speed_milli).is_some()) =>
                {
                    Ok(())
                }
                _ => fail(Expectation::NumberList),
            },
            Kind::Enum(values) => match value.as_str() {
                Some(text) if values.contains(&text) => Ok(()),
                _ => fail(Expectation::OneOf(values)),
            },
            Kind::Path | Kind::Text => match value.as_str() {
                Some(text) if !text.is_empty() => Ok(()),
                _ => fail(Expectation::NonEmptyString),
            },
            Kind::KeyName => match value.as_str() {
                Some(text) if key_name(text).is_some() => Ok(()),
                _ => fail(Expectation::KeyName),
            },
        }
    }
}

/// `0.5,1,2` or `[0.5, 1, 2]` as an array of floats.
fn parse_list(text: &str) -> Option<Value> {
    if text.trim_start().starts_with('[') {
        let mut table: toml::Table = format!("v = {text}").parse().ok()?;
        let array = table.remove("v")?.try_into::<Vec<Value>>().ok()?;
        return array
            .into_iter()
            .map(|item| as_float(&item).ok().map(Value::Float))
            .collect::<Option<Vec<_>>>()
            .map(Value::Array);
    }
    text.split(',')
        .map(|part| part.trim().parse::<f64>().ok().map(Value::Float))
        .collect::<Option<Vec<_>>>()
        .map(Value::Array)
}

/// A multiplier > 0 in thousandths (resolution 0.001).
pub(crate) fn speed_milli(value: f64) -> Option<u32> {
    let milli = (value * f64::from(SPEED_SCALE)).round();
    (1.0..=f64::from(u32::MAX)).contains(&milli).then_some(milli as u32)
}

/// `F1`..`F12`, `A`..`Z`, `0`..`9`.
fn valid_key(key: &str) -> bool {
    match key.strip_prefix('F') {
        Some(n) if !n.is_empty() => {
            n.bytes().all(|b| b.is_ascii_digit())
                && !n.starts_with('0')
                && n.parse::<u8>().is_ok_and(|n| n <= MAX_FUNCTION_KEY)
        }
        _ => key.len() == 1 && key.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
    }
}

/// The canonical key a `KeyName` text names: `Some(None)` = `off`, `Some(Some("F9"))`, `None` = invalid.
fn key_name(text: &str) -> Option<Option<String>> {
    let upper = text.to_ascii_uppercase();
    if upper == "OFF" {
        return Some(None);
    }
    valid_key(&upper).then_some(Some(upper))
}

fn mismatch(value: &Value) -> SettingsError {
    SettingsError::unexpected(value)
}

fn as_bool(value: &Value) -> Result<bool, SettingsError> {
    value.as_bool().ok_or_else(|| mismatch(value))
}

fn as_uint(value: &Value) -> Result<u64, SettingsError> {
    value.as_integer().and_then(|n| u64::try_from(n).ok()).ok_or_else(|| mismatch(value))
}

fn as_u32(value: &Value) -> Result<u32, SettingsError> {
    u32::try_from(as_uint(value)?).map_err(|_| mismatch(value))
}

fn as_text(value: &Value) -> Result<&str, SettingsError> {
    value.as_str().ok_or_else(|| mismatch(value))
}

fn as_float(value: &Value) -> Result<f64, SettingsError> {
    match value {
        Value::Float(number) => Ok(*number),
        Value::Integer(number) => Ok(*number as f64),
        _ => Err(mismatch(value)),
    }
}

fn milli_of(value: &Value) -> Result<u32, SettingsError> {
    speed_milli(as_float(value)?).ok_or_else(|| mismatch(value))
}

fn milli_value(milli: u32) -> Value {
    Value::Float(f64::from(milli) / f64::from(SPEED_SCALE))
}

fn text_value(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn path_value(path: &Option<std::path::PathBuf>) -> Option<Value> {
    path.as_ref().map(|path| Value::String(path.to_string_lossy().into_owned()))
}

fn key_value(key: &Option<String>) -> Option<Value> {
    Some(text_value(key.as_deref().unwrap_or("off")))
}

macro_rules! bool_key {
    ($name:literal, $default:literal, $doc:literal, |$s:ident| $place:expr) => {
        entry(
            $name,
            Kind::Bool,
            "true | false",
            $default,
            $doc,
            |$s| Some(Value::Boolean($place)),
            |$s, value, _| {
                $place = as_bool(value)?;
                Ok(())
            },
        )
    };
}

/// A boolean stored as `Option<bool>` (unset keeps the original's shipped default).
macro_rules! optional_bool_key {
    ($name:literal, $default:literal, $doc:literal, |$s:ident| $place:expr) => {
        entry(
            $name,
            Kind::Bool,
            "true | false",
            $default,
            $doc,
            |$s| $place.map(Value::Boolean),
            |$s, value, _| {
                $place = Some(as_bool(value)?);
                Ok(())
            },
        )
    };
}

macro_rules! uint_key {
    ($name:literal, $min:expr, $max:expr, $values:literal, $default:literal, $doc:literal, $ty:ty, |$s:ident| $place:expr) => {
        entry(
            $name,
            Kind::UInt { min: $min, max: $max },
            $values,
            $default,
            $doc,
            |$s| Some(Value::Integer(i64::from($place))),
            |$s, value, _| {
                $place = <$ty>::try_from(as_uint(value)?).map_err(|_| mismatch(value))?;
                Ok(())
            },
        )
    };
}

/// A string choice mapped to values of the field (`Option` fields list `Some(..)` variants).
macro_rules! enum_key {
    ($name:literal, $values:literal, $default:literal, $doc:literal, |$s:ident| $place:expr, $($text:literal => $variant:expr),+ $(,)?) => {
        entry(
            $name,
            Kind::Enum(&[$($text),+]),
            $values,
            $default,
            $doc,
            |$s| {
                $(
                    if $place == $variant {
                        return Some(text_value($text));
                    }
                )+
                None
            },
            |$s, value, _| {
                $place = match as_text(value)? {
                    $($text => $variant,)+
                    _ => return Err(mismatch(value)),
                };
                Ok(())
            },
        )
    };
}

static KEYS: &[Key] = &[
    // [paths]
    entry(
        "paths.content",
        Kind::Path,
        "directory path",
        "\"content\"",
        "Directory with the imported game content (`openosaka import`); a relative path resolves against this file. The only game data the runtime reads.",
        |s| path_value(&s.content),
        |s, value, base| {
            s.content = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
    entry(
        "paths.mods",
        Kind::Path,
        "directory path",
        "\"mods\"",
        "Directory with the installed mods (order.txt, <id>/ or <id>.zip sources, .built/<id>/ layers); a missing directory means no mods. When unset, `mods` next to the content directory.",
        |s| path_value(&s.mods),
        |s, value, base| {
            s.mods = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
    entry(
        "paths.saves",
        Kind::Path,
        "directory path",
        "",
        "Directory that holds the saves, one folder per save (`openosaka save list`). When unset, `saves` in the default state directory ($XDG_STATE_HOME/openosaka, Windows %LOCALAPPDATA%/OpenOsaka).",
        |s| path_value(&s.saves),
        |s, value, base| {
            s.saves = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
    // [game]
    entry(
        "game.seed",
        Kind::UInt { min: 0, max: u32::MAX as u64 },
        "integer 0..=4294967295",
        "",
        "Game RNG seed. When unset, every launch draws a fresh random seed, printed as `seed N` at start so the run can be reproduced (`--seed N` overrides).",
        |s| s.seed.map(|seed| Value::Integer(i64::from(seed))),
        |s, value, _| {
            s.seed = Some(as_u32(value)?);
            Ok(())
        },
    ),
    enum_key!(
        "game.pacing",
        "\"modern\" | \"original\"",
        "\"modern\"",
        "How the game is paced. modern runs it at its own fixed rate whatever the frame rate (240 or 2 FPS is still 1x). original binds the whole game to the frame rate: one update per presented frame, no internal limiter, so more FPS is faster and fewer is slower.",
        |s| s.pacing,
        "modern" => Pacing::Modern,
        "original" => Pacing::Original,
    ),
    entry(
        "game.speed",
        Kind::Float,
        "number > 0",
        "1.0",
        "Game speed multiplier (modern pacing only): 1 is the original rate, 2.5 is 2.5x. Audio is not stretched; a speed the CPU cannot sustain simply runs slower.",
        |s| Some(milli_value(s.speed_milli)),
        |s, value, _| {
            s.speed_milli = milli_of(value)?;
            Ok(())
        },
    ),
    entry(
        "game.speed_presets",
        Kind::FloatList,
        "array of numbers > 0",
        "[0.5, 1.0, 2.0, 4.0, 10.0]",
        "Speed multipliers that the speed key (controls.speed_key) cycles through.",
        |s| Some(Value::Array(s.speed_presets.iter().map(|milli| milli_value(*milli)).collect())),
        |s, value, _| {
            let items = value.as_array().ok_or_else(|| mismatch(value))?;
            s.speed_presets = items.iter().map(milli_of).collect::<Result<_, _>>()?;
            Ok(())
        },
    ),
    bool_key!(
        "game.autobuy",
        "false",
        "Buy the shop offer without a click once the windup elapsed (needs the balance; also the ending offer).",
        |s| s.autobuy
    ),
    uint_key!(
        "game.autobuy_windup_ms",
        0,
        u32::MAX as u64,
        "integer milliseconds",
        "3000",
        "Milliseconds the offer stays open (the shop jingle plays) before autobuy clicks.",
        u32,
        |s| s.autobuy_windup_ms
    ),
    bool_key!(
        "game.initialize",
        "false",
        "The next window start begins from the original fresh state instead of the saved progression, then this key reverts to false.",
        |s| s.initialize
    ),
    optional_bool_key!("game.hirahira", "true", "Original Hirahira menu setting (HirahiraMode).", |s| s.hirahira),
    optional_bool_key!(
        "game.persistence",
        "true",
        "Keep progress in the native profile; one session owns it. Headless and capture runs write a profile only when asked on the command line.",
        |s| s.persistence
    ),
    entry(
        "game.save",
        Kind::Text,
        "a save name: lowercase letters, digits, `-` and `_`",
        "\"default\"",
        "The save that plays, one of `openosaka save list`; `openosaka save use NAME` sets it. The `default` save starts from the original's fresh state when it does not exist yet; any other save must exist (`openosaka save create NAME`) so that a typo never starts a new game.",
        |s| Some(text_value(s.save.as_str())),
        |s, value, _| {
            s.save = SaveName::new(as_text(value)?)?;
            Ok(())
        },
    ),
    // [display]
    enum_key!(
        "display.backend",
        "\"auto\" | \"vulkan\" | \"dx12\" | \"opengl\"",
        "\"auto\"",
        "Renderer backend preference. dx12 is Direct3D 12 (Windows only; its software adapter, WARP, serves machines without a GPU driver). auto tries Vulkan then OpenGL; on Windows Vulkan, dx12, OpenGL, then dx12's software adapter.",
        |s| s.backend,
        "auto" => Backend::Auto,
        "vulkan" => Backend::Vulkan,
        "dx12" => Backend::Dx12,
        "opengl" => Backend::OpenGl,
    ),
    enum_key!(
        "display.resolution",
        "\"small\" | \"medium\" | \"big\"",
        "\"big\"",
        "Original WindowConfig canvas, applied at start: small 640x480, medium 800x600, big 1280x1024.",
        |s| s.resolution,
        "small" => Some(RESOLUTION_SMALL),
        "medium" => Some(RESOLUTION_MEDIUM),
        "big" => Some(RESOLUTION_BIG),
    ),
    enum_key!(
        "display.fit",
        "\"letterbox\" | \"expand-horizontal\" | \"expand-vertical\" | \"expand-both\"",
        "\"expand-both\"",
        "How the canvas fits a window or wallpaper output. letterbox adds black bars as needed. expand-horizontal widens the 3D view on wider surfaces; expand-vertical extends it on taller surfaces. Each keeps bars on the other axis. expand-both fills either shape without cropping or stretching. Camera logic, overlays and clicks stay at the original canvas aspect, centred.",
        |s| s.fit,
        "letterbox" => Fit::Letterbox,
        "expand-horizontal" => Fit::ExpandHorizontal,
        "expand-vertical" => Fit::ExpandVertical,
        "expand-both" => Fit::ExpandBoth,
    ),
    entry(
        "display.width",
        Kind::UInt { min: 1, max: u32::MAX as u64 },
        "integer > 0",
        "800",
        "Initial window width in physical pixels; display.width and display.height are set together or not at all.",
        |s| s.size.map(|(width, _)| width).filter(|width| *width > 0).map(|width| Value::Integer(i64::from(width))),
        |s, value, _| {
            s.size = Some((as_u32(value)?, s.size.map_or(0, |(_, height)| height)));
            Ok(())
        },
    ),
    entry(
        "display.height",
        Kind::UInt { min: 1, max: u32::MAX as u64 },
        "integer > 0",
        "600",
        "Initial window height in physical pixels; display.width and display.height are set together or not at all.",
        |s| {
            s.size
                .map(|(_, height)| height)
                .filter(|height| *height > 0)
                .map(|height| Value::Integer(i64::from(height)))
        },
        |s, value, _| {
            s.size = Some((s.size.map_or(0, |(width, _)| width), as_u32(value)?));
            Ok(())
        },
    ),
    enum_key!(
        "display.fullscreen",
        "\"windowed\" | \"borderless\"",
        "\"windowed\"",
        "Window placement: a normal window, or a borderless window covering the display.",
        |s| s.fullscreen,
        "windowed" => Fullscreen::Windowed,
        "borderless" => Fullscreen::Borderless,
    ),
    bool_key!("display.vsync", "true", "Wait for the vertical blank before presenting.", |s| s.vsync),
    entry(
        "display.max_fps",
        Kind::UInt { min: 0, max: u32::MAX as u64 },
        "integer, 0 = uncapped",
        "60",
        "Presentation frame cap; 0 is uncapped. With original pacing it is the game speed.",
        |s| Some(Value::Integer(i64::from(s.max_fps.unwrap_or(0)))),
        |s, value, _| {
            s.max_fps = Some(as_u32(value)?).filter(|fps| *fps > 0);
            Ok(())
        },
    ),
    uint_key!(
        "display.battery_fps",
        0,
        u32::MAX as u64,
        "integer, 0 = no cap",
        "30",
        "Frame cap while the computer runs on battery or in the system's power-saving mode: the window presents at most this many frames per second, never more than display.max_fps; 0 is no cap. The wallpaper applies it only when its pause for the condition is turned off (wallpaper.pause_on_battery or wallpaper.pause_on_power_saver false), at most wallpaper.fps. Linux reads /sys/class/power_supply and the ACPI platform profile, Windows the system power status, every 10 seconds (the X11 wallpaper: every 2 seconds); on mains the cap is lifted at the next check. The simulation keeps its rate and modern.interpolation keeps the motion smooth. Modern pacing only: original pacing ties the game speed to the frame rate and is never capped this way.",
        u32,
        |s| s.battery_fps
    ),
    enum_key!(
        "display.ui_scale",
        "\"proportional\" | \"original\"",
        "\"proportional\"",
        "Layout of the 2D interface (shop, credits, menu): proportional uses a logical 480-high viewport of the canvas aspect, original the canvas pixels.",
        |s| s.visual.ui_scale,
        "proportional" => UiScale::Proportional,
        "original" => UiScale::Original,
    ),
    bool_key!(
        "display.mipmaps",
        "false",
        "Sample the textures' mip chains (trilinear, minification without shimmer); false is the original's level-0-only sampling, byte for byte. UI and mask textures always stay level 0. Startup-only.",
        |s| s.mipmaps
    ),
    enum_key!(
        "display.texture_compression",
        "\"auto\" | \"off\"",
        "\"auto\"",
        "Whether scene textures are kept compressed on the GPU. auto uploads the textures the game stores as UASTC (about half of the texture memory) as BC7, a quarter of the size of RGBA8, on an adapter that supports BC7; a software renderer never does, and the textures that are stored lossless stay RGBA8. The frames then differ from the shipped pixels by at most 7 of 255 on a colour channel (PSNR above 51 dB). off uploads RGBA8 everywhere: the shipped pixels, byte for byte. Window and wallpaper, startup-only.",
        |s| s.texture_compression,
        "auto" => TextureCompression::Auto,
        "off" => TextureCompression::Off,
    ),
    entry(
        "display.render_scale",
        Kind::Scale { min_milli: MIN_RENDER_SCALE_MILLI, max_milli: RENDER_SCALE_UNIT },
        "number 0.25..=1",
        "1.0",
        "How large the 3D view is drawn, as a fraction of the size it is shown at: 1 draws every pixel, the shipped frames byte for byte; a smaller value draws fewer pixels and the presentation stretches them to the window with linear filtering (a softer picture for much less GPU or CPU work; 0.5 is a quarter of the pixels). The 2D interface (shop, credits, menu) is drawn at the full size, so it stays sharp; the ending's fade and its credits backdrop are part of the 3D view. Window and wallpaper. The canvas, the clicks and the simulation do not change. Startup-only.",
        |s| Some(milli_value(s.render_scale_milli)),
        |s, value, _| {
            s.render_scale_milli = milli_of(value)?;
            Ok(())
        },
    ),
    uint_key!(
        "display.brightness",
        0,
        MAX_BRIGHTNESS_PERCENT,
        "integer 0..=200",
        "100",
        "Brightness of the 3D view in percent: 0 makes it black, 100 leaves it unchanged and higher values brighten it. Does not affect the 2D interface or monitor. Window and wallpaper, startup-only.",
        u16,
        |s| s.brightness_percent
    ),
    uint_key!(
        "display.ui_brightness",
        0,
        MAX_BRIGHTNESS_PERCENT,
        "integer 0..=200",
        "100",
        "Brightness of the in-game interface in percent: 0 makes it black, 100 leaves it unchanged and higher values brighten it. Transparency, input and the loading screen are unchanged. Window and wallpaper, startup-only.",
        u16,
        |s| s.ui_brightness_percent
    ),
    enum_key!(
        "display.camera",
        "\"auto\" | \"manual\"",
        "\"auto\"",
        "Original CameraMode: the automatic camera, or the manual one.",
        |s| s.camera_auto,
        "auto" => Some(true),
        "manual" => Some(false),
    ),
    enum_key!(
        "display.mode",
        "\"window\" | \"wallpaper\"",
        "\"window\"",
        "The frontend: an ordinary window, or the desktop wallpaper plugin (openosaka-wallpaper).",
        |s| s.mode,
        "window" => Mode::Window,
        "wallpaper" => Mode::Wallpaper,
    ),
    bool_key!(
        "display.tray",
        "true",
        "Show the native system tray menu for the game window or wallpaper when the desktop provides one. Startup-only.",
        |s| s.tray
    ),
    // [window]
    bool_key!(
        "window.clip",
        "false",
        "Window&Clip speech-bubble window: the square WindowConfig canvas shaped by the original clipper mask (X11 only).",
        |s| s.window_clip
    ),
    optional_bool_key!(
        "window.fix_position",
        "false",
        "Menu window control: keep the window where it is (X11 or Windows only).",
        |s| s.fix_position
    ),
    optional_bool_key!(
        "window.topmost",
        "false",
        "Menu window control: keep the window above other windows (X11 or Windows only).",
        |s| s.topmost
    ),
    entry(
        "window.splash",
        Kind::Text,
        "\"openosaka\" | \"original\" | \"off\" | PNG file path",
        "\"openosaka\"",
        "What the startup window shows. openosaka is the shipped splash; original is the game's own startup bitmap from the imported content; off shows none; any other text is the path of a PNG file (relative to this file; write ./original for a file named like a keyword). A PNG is drawn at its pixel size in logical pixels, or at half of it when its name ends in @2x, and shrunk to fit 80% of the screen. A file that cannot be read warns and shows openosaka instead.",
        |s| {
            Some(match &s.splash {
                SplashSource::Openosaka => text_value(SplashSource::OPENOSAKA),
                SplashSource::Original => text_value(SplashSource::ORIGINAL),
                SplashSource::Off => text_value(SplashSource::OFF),
                SplashSource::Image(path) => Value::String(path.to_string_lossy().into_owned()),
            })
        },
        |s, value, base| {
            s.splash = match as_text(value)? {
                SplashSource::OPENOSAKA => SplashSource::Openosaka,
                SplashSource::ORIGINAL => SplashSource::Original,
                SplashSource::OFF => SplashSource::Off,
                path => SplashSource::Image(base.join(path)),
            };
            Ok(())
        },
    ),
    uint_key!(
        "window.startup_hud_ms",
        0,
        u32::MAX as u64,
        "integer milliseconds, 0 = none",
        "5000",
        "The time the startup window stays up, counted from the start of loading; 0 shows none, whatever window.splash is.",
        u32,
        |s| s.startup_hud_ms
    ),
    // [audio]
    optional_bool_key!(
        "audio.enabled",
        "true",
        "Sound on or off. Unset keeps the default: on in a window (the original's SoundMode 1), off in wallpaper mode.",
        |s| s.audio
    ),
    uint_key!("audio.volume", 0, MAX_VOLUME as u64, "integer 0..=100", "100", "Master volume in percent.", u8, |s| s
        .volume),
    bool_key!(
        "audio.mute_when_hidden",
        "true",
        "Silence the game while its window is hidden (minimized, covered, on another workspace) or the wallpaper is paused: the cues that come due meanwhile are not played later, except the ending music, which goes on in time and is heard from where it has got to when the game is shown. The simulation then runs in batches that cost the processor far less. Sound returns the moment the game is shown. false keeps the sound playing, and the game wakes for every update.",
        |s| s.mute_when_hidden
    ),
    // [modern]
    bool_key!(
        "modern.smooth_transitions",
        "true",
        "Presentation-only transition layer (quaternion inertialization, adaptive 100-450 ms blend, boundary extrapolation) over action and walk boundaries; false is the exact authoritative pose. The simulation is untouched.",
        |s| s.visual.smooth_transitions
    ),
    bool_key!("modern.smooth_lighting", "true", "Presentation-only transition of the room light.", |s| s
        .visual
        .smooth_lighting),
    bool_key!(
        "modern.secondary_physics",
        "true",
        "The modern hair and dress: one solver with weight, air drag and inertia over simplified body, floor, bed, kotatsu, desk and chair volumes that keep both above surfaces. Startup-only, presentation-only.",
        |s| s.visual.secondary_physics
    ),
    bool_key!(
        "modern.interpolation",
        "true",
        "The window shows the in-between state of two consecutive game updates at the display rate, so slow motion and high speed stay smooth (modern pacing only; the wallpaper ignores it; costs one update interval of display latency).",
        |s| s.interpolation
    ),
    // [wallpaper]
    entry(
        "wallpaper.output",
        Kind::Text,
        "\"all\" | an output name",
        "\"all\"",
        "The output the wallpaper covers.",
        |s| Some(text_value(s.wallpaper_output.as_deref().unwrap_or("all"))),
        |s, value, _| {
            s.wallpaper_output = match as_text(value)? {
                "all" => None,
                name => Some(name.to_owned()),
            };
            Ok(())
        },
    ),
    uint_key!(
        "wallpaper.fps",
        0,
        u32::MAX as u64,
        "integer, 0 = display rate",
        "60",
        "Wallpaper frame cap; 0 follows the display rate.",
        u32,
        |s| s.wallpaper_fps
    ),
    uint_key!(
        "wallpaper.idle_pause_s",
        0,
        u32::MAX as u64,
        "integer seconds, 0 = never",
        "300",
        "Seconds of user idleness before the wallpaper stops drawing and releases its GPU resources (rebuilt on the next input; a software renderer keeps them); the simulation keeps running. 0 never pauses. Wayland reports the idleness through the compositor; X11 and Windows read the last input time every 2 seconds.",
        u32,
        |s| s.wallpaper_idle_pause
    ),
    bool_key!(
        "wallpaper.pause_on_battery",
        "true",
        "Stop drawing and free the GPU memory while the computer runs on battery (Linux: no mains or USB supply is online and a battery exists, read from /sys/class/power_supply; Windows: the power source setting). The simulation keeps running. Resumes on mains, rebuilding the GPU state in a fraction of a second. false keeps drawing on battery.",
        |s| s.wallpaper_pause_on_battery
    ),
    bool_key!(
        "wallpaper.pause_on_power_saver",
        "true",
        "Stop drawing and free the GPU memory while the system's power-saving mode is on (Linux: the ACPI platform profile is low-power, read from /sys/firmware/acpi/platform_profile; Windows: battery saver or energy saver). The simulation keeps running. false keeps drawing in that mode.",
        |s| s.wallpaper_pause_on_power_saver
    ),
    bool_key!(
        "wallpaper.pause_on_fullscreen",
        "true",
        "Stop drawing while another application runs full screen or presents (Windows: full-screen application, Direct3D full screen or presentation mode) or, on Linux, while a window covers the output (Wayland: the compositor stops answering the wallpaper's frame requests promptly; the wallpaper then only asks with empty commits and draws again within a frame of the window going away. X11: the X server reports the output as fully obscured). The simulation keeps running. false keeps drawing under it.",
        |s| s.wallpaper_pause_on_fullscreen
    ),
    bool_key!(
        "wallpaper.share_scene",
        "false",
        "Draw the scene once for outputs of the same shape and different sizes: it is drawn at the largest of them (if that is at most twice the size of the others) and the smaller outputs show it resampled with linear filtering, a filtered downscale instead of native rendering. It saves one drawn scene per frame for each such output. false draws every size itself, as it always has; outputs of exactly the same size share one scene either way. Startup-only.",
        |s| s.wallpaper_share_scene
    ),
    // [controls]
    entry(
        "controls.speed_key",
        Kind::KeyName,
        "\"F1\"..\"F12\", \"A\"..\"Z\", \"0\"..\"9\" or \"off\"",
        "\"F9\"",
        "Key that jumps to the next speed preset above the current speed, wrapping to the first (window mode, modern pacing only).",
        |s| key_value(&s.speed_key),
        |s, value, _| {
            s.speed_key = key_name(as_text(value)?).ok_or_else(|| mismatch(value))?;
            Ok(())
        },
    ),
    entry(
        "controls.report_key",
        Kind::KeyName,
        "\"F1\"..\"F12\", \"A\"..\"Z\", \"0\"..\"9\" or \"off\"",
        "\"F12\"",
        "Key that marks a bug moment in the session journal with a screenshot, for `openosaka report` (window mode). It must differ from controls.speed_key.",
        |s| key_value(&s.report_key),
        |s, value, _| {
            s.report_key = key_name(as_text(value)?).ok_or_else(|| mismatch(value))?;
            Ok(())
        },
    ),
    // [debug]
    bool_key!(
        "debug.journal",
        "true",
        "Record every play session (inputs and state checks) so `openosaka debug replay` can reproduce it.",
        |s| s.journal
    ),
    uint_key!(
        "debug.journal_keep",
        1,
        MAX_JOURNAL_KEEP,
        "integer 1..=1000",
        "10",
        "How many of the most recent session journals are kept.",
        u32,
        |s| s.journal_keep
    ),
];

/// Every key of `settings.toml`, grouped by section in file order.
pub fn keys() -> &'static [Key] {
    KEYS
}

/// The key `section.key`, if it exists.
pub fn key(name: &str) -> Option<&'static Key> {
    KEYS.iter().find(|key| key.name == name)
}

/// The sections of the file, in order.
pub fn sections() -> Vec<&'static str> {
    let mut sections: Vec<&'static str> = Vec::new();
    for key in KEYS {
        if sections.last() != Some(&key.section()) {
            sections.push(key.section());
        }
    }
    sections
}

/// The keys of one section, without the section prefix, in order.
pub fn section_keys(section: &str) -> Vec<&'static str> {
    KEYS.iter().filter(|key| key.section() == section).map(Key::short_name).collect()
}

/// The error for an unknown `section.key`; its message lists the keys of the section, or the sections when that is
/// unknown.
pub fn unknown_key(name: &str) -> SettingsError {
    SettingsError::UnknownKey { name: name.to_owned() }
}

/// The settings file written on first run: every key commented out with its default, grouped in sections.
pub fn default_settings_text() -> String {
    let mut text = String::from(
        "# OpenOsaka settings (TOML), written on first run. Every key below is commented out and shows its\n\
         # default: uncomment a line and change the value to override it. Unknown sections, unknown keys and invalid\n\
         # values are errors. Command-line options (--set KEY=VALUE, --content DIR) override this file.\n\
         # `openosaka config explain` describes every key.\n",
    );
    let mut section = "";
    for key in KEYS {
        if key.section() != section {
            section = key.section();
            text.push_str(&format!("\n[{section}]\n"));
        }
        text.push('\n');
        for line in wrap(key.doc, WRAP_COLUMNS - 2) {
            text.push_str(&format!("# {line}\n"));
        }
        text.push_str(&format!("# Values: {}\n", key.values));
        text.push_str(&commented_default(key));
        text.push('\n');
    }
    text
}

/// `# key = default` (`# key =` for a key that is unset by default), without a line ending.
pub(crate) fn commented_default(key: &Key) -> String {
    format!("# {} = {}", key.short_name(), key.default).trim_end().to_owned()
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.len() + 1 + word.len() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use crate::defaults::{DEFAULT_JOURNAL_KEEP, DEFAULT_REPORT_KEY, DEFAULT_SPEED_KEY};

    use super::*;

    fn base() -> &'static Path {
        Path::new("/cfg dir")
    }

    #[test]
    fn names_are_unique_grouped_by_section_and_documented() {
        let mut seen = std::collections::HashSet::new();
        let mut closed: Vec<&str> = Vec::new();
        let mut open = "";
        for key in keys() {
            assert!(seen.insert(key.name), "{} is listed twice", key.name);
            assert!(key.name.contains('.') && !key.doc.is_empty() && !key.values.is_empty(), "{}", key.name);
            assert!(!key.doc.contains(" = "), "{}: a doc line could look like a setting", key.name);
            if key.section() != open {
                assert!(!closed.contains(&key.section()), "{} is split across sections", key.name);
                closed.push(open);
                open = key.section();
            }
        }
        assert_eq!(
            sections(),
            ["paths", "game", "display", "window", "audio", "modern", "wallpaper", "controls", "debug"]
        );
    }

    /// Every default is a valid value of its key, every enum value round-trips through the field, and the human
    /// `values` text names every enum choice.
    #[test]
    fn defaults_enum_values_and_getters_are_consistent() {
        for key in keys() {
            if !key.default.is_empty() {
                let parsed: toml::Table =
                    format!("v = {}", key.default).parse().unwrap_or_else(|e| panic!("{}: {e}", key.name));
                key.check(&parsed["v"]).unwrap_or_else(|e| panic!("default of {}: {e}", key.name));
            }
            if let Kind::Enum(values) = key.kind {
                for value in values {
                    assert!(key.values.contains(&format!("\"{value}\"")), "{} does not list {value}", key.name);
                    let mut settings = Settings::default();
                    let parsed = key.parse_cli(value).unwrap();
                    key.apply(&mut settings, &parsed, base()).unwrap();
                    assert_eq!(key.get(&settings), Some(Value::String((*value).to_owned())), "{}", key.name);
                }
            }
        }
    }

    /// The documented defaults, set explicitly, equal [`Settings::default`] except where a default stays `None`
    /// (resolved at use): the same values the `Option` fields take when the file states them.
    #[test]
    fn every_documented_default_set_explicitly_matches_the_default_settings() {
        let mut text = String::new();
        let mut section = "";
        for key in keys().iter().filter(|key| !key.default.is_empty()) {
            if key.section() != section {
                section = key.section();
                text.push_str(&format!("[{section}]\n"));
            }
            text.push_str(&format!("{} = {}\n", key.short_name(), key.default));
        }
        let explicit = crate::parse(&text, base()).unwrap();
        let expected = Settings {
            content: Some(base().join("content")),
            mods: Some(base().join("mods")),
            size: Some((800, 600)),
            resolution: Some(RESOLUTION_BIG),
            camera_auto: Some(true),
            hirahira: Some(true),
            fix_position: Some(false),
            topmost: Some(false),
            audio: Some(true),
            persistence: Some(true),
            ..Settings::default()
        };
        assert_eq!(explicit, expected);
        for key in keys().iter().filter(|key| !key.default.is_empty() && !matches!(key.kind, Kind::Path)) {
            let documented: toml::Table = format!("v = {}", key.default).parse().unwrap();
            assert_eq!(key.get(&explicit).as_ref(), documented.get("v"), "{}", key.name);
        }
        assert_eq!(DEFAULT_SPEED_KEY, "F9");
        assert_eq!(DEFAULT_REPORT_KEY, "F12");
        assert_eq!(Settings::default().journal_keep, DEFAULT_JOURNAL_KEEP);
    }

    #[test]
    fn the_generated_default_file_parses_to_the_default_settings_and_documents_every_key() {
        let text = default_settings_text();
        assert_eq!(crate::parse(&text, base()).unwrap(), Settings::default());
        for key in keys() {
            assert!(text.contains(&commented_default(key)), "{} missing from the default file", key.name);
        }
        assert!(
            text.contains("\n[display]\n")
                && text.contains("# Values: \"auto\" | \"vulkan\" | \"dx12\" | \"opengl\"\n")
        );
        assert!(text.lines().all(|line| line.len() <= WRAP_COLUMNS + 20 || line.starts_with("# Values")), "{text}");
    }

    #[test]
    fn parse_cli_takes_the_plain_text_of_every_kind() {
        let value = |name: &str, text: &str| key(name).unwrap().parse_cli(text);
        assert_eq!(value("display.vsync", "on").unwrap(), Value::Boolean(true));
        assert_eq!(value("display.vsync", "false").unwrap(), Value::Boolean(false));
        assert_eq!(value("audio.volume", "40").unwrap(), Value::Integer(40));
        assert_eq!(value("game.speed", "2").unwrap(), Value::Float(2.0));
        assert_eq!(value("display.backend", "vulkan").unwrap(), Value::String("vulkan".into()));
        assert_eq!(value("paths.content", "my content/pack#1").unwrap(), Value::String("my content/pack#1".into()));
        assert_eq!(
            value("game.speed_presets", "0.5, 3,10000").unwrap(),
            Value::Array(vec![Value::Float(0.5), Value::Float(3.0), Value::Float(10000.0)])
        );
        assert_eq!(
            value("game.speed_presets", "[1, 2.5]").unwrap(),
            Value::Array(vec![Value::Float(1.0), Value::Float(2.5)])
        );
        assert_eq!(value("controls.speed_key", "q").unwrap(), Value::String("q".into()));
        assert_eq!(
            value("display.vsync", "maybe").unwrap_err().to_string(),
            "`display.vsync` must be true or false (found \"maybe\")"
        );
        assert_eq!(
            value("audio.volume", "101").unwrap_err().to_string(),
            "`audio.volume` must be an integer 0..=100 (found 101)"
        );
        assert_eq!(
            value("display.backend", "metal").unwrap_err().to_string(),
            "`display.backend` must be \"auto\", \"vulkan\", \"dx12\" or \"opengl\" (found \"metal\")"
        );
        for (name, text) in [
            ("audio.volume", "-1"),
            ("audio.volume", "x"),
            ("game.speed", "0"),
            ("game.speed", "-1"),
            ("game.speed", "inf"),
            ("game.speed", "0.0001"),
            ("game.speed_presets", "1,,2"),
            ("game.speed_presets", ""),
            ("controls.speed_key", "F13"),
            ("controls.speed_key", "F0"),
            ("controls.speed_key", "F+1"),
            ("controls.speed_key", "ab"),
            ("game.seed", "4294967296"),
            ("game.seed", "-1"),
            ("paths.content", ""),
            ("wallpaper.output", ""),
        ] {
            assert!(value(name, text).is_err(), "{name}={text}");
        }
    }

    #[test]
    fn unknown_keys_list_their_section() {
        assert_eq!(
            unknown_key("display.x").to_string(),
            format!("unknown key `display.x`; keys of [display]: {}", section_keys("display").join(", "))
        );
        assert!(unknown_key("nope").to_string().contains("sections: paths, game"));
        assert!(unknown_key("nope.key").to_string().contains("sections: paths, game"));
        assert!(section_keys("display").contains(&"backend"));
        assert_eq!(key("display.backend").map(Key::short_name), Some("backend"));
        assert!(key("display.nope").is_none());
    }
}
