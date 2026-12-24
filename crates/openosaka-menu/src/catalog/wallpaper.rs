//! Wallpaper settings.
use super::{Entry, Group, Opt};

/// What a `wallpaper.on_*` setting can do.
const ACTIONS: &[Opt] = &[
    Opt { value: "keep", label: "Keep running", detail: None },
    Opt { value: "mute", label: "Mute", detail: Some("Keeps drawing") },
    Opt { value: "pause", label: "Pause", detail: Some("Stays loaded") },
    Opt { value: "stop", label: "Stop", detail: Some("Frees memory") },
];

/// An entry of the page whose value is one of [`ACTIONS`].
const fn action(section: Option<&'static str>, key: &'static str, label: &'static str, about: &'static str) -> Entry {
    Entry {
        key,
        group: Group::Wallpaper,
        section,
        label,
        about,
        options: ACTIONS,
        basics: false,
        needs: None,
        avail: None,
        confirm: None,
    }
}

/// Entries in this group.
pub(super) static ENTRIES: &[Entry] = &[
    Entry {
        key: "app.mode",
        group: Group::Wallpaper,
        section: None,
        label: "Start as",
        about: "What opens when you start OpenOsaka. The tray switches between the two at any time.",
        options: &[
            Opt { value: "window", label: "Window", detail: None },
            Opt { value: "wallpaper", label: "Wallpaper", detail: None },
        ],
        basics: false,
        needs: None,
        avail: None,
        confirm: None,
    },
    Entry {
        key: "wallpaper.output",
        group: Group::Wallpaper,
        section: None,
        label: "Screens",
        about: "The screens the wallpaper covers: all of them, or each one you mark.",
        options: &[Opt { value: "all", label: "All screens", detail: None }],
        basics: false,
        needs: None,
        avail: None,
        confirm: None,
    },
    action(
        Some("When another app"),
        "wallpaper.on_focused",
        "Is focused",
        "What the wallpaper does while another app's window has the focus.",
    ),
    action(
        Some("When another app"),
        "wallpaper.on_maximized",
        "Is maximized",
        "What the wallpaper does while another app's window is maximized.",
    ),
    action(
        Some("When another app"),
        "wallpaper.on_fullscreen",
        "Is full screen",
        "What the wallpaper does while another app is full screen or a window covers the screen.",
    ),
    action(
        Some("When another app"),
        "wallpaper.on_audio",
        "Plays audio",
        "What the wallpaper does while another app plays sound.",
    ),
    Entry {
        key: "wallpaper.per_monitor",
        group: Group::Wallpaper,
        section: Some("When another app"),
        label: "Apply per screen",
        about: "A window pauses only the screen it is on. Off: it pauses every screen.",
        options: &[],
        basics: false,
        needs: None,
        avail: None,
        confirm: None,
    },
    action(
        Some("Power and idle"),
        "wallpaper.on_battery",
        "On battery",
        "What the wallpaper does while the computer runs on battery.",
    ),
    action(
        Some("Power and idle"),
        "wallpaper.on_power_saver",
        "In power saving",
        "What the wallpaper does while the system saves power.",
    ),
    Entry {
        key: "wallpaper.idle_pause_s",
        group: Group::Wallpaper,
        section: Some("Power and idle"),
        label: "Stop when idle after",
        about: "Stop drawing and free graphics memory after this long without input.",
        options: &[],
        basics: false,
        needs: None,
        avail: None,
        confirm: None,
    },
];
