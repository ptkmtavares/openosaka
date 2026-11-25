//! The `[window]` section of the registry: the startup window's size, placement, shape and splash.

use toml::Value;

use super::{Key, Kind, as_text, as_u32, entry, text_value};
use crate::{Fullscreen, SplashSource};

pub(super) static KEYS: &[Key] = &[
    entry(
        "window.width",
        Kind::UInt { min: 1, max: u32::MAX as u64 },
        "integer > 0",
        "800",
        "Initial window width in physical pixels; window.width and window.height are set together or not at all.",
        |s| {
            s.window
                .size
                .map(|(width, _)| width)
                .filter(|width| *width > 0)
                .map(|width| Value::Integer(i64::from(width)))
        },
        |s, value, _| {
            s.window.size = Some((as_u32(value)?, s.window.size.map_or(0, |(_, height)| height)));
            Ok(())
        },
    ),
    entry(
        "window.height",
        Kind::UInt { min: 1, max: u32::MAX as u64 },
        "integer > 0",
        "600",
        "Initial window height in physical pixels; window.width and window.height are set together or not at all.",
        |s| {
            s.window
                .size
                .map(|(_, height)| height)
                .filter(|height| *height > 0)
                .map(|height| Value::Integer(i64::from(height)))
        },
        |s, value, _| {
            s.window.size = Some((s.window.size.map_or(0, |(width, _)| width), as_u32(value)?));
            Ok(())
        },
    ),
    enum_key!(
        "window.fullscreen",
        "\"windowed\" | \"borderless\"",
        "\"windowed\"",
        "Window placement: a normal window, or a borderless window covering the display.",
        |s| s.window.fullscreen,
        "windowed" => Fullscreen::Windowed,
        "borderless" => Fullscreen::Borderless,
    ),
    bool_key!(
        "window.clip",
        "false",
        "Window&Clip speech-bubble window: the square WindowConfig canvas shaped by the original clipper mask (X11 only).",
        |s| s.window.clip
    ),
    optional_bool_key!(
        "window.fix_position",
        "false",
        "Menu window control: keep the window where it is (X11 or Windows only).",
        |s| s.window.fix_position
    ),
    optional_bool_key!(
        "window.topmost",
        "false",
        "Menu window control: keep the window above other windows (X11 or Windows only).",
        |s| s.window.topmost
    ),
    entry(
        "window.splash",
        Kind::Text,
        "\"openosaka\" | \"original\" | \"off\" | PNG file path",
        "\"openosaka\"",
        "What the startup window shows. openosaka is the shipped splash; original is the game's own startup bitmap from the imported content; off shows none; any other text is the path of a PNG file (relative to this file; write ./original for a file named like a keyword). A PNG is drawn at its pixel size in logical pixels, or at half of it when its name ends in @2x, and shrunk to fit 80% of the screen. A file that cannot be read warns and shows openosaka instead.",
        |s| {
            Some(match &s.window.splash {
                SplashSource::Openosaka => text_value(SplashSource::OPENOSAKA),
                SplashSource::Original => text_value(SplashSource::ORIGINAL),
                SplashSource::Off => text_value(SplashSource::OFF),
                SplashSource::Image(path) => Value::String(path.to_string_lossy().into_owned()),
            })
        },
        |s, value, base| {
            s.window.splash = match as_text(value)? {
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
        |s| s.window.startup_hud_ms
    ),
];
