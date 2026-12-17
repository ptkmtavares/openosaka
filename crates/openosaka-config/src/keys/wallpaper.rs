//! The `[wallpaper]` section of the registry: the wallpaper frontend.

use super::{Key, Kind, Scope, as_text, entry, text_value};
use crate::reload::Group;

pub(super) static KEYS: &[Key] = &[
    entry(
        "wallpaper.output",
        Scope::Wallpaper,
        Kind::Text,
        "\"all\" | output names separated by commas (`\\,` for a comma in a name)",
        "\"all\"",
        "The outputs the wallpaper covers: all, one output name or several separated by commas (`DP-1,HDMI-A-1`; a comma in a name is written `\\,`).",
        |s| Some(text_value(s.wallpaper.output.as_deref().unwrap_or("all"))),
        |s, value, _| {
            s.wallpaper.output = match as_text(value)? {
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
        u32::MAX,
        "integer seconds, 0 = never",
        "300",
        "Seconds of user idleness before the wallpaper stops drawing and frees GPU resources; 0 never pauses.",
        u32,
        |s| s.wallpaper.idle_pause_s
    ),
    bool_key!(
        "wallpaper.pause_on_battery",
        Scope::Wallpaper,
        "true",
        "Stop drawing and free GPU memory while on battery; false keeps drawing.",
        |s| s.wallpaper.pause_on_battery
    )
    .frontend(Group::Policy),
    bool_key!(
        "wallpaper.pause_on_power_saver",
        Scope::Wallpaper,
        "true",
        "Stop drawing and free GPU memory while the system's power-saving mode is on; false keeps drawing.",
        |s| s.wallpaper.pause_on_power_saver
    )
    .frontend(Group::Policy),
    bool_key!(
        "wallpaper.pause_on_fullscreen",
        Scope::Wallpaper,
        "true",
        "Stop drawing while another application is full screen or a window covers the output; false keeps drawing.",
        |s| s.wallpaper.pause_on_fullscreen
    )
    .frontend(Group::Policy),
];
