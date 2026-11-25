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
        "How frames reach the display: fifo waits for vblank (no tearing), mailbox is low latency, immediate may tear. Unsupported modes fall back. Window only.",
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
        "Frames the GPU may queue ahead of the display: lower is less input latency, higher is smoother.",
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
        "Frame cap on battery or in power-saving mode, at most frame.max_fps; 0 is no cap. Modern pacing only.",
        u32,
        |s| s.frame.battery_fps
    ),
];
