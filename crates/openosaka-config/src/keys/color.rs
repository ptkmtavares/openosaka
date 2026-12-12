//! The `[color]` section of the registry: brightness and grading of the picture.

use super::{Key, Kind, Scope, entry, milli_of, milli_value, mismatch};
use crate::defaults::{MAX_BRIGHTNESS_PERCENT, MAX_GAMMA_MILLI, MAX_GRADE_PERCENT, MIN_GAMMA_MILLI};
use crate::reload::Group;

pub(super) static KEYS: &[Key] = &[
    uint_key!(
        "color.brightness",
        Scope::Shared,
        0,
        MAX_BRIGHTNESS_PERCENT,
        "integer 0..=200",
        "100",
        "Brightness of the 3D view in percent: 0 is black, 100 unchanged.",
        u16,
        |s| s.color.brightness_percent
    )
    .frontend(Group::Render),
    uint_key!(
        "color.ui_brightness",
        Scope::Shared,
        0,
        MAX_BRIGHTNESS_PERCENT,
        "integer 0..=200",
        "100",
        "Brightness of the in-game interface in percent: 0 is black, 100 unchanged.",
        u16,
        |s| s.color.ui_brightness_percent
    )
    .frontend(Group::Render),
    entry(
        "color.gamma",
        Scope::Shared,
        Kind::Scale { min_milli: MIN_GAMMA_MILLI, max_milli: MAX_GAMMA_MILLI },
        "number 0.2..=3",
        "1.0",
        "Gamma of the 3D view: above 1 lightens mid-tones, below 1 darkens them; 1 is unchanged.",
        |s| Some(milli_value(u32::from(s.color.gamma_milli))),
        |s, value, _| {
            s.color.gamma_milli = u16::try_from(milli_of(value)?).map_err(|_| mismatch(value))?;
            Ok(())
        },
    )
    .frontend(Group::Render),
    uint_key!(
        "color.contrast",
        Scope::Shared,
        0,
        MAX_GRADE_PERCENT,
        "integer 0..=200",
        "100",
        "Contrast of the 3D view in percent: 0 is flat grey, 100 unchanged.",
        u16,
        |s| s.color.contrast_percent
    )
    .frontend(Group::Render),
    uint_key!(
        "color.saturation",
        Scope::Shared,
        0,
        MAX_GRADE_PERCENT,
        "integer 0..=200",
        "100",
        "Saturation of the 3D view in percent: 0 is black and white, 100 unchanged.",
        u16,
        |s| s.color.saturation_percent
    )
    .frontend(Group::Render),
];
