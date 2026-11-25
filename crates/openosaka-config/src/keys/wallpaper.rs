//! The `[wallpaper]` section of the registry: the wallpaper frontend.

use super::{Key, Kind, as_text, entry, text_value};

pub(super) static KEYS: &[Key] = &[
    entry(
        "wallpaper.output",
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
        "wallpaper.fps",
        0,
        u32::MAX as u64,
        "integer, 0 = display rate",
        "60",
        "Wallpaper frame cap; 0 follows the display rate.",
        u32,
        |s| s.wallpaper_fps
    ),
    uint_key!(
        "wallpaper.idle_pause_s",
        0,
        u32::MAX as u64,
        "integer seconds, 0 = never",
        "300",
        "Seconds of user idleness before the wallpaper stops drawing and releases its GPU resources (rebuilt on the next input; a software renderer keeps them); the simulation keeps running. 0 never pauses. Wayland reports the idleness through the compositor; X11 and Windows read the last input time every 2 seconds.",
        u32,
        |s| s.wallpaper_idle_pause
    ),
    bool_key!(
        "wallpaper.pause_on_battery",
        "true",
        "Stop drawing and free the GPU memory while the computer runs on battery (Linux: no mains or USB supply is online and a battery exists, read from /sys/class/power_supply; Windows: the power source setting). The simulation keeps running. Resumes on mains, rebuilding the GPU state in a fraction of a second. false keeps drawing on battery.",
        |s| s.wallpaper_pause_on_battery
    ),
    bool_key!(
        "wallpaper.pause_on_power_saver",
        "true",
        "Stop drawing and free the GPU memory while the system's power-saving mode is on (Linux: the ACPI platform profile is low-power, read from /sys/firmware/acpi/platform_profile; Windows: battery saver or energy saver). The simulation keeps running. false keeps drawing in that mode.",
        |s| s.wallpaper_pause_on_power_saver
    ),
    bool_key!(
        "wallpaper.pause_on_fullscreen",
        "true",
        "Stop drawing while another application runs full screen or presents (Windows: full-screen application, Direct3D full screen or presentation mode) or, on Linux, while a window covers the output (Wayland: the compositor stops answering the wallpaper's frame requests promptly; the wallpaper then only asks with empty commits and draws again within a frame of the window going away. X11: the X server reports the output as fully obscured). The simulation keeps running. false keeps drawing under it.",
        |s| s.wallpaper_pause_on_fullscreen
    ),
    bool_key!(
        "wallpaper.share_scene",
        "false",
        "Draw the scene once for outputs of the same shape and different sizes: it is drawn at the largest of them (if that is at most twice the size of the others) and the smaller outputs show it averaged down with an area filter, a filtered downscale instead of native rendering. It saves one drawn scene per frame for each such output. An output that supersamples (graphics.render_scale above 1) shares only a scene of its own extent. false draws every size itself, as it always has; outputs of exactly the same size share one scene either way. Startup-only.",
        |s| s.wallpaper_share_scene
    ),
];
