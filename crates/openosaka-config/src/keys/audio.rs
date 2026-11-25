//! The `[audio]` section of the registry: sound.

use super::Key;
use crate::defaults::MAX_VOLUME;

pub(super) static KEYS: &[Key] = &[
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
        "Silence the game while its window is hidden or the wallpaper is paused, which also lets the game idle cheaply.",
        |s| s.mute_when_hidden
    ),
];
