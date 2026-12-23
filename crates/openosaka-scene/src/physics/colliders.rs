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
use crate::{animation::PoseNodeId, physics::HELPER_COUNT};

mod garment;
mod shapes;
mod volumes;
mod witness;
mod world;

pub(crate) use garment::Garment;
pub use witness::{BodyWitness, CapsuleView};
pub(crate) use world::Silhouettes;

/// The sum of the base actor's body capsule segment lengths in its bind pose, in world units.
/// Source: imported `OSAKA`, tier 2 test `the_references_of_the_base_content_are_the_constants`.
pub(crate) const BASE_ACTOR_REFERENCE: f32 = 259.87415;
/// A length as a fraction of its reference, rounded once to `f32`.
const fn fraction(literal: f64, reference: f32) -> f32 {
    (literal / reference as f64) as f32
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

/// Hair contacts remove none of the tangential speed: spring-driven strands can then slide back to rest.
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
    /// Whether this garment can compress soft room surfaces.
    cloth: bool,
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
            cloth: false,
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
            cloth: true,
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
    cloth_world: Bounds,
    cloth_sink: f32,
    matrix: Option<Mat4>,
    active: bool,
}

impl Volume {
    fn bounds(&self, cloth: bool) -> &Bounds {
        if cloth { &self.cloth_world } else { &self.world }
    }

    fn set_world(&mut self, world: Bounds) {
        self.world = world;
        self.cloth_world = world;
        self.cloth_world[1][1] = (world[1][1] - self.cloth_sink).max(world[0][1]);
    }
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
mod tests {
    use openosaka_content::physics::{self, CapsuleDef};

    use super::volumes::{SLIDE, exit, slide};
    use super::world::push_reach_of;
    use super::*;
    use crate::animation::{PoseNodeId, PoseState};
    use crate::scene::{Asset, SceneAssets};

    impl ColliderWorld {
        /// A world of the given capsules and boxes, with the actor's reference length `reference`.
        pub(crate) fn synthetic(shapes: &[Shape], boxes: &[Bounds], reference: f32) -> Self {
            let mut previous = [NO_SHAPE; MAX_SHAPES];
            previous[..shapes.len()].copy_from_slice(shapes);
            let body: Vec<BodyShape> = shapes
                .iter()
                .map(|shape| BodyShape {
                    from: 0,
                    to: 0,
                    radius: shape.radius,
                    meets: Meets::HAIR.union(Meets::DRESS),
                    pins: true,
                })
                .collect();
            let lengths = Lengths::of(reference);
            Self {
                nodes: Vec::new(),
                positions: Vec::new(),
                reach: push_reach_of(&body, &lengths),
                reference,
                lengths,
                derivable: (1 << body.len()) - 1,
                body,
                previous,
                current: previous,
                volumes: boxes
                    .iter()
                    .map(|&world| Volume {
                        node: PoseNodeId::for_test(0),
                        local: world,
                        world,
                        cloth_world: world,
                        cloth_sink: 0.0,
                        matrix: None,
                        active: true,
                    })
                    .collect(),
                epoch: Some(0),
                stats: SecondaryStats::default(),
                skin: None,
            }
        }
    }

    const GROUP: Contact = Contact::of(&ClothProfile::skirt(), BASE_GARMENT_REFERENCE);
    /// The lengths of the base actor: the literals the tests were written with.
    const LENGTHS: Lengths = Lengths::of(BASE_ACTOR_REFERENCE);
    const SKIN: f32 = LENGTHS.skin;
    const BODY_SKIN_PUSH: f32 = LENGTHS.skin_push;

    /// A world of the given capsules and boxes, the shapes standing still.
    fn world(shapes: &[Shape], boxes: &[Bounds]) -> ColliderWorld {
        ColliderWorld::synthetic(shapes, boxes, BASE_ACTOR_REFERENCE)
    }

    fn project(world: &mut ColliderWorld, point: &mut Vec3, before: &mut Vec3, radius: f32) {
        let mut garment = Garment::new();
        garment.begin(world, GROUP, None, core::slice::from_ref(point), &[radius], &[true], &[]);
        garment.project(
            world,
            Points { points: core::slice::from_mut(point), previous: core::slice::from_mut(before), radius: &[radius] },
            1.0,
        );
    }

    const FLOOR: Bounds = [[-100.0, -10.0, -100.0], [100.0, 0.0, 100.0]];

