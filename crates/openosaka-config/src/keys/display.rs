//! The `[display]` section of the registry: how the canvas is laid out on a window or wallpaper output.

use super::{Key, Scope};
use crate::defaults::{RESOLUTION_BIG, RESOLUTION_MEDIUM, RESOLUTION_SMALL};
use crate::reload::{Group, WorldSetting};
use crate::{Fit, UiScale};

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "display.resolution",
        Scope::Shared,
        "\"small\" | \"medium\" | \"big\"",
        "\"big\"",
        "Original WindowConfig canvas: small 640x480, medium 800x600, big 1280x1024.",
        |s| s.resolution,
        "small" => Some(RESOLUTION_SMALL),
        "medium" => Some(RESOLUTION_MEDIUM),
        "big" => Some(RESOLUTION_BIG),
    )
    .world(WorldSetting::Resolution),
    enum_key!(
        "display.fit",
        Scope::Shared,
        "\"letterbox\" | \"expand-horizontal\" | \"expand-vertical\" | \"expand-both\"",
        "\"expand-both\"",
        "How the canvas fits the output: letterbox adds bars; expand-horizontal, expand-vertical and expand-both widen the 3D view instead.",
        |s| s.fit,
        "letterbox" => Fit::Letterbox,
        "expand-horizontal" => Fit::ExpandHorizontal,
        "expand-vertical" => Fit::ExpandVertical,
        "expand-both" => Fit::ExpandBoth,
    )
    .frontend(Group::Layout),
    enum_key!(
        "display.ui_scale",
        Scope::Shared,
        "\"proportional\" | \"original\"",
        "\"proportional\"",
        "Layout of the 2D interface (shop, credits, menu): proportional scales it to the canvas aspect, original uses canvas pixels.",
        |s| s.visual.ui_scale,
        "proportional" => UiScale::Proportional,
        "original" => UiScale::Original,
    ),
];
