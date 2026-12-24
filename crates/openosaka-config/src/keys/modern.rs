//! The `[modern]` section of the registry: presentation-only improvements over the original.

use super::{Key, Scope};
use crate::reload::{Group, WorldSetting};

pub(super) static KEYS: &[Key] = &[
    bool_key!(
        "modern.smooth_transitions",
        Scope::Shared,
        "true",
        "Blend smoothly between actions and walks; false shows the exact game pose. Presentation only.",
        |s| s.visual.smooth_transitions
    )
    .world(WorldSetting::SmoothTransitions),
    bool_key!(
        "modern.smooth_lighting",
        Scope::Shared,
        "true",
        "Presentation-only transition of the room light.",
        |s| s.visual.smooth_lighting
    )
    .world(WorldSetting::SmoothLighting),
    bool_key!(
        "modern.smooth_camera",
        Scope::Shared,
        "true",
        "Glide briefly to where a drag or a zoom puts the camera; false moves the view at once. Presentation only.",
        |s| s.visual.smooth_camera
    )
    .world(WorldSetting::SmoothCamera),
    bool_key!(
        "modern.secondary_physics",
        Scope::Shared,
        "true",
        "The modern hair and dress physics, colliding with body, floor and furniture; the hair blows with the electric fan. Presentation only.",
        |s| s.visual.secondary_physics
    )
    .world(WorldSetting::SecondaryPhysics),
    bool_key!(
        "modern.interpolation",
        Scope::Window,
        "true",
        "Show the in-between state of game updates at the display rate for smooth slow motion and speed-ups (modern pacing only).",
        |s| s.interpolation
    )
    .frontend(Group::Cadence),
];
