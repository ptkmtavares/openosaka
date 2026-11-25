//! The `[modern]` section of the registry: presentation-only improvements over the original.

use super::Key;

pub(super) static KEYS: &[Key] = &[
    bool_key!(
        "modern.smooth_transitions",
        "true",
        "Blend smoothly between actions and walks; false shows the exact game pose. Presentation only.",
        |s| s.visual.smooth_transitions
    ),
    bool_key!("modern.smooth_lighting", "true", "Presentation-only transition of the room light.", |s| s
        .visual
        .smooth_lighting),
    bool_key!(
        "modern.secondary_physics",
        "true",
        "The modern hair and dress physics, colliding with body, floor and furniture. Startup-only, presentation only.",
        |s| s.visual.secondary_physics
    ),
    bool_key!(
        "modern.interpolation",
        "true",
        "Show the in-between state of game updates at the display rate for smooth slow motion and speed-ups (window, modern pacing only).",
        |s| s.interpolation
    ),
];
