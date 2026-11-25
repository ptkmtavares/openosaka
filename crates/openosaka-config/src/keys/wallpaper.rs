//! The `[wallpaper]` section of the registry: the wallpaper frontend.

use super::{Key, Kind, Scope, as_text, entry, text_value};

pub(super) static KEYS: &[Key] = &[
    entry(
        "wallpaper.output",
        Scope::Wallpaper,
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
        "wallpaper.idle_pause_s",
        Scope::Wallpaper,
        0,
        u32::MAX as u64,
        "integer seconds, 0 = never",
        "300",
        "Seconds of user idleness before the wallpaper stops drawing and frees GPU resources; 0 never pauses.",
        u32,
        |s| s.wallpaper_idle_pause
    ),
    bool_key!(
        "wallpaper.pause_on_battery",
        Scope::Wallpaper,
        "true",
        "Stop drawing and free GPU memory while on battery; false keeps drawing.",
        |s| s.wallpaper_pause_on_battery
    ),
    bool_key!(
        "wallpaper.pause_on_power_saver",
        Scope::Wallpaper,
        "true",
        "Stop drawing and free GPU memory while the system's power-saving mode is on; false keeps drawing.",
        |s| s.wallpaper_pause_on_power_saver
    ),
    bool_key!(
        "wallpaper.pause_on_fullscreen",
        Scope::Wallpaper,
        "true",
        "Stop drawing while another application is full screen or a window covers the output; false keeps drawing.",
        |s| s.wallpaper_pause_on_fullscreen
    ),
    bool_key!(
        "wallpaper.share_scene",
        Scope::Wallpaper,
        "false",
        "Draw one scene for outputs of the same shape and different sizes, scaled down for the smaller ones. Startup-only.",
        |s| s.wallpaper_share_scene
    ),
];
