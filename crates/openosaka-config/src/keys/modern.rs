//! The `[modern]` section of the registry: presentation-only improvements over the original.

use super::{Key, Scope};

pub(super) static KEYS: &[Key] = &[
    bool_key!(
        "modern.smooth_transitions",
        Scope::Shared,
        "true",
        "Blend smoothly between actions and walks; false shows the exact game pose. Presentation only.",
        |s| s.visual.smooth_transitions
    ),
    bool_key!(
        "modern.smooth_lighting",
        Scope::Shared,
        "true",
        "Presentation-only transition of the room light.",
        |s| s.visual.smooth_lighting
    ),
    bool_key!(
        "modern.secondary_physics",
        Scope::Shared,
        "true",
        "The modern hair and dress physics, colliding with body, floor and furniture; the hair blows with the electric fan. Startup-only, presentation only.",
        |s| s.visual.secondary_physics
    ),
    bool_key!(
        "modern.interpolation",
        Scope::Window,
        "true",
        "Show the in-between state of game updates at the display rate for smooth slow motion and speed-ups (modern pacing only).",
        |s| s.interpolation
    ),
];