    #[test]
    fn contacts_keep_point_indices_above_u16_range() {
        let shape = Shape { a: [0.0; 3], b: [0.0; 3], radius: 2.0 };
        for (shapes, boxes) in [(&[shape][..], &[][..]), (&[][..], &[FLOOR][..])] {
            let mut world = world(shapes, boxes);
            let mut points = vec![[0.0, -0.5, 0.0]; 65_537];
            let mut previous = points.clone();
            let mut loose = vec![false; points.len()];
            loose[65_536] = true;
            let radius = vec![0.0; points.len()];
            let mut garment = Garment::new();
            garment.begin(&world, Contact::hair(BASE_HAIR_REFERENCE), None, &points, &radius, &loose, &[]);
            garment.project(&mut world, Points { points: &mut points, previous: &mut previous, radius: &radius }, 1.0);
            assert_eq!(points[0], [0.0, -0.5, 0.0]);
            assert_ne!(points[65_536], [0.0, -0.5, 0.0]);
        }
    }

    #[test]
    fn a_surface_correction_cannot_jump_through_a_room_volume() {
        let world = world(&[], &[FLOOR]);
        assert!(!world.allows_surface_push([0.0, 1.0, 0.0], [0.0, -12.0, 0.0], 0.0, |_| false));
        assert!(world.allows_surface_push([0.0, 1.0, 0.0], [20.0, 0.0, 0.0], 0.0, |_| false));
        assert!(world.allows_surface_push([0.0, -0.1, 0.0], [0.0, 1.0, 0.0], 0.0, |_| false));
        assert!(world.allows_surface_push([0.0, 1.0, 0.0], [0.0, -12.0, 0.0], 0.0, |volume| volume == 0));
    }

    /// A point whose root is inside a room volume is not held out of it; one rooted outside is.
    #[test]
    fn a_point_rooted_inside_a_room_volume_is_not_held_out_of_it() {
        let stays = [false, true].map(|released| {
            let mut world = world(&[], &[FLOOR]);
            let (mut point, mut before) = ([0.0, -3.0, 0.0], [0.0, -3.0, 0.0]);
            let mut garment = Garment::new();
            garment.begin(&world, GROUP, None, core::slice::from_ref(&point), &[0.0], &[true], &[]);
            let root = if released { [0.0, -2.0, 0.0] } else { [0.0, 5.0, 0.0] };
            garment.release_rooted(&world, |_| (root, 0.0));
            assert_eq!(garment.is_released(0), released);
            garment.project(
                &mut world,
                Points {
                    points: core::slice::from_mut(&mut point),
                    previous: core::slice::from_mut(&mut before),
                    radius: &[0.0],
                },
                1.0,
            );
            point[1] == -3.0
        });
        assert_eq!(stays, [false, true], "the held point leaves the floor, the released one stays");
    }

    /// The lengths of the base actor and garments are the literals the collider world was tuned with: the
    /// fractions times the measured references give back the old numbers.
    #[test]
    fn the_references_of_the_base_content_reproduce_the_old_literals() {
        let near = |got: f32, old: f32| (got - old).abs() <= 1e-4 * old;
        let l = Lengths::of(BASE_ACTOR_REFERENCE);
        for (got, old) in [
            (l.skin, 0.1),
            (l.travel, 4.0),
            (l.intruded_slack, 0.01),
            (l.skin_deadband, 0.1),
            (l.skin_push, 12.0),
            (l.support_reach, 3.0),
            (l.fit_reach, 10.0),
            (l.contact_reach, 6.0),
            (l.carry, 6.0),
        ] {
            assert!(near(got, old), "{got} is not {old}");
        }
        assert!(near(Contact::of(&ClothProfile::skirt(), BASE_GARMENT_REFERENCE).settled, 1e-3));
        assert!(near(Contact::hair(BASE_HAIR_REFERENCE).settled, 1e-3));
    }

    #[test]
    fn the_push_reach_follows_the_largest_shape() {
        let big = Shape { a: [0.0; 3], b: [0.0, 10.0, 0.0], radius: 30.0 };
        assert!(
            world(&[big], &[]).push_reach() >= 30.0,
            "a body push carries a point as far as the largest shape reaches"
        );
        let small = Shape { radius: 2.0, ..big };
        assert!(world(&[small], &[]).push_reach() >= BODY_SKIN_PUSH, "and never less than the skin pushes");
    }

