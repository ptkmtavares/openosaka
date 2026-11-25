//! The `[frame]` section of the registry: frame pacing and presentation.

use toml::Value;

use super::{Key, Kind, as_u32, entry};

pub(super) static KEYS: &[Key] = &[
    bool_key!("frame.vsync", "true", "Wait for the vertical blank before presenting.", |s| s.frame.vsync),
    entry(
        "frame.max_fps",
        Kind::UInt { min: 0, max: u32::MAX as u64 },
        "integer, 0 = uncapped",
        "60",
        "Presentation frame cap; 0 is uncapped. With original pacing it is the game speed.",
        |s| Some(Value::Integer(i64::from(s.frame.max_fps.unwrap_or(0)))),
        |s, value, _| {
            s.frame.max_fps = Some(as_u32(value)?).filter(|fps| *fps > 0);
            Ok(())
        },
    ),
    uint_key!(
        "frame.battery_fps",
        0,
        u32::MAX as u64,
        "integer, 0 = no cap",
        "30",
        "Frame cap while the computer runs on battery or in the system's power-saving mode: the window presents at most this many frames per second, never more than frame.max_fps; 0 is no cap. The wallpaper applies it only when its pause for the condition is turned off (wallpaper.pause_on_battery or wallpaper.pause_on_power_saver false), at most wallpaper.fps. Linux reads /sys/class/power_supply and the ACPI platform profile, Windows the system power status, every 10 seconds (the X11 wallpaper: every 2 seconds); on mains the cap is lifted at the next check. The simulation keeps its rate and modern.interpolation keeps the motion smooth. Modern pacing only: original pacing ties the game speed to the frame rate and is never capped this way.",
        u32,
        |s| s.frame.battery_fps
    ),
];
