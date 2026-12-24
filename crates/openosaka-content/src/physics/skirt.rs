//! The skirt preset: the numbers the modern dress was tuned with, and the two garment presets built from them.
use super::{Class, ClothProfile, Drape, Gravity, Meets, RestSwing, Silhouette, SkinHold, Sleep, Swing};

/// Share of the way to its rest a loose point is drawn in one update: a skirt thrown off by a pose is back in about half a
/// second, and gravity and the contacts still shape the cloth. Source: modern tuning.
const SKIRT_HOLD: f32 = 0.15;
/// Lean of the hem over the swing's offset: the swing is the skirt as a whole, the hem travels farther. Source: modern tuning.
const SKIRT_LAG: f32 = 2.2;
/// No speed carries between stages, preventing shaking at contacts. Source: modern tuning.
const SKIRT_RETAIN: f32 = 0.0;
/// Natural frequency of the body-driven skirt oscillator, radians per update. Source: modern tuning.
const SKIRT_FREQUENCY: f32 = 0.12;
/// Allowance beyond loose-point displacement for the oscillator, in units. Source: modern tuning.
const SKIRT_SLACK: f32 = 0.5;
/// Damping ratio of the skirt, allowing one short swing around rest. Source: modern tuning.
const SKIRT_DAMPING: f32 = 0.7;
/// Share of pinned-point motion carried by the loose points, reducing the skirt's trail. Source: modern tuning.
const SKIRT_CARRY: f32 = 0.5;
/// Power applied to the horizontal share of the motion driving the skirt. Source: modern tuning.
const SKIRT_SHARPNESS: i32 = 2;
/// Share of pinned-point travel available for pushing dragged points beyond the fixed cap. Source: modern tuning.
const SKIRT_DRAG: f32 = 0.5;
/// Maximum pinned-point motion driving the skirt per update, in units. Source: modern tuning.
const SKIRT_MOTION_LIMIT: f32 = 2.0;
/// Maximum distance from the body silhouette, keeping a lying skirt near the body. Source: modern tuning.
const SKIRT_SILHOUETTE: f32 = 10.0;
/// Links from the pins to the full contact distance of the body shapes, keeping the waist narrow. Source: modern tuning.
const SKIRT_SKIN_ROWS: f32 = 3.0;
/// Distance from rigidly carried points below which silhouette search is skipped, in units. Source: modern tuning.
const SKIRT_RIGID_NEAR: f32 = 18.0;
/// A dress goes to sleep (its stages are skipped, its points kept) once, for [`SKIRT_SLEEP_AFTER`] updates running, the body
/// and the room stood still, the pinned points moved at most this much (units), the skirt's swing was at rest and no point
/// moved more than [`SKIRT_SLEEP_MOVED`] (units, on average over the loose points: a few jittering points must not keep it
/// awake): a garment that has come to rest has nothing left to compute, and the contacts of a skirt pressed between a thigh
/// and a mattress cannot keep shaking it. It wakes when any of that stops, or when the pinned points have drifted
/// [`SKIRT_SLEEP_DRIFT`] since it fell asleep. Source: modern tuning.
const SKIRT_SLEEP_MOTION: f32 = 0.05;
/// Average loose-point motion threshold for sleep. Source: modern tuning.
const SKIRT_SLEEP_MOVED: f32 = 0.02;
/// Pinned-point drift that wakes a sleeping skirt. Source: modern tuning.
const SKIRT_SLEEP_DRIFT: f32 = 0.1;
/// Updates at rest before sleep. Source: modern tuning.
const SKIRT_SLEEP_AFTER: u32 = 3;
/// Swing offset and speed thresholds for sleep, in units and units per update. Source: modern tuning.
const SKIRT_SLEEP_SWING: RestSwing = RestSwing { offset: 0.3, speed: 0.02 };
/// Link passes per stage. Source: the original runs one pass.
const SKIRT_PASSES: u32 = 1;
/// Share of compressed link stiffness retained to keep the skirt spread. Source: modern tuning.
const SKIRT_COMPRESSION: f32 = 0.05;
/// Cloth clearance from a surface, in units. Source: modern tuning.
const SKIRT_CLEARANCE: f32 = 0.05;
/// Share of tangential speed removed by a sliding contact. Source: modern tuning.
const SKIRT_FRICTION: f32 = 0.5;
/// Maximum tangential displacement as a multiple of the push for a sticking contact. Source: modern tuning.
const SKIRT_STICK: f32 = 4.0;
/// Maximum body-shape push in one substep, in units. Source: modern tuning.
const SKIRT_MAX_PUSH: f32 = 1.5;
/// Contact-distance reduction near the pins, tapering with the skin share. Source: modern tuning.
const SKIRT_TIGHTNESS: f32 = 1.1;
/// Most the cloth is held off the skin it covers, in units. Source: modern tuning.
const SKIRT_SKIN_OFFSET: f32 = 1.0;

/// Drape of the skirt preset. Source: modern tuning.
pub(super) const SKIRT_DRAPE: Drape = Drape { hold: SKIRT_HOLD, lag: SKIRT_LAG };
/// Oscillator parameters of the skirt preset. Source: modern tuning.
pub(super) const SKIRT_SWING: Swing = Swing {
    frequency: SKIRT_FREQUENCY,
    damping: SKIRT_DAMPING,
    carry: SKIRT_CARRY,
    slack: SKIRT_SLACK,
    limit: SKIRT_MOTION_LIMIT,
    sharpness: SKIRT_SHARPNESS,
};
/// Body silhouette tether of the skirt preset. Source: modern tuning.
pub(super) const SKIRT_SILHOUETTE_HOLD: Silhouette =
    Silhouette { distance: SKIRT_SILHOUETTE, rigid_near: SKIRT_RIGID_NEAR };
/// Skin hold parameters of the skirt preset. Source: modern tuning.
pub(super) const SKIRT_SKIN: SkinHold =
    SkinHold { offset: SKIRT_SKIN_OFFSET, rows: SKIRT_SKIN_ROWS, tightness: SKIRT_TIGHTNESS };

impl ClothProfile {
    /// Today's modern dress.
    pub const fn skirt() -> Self {
        Self {
            class: Class::Skirt,
            clearance: SKIRT_CLEARANCE,
            friction: SKIRT_FRICTION,
            stick: SKIRT_STICK,
            max_push: SKIRT_MAX_PUSH,
            passes: SKIRT_PASSES,
            compression: SKIRT_COMPRESSION,
            retain: SKIRT_RETAIN,
            gravity: Gravity::Shared,
            drape: Some(SKIRT_DRAPE),
            swing: Some(SKIRT_SWING),
            silhouette: Some(SKIRT_SILHOUETTE_HOLD),
            skin: Some(SKIRT_SKIN),
            sleep: Sleep {
                motion: SKIRT_SLEEP_MOTION,
                moved: SKIRT_SLEEP_MOVED,
                drift: SKIRT_SLEEP_DRIFT,
                after: SKIRT_SLEEP_AFTER,
                swing: SKIRT_SLEEP_SWING,
            },
            meets: Meets::DRESS,
            drag: SKIRT_DRAG,
        }
    }

    /// A free garment (a ribbon): the skirt's contact and sleep numbers, world gravity, and no drape, swing, tether or skin hold.
    pub const fn free() -> Self {
        Self {
            class: Class::Free,
            gravity: Gravity::World,
            drape: None,
            swing: None,
            silhouette: None,
            skin: None,
            ..Self::skirt()
        }
    }
}