    #[test]
    fn a_point_in_the_floor_is_put_on_it_and_does_not_bounce() {
        let mut world = world(&[], &[FLOOR]);
        let mut before = [0.0, 1.0, 0.0];
        let mut point = [0.0, -0.5, 0.0];
        project(&mut world, &mut point, &mut before, 0.05);
        assert!((point[1] - (0.05 + SKIN)).abs() < 1e-6, "{point:?}");
        assert_eq!(point[1] - before[1], 0.0, "the speed into the floor is gone and none came back");
    }

    #[test]
    fn a_deep_point_leaves_by_the_top_not_the_bottom() {
        let mut world = world(&[], &[FLOOR]);
        let mut before = [0.0, -6.0, 0.0];
        let mut point = [0.0, -6.0, 0.0];
        project(&mut world, &mut point, &mut before, 0.0);
        assert!(point[1] > 0.0, "{point:?}");
    }

    #[test]
    fn a_point_resting_on_a_top_face_and_sliding_in_leaves_by_the_top_not_the_edge_it_slid_over() {
        // A mattress 100 wide, its top at 28, seen by a point of clearance 0.05 plus the skin: it rests 0.05 under the inflated top
        // and slid in 3 units from beyond the side face.
        let slab: Bounds = [[0.0, 0.0, -50.0], [100.0, 28.0, 50.0]];
        let radius = 0.05 + SKIN;
        let entered = [-radius - 0.05, 28.0 + radius - SKIN * 0.5, 0.0];
        let point = [3.0, 28.0 + radius - SKIN * 0.5, 0.0];
        let (axis, direction, distance) =
            exit(&slab, radius, point, entered, &LENGTHS).expect("inside the inflated slab");
        assert_eq!((axis, direction), (1, 1.0), "it leaves up, not back over the edge ({distance})");
        assert!(distance <= SKIN, "by the skin it is under the top: {distance}");
    }

    #[test]
    fn a_point_caught_at_the_lip_of_a_slab_is_lifted_onto_it_not_thrown_over_the_edge() {
        let slab: Bounds = [[0.0, 0.0, -50.0], [100.0, 28.0, 50.0]];
        // 0.7 under the inflated top and 0.3 inside the side face, from outside it: the side is nearer, the top is the support.
        let point = [0.0, 27.4, 0.0];
        let entered = [-0.2, 27.4, 0.0];
        let (axis, direction, _) = exit(&slab, 0.1, point, entered, &LENGTHS).expect("inside");
        assert_eq!((axis, direction), (1, 1.0));
        // Deeper than the reach under the top it leaves by the side it came in by.
        let point = [0.0, 20.0, 0.0];
        let entered = [-0.2, 20.0, 0.0];
        let (axis, direction, _) = exit(&slab, 0.1, point, entered, &LENGTHS).expect("inside");
        assert_eq!((axis, direction), (0, -1.0));
    }

    #[test]
    fn a_point_that_came_from_below_a_slab_leaves_downwards() {
        let slab: Bounds = [[-50.0, 30.0, -50.0], [50.0, 34.0, 50.0]];
        let mut world = world(&[], &[slab]);
        let mut before = [0.0, 29.0, 0.0];
        let mut point = [0.0, 30.5, 0.0];
        project(&mut world, &mut point, &mut before, 0.0);
        assert!(point[1] < 30.0, "a point under a table stays under it: {point:?}");
    }

    #[test]
    fn a_capsule_pushes_a_point_out_to_its_radius_and_works_a_deep_one_out_in_steps() {
        let shape = Shape { a: [0.0, 0.0, 0.0], b: [0.0, 10.0, 0.0], radius: 3.0 };
        let mut world = world(&[shape], &[]);
        let mut before = [2.9, 5.0, 0.0];
        let mut point = [2.5, 5.0, 0.0];
        project(&mut world, &mut point, &mut before, 0.0);
        assert!((point[0] - (3.0 + SKIN)).abs() < 1e-5 && point[1] == 5.0, "{point:?}");
        // Deeper than a free point travels in a substep: pushed out half the cap per round, not yanked across the shape and
        // not left inside it, where a shape that moved past the point would keep it.
        let mut before = [0.5, 5.0, 0.0];
        let mut point = [0.5, 5.0, 0.0];
        project(&mut world, &mut point, &mut before, 0.0);
        let step = 0.5 * GROUP.max_push;
        assert!((point[0] - (0.5 + ROUNDS as f32 * step)).abs() < 1e-4 && point[1] == 5.0, "{point:?}");
    }

