//! The `[frame]` section of the registry: frame pacing and presentation.

use toml::Value;

use super::{Key, Kind, as_u32, entry};
use crate::PresentMode;
use crate::defaults::MAX_FRAME_LATENCY;

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "frame.present_mode",
        "\"fifo\" | \"fifo-relaxed\" | \"mailbox\" | \"immediate\"",
        "\"fifo\"",
        "How a finished frame reaches the display. fifo waits for the vertical blank: no tearing. fifo-relaxed is fifo, but tears instead of waiting when a frame is late. mailbox never tears and the newest frame replaces the queued one (low latency). immediate never waits and may tear. A mode the surface does not support falls back: immediate to mailbox to fifo, mailbox to fifo, fifo-relaxed to fifo; fifo always works. Window; the wallpaper always presents in fifo, driven by the compositor.",
        |s| s.frame.present_mode,
        "fifo" => PresentMode::Fifo,
        "fifo-relaxed" => PresentMode::FifoRelaxed,
        "mailbox" => PresentMode::Mailbox,
        "immediate" => PresentMode::Immediate,
    ),
    uint_key!(
        "frame.latency",
        1,
        MAX_FRAME_LATENCY as u64,
        "integer 1..=3",
        "1",
        "Frames the GPU may queue ahead of the display: lower is lower input latency, higher is smoother when frames take unequal time. Window and wallpaper (the wallpaper presents in fifo and honours only this).",
        u8,
        |s| s.frame.latency
    ),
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
