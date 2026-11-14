//! The analytic collider world of the modern secondary motion (setting `secondary_physics`).
//!
//! The hair and the dress meet a small set of closed shapes instead of the drawn triangles:
//!
//! * the **body**: capsules along the skeleton (arms, torso, shins, feet; the dress ignores the arms), each from one bone to the
//!   next, with a radius fitted once, at load, to the skin of the actor (the 90th percentile of the distance of the vertices a
//!   bone carries to its segment in the bind pose) unless the model's physics descriptor gives one (an override: the base keeps
//!   it for the four capsules where the plain percentile overshoots the measured table by more than 0.3 u);
//! * the **room**: boxes for the floor, the beds, the kotatsu top, the desk top and the chair seat, each cut from the bounds
//!   of the mesh it stands for (the volumes of the models' physics descriptors) and following that mesh's node, so a piece of
//!   furniture the game hides or moves takes its volume along.
//!
//! One point is resolved in one fixed order: the body first, the room last, so **the room wins**. A body contact whose
//! push target lies inside a room volume (the animation sinks the body into the floor, a mattress, a seat) is dropped:
//! the sunk part of a capsule is clipped, and a garment is never squeezed between the two. Every correction is a
//! projection of the position; the part of the speed that points into the surface is removed and the tangential part
//! loses a share of it ([`HAIR_FRICTION`] for the hair, the profile's `friction` for a garment), so a contact injects no speed (nothing bounces). Kinematic points (a hair root, a pin of the
//! dress) are never touched: they stay on the body even when the body is inside the floor, and the links of the solver
//! absorb the difference.
//!
//! A handful of arithmetic per point, fixed-size scratch per garment, no allocation after a garment's first update.
use openosaka_content::physics::{ClothProfile, Meets, SkinHold};
use openosaka_core::math::{self, Mat4, Vec3};

use super::body_skin::BodySkin;
use crate::{pose::PoseNodeId, secondary::HELPER_COUNT};

mod garment;
mod shapes;
mod volumes;
mod witness;
mod world;

pub(crate) use garment::Garment;
pub use witness::{BodyWitness, CapsuleView};

/// The reference length of the base actor (world units): the sum of the segment lengths of its body capsules in the bind pose,
/// measured on the imported `OSAKA` by the tier 2 test `the_references_of_the_base_content_are_the_constants`
/// (lengths are world units, post root scale, documented in `docs/modding/Secondary-Physics.md`; the reference is measured in them, so a mod model's own file
/// units never enter). The lengths of the collider world that belong to no asset are their old literal over this number and
/// scale with the reference of the actor in the world ([`Lengths`]), so the base actor gets today's literals (to rounding) and
/// an actor of another size a proportional set.
pub(crate) const BASE_ACTOR_REFERENCE: f32 = 259.87415;
/// `old / reference` computed in double precision and rounded once, so that `fraction * reference` gives back `old` to the last
/// digit of an `f32` on the base content (the fractions are then not a second source of rounding).
const fn fraction(old: f64, reference: f32) -> f32 {
    (old / reference as f64) as f32
}
/// Thickness of the skin a contacted point is left outside of a surface: resting points sit this far off it, so they
/// neither fight the drawn surface nor re-enter it with the next step's gravity. 0.1 units on the base actor.
const SKIN_FRACTION: f32 = fraction(0.1, BASE_ACTOR_REFERENCE);
/// Distance a loose point is expected to travel within one update at most: the candidates are the pairs within the contact
/// distance plus this, found once at the start of the update. 4 units on the base actor. shortcut: a point that moves farther
/// inside one update (a pose cut the garment reseeds on) is caught by the next update's pairs.
const TRAVEL_FRACTION: f32 = fraction(4.0, BASE_ACTOR_REFERENCE);
/// How far inside a room volume a body push may leave a point before it counts as an intrusion: a push cut at the face ends on
/// it, up to the rounding of the arithmetic. 0.01 units on the base actor.
const INTRUDED_SLACK_FRACTION: f32 = fraction(0.01, BASE_ACTOR_REFERENCE);
/// A point less than this inside the offset is left: the weighted plane moves a little with the neighbours a point keeps, and a
/// push for every such move would shake a dress at rest. 0.1 units on the base actor.
const BODY_SKIN_DEADBAND_FRACTION: f32 = fraction(0.1, BASE_ACTOR_REFERENCE);
/// Deepest inside the skin a point is still brought out from in one substep: deeper than that it is behind the body (dragged
/// across by its links) and is left, not yanked through it. 12 units on the base actor.
const BODY_SKIN_PUSH_FRACTION: f32 = fraction(12.0, BASE_ACTOR_REFERENCE);
/// How far under the top face of a room volume a point still counts as resting on it: the cloth caught at the lip of a bed that
/// a body sits at is lifted onto the top, not thrown over the side face it is nearer to (see `exit`). 3 units on the base actor.
const SUPPORT_REACH_FRACTION: f32 = fraction(3.0, BASE_ACTOR_REFERENCE);
/// A body vertex farther than this from a dress point is not one of the point's nearest when they are chosen (`body_skin`). 10
/// units on the base actor.
const FIT_REACH_FRACTION: f32 = fraction(10.0, BASE_ACTOR_REFERENCE);
/// A body vertex farther than this from a dress point does not count for its plane: the point is not at that surface. 6 units on
/// the base actor.
const CONTACT_REACH_FRACTION: f32 = fraction(6.0, BASE_ACTOR_REFERENCE);
/// Root travel in one update above which a hair strand is carried along rather than dragged: the head walks about a unit per
/// update, a relocation moves it tens. 6 units on the base actor.
const CARRY_FRACTION: f32 = fraction(6.0, BASE_ACTOR_REFERENCE);

