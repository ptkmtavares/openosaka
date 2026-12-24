//! The `[wallpaper]` section of the registry: the wallpaper frontend.

use super::{Key, Kind, Scope, as_text, entry, text_value};
use crate::ConditionAction;
use crate::reload::Group;

/// A `wallpaper.on_*` key: what the wallpaper does under one condition.
macro_rules! action_key {
    ($name:literal, $default:literal, $doc:literal, |$s:ident| $place:expr $(,)?) => {
        enum_key!(
            $name,
            Scope::Wallpaper,
            "\"keep\" | \"mute\" | \"pause\" | \"stop\"",
            $default,
            $doc,
            |$s| $place,
            "keep" => ConditionAction::Keep,
            "mute" => ConditionAction::Mute,
            "pause" => ConditionAction::Pause,
            "stop" => ConditionAction::Stop,
        )
        .frontend(Group::Policy)
    };
}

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
    action_key!(
        "wallpaper.on_focused",
        "\"keep\"",
        "While another window is focused: keep runs on, mute silences, pause freezes the picture, stop also frees GPU \
         memory. The game always goes on.",
        |s| s.wallpaper.on_focused
    ),
    action_key!("wallpaper.on_maximized", "\"pause\"", "What the wallpaper does while a window is maximized.", |s| s
        .wallpaper
        .on_maximized),
    action_key!(
        "wallpaper.on_fullscreen",
        "\"pause\"",
        "What the wallpaper does while another application is full screen or a window covers the output.",
        |s| s.wallpaper.on_fullscreen
    ),
    action_key!(
        "wallpaper.on_audio",
        "\"mute\"",
        "What the wallpaper does while another application plays sound.",
        |s| s.wallpaper.on_audio
    ),
    bool_key!(
        "wallpaper.per_monitor",
        Scope::Wallpaper,
        "true",
        "A focused, maximized or full-screen window pauses only its own output; false pauses every output. Muting is \
         always for all of them.",
        |s| s.wallpaper.per_monitor
    )
    .frontend(Group::Policy),
    action_key!(
        "wallpaper.on_battery",
        "\"stop\"",
        "What the wallpaper does while the computer runs on battery.",
        |s| s.wallpaper.on_battery
    ),
    action_key!(
        "wallpaper.on_power_saver",
        "\"stop\"",
        "What the wallpaper does while the system's power-saving mode is on.",
        |s| s.wallpaper.on_power_saver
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
];
