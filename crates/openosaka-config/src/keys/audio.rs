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
        "Silence the game while its window is hidden (minimized, covered, on another workspace) or the wallpaper is paused: the cues that come due meanwhile are not played later, except the ending music, which goes on in time and is heard from where it has got to when the game is shown. The simulation then runs in batches that cost the processor far less. Sound returns the moment the game is shown. false keeps the sound playing, and the game wakes for every update.",
        |s| s.mute_when_hidden
    ),
];