    #[test]
    fn a_point_the_body_drags_in_is_pushed_out_deeper_than_one_it_left_inside() {
        let shape = Shape { a: [0.0, 0.0, 0.0], b: [0.0, 10.0, 0.0], radius: 3.0 };
        let mut world = world(&[shape], &[]);
        // From `entered` to `now` in one substep, the body let push `drive` deeper than its cap: where the point ends up.
        let mut moved = |entered: f32, now: f32, drive: f32| {
            let (mut before, mut point) = ([entered, 5.0, 0.0], [now, 5.0, 0.0]);
            let mut garment = Garment::new();
            garment.begin(&world, GROUP, None, core::slice::from_ref(&point), &[0.0], &[true], &[]);
            garment.drag(drive);
            garment.project(
                &mut world,
                Points {
                    points: core::slice::from_mut(&mut point),
                    previous: core::slice::from_mut(&mut before),
                    radius: &[0.0],
                },
                1.0,
            );
            point[0]
        };
        // Dragged 3 units in (deeper than the cap of 1.5): pushed out by half the cap per round without the allowance, by more
        // with it.
        assert!(moved(3.5, 0.5, 2.0) > moved(3.5, 0.5, 0.0));
        // The same depth, but already there at the start of the substep: the allowance does not apply.
        assert_eq!(moved(0.5, 0.5, 2.0), moved(0.5, 0.5, 0.0));
    }

    #[test]
    fn the_dress_meets_no_arm_and_the_hair_keeps_the_upper_arms() {
        let osaka = physics::base("OSAKA").expect("the base describes OSAKA");
        let arms: Vec<&CapsuleDef> = osaka.capsules.iter().filter(|capsule| capsule.ignore_skin).collect();
        let meets = |capsule: &CapsuleDef, tag| capsule.meets.is_some_and(|meets| meets.has(tag));
        assert_eq!(arms.len(), 8, "two arms of four capsules");
        assert!(arms.iter().all(|capsule| !meets(capsule, Meets::DRESS)), "no arm capsule meets the dress");
        assert_eq!(
            arms.iter().filter(|capsule| meets(capsule, Meets::HAIR)).count(),
            4,
            "the hair keeps the shoulders and upper arms"
        );
        assert!(
            osaka.capsules.iter().filter(|capsule| !capsule.ignore_skin).any(|capsule| meets(capsule, Meets::DRESS)),
            "the torso and the legs still do"
        );
    }

    /// A scene of one model named like the actor (the pose needs `osakaRoot` and `osaka2002`) with the bones `a` and `b`, whose
    /// own physics asks for the capsule `a`-`b` and for one to a bone it does not have; `layer` says whose file it is.
    fn an_actor_with_a_missing_bone(layer: openosaka_content::Origin<String>) -> SceneAssets {
        let capsule = |from: &str, to: &str| CapsuleDef {
            from: from.into(),
            to: to.into(),
            radius: Some(2.0),
            meets: Some(Meets::DRESS),
            ignore_skin: false,
        };
        an_actor_with(layer, vec![capsule("a", "b"), capsule("b", "gone")])
    }

    /// The scene of [`an_actor_with_a_missing_bone`] with the given capsules.
    fn an_actor_with(layer: openosaka_content::Origin<String>, capsules: Vec<CapsuleDef>) -> SceneAssets {
        let transform = |name: &str| openosaka_content::TransformNode {
            name: name.into(),
            attribute: 4,
            scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            bind_tail: None,
        };
        let model = openosaka_content::ModelAsset {
            name: "OSAKA".into(),
            nodes: Vec::new(),
            transforms: ["osakaRoot", "osaka2002", "a", "b"].map(transform).into(),
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: Vec::new(),
            textures: Vec::new(),
            physics: Some(physics::PhysicsDef { capsules, ..physics::PhysicsDef::default() }),
            lights: Vec::new(),
        };
        SceneAssets {
            assets: vec![Asset {
                name: "OSAKA".into(),
                layer,
                model,
                resources: Vec::new(),
                material_bones: Vec::new(),
                material_resources: Vec::new(),
                geometry_bounds: Vec::new(),
            }],
            textures: Vec::new(),
            texture_file_indices: Default::default(),
            texture_name_indices: Default::default(),
            decorations: Vec::new(),
            source_asset_count: 1,
            worn_start: 1,
            speeches: false,
            actor_asset: Some(0),
            effects: Vec::new(),
        }
    }

