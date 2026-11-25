//! The `[display]` section of the registry: how the canvas is laid out on a window or wallpaper output.

use super::Key;
use crate::defaults::{RESOLUTION_BIG, RESOLUTION_MEDIUM, RESOLUTION_SMALL};
use crate::{Fit, UiScale};

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "display.resolution",
        "\"small\" | \"medium\" | \"big\"",
        "\"big\"",
        "Original WindowConfig canvas, applied at start: small 640x480, medium 800x600, big 1280x1024.",
        |s| s.resolution,
        "small" => Some(RESOLUTION_SMALL),
        "medium" => Some(RESOLUTION_MEDIUM),
        "big" => Some(RESOLUTION_BIG),
    ),
    enum_key!(
        "display.fit",
        "\"letterbox\" | \"expand-horizontal\" | \"expand-vertical\" | \"expand-both\"",
        "\"expand-both\"",
        "How the canvas fits a window or wallpaper output. letterbox adds black bars as needed. expand-horizontal widens the 3D view on wider surfaces; expand-vertical extends it on taller surfaces. Each keeps bars on the other axis. expand-both fills either shape without cropping or stretching. Camera logic, overlays and clicks stay at the original canvas aspect, centred.",
        |s| s.fit,
        "letterbox" => Fit::Letterbox,
        "expand-horizontal" => Fit::ExpandHorizontal,
        "expand-vertical" => Fit::ExpandVertical,
        "expand-both" => Fit::ExpandBoth,
    ),
    enum_key!(
        "display.ui_scale",
        "\"proportional\" | \"original\"",
        "\"proportional\"",
        "Layout of the 2D interface (shop, credits, menu): proportional uses a logical 480-high viewport of the canvas aspect, original the canvas pixels.",
        |s| s.visual.ui_scale,
        "proportional" => UiScale::Proportional,
        "original" => UiScale::Original,
    ),
];