/// The mean length of a link of the base garment the dress was tuned on (`DYNAMICSCLOTHPINK`, links longer than the weld
/// threshold, at the cold seed, world units), and the same for the nine strands of the base hair: the reference lengths of a
/// garment and of the hair (tier 2 test `the_references_of_the_base_content_are_the_constants`).
pub(crate) const BASE_GARMENT_REFERENCE: f32 = 4.460135;
/// See [`BASE_GARMENT_REFERENCE`].
pub(crate) const BASE_HAIR_REFERENCE: f32 = 12.203476;
/// A round that moved a point of a garment by this much or less has settled it: another would only move it by rounding. 1e-3
/// units on the base dress, whose links are [`BASE_GARMENT_REFERENCE`] long.
const SETTLED_FRACTION: f32 = fraction(1e-3, BASE_GARMENT_REFERENCE);
/// The same for a strand of the hair, 1e-3 units on the base hair ([`BASE_HAIR_REFERENCE`]).
const HAIR_SETTLED_FRACTION: f32 = fraction(1e-3, BASE_HAIR_REFERENCE);

/// The lengths of the collider world of one actor (world units): the fractions above times the reference length of the actor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lengths {
    /// How far outside a surface a contacted point rests.
    pub(crate) skin: f32,
    /// How far a point can travel in one update, at most.
    travel: f32,
    /// How far inside a volume a body push may leave a point and not be an intrusion.
    intruded_slack: f32,
    /// The push of the skin hold under which a point is left.
    skin_deadband: f32,
    /// The depth of the skin under which a point is pushed out of it.
    skin_push: f32,
    /// How far under a top face a point rests on it.
    support_reach: f32,
    /// Reach of the choice of the nearest body vertices.
    pub(super) fit_reach: f32,
    /// Reach of the plane of the skin.
    pub(super) contact_reach: f32,
    /// Travel of a hair root above which the strand is carried.
    pub(crate) carry: f32,
}

impl Lengths {
    /// The lengths of an actor whose reference length is `reference`.
    pub(crate) const fn of(reference: f32) -> Self {
        Self {
            skin: SKIN_FRACTION * reference,
            travel: TRAVEL_FRACTION * reference,
            intruded_slack: INTRUDED_SLACK_FRACTION * reference,
            skin_deadband: BODY_SKIN_DEADBAND_FRACTION * reference,
            skin_push: BODY_SKIN_PUSH_FRACTION * reference,
            support_reach: SUPPORT_REACH_FRACTION * reference,
            fit_reach: FIT_REACH_FRACTION * reference,
            contact_reach: CONTACT_REACH_FRACTION * reference,
            carry: CARRY_FRACTION * reference,
        }
    }
}

