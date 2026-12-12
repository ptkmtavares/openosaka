//! The `[audio]` section of the registry: sound.

use super::{Key, Scope};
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
        "100",
        "Master volume in percent.",
        u8,
        |s| s.audio.volume
    )
    .world(WorldSetting::Volume),
    bool_key!(
        "audio.mute_when_hidden",
        Scope::Shared,
        "true",
        "Silence the game while its window is hidden or the wallpaper is paused, which also lets the game idle cheaply.",
        |s| s.audio.mute_when_hidden
    )
    .world(WorldSetting::MuteWhenHidden),
];
