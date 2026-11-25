//! The `[modern]` section of the registry: presentation-only improvements over the original.

use super::Key;

pub(super) static KEYS: &[Key] = &[
    bool_key!(
        "modern.smooth_transitions",
        "true",
        "Presentation-only transition layer (quaternion inertialization, adaptive 100-450 ms blend, boundary extrapolation) over action and walk boundaries; false is the exact authoritative pose. The simulation is untouched.",
        |s| s.visual.smooth_transitions
    ),
    bool_key!("modern.smooth_lighting", "true", "Presentation-only transition of the room light.", |s| s
        .visual
        .smooth_lighting),
    bool_key!(
        "modern.secondary_physics",
        "true",
        "The modern hair and dress: one solver with weight, air drag and inertia over simplified body, floor, bed, kotatsu, desk and chair volumes that keep both above surfaces. Startup-only, presentation-only.",
        |s| s.visual.secondary_physics
    ),
    bool_key!(
        "modern.interpolation",
        "true",
        "The window shows the in-between state of two consecutive game updates at the display rate, so slow motion and high speed stay smooth (modern pacing only; the wallpaper ignores it; costs one update interval of display latency).",
        |s| s.interpolation
    ),
];