    #[test]
    fn a_descriptor_with_more_capsules_than_the_world_holds_does_not_panic() {
        let root = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let capsules = || {
            vec![
                CapsuleDef {
                    from: "a".into(),
                    to: "b".into(),
                    radius: Some(2.0),
                    meets: Some(Meets::DRESS),
                    ignore_skin: false
                };
                40
            ]
        };
        let assets = an_actor_with(openosaka_content::Origin::Mod("somemod".into()), capsules());
        let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
        let Ok((mut world, skipped)) = ColliderWorld::new(&assets, &pose, &[], 0) else {
            panic!("a mod's extra capsules do not fail the world")
        };
        assert_eq!(world.body.len(), MAX_CAPSULES, "the capsules that fit stand");
        assert_eq!(skipped.len(), 40 - MAX_CAPSULES);
        assert!(skipped.iter().all(|skip| skip.reason.contains("too many capsules")), "{skipped:?}");
        // Every step that indexes the fixed arrays by capsule works.
        world.begin_tick(&pose, 1, &mut Vec::new()).expect("tick");
        assert!(world.still(0.1));
        let penetration = world.penetration(&Garment::new(), Meets::DRESS, &[[0.0; 3]], &[0.0], &[true], &[]);
        assert_eq!(penetration.points, 1);
        assert_eq!(MAX_CAPSULES + HELPER_COUNT, MAX_SHAPES, "the dress's helpers fit beside them");
        assert_eq!(
            MAX_CAPSULES,
            openosaka_content::physics::MAX_CAPSULES,
            "the descriptor parser bounds the same number"
        );
        // On a base model the descriptor must fit: an error.
        let assets = an_actor_with(openosaka_content::Origin::Base, capsules());
        let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
        let Err(error) = ColliderWorld::new(&assets, &pose, &[], 0) else { panic!("a base model must fit") };
        assert!(error.to_string().contains("too many capsules"), "{error:?}");
    }

    #[test]
    fn a_mod_model_with_a_missing_bone_skips_only_that_capsule_and_warns() {
        let root = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let assets = an_actor_with_a_missing_bone(openosaka_content::Origin::Mod("base".into()));
        let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
        let Ok((world, skipped)) = ColliderWorld::new(&assets, &pose, &[], 0) else {
            panic!("a mod's missing bone does not fail the world")
        };
        assert_eq!(world.body.len(), 1, "the capsule whose bones exist stands");
        let lines: Vec<String> = skipped.iter().map(ToString::to_string).collect();
        assert_eq!(lines, ["warning: base/OSAKA: collider capsule b->gone skipped: bone gone is missing"]);
        // The same input in the base game is a hard error: the embedded descriptor must resolve.
        let assets = an_actor_with_a_missing_bone(openosaka_content::Origin::Base);
        let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
        let Err(error) = ColliderWorld::new(&assets, &pose, &[], 0) else {
            panic!("a base model's missing bone is an error")
        };
        assert!(error.to_string().contains("gone"), "{error:?}");
    }

    /// A capsule with no radius whose skin cannot give one (no vertices; here no bind pose either) is skipped on a mod model, with
    /// a reason (see `docs/modding/Secondary-Physics.md`), and keeps the world; the capsules that carry their own radius stand. A base model errors.
    #[test]
    fn a_capsule_whose_radius_cannot_be_derived_is_skipped_on_a_mod_model_and_an_error_on_a_base_one() {
        let root = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let capsule = |from: &str, to: &str, radius| CapsuleDef {
            from: from.into(),
            to: to.into(),
            radius,
            meets: Some(Meets::DRESS),
            ignore_skin: false,
        };
        let capsules = || vec![capsule("a", "b", None), capsule("b", "a", Some(2.0))];
        let assets = an_actor_with(openosaka_content::Origin::Mod("somemod".into()), capsules());
        let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
        let Ok((world, skipped)) = ColliderWorld::new(&assets, &pose, &[], 0) else {
            panic!("a mod capsule with no derivable radius does not fail the world")
        };
        assert_eq!(world.body.len(), 1, "the capsule with its own radius stands");
        assert_eq!(world.body[0].radius, 2.0);
        let lines: Vec<String> = skipped.iter().map(ToString::to_string).collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with("warning: somemod/OSAKA: collider capsule a->b skipped: ")
                && lines[0].contains("cannot be derived"),
            "{lines:?}"
        );
        let assets = an_actor_with(openosaka_content::Origin::Base, capsules());
        let pose = PoseState::from_scene_assets(&assets, root, [1.0; 3]).expect("pose");
        let Err(error) = ColliderWorld::new(&assets, &pose, &[], 0) else { panic!("a base model must derive") };
        assert!(["capsule a->b", "cannot be derived"].iter().all(|part| error.to_string().contains(part)), "{error:?}");
    }

