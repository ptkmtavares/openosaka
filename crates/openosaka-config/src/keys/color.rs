//! The `[color]` section of the registry: brightness of the picture.

use super::Key;
use crate::defaults::MAX_BRIGHTNESS_PERCENT;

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
];
