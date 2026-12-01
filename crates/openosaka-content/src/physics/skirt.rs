//! The skirt preset: the numbers the modern dress was tuned with, and the two garment presets built from them.
use super::{Class, ClothProfile, Gravity, Meets, Silhouette, SkinHold, Sleep, Swing};

// The skirt preset: the numbers the modern dress was tuned with.

/// The modern dress keeps no speed from one stage to the next, like the original (a point squeezed between a link and a
/// surface must not trade speed with them: that shakes). Its inertia is the body's: see [`SKIRT_FREQUENCY`].
const SKIRT_RETAIN: f32 = 0.0;
/// Natural frequency of the skirt as a whole around the body that carries it, radians per update. The skirt is a damped
/// oscillator driven by the body: it lags a body walking at `v` units per update by `2 SKIRT_DAMPING v / SKIRT_FREQUENCY`
/// and swings back when the body stops. The links and the pins shorten what a point can lag, so the trail measured on the
/// dress is a share of that.
const SKIRT_FREQUENCY: f32 = 0.12;
/// How much more than the loose points are actually displaced the skirt's oscillator may hold (units).
const SKIRT_SLACK: f32 = 0.5;
/// Damping ratio of the skirt: 0.7 swings back past its rest by about 5% (one short swing at most; 0.5 would be 16%).
const SKIRT_DAMPING: f32 = 0.7;
/// The share of the pinned points' motion that the loose points ride in addition to the swing. The links (which fold) and the
/// pins alone let the skirt lag 9.3 units behind a walking body; riding half of its motion brings the trail to the original's
/// neighbourhood (7.6 units: the skirt stays a skirt, where 10 units left a flap with the legs showing). Steep: 0.55 gives
/// 5.4 units with a 35% overshoot.
const SKIRT_CARRY: f32 = 0.5;
/// How sharply the skirt's swing and carry follow only the level motion of the body: the horizontal share of the motion
/// squared this many times (2: a body sinking as fast as it moves back drives a quarter of it).
const SKIRT_SHARPNESS: i32 = 2;
/// How much deeper than [`SKIRT_MAX_PUSH`] the body may push a point it drags along, as a share of how far it carries the
/// pinned points in the update: a hip swinging into the cloth takes the points the links pull with it, which the fixed cap alone
/// left inside the body (measured on the chair, the walk and the turns). Half: one share higher and a squeezed pose (the
/// kotatsu) shakes when the clip moves the body.
const SKIRT_DRAG: f32 = 0.5;
/// Largest motion of the pinned points per update (units) that drives the skirt: twice a run (about 1 unit), so that a body
/// dropping onto a bed, or a smoothed glide of the presented body (up to 20 units in one update), cannot kick it harder.
const SKIRT_MOTION_LIMIT: f32 = 2.0;
/// Farthest a loose point of the dress is allowed from the surface of the nearest body shape (units): a skirt on a lying
/// girl is held beside her instead of falling out onto the mattress (40.8 u without it).
const SKIRT_SILHOUETTE: f32 = 10.0;
/// How many links from the pins the dress takes to be pushed out of the skin in full. The rows next to the pins already
/// stand where the animation puts the waist; the skin is a plane through the vertices around the point, and across the narrow
/// of the waist that plane lies out beyond the surface, so a push to it there stands the skirt off the body.
const SKIRT_SKIN_ROWS: f32 = 3.0;
/// Points at least this close to where the body carries them rigidly are near the body and skip the silhouette search (units).
const SKIRT_RIGID_NEAR: f32 = 18.0;
/// A dress goes to sleep (its stages are skipped, its points kept) once, for [`SKIRT_SLEEP_AFTER`] updates running, the body
/// and the room stood still, the pinned points moved at most this much (units), the skirt's swing was at rest and no point
/// moved more than [`SKIRT_SLEEP_MOVED`] (units, on average over the loose points: a few jittering points must not keep it
/// awake): a garment that has come to rest has nothing left to compute, and the contacts of a skirt pressed between a thigh
/// and a mattress cannot keep shaking it. It wakes when any of that stops, or when the pinned points have drifted
/// [`SKIRT_SLEEP_DRIFT`] since it fell asleep.
const SKIRT_SLEEP_MOTION: f32 = 0.05;
/// See [`SKIRT_SLEEP_MOTION`].
const SKIRT_SLEEP_MOVED: f32 = 0.02;
/// See [`SKIRT_SLEEP_MOTION`].
const SKIRT_SLEEP_DRIFT: f32 = 0.1;
/// See [`SKIRT_SLEEP_MOTION`].
const SKIRT_SLEEP_AFTER: u32 = 3;
/// The swing of a sleeping skirt: offset and speed under these (units, units per update).
const SKIRT_SLEEP_SWING: [f32; 2] = [0.3, 0.02];
/// Link passes per stage of the modern dress (the original runs one).
const SKIRT_PASSES: u32 = 1;
/// Share of a link's stiffness when it is compressed: cloth folds under its own weight, but one that holds no share (or 0.02)
/// telescopes into its waist ring and drops through a girl lying on her stomach, and this much keeps the skirt spread over
/// her.
const SKIRT_COMPRESSION: f32 = 0.05;
/// Clearance the cloth keeps from a surface (the thickness of the drawn cloth).
const SKIRT_CLEARANCE: f32 = 0.05;
/// Share of the tangential speed a sliding dress contact removes (a garment rubs, it does not slide like ice).
const SKIRT_FRICTION: f32 = 0.5;
/// Static friction of the dress: a contact whose tangential displacement over the substep is at most this multiple of how
/// far the contact pushed the point sticks (it keeps no speed at all), so a point squeezed between a link and a surface
/// comes to rest instead of creeping.
const SKIRT_STICK: f32 = 4.0;
/// Deepest a body shape may push a point of the dress in one substep (units): a point deeper inside than a free point of the
/// dress travels in a substep is already behind the shape (the dress dragged across it by its links) and is left there, not
/// yanked across.
const SKIRT_MAX_PUSH: f32 = 1.5;
/// How much closer to the body the shapes let the points next to the pins of the dress than the points far from them (units,
/// off the shape's contact distance, tapering with the skin share to nothing). The shapes are fitted at the 90th percentile of
/// the skin, so they stand the first rows of the skirt off the waist (3.3 units off the skin against the original's 2.8);
/// the skin pass catches what goes through.
const SKIRT_TIGHTNESS: f32 = 1.0;
/// How far outside the skin of the body mesh a point of the dress is held, on top of its clearance (units): a thin cloth over
/// the skin, enough for the coarse mesh's chords.
const SKIRT_SKIN_OFFSET: f32 = 1.0;

pub(super) const SKIRT_SWING: Swing = Swing {
    frequency: SKIRT_FREQUENCY,
    damping: SKIRT_DAMPING,
    carry: SKIRT_CARRY,
    slack: SKIRT_SLACK,
    limit: SKIRT_MOTION_LIMIT,
    sharpness: SKIRT_SHARPNESS,
};
pub(super) const SKIRT_SILHOUETTE_HOLD: Silhouette =
    Silhouette { distance: SKIRT_SILHOUETTE, rigid_near: SKIRT_RIGID_NEAR };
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

    /// A free garment (a ribbon): the skirt's contact and sleep numbers, world gravity, and no swing, tether or skin hold.
    pub const fn free() -> Self {
        Self { class: Class::Free, gravity: Gravity::World, swing: None, silhouette: None, skin: None, ..Self::skirt() }
    }
}