/// The share of the tangential speed a sliding contact of the hair removes: none (a garment's is its profile's `friction`). A strand pulled to its rest by a spring slides along a shoulder on that pull alone, and any
/// friction turns the swing back into a creep of a hundred updates (measured: 0.5 leaves a strand 15 units off its rest 60
/// updates after a stop, 0 settles in 12).
const HAIR_FRICTION: f32 = 0.0;
/// Most capsules (fitted body shapes plus a garment's own) one projection tests.
pub(crate) const MAX_SHAPES: usize = 32;
const _: () = assert!(MAX_SHAPES <= u64::BITS as usize, "a shape mask (`Garment::begin`) holds one bit per shape");
/// Most body capsules the world keeps: the rest of [`MAX_SHAPES`] is for the dress's own helper colliders (`HELPER_COUNT`).
/// `openosaka_content::physics::MAX_CAPSULES` bounds the descriptor to the same number (a test pins them equal).
pub(crate) const MAX_CAPSULES: usize = MAX_SHAPES - HELPER_COUNT;
/// Most room volumes one projection tests: one bit of a point's `near` mask each.
const MAX_VOLUMES: usize = u64::BITS as usize;
/// Capacity reserved for the candidate pairs of a garment (a dress touches a few hundred per update).
const PAIRS_HINT: usize = 4096;
/// Rounds a point between two shapes is pushed out of each in turn.
const ROUNDS: usize = 3;
/// What a garment is to the collider world: which body shapes it meets and how its contacts behave.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Contact {
    /// The body shapes that count: those whose `meets` shares a tag.
    pub(crate) meets: Meets,
    /// Deepest a body shape may push a point in one substep (units).
    max_push: f32,
    /// Static friction: a contact whose tangential displacement over the substep is at most this multiple of how far it pushed
    /// the point sticks (it keeps no speed at all).
    stick: f32,
    /// Share of the tangential speed a sliding contact removes.
    friction: f32,
    /// The hold outside the skin of the body mesh, if the garment has one.
    skin: Option<SkinHold>,
    /// Whether the body capsules that hold a pinned point of the garment, at its first update, are left out of the shapes it
    /// meets (a dress hangs from the body it is pinned to and cannot collide with the part it grows out of). The hair does not:
    /// its roots are carried by the head, which is not what the capsules around them are about.
    pins: bool,
    /// A round that moved a point by this much or less has settled it (units), a share of the garment's own link length.
    settled: f32,
}

impl Contact {
    /// The hair, whose strands have links `reference` long on average: it meets the shapes tagged for it, has no push limit (its
    /// roots are carried through the arms by the head), has no static friction (a strand lying on a back must still fall into
    /// place) and no skin hold.
    pub(crate) const fn hair(reference: f32) -> Self {
        Self {
            meets: Meets::HAIR,
            max_push: f32::MAX,
            stick: 0.0,
            friction: HAIR_FRICTION,
            skin: None,
            pins: false,
            settled: HAIR_SETTLED_FRACTION * reference,
        }
    }

    /// A cloth garment of `profile` whose links are `reference` long on average.
    pub(crate) const fn of(profile: &ClothProfile, reference: f32) -> Self {
        Self {
            meets: profile.meets,
            max_push: profile.max_push,
            stick: profile.stick,
            friction: profile.friction,
            skin: profile.skin,
            pins: true,
            settled: SETTLED_FRACTION * reference,
        }
    }
}

/// A collider the descriptor of a mod's model names that the model lacks: dropped, with the reason (documented in `docs/modding/Secondary-Physics.md`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Skipped {
    /// The mod whose model it is.
    layer: String,
    /// The model.
    model: String,
    /// The collider that was dropped.
    what: String,
    /// Why.
    reason: String,
}

impl std::fmt::Display for Skipped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "warning: {}/{}: collider {} skipped: {}", self.layer, self.model, self.what, self.reason)
    }
}

/// A capsule `a b` of `radius`; a sphere has `a == b`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub(crate) a: Vec3,
    pub(crate) b: Vec3,
    pub(crate) radius: f32,
}

const NO_SHAPE: Shape = Shape { a: [0.0; 3], b: [0.0; 3], radius: 0.0 };

type Bounds = [Vec3; 2];

struct Volume {
    node: PoseNodeId,
    local: Bounds,
    world: Bounds,
    matrix: Option<Mat4>,
    active: bool,
}

/// One body capsule bound to its two bones (indices into the node list).
struct BodyShape {
    from: usize,
    to: usize,
    radius: f32,
    meets: Meets,
    /// The descriptor left `meets` to its default, so the garments whose pins the capsule holds do not collide with it;
    /// an explicit `meets` is taken as written.
    pins: bool,
}

impl BodyShape {
    fn counts(&self, meets: Meets) -> bool {
        self.meets.has(meets)
    }
}

