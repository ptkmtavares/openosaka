//! Sound settings.
use super::{Entry, Group, Need, Opt, sound};

/// Entries in this group.
pub(super) static ENTRIES: &[Entry] = &[
    Entry {
        key: "audio.enabled",
        group: Group::Sound,
        section: None,
        label: "Sound",
        about: "Sound on or off.",
        options: &[],
        basics: true,
        needs: None,
        avail: Some(sound),
        confirm: None,
    },
    Entry {
        key: "audio.volume",
        group: Group::Sound,
        section: None,
        label: "Volume",
        about: "Master volume.",
        options: &[],
        basics: true,
        needs: Some(Need { key: "audio.enabled", message: "Sound is off.", fix: Some("true") }),
        avail: Some(sound),
        confirm: None,
    },
    Entry {
        key: "audio.device",
        group: Group::Sound,
        section: None,
        label: "Output device",
        about: "Where the sound plays. A device that is gone is replaced by one that works.",
        options: &[Opt { value: "default", label: "Default", detail: None }],
        basics: false,
        needs: Some(Need { key: "audio.enabled", message: "Sound is off.", fix: Some("true") }),
        avail: Some(sound),
        confirm: None,
    },
    Entry {
        key: "audio.mute_when_hidden",
        group: Group::Sound,
        section: None,
        label: "Mute when hidden",
        about: "Silence the game while its window is hidden or the wallpaper is paused. Missed sounds are not played later.",
        options: &[],
        basics: false,
        needs: None,
        avail: Some(sound),
        confirm: None,
    },
];
