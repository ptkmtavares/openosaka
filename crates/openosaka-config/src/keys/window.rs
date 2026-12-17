//! The `[window]` section of the registry: the startup window's size, placement, shape and splash.

use toml::Value;

use super::{Key, Kind, Scope, U32_MAX, as_text, as_u32, entry, text_value};
use crate::reload::{Group, WorldSetting};
use crate::{Fullscreen, MenuKind, SplashSource};

pub(super) static KEYS: &[Key] = &[
    entry(
        "window.width",
        Scope::Window,
        Kind::UInt { min: 1, max: U32_MAX },
        "integer > 0",
        "800",
        "Initial window width in physical pixels; set together with window.height.",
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
        Scope::Window,
        Kind::UInt { min: 1, max: U32_MAX },
        "integer > 0",
        "600",
        "Initial window height in physical pixels; set together with window.width.",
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
        Scope::Install,
        "\"windowed\" | \"borderless\"",
        "\"windowed\"",
        "Window placement: a normal window, or a borderless window covering the display.",
        |s| s.window.fullscreen,
        "windowed" => Fullscreen::Windowed,
        "borderless" => Fullscreen::Borderless,
    )
    .frontend(Group::Window),
    bool_key!(
        "window.clip",
        Scope::Install,
        "false",
        "Speech-bubble window shaped by the original clipper mask (X11 only).",
        |s| s.window.clip
    )
    .world(WorldSetting::Clip),
    optional_bool_key!(
        "window.fix_position",
        Scope::Window,
        "false",
        "Menu window control: keep the window where it is (X11 or Windows only).",
        |s| s.window.fix_position
    )
    .frontend(Group::Window),
    optional_bool_key!(
        "window.topmost",
        Scope::Window,
        "false",
        "Menu window control: keep the window above other windows (X11 or Windows only).",
        |s| s.window.topmost
    )
    .frontend(Group::Window),
    entry(
        "window.splash",
        Scope::Window,
        Kind::Text,
        "\"openosaka\" | \"original\" | \"off\" | PNG file path",
        "\"openosaka\"",
        "Startup window content: openosaka, original (the game's own bitmap), off, or a PNG path relative to this file (use ./name for keyword names).",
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
    enum_key!(
        "window.menu",
        Scope::Window,
        "\"openosaka\" | \"original\"",
        "\"openosaka\"",
        "In-game menu: openosaka, or original (the game's own settings panel).",
        |s| s.window.menu,
        "openosaka" => MenuKind::OpenOsaka,
        "original" => MenuKind::Original,
    ),
    uint_key!(
        "window.startup_hud_ms",
        Scope::Window,
        0,
        u32::MAX,
        "integer milliseconds, 0 = none",
        "1500",
        "How long the startup window stays up, in milliseconds from the start of loading; 0 shows none.",
        u32,
        |s| s.window.startup_hud_ms
    ),
];