/// What the collider world did, for the observation views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SecondaryStats {
    /// Contact rounds that moved a point (body or room); a point can take several in one `project`.
    pub pushed: u64,
    /// Body pushes (rounds, not points) that a room volume cut short or stopped: the room wins.
    pub dropped: u64,
    /// Body pushes that put a point inside a room volume it was outside of: none by construction, counted as the proof.
    pub intruded: u64,
    /// Hair strands carried along with a root that relocated in one update instead of being dragged by it.
    pub carried: u64,
    /// Wall time spent in the secondary physics (the hair step and the garments' step), nanoseconds.
    pub nanos: u64,
    /// Updates whose hair step ran (the divisor of `nanos`).
    pub updates: u64,
}

/// What one garment cost the collider world, for the observation views (`DynamicCloth` keeps one; no allocation).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GarmentCost {
    /// Wall time of the garment's modern stages, nanoseconds (the part of [`SecondaryStats::nanos`] that is this garment).
    pub nanos: u64,
    /// Updates whose stages ran (the divisor of `nanos`; a sleeping garment counts none).
    pub updates: u64,
    /// Points the physics moves (fixed by the garment).
    pub loose: u32,
    /// Shape and point pairs the last update's stages tested (`Garment::begin` candidates).
    pub shapes: u32,
    /// Room volumes near the garment in the last update.
    pub volumes: u32,
}

/// `elapsed` in nanoseconds, saturating.
pub(crate) fn nanos(elapsed: std::time::Duration) -> u64 {
    u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
}

/// How deep points are inside the surfaces they should be outside of (the strand's or the cloth's own clearance
/// included).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Penetration {
    /// Deepest point inside a room volume (units, 0 = none).
    pub environment: f32,
    /// Deepest point inside a body capsule of its group.
    pub body: f32,
    /// Points inside either.
    pub points: u32,
    /// Farthest a point is from the surface of the nearest body shape of any group (units, 0 = touching): how far the
    /// garment strays from the silhouette of the body (the dress's own helper capsules count as body).
    pub stray: f32,
}

/// The points one projection works on (the loose ones were chosen by [`Garment::begin`]).
pub(crate) struct Points<'a> {
    /// Positions after the substep; loose ones are moved.
    pub(crate) points: &'a mut [Vec3],
    /// Positions at the start of the substep (the side of a surface a point entered from, and the velocity).
    pub(crate) previous: &'a mut [Vec3],
    /// Clearance each point keeps from a surface.
    pub(crate) radius: &'a [f32],
}

/// The shapes of the world: the body capsules, the room volumes, the skin of the body mesh, and the epoch they were refreshed
/// at. Nothing here belongs to one garment: each garment keeps its own candidates, contact settings and skin lists in a
/// [`Garment`], which reads the world to begin an update and counts its contacts into it.
pub(crate) struct ColliderWorld {
    nodes: Vec<PoseNodeId>,
    positions: Vec<Vec3>,
    body: Vec<BodyShape>,
    previous: [Shape; MAX_SHAPES],
    current: [Shape; MAX_SHAPES],
    volumes: Vec<Volume>,
    epoch: Option<u64>,
    /// How far a body push can carry a point, see [`push_reach`](Self::push_reach).
    reach: f32,
    /// The reference length of the actor (world units) and the lengths that follow from it, see [`Lengths`].
    reference: f32,
    lengths: Lengths,
    /// Bit `slot` set: the body capsule `slot` has [`BodyShape::pins`].
    derivable: u32,
    stats: SecondaryStats,
    /// The skinned body mesh the garments with a skin hold are held outside of (their lists are theirs: [`Garment`]).
    skin: Option<BodySkin>,
}

/// Removes the speed into the surface from a point a contact moved `pushed` units, and rubs the rest; a point that
/// barely slides sticks.
fn settle(point: Vec3, previous: &mut Vec3, normal: Vec3, pushed: f32, stick: f32, friction: f32) {
    let speed = math::sub(point, *previous);
    let tangential = math::sub(speed, math::scale(normal, math::dot(speed, normal)));
    *previous = if math::length(tangential) <= stick * pushed {
        point
    } else {
        math::sub(point, math::scale(tangential, 1.0 - friction))
    };
}

/// The bits set in the slot mask `near` (one per slot of [`Garment`]'s live volumes or of the shapes), lowest first.
fn slots(mut near: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (near != 0).then(|| {
            let slot = near.trailing_zeros() as usize;
            near &= near - 1;
            slot
        })
    })
}

#[cfg(test)]
mod tests;