    #[test]
    fn a_resting_point_in_the_skin_band_is_held_at_the_skin() {
        let mut world = world(&[], &[FLOOR]);
        let (mut before, mut point) = ([0.0, 0.5, 0.0], [0.0, 0.1, 0.0]);
        project(&mut world, &mut point, &mut before, 0.05);
        assert!((point[1] - (0.05 + SKIN)).abs() < 1e-6, "{point:?}");
        // Again: it is already there, nothing moves and nothing is counted.
        let pushed = world.stats().pushed;
        let held = point;
        project(&mut world, &mut point, &mut before, 0.05);
        assert_eq!((point, world.stats().pushed), (held, pushed));
    }

    #[test]
    fn the_room_wins_over_a_body_that_sank_into_it() {
        // A shin lying half in the floor: its push would drive the point down into the floor, so it is dropped.
        let shape = Shape { a: [-10.0, -0.5, 0.0], b: [10.0, -0.5, 0.0], radius: 1.0 };
        let mut world = world(&[shape], &[FLOOR]);
        let mut before = [0.0, -1.0, 0.0];
        let mut point = [0.0, -1.0, 0.0];
        project(&mut world, &mut point, &mut before, 0.05);
        assert!((point[1] - (0.05 + SKIN)).abs() < 1e-5, "the point is on the floor: {point:?}");
        assert_eq!(world.stats().dropped, 1, "the body contact was dropped");
    }

    #[test]
    fn a_kinematic_point_is_never_touched() {
        let mut world = world(&[], &[FLOOR]);
        let mut point = [0.0, -3.0, 0.0];
        let mut before = point;
        let mut garment = Garment::new();
        garment.begin(&world, GROUP, None, core::slice::from_ref(&point), &[0.0], &[false], &[]);
        garment.project(
            &mut world,
            Points {
                points: core::slice::from_mut(&mut point),
                previous: core::slice::from_mut(&mut before),
                radius: &[0.0],
            },
            1.0,
        );
        assert_eq!(point, [0.0, -3.0, 0.0]);
    }

    /// The pairs `Garment::begin` finds are in point order, so the projection of the first points of the set (the hair projects its
    /// guides after its guides and segment middles, with the candidates of the latter) is the projection of those points alone.
    #[test]
    fn a_projection_of_the_first_points_equals_one_prepared_for_them_alone() {
        let shape = Shape { a: [0.0, 5.0, 0.0], b: [0.0, 15.0, 0.0], radius: 3.0 };
        let start =
            [[2.0, 8.0, 0.0], [0.0, -0.5, 4.0], [20.0, 5.0, 0.0], [2.5, 12.0, 0.0], [-1.0, 1.0, 0.0], [0.0, 10.0, 1.0]];
        let moved = start.map(|p| [p[0] * 0.9, p[1] - 0.2, p[2]]);
        let radius = [0.05; 6];
        let run = |begun: usize| {
            let mut world = world(&[shape], &[FLOOR]);
            let (mut points, mut previous) = (moved, start);
            let mut garment = Garment::new();
            garment.begin(&world, GROUP, None, &start[..begun], &radius[..begun], &[true; 6][..begun], &[]);
            garment.project(
                &mut world,
                Points { points: &mut points[..3], previous: &mut previous[..3], radius: &radius[..3] },
                1.0,
            );
            (points, previous, world.stats().pushed)
        };
        let (whole, alone) = (run(6), run(3));
        let bits = |points: &[Vec3]| points.iter().flatten().map(|value| value.to_bits()).collect::<Vec<_>>();
        assert_ne!(bits(&whole.0[..3]), bits(&moved[..3]), "the projection moved something");
        assert_eq!(bits(&whole.0), bits(&alone.0), "the points, and those past the prefix are left alone");
        assert_eq!(bits(&whole.1), bits(&alone.1), "their velocities");
        assert_eq!(whole.2, alone.2, "what it counted");
    }

    fn measure(world: &ColliderWorld, point: &Vec3) -> Penetration {
        world.penetration(&Garment::new(), GROUP.meets, core::slice::from_ref(point), &[0.05], &[true], &[])
    }

    #[test]
    fn penetration_counts_what_the_projection_leaves_out() {
        let mut world = world(&[], &[FLOOR]);
        let mut before = [0.0, 1.0, 0.0];
        let mut point = [0.0, -0.5, 0.0];
        let found = measure(&world, &point);
        assert!(found.environment > 0.5 && found.points == 1, "{found:?}");
        project(&mut world, &mut point, &mut before, 0.05);
        assert_eq!(measure(&world, &point), Penetration::default());
    }

