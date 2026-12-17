//! The `[audio]` section of the registry: sound.

use super::{Key, Kind, Scope, as_text, entry, text_value};
use crate::defaults::MAX_VOLUME;
use crate::reload::WorldSetting;

pub(super) static KEYS: &[Key] = &[
    optional_bool_key!(
        "audio.enabled",
        Scope::Shared,
        "true",
        "Sound on or off. Unset keeps the default: on (the original's SoundMode 1).",
        |s| s.audio.enabled
    )
    .world(WorldSetting::Sound),
    uint_key!(
        "audio.volume",
        Scope::Shared,
        0,
        MAX_VOLUME,
        "integer 0..=100",
        "50",
        "Master volume in percent.",
        u8,
        |s| s.audio.volume
    )
    .world(WorldSetting::Volume),
    entry(
        "audio.device",
        Scope::Shared,
        Kind::Text,
        "\"default\" | output device name (or part of it)",
        "\"default\"",
        "The output device: default, or a device name (a part of it works). A gone device is replaced by one that works.",
        |s| Some(text_value(s.audio.device.as_deref().unwrap_or("default"))),
        |s, value, _| {
            s.audio.device = match as_text(value)? {
                "default" => None,
                id => Some(id.to_owned()),
            };
            Ok(())
        },
    )
    .world(WorldSetting::Device),
    bool_key!(
        "audio.mute_when_hidden",
        Scope::Shared,
        "true",
        "Silence the game while its window is hidden or the wallpaper is paused, which also lets the game idle cheaply.",
        |s| s.audio.mute_when_hidden
    )
    .world(WorldSetting::MuteWhenHidden),
];
