//! The `[app]` section of the registry: which frontend runs and its tray icon.

use super::{Key, Scope};
use crate::Mode;

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "app.mode",
        Scope::Install,
        "\"window\" | \"wallpaper\"",
        "\"window\"",
        "The frontend: an ordinary window, or the desktop wallpaper plugin (openosaka-wallpaper).",
        |s| s.mode,
        "window" => Mode::Window,
        "wallpaper" => Mode::Wallpaper,
    ),
    bool_key!(
        "app.tray",
        Scope::Shared,
        "true",
        "Show the native system tray menu for the game window or wallpaper when the desktop provides one. Startup-only.",
        |s| s.tray
    ),
];