    #[test]
    fn the_dress_can_compress_a_mattress_but_hair_and_the_floor_stay_solid() {
        let mattress = [[-20.0, 0.0, -20.0], [20.0, 10.0, 20.0]];
        let mut world = world(&[], &[FLOOR, mattress]);
        world.volumes[1].cloth_sink = 4.0;
        world.volumes[1].set_world(mattress);
        for (contact, x, surface) in [(GROUP, 0.0, 6.0), (Contact::hair(1.0), 0.0, 10.0), (GROUP, 40.0, 0.0)] {
            let mut previous = [[x, surface + 1.0, 0.0]];
            let mut points = [[x, surface - 0.5, 0.0]];
            let radius = [0.05];
            let mut garment = Garment::new();
            garment.begin(&world, contact, None, &previous, &radius, &[true], &[]);
            garment.project(&mut world, Points { points: &mut points, previous: &mut previous, radius: &radius }, 1.0);
            assert!(points[0][1] > surface && points[0][1] < surface + 0.2, "{contact:?}: {points:?}");
            assert_eq!(world.penetration(&garment, contact.meets, &points, &radius, &[true], &[]).environment, 0.0);
        }
    }

    #[test]
    fn a_point_resting_in_a_surface_slides_along_it_by_a_share_of_the_push() {
        let volume = &FLOOR;
        // Inside the skin (0.03 under the inflated top at 0.05), a push along the floor that dips a little: the dip is
        // dropped, the rest goes by `SLIDE`.
        let slid = slide(volume, 0.05, [0.0, 0.02, 0.0], [1.0, -0.02, 0.0], &LENGTHS);
        assert!((slid[0] - SLIDE).abs() < 1e-6 && slid[1] == 0.0 && slid[2] == 0.0, "{slid:?}");
        // A push out of the surface goes through whole.
        assert_eq!(slide(volume, 0.05, [0.0, 0.02, 0.0], [0.5, 1.0, 0.0], &LENGTHS), [0.5, 1.0, 0.0]);
        // Deeper than a skin the point is held.
        assert_eq!(slide(volume, 0.05, [0.0, -5.0, 0.0], [1.0, 0.0, 0.0], &LENGTHS), [0.0; 3]);
        // From outside, down onto the surface: down to it, and along it for the rest.
        let landed = slide(volume, 0.05, [0.0, 0.5, 0.0], [1.0, -1.0, 0.0], &LENGTHS);
        assert!((landed[0] - 1.0).abs() < 1e-5 && (landed[1] + 0.45).abs() < 1e-5, "{landed:?}");
        // A push that stays out of the box is not touched.
        assert_eq!(slide(volume, 0.05, [0.0, 0.5, 0.0], [1.0, 0.1, 0.0], &LENGTHS), [1.0, 0.1, 0.0]);
    }

    #[test]
    fn a_far_point_is_tethered_to_a_shell_around_the_body_and_a_near_one_is_left() {
        let shape = Shape { a: [0.0, 5.0, 0.0], b: [0.0, 5.0, 0.0], radius: 1.0 };
        let world = world(&[shape], &[FLOOR]);
        assert_eq!(
            world.silhouette_shell([5.0, 5.0, 0.0], 0.05, &world.silhouettes(&[]), 10.0),
            None,
            "within reach of the surface"
        );
        let shell =
            world.silhouette_shell([30.0, 5.0, 0.0], 0.05, &world.silhouettes(&[]), 10.0).expect("far from the body");
        assert!((shell[0] - 11.05).abs() < 1e-4 && shell[1] == 5.0, "{shell:?}");
        // A shell point that falls into the floor is lifted out of it, by the top.
        let low = Shape { a: [0.0, 0.5, 0.0], b: [0.0, 0.5, 0.0], radius: 1.0 };
        let world = self::world(&[low], &[FLOOR]);
        let shell = world.silhouette_shell([0.0, 20.0, 40.0], 0.05, &world.silhouettes(&[]), 10.0).expect("far");
        assert!(shell[1] > 0.0, "above the floor: {shell:?}");
        // Under the floor a point is brought to its underside, where it already was; from above, to the top.
        assert_eq!(world.feasible([0.0, -5.0, 0.0], [0.0, -20.0, 0.0], 0.05), [0.0, -10.15, 0.0]);
        assert_eq!(world.feasible([0.0, -5.0, 0.0], [0.0, 3.0, 0.0], 0.05), [0.0, 0.05 + SKIN, 0.0]);
    }

