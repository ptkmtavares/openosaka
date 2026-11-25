//! The `[controls]` section of the registry: keyboard shortcuts.

use super::{Key, Kind, as_text, entry, key_name, key_value, mismatch};

pub(super) static KEYS: &[Key] = &[
    entry(
        "controls.speed_key",
        Kind::KeyName,
        "\"F1\"..\"F12\", \"A\"..\"Z\", \"0\"..\"9\" or \"off\"",
        "\"F9\"",
        "Key that jumps to the next speed preset above the current speed, wrapping to the first (window mode, modern pacing only).",
        |s| key_value(&s.speed_key),
        |s, value, _| {
            s.speed_key = key_name(as_text(value)?).ok_or_else(|| mismatch(value))?;
            Ok(())
        },
    ),
    entry(
        "controls.report_key",
        Kind::KeyName,
        "\"F1\"..\"F12\", \"A\"..\"Z\", \"0\"..\"9\" or \"off\"",
        "\"F12\"",
        "Key that marks a bug moment in the session journal with a screenshot, for `openosaka report` (window mode). It must differ from controls.speed_key.",
        |s| key_value(&s.report_key),
        |s, value, _| {
            s.report_key = key_name(as_text(value)?).ok_or_else(|| mismatch(value))?;
            Ok(())
        },
    ),
];
