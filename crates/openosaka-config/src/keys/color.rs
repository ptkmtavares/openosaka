//! The `[color]` section of the registry: brightness and grading of the picture.

use super::{Key, Kind, entry, milli_of, milli_value, mismatch};
use crate::defaults::{MAX_BRIGHTNESS_PERCENT, MAX_GAMMA_MILLI, MAX_GRADE_PERCENT, MIN_GAMMA_MILLI};

pub(super) static KEYS: &[Key] = &[
    uint_key!(
        "color.brightness",
        0,
        MAX_BRIGHTNESS_PERCENT,
        "integer 0..=200",
        "100",
        "Brightness of the 3D view in percent: 0 makes it black, 100 leaves it unchanged and higher values brighten it. Does not affect the 2D interface or monitor. Window and wallpaper, startup-only.",
        u16,
        |s| s.color.brightness_percent
    ),
    uint_key!(
        "color.ui_brightness",
        0,
        MAX_BRIGHTNESS_PERCENT,
        "integer 0..=200",
        "100",
        "Brightness of the in-game interface in percent: 0 makes it black, 100 leaves it unchanged and higher values brighten it. Transparency, input and the loading screen are unchanged. Window and wallpaper, startup-only.",
        u16,
        |s| s.color.ui_brightness_percent
    ),
    entry(
        "color.gamma",
        Kind::Scale { min_milli: MIN_GAMMA_MILLI, max_milli: MAX_GAMMA_MILLI },
        "number 0.2..=3",
        "1.0",
        "Gamma of the 3D view: its RGB is raised to 1/gamma, so a value above 1 lightens the mid-tones and one below 1 darkens them, without moving black and white. 1 leaves the view unchanged. Does not affect the 2D interface or monitor. Window and wallpaper, startup-only.",
        |s| Some(milli_value(u32::from(s.color.gamma_milli))),
        |s, value, _| {
            s.color.gamma_milli = u16::try_from(milli_of(value)?).map_err(|_| mismatch(value))?;
            Ok(())
        },
    ),
    uint_key!(
        "color.contrast",
        0,
        MAX_GRADE_PERCENT,
        "integer 0..=200",
        "100",
        "Contrast of the 3D view in percent: its colours move away from (above 100) or toward (below 100) mid grey, then are clamped; 0 is a flat grey view, 100 leaves it unchanged. Does not affect the 2D interface or monitor. Window and wallpaper, startup-only.",
        u16,
        |s| s.color.contrast_percent
    ),
    uint_key!(
        "color.saturation",
        0,
        MAX_GRADE_PERCENT,
        "integer 0..=200",
        "100",
        "Colour saturation of the 3D view in percent: its colours move away from (above 100) or toward (below 100) their grey luma, then are clamped; 0 is black and white, 100 leaves it unchanged. Does not affect the 2D interface or monitor. Window and wallpaper, startup-only.",
        u16,
        |s| s.color.saturation_percent
    ),
];