    /// Two capsules side by side, with two pins in the waist and a loose point just inside each capsule.
    fn pins_in_the_waist() -> (ColliderWorld, [Vec3; 4], [bool; 4]) {
        let waist = Shape { a: [0.0, 0.0, 0.0], b: [0.0, 10.0, 0.0], radius: 5.0 };
        let leg = Shape { a: [20.0, 0.0, 0.0], b: [20.0, 10.0, 0.0], radius: 5.0 };
        let points = [[2.0, 5.0, 0.0], [3.0, 8.0, 0.0], [-4.5, 5.0, 0.0], [24.5, 5.0, 0.0]];
        (world(&[waist, leg], &[]), points, [false, false, true, true])
    }

    #[test]
    fn a_capsule_that_holds_a_pinned_point_is_not_a_collider_of_that_garment() {
        let (mut world, points, loose) = pins_in_the_waist();
        let mut garment = Garment::new();
        assert_eq!(garment.pinned(), None, "nothing is known before the garment's first update");
        garment.begin(&world, GROUP, None, &points, &[0.05; 4], &loose, &[]);
        assert_eq!(garment.pinned(), Some(0b01), "the waist holds the pins, the leg none");
        // The loose point in the waist is left where it is, the one in the leg is pushed out of it.
        let (mut moved, mut before) = (points, points);
        garment.project(&mut world, Points { points: &mut moved, previous: &mut before, radius: &[0.05; 4] }, 1.0);
        assert_eq!(moved[2], points[2], "the waist is not a collider of this garment");
        assert!(moved[3][0] > points[3][0] + 0.3, "the leg still is: {:?}", moved[3]);
        let found = world.penetration(&garment, GROUP.meets, &moved, &[0.05; 4], &loose, &[]);
        assert!(found.body < 0.1, "the measure leaves the excluded capsule out too: {found:?}");
        // Where the pins are found is fixed by the first update: later pins elsewhere change nothing.
        let elsewhere = [[20.0, 5.0, 0.0], [20.0, 8.0, 0.0], points[2], points[3]];
        garment.begin(&world, GROUP, None, &elsewhere, &[0.05; 4], &loose, &[]);
        assert_eq!(garment.pinned(), Some(0b01));
    }

    #[test]
    fn the_hair_and_a_garment_of_another_slot_keep_every_capsule_their_tags_name() {
        let (mut world, points, loose) = pins_in_the_waist();
        let mut dress = Garment::new();
        dress.begin(&world, GROUP, None, &points, &[0.05; 4], &loose, &[]);
        // The hair's roots are carried by the head, so what they sit in is not derived: no exclusion at all.
        let mut hair = Garment::new();
        hair.begin(&world, Contact::hair(BASE_HAIR_REFERENCE), None, &points, &[0.05; 4], &loose, &[]);
        assert_eq!(hair.pinned(), None);
        let (mut moved, mut before) = (points, points);
        hair.project(&mut world, Points { points: &mut moved, previous: &mut before, radius: &[0.05; 4] }, 1.0);
        assert!(moved[2][0] != points[2][0], "the hair is still pushed out of the waist: {:?}", moved[2]);
        // A second dress with its pins in the leg meets the waist.
        let free = [[20.0, 5.0, 0.0], [20.0, 8.0, 0.0], points[2], points[3]];
        let mut second = Garment::new();
        second.begin(&world, GROUP, None, &free, &[0.05; 4], &loose, &[]);
        assert_eq!(second.pinned(), Some(0b10), "its pins are in the leg");
        assert_eq!(dress.pinned(), Some(0b01), "the first garment's set is its own");
    }

    #[test]
    fn a_capsule_with_an_explicit_meets_stays_a_collider_where_the_pins_are() {
        let (mut world, points, loose) = pins_in_the_waist();
        // The waist's descriptor gave `meets`, the leg's did not: only the leg derives the exclusion.
        world.derivable = 0b10;
        let mut garment = Garment::new();
        garment.begin(&world, GROUP, None, &points, &[0.05; 4], &loose, &[]);
        assert_eq!(garment.pinned(), Some(0b01), "the pins are still found in the waist");
        let (mut moved, mut before) = (points, points);
        garment.project(&mut world, Points { points: &mut moved, previous: &mut before, radius: &[0.05; 4] }, 1.0);
        assert!(moved[2][0] < points[2][0] - 0.3, "the waist pushes the loose point out: {:?}", moved[2]);
    }
}
