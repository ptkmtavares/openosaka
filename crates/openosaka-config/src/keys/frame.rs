//! The `[frame]` section of the registry: frame pacing and presentation.

use toml::Value;

use super::{Key, Kind, Scope, U32_MAX, as_u32, entry};
use crate::PresentMode;
use crate::defaults::MAX_FRAME_LATENCY;
use crate::reload::Group;

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "frame.present_mode",
        Scope::Window,
        "\"fifo\" | \"fifo-relaxed\" | \"mailbox\" | \"immediate\"",
        "\"fifo\"",
        "How frames reach the display: fifo waits for vblank (no tearing), mailbox is low latency, immediate may tear. Unsupported modes fall back.",
        |s| s.frame.present_mode,
        "fifo" => PresentMode::Fifo,
        "fifo-relaxed" => PresentMode::FifoRelaxed,
        "mailbox" => PresentMode::Mailbox,
        "immediate" => PresentMode::Immediate,
    )
    .frontend(Group::PresentMode),
    uint_key!(
        "frame.latency",
        Scope::Shared,
        1,
        MAX_FRAME_LATENCY,
        "integer 1..=3",
        "1",
        "Frames the GPU may queue ahead of the display: lower is less input latency, higher is smoother.",
        u8,
        |s| s.frame.latency
    )
    .frontend(Group::Render),
    entry(
        "frame.max_fps",
        Scope::Shared,
        Kind::UInt { min: 0, max: U32_MAX },
        "integer, 0 = uncapped (the wallpaper: the display rate)",
        "60",
        "Presentation frame cap; 0 is uncapped, and on the wallpaper the display rate. With original pacing it is the game speed.",
        |s| Some(Value::Integer(i64::from(s.frame.max_fps.unwrap_or(0)))),
        |s, value, _| {
            s.frame.max_fps = Some(as_u32(value)?).filter(|fps| *fps > 0);
            Ok(())
        },
    )
    .frontend(Group::Cadence),
    uint_key!(
        "frame.battery_fps",
        Scope::Shared,
        0,
        u32::MAX,
        "integer, 0 = no cap",
        "30",
        "Frame cap on battery or in power-saving mode, at most frame.max_fps; 0 is no cap. Modern pacing only.",
        u32,
        |s| s.frame.battery_fps
    )
    .frontend(Group::Cadence),
];
