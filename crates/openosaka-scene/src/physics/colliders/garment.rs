//! One garment against the collider world: what its stages can touch, found once per update ([`Garment::begin`]), and the
//! projection of its loose points out of it ([`Garment::project`]).
//!
//! The garment owns this state, not the world: the candidate pairs, the contact settings of its [`Contact`], the pins it has found
//! and its hold on the skin of the body mesh are the garment's, so garments of one size never share them and the world
//! ([`ColliderWorld`]: the body shapes, the room volumes, the skin it is held outside of, the epoch refresh) knows nothing of how
//! many garments there are. The world is only read by `begin` and counted into by `project`.
use openosaka_content::physics::SkinHold;
use openosaka_core::math::{self, Vec3};

use super::shapes::{Capsule, held_by_pins};
use super::volumes::{bounds_of, contains, exit, slide, within};
use super::{
    Bounds, ColliderWorld, Contact, MAX_SHAPES, MAX_VOLUMES, NO_SHAPE, PAIRS_HINT, Points, ROUNDS, Shape, settle, slots,
};
use crate::physics::body_skin::GarmentSkin;

/// What a garment's coming stages can touch, found once by [`Garment::begin`]: the shapes (at the start and the end of the
/// update) and the pairs of a shape and a point within reach of it, and the room volumes near the garment with the points within
/// reach of each. The stages then test only those pairs. Scratch of the garment: the first update allocates it, the next ones do
/// not.
pub(crate) struct Garment {
    count: usize,
    from: [Shape; MAX_SHAPES],
    to: [Shape; MAX_SHAPES],
    at_alpha: Option<f32>,
    capsules: [Capsule; MAX_SHAPES],
    /// Per shape: where a point can touch it during the update.
    window: [Bounds; MAX_SHAPES],
    /// `(shape, point)`, in point order.
    shapes: Vec<(u8, u16)>,
    live: [usize; MAX_VOLUMES],
    lives: usize,
    /// `(slot in live, point)`.
    volumes: Vec<(u8, u16)>,
    /// Per point: the bits of the `live` slots whose volume is near it (a push is cut only by those).
    near: Vec<u64>,
    /// Cloth compresses soft room surfaces; hair uses their full bounds.
    cloth: bool,
    /// Deepest a body shape may push a point of this garment in one substep.
    max_push: f32,
    /// How much deeper the body may push a point it drags along, see [`Garment::drag`].
    drive: f32,
    /// Static friction of this garment's contacts ([`Contact`]).
    stick: f32,
    friction: f32,
    /// The hold outside the skin of the body mesh, if this garment has one, and the lists of its points against that skin.
    skin: Option<SkinHold>,
    lists: GarmentSkin,
    /// Per point: how much of the soft push out of the body it takes (1 where the list is short), see [`SkinHold::tightness`].
    /// A faded point is still held out to the gap its authored pose leaves ([`Self::fit_skin_padding`]).
    share: Vec<f32>,
    /// Bit `slot` set: the body capsule `slot` holds a pinned point of this garment (the capsule inflated by its radius, at the
    /// garment's first update). Found by the first `begin` of a garment that has the pins ([`Contact::pins`]) and kept: `None`
    /// until then. The capsules among them that derive it (`BodyShape::pins`) are not this garment's colliders.
    pinned: Option<u32>,
    /// A round that moved a point by this much or less has settled it ([`Contact::settled`]).
    settled: f32,
    /// The points as the substep started, for the room pass of [`Garment::project`].
    entered: Vec<Vec3>,
    /// Per point: the bits of the `live` slots whose volume does not hold it out ([`Garment::release_rooted`]).
    released: Vec<u64>,
}

impl Garment {
    /// A garment that has met no world yet.
    pub(crate) fn new() -> Self {
        Self {
            count: 0,
            from: [NO_SHAPE; MAX_SHAPES],
            to: [NO_SHAPE; MAX_SHAPES],
            at_alpha: None,
            capsules: [Capsule::of(&NO_SHAPE); MAX_SHAPES],
            window: [[[0.0; 3]; 2]; MAX_SHAPES],
            shapes: Vec::new(),
            live: [0; MAX_VOLUMES],
            lives: 0,
            volumes: Vec::new(),
            near: Vec::new(),
            cloth: false,
            max_push: f32::MAX,
            drive: 0.0,
            stick: 0.0,
            friction: 0.0,
            skin: None,
            lists: GarmentSkin::default(),
            share: Vec::new(),
            pinned: None,
            settled: 0.0,
            entered: Vec::new(),
            released: Vec::new(),
        }
    }

    /// The capacity of a dress (a dress touches a few hundred pairs per update), reserved by the first `begin`.
    fn reserve(&mut self) {
        self.shapes.reserve(PAIRS_HINT);
        self.volumes.reserve(PAIRS_HINT);
        self.near.reserve(PAIRS_HINT);
        self.share.reserve(PAIRS_HINT);
        self.entered.reserve(PAIRS_HINT);
    }

    /// The body capsules that hold a pinned point of this garment, `None` before its first update (see the field `pinned`).
    pub(crate) fn pinned(&self) -> Option<u32> {
        self.pinned
    }

    pub(super) fn compresses_room(&self) -> bool {
        self.cloth
    }

    /// The pairs of a shape and a point, and the room volumes, that the last [`begin`](Self::begin) found.
    pub(crate) fn last_counts(&self) -> (u32, u32) {
        let count = |len: usize| u32::try_from(len).unwrap_or(u32::MAX);
        (count(self.shapes.len()), count(self.lives))
    }

    /// How much deeper than the push cap the body may push a point it drags along, in the stages of this garment after the last
    /// [`begin`](Self::begin) (units; zero by default): a point the body carries with it travels that much more than a free one in
    /// a substep, so it is let be pushed that much deeper. A point already deep at the start of the substep is not.
    pub(crate) fn drag(&mut self, drive: f32) {
        self.drive = drive;
    }

    /// Lets the points rooted inside a room volume pass through it. `root` gives, for a point, where its root is and the
    /// clearance the point keeps from volumes. The head of a hair that lies on the bed or kneels at the floor rests in the
    /// pillow or within the strand's half-width of the floor: a strand rooted there cannot be held out of the volume (its
    /// root would have to leave first), and squeezing it between the root and the surface only makes it shake. The strand
    /// lies on the surface as well as it can, and may cross it. Call after [`begin`](Self::begin).
    pub(crate) fn release_rooted(&mut self, world: &ColliderWorld, root: impl Fn(usize) -> (Vec3, f32)) {
        let (volumes, live) = (&world.volumes, &self.live);
        let (near, released) = (&mut self.near, &mut self.released);
        released.clear();
        released.resize(near.len(), 0);
        self.volumes.retain(|&(slot, point)| {
            let (at, clearance) = root(usize::from(point));
            let rooted = contains(&volumes[live[usize::from(slot)]].world, clearance, at);
            if rooted {
                near[usize::from(point)] &= !(1 << slot);
                released[usize::from(point)] |= 1 << slot;
            }
            !rooted
        });
    }

    /// Whether a room volume (an index of the world's volumes) is not holding `point` out.
    pub(crate) fn releases(&self, point: usize, volume: usize) -> bool {
        released_by(&self.released, &self.live, point, volume)
    }

    /// Whether any room volume is not holding `point` out.
    pub(crate) fn is_released(&self, point: usize) -> bool {
        self.released.get(point).is_some_and(|&bits| bits != 0)
    }

    /// Start of the stages of the garment in this update: finds what they can touch in `world`. `helpers` are the garment's own
    /// shapes at the start and the end of the update (the dress's thigh and hip colliders); `points` are where the loose points
    /// are now; `share` is per point how much of the push out of the body's skin it takes (1 where the list is short, and for
    /// all of the hair: see `skin_shares` for the dress). Costs one pass over the points per shape and volume near them; the
    /// stages then test only the pairs found.
    #[expect(
        clippy::too_many_arguments,
        reason = "the world joins the six facts the garment's candidates are found from"
    )]
    pub(crate) fn begin(
        &mut self,
        world: &ColliderWorld,
        contact: Contact,
        helpers: Option<(&[Shape], &[Shape])>,
        points: &[Vec3],
        radius: &[f32],
        loose: &[bool],
        share: &[f32],
    ) {
        if self.shapes.capacity() == 0 {
            self.reserve();
        }
        let (push_reach, lengths) = (world.push_reach(), world.lengths);
        self.shapes.clear();
        self.volumes.clear();
        self.near.clear();
        self.near.resize(points.len(), 0);
        self.released.clear();
        (self.max_push, self.stick, self.friction) = (contact.max_push, contact.stick, contact.friction);
        self.settled = contact.settled;
        self.cloth = contact.cloth;
        self.drive = 0.0;
        self.count = 0;
        self.at_alpha = None;
        self.lives = 0;
        self.share.clear();
        self.share.extend_from_slice(share);
        self.skin = contact.skin;
        if contact.pins && self.pinned.is_none() {
            self.pinned = Some(held_by_pins(&world.current[..world.body.len()], points, loose));
        }
        let excluded = self.pinned.map_or(0, |held| held & world.derivable);
        if let (Some(_), Some(skin)) = (contact.skin, world.skin.as_ref()) {
            skin.prepare(&mut self.lists, points, loose);
        }
        let reach = (0..points.len()).filter(|&i| loose[i]).fold(0.0_f32, |reach, i| reach.max(radius[i]));
        let own = world
            .body
            .iter()
            .enumerate()
            .filter(|&(slot, shape)| shape.counts(contact.meets) && excluded >> slot & 1 == 0)
            .map(|(slot, _)| (world.previous[slot], world.current[slot]));
        let theirs = helpers.into_iter().flat_map(|(from, to)| from.iter().copied().zip(to.iter().copied()));
        for (from, to) in own.chain(theirs) {
            if self.count == MAX_SHAPES {
                break;
            }
            let slot = self.count;
            self.from[slot] = from;
            self.to[slot] = to;
            self.count += 1;
            let (a, b) = (from.bounds(reach + lengths.travel), to.bounds(reach + lengths.travel));
            self.window[slot] = [
                core::array::from_fn(|axis| a[0][axis].min(b[0][axis])),
                core::array::from_fn(|axis| a[1][axis].max(b[1][axis])),
            ];
        }
        // The box of the loose points: a shape or volume whose window misses it can pass no point, so its per-point tests
        // are skipped (a NaN bound misses it, as it fails `within` for every point).
        let area = bounds_of((0..points.len()).filter(|&i| loose[i]).map(|i| points[i]));
        let overlaps =
            |window: &Bounds| (0..3).all(|axis| window[0][axis] <= area[1][axis] && window[1][axis] >= area[0][axis]);
        // The box test is cheap and loose (a thigh's box is mostly air): what passes it must also be near the shape at the
        // start, the middle or the end of the update.
        let mut boxed = 0_u64;
        let mut swept = [[Capsule::of(&NO_SHAPE); 3]; MAX_SHAPES];
        for (slot, capsules) in swept.iter_mut().enumerate().take(self.count) {
            if overlaps(&self.window[slot]) {
                boxed |= 1 << slot;
                *capsules =
                    [0.0, 0.5, 1.0].map(|alpha| Capsule::of(&Shape::at(&self.from[slot], &self.to[slot], alpha)));
            }
        }
        // The pairs are pushed point by point, in ascending point order: `project` relies on it to take the pairs of the first
        // points of the set as the front of the list.
        if boxed != 0 {
            for i in (0..points.len()).filter(|&i| loose[i]) {
                for slot in slots(boxed).filter(|&slot| within(&self.window[slot], points[i])) {
                    let near = swept[slot].iter().any(|capsule| {
                        let away = math::sub(points[i], capsule.nearest(points[i]));
                        let limit = capsule.radius + radius[i] + lengths.travel;
                        math::dot(away, away) <= limit * limit
                    });
                    if near {
                        self.shapes.push((slot as u8, i as u16));
                    }
                }
            }
        }
        for (index, volume) in world.volumes.iter().enumerate().filter(|(_, volume)| volume.active) {
            if self.lives == MAX_VOLUMES {
                break;
            }
            let margin = reach + lengths.travel.max(push_reach);
            let [lo, hi] = volume.bounds(self.cloth);
            let window: Bounds = [lo.map(|v| v - margin), hi.map(|v| v + margin)];
            let slot = self.lives;
            self.live[slot] = index;
            self.lives += 1;
            if !overlaps(&window) {
                continue;
            }
            for i in (0..points.len()).filter(|&i| loose[i] && within(&window, points[i])) {
                self.volumes.push((slot as u8, i as u16));
                self.near[i] |= 1 << slot;
            }
        }
    }

    /// The solid skin contact may keep some of the authored clearance, even where the soft hold is faded near the
    /// seam. Do not push a point farther out along the normal than its pose would have carried it.
    pub(crate) fn fit_skin_padding(&mut self, rigid: &[Vec3], radii: &[f32]) {
        if let Some(skin) = self.skin {
            self.lists.fit_padding(rigid, radii, &self.share, skin.offset.max(0.0));
        }
    }

    /// Holds the loose points out of `world` at `alpha` of the way through the update (the body moves during it), for the
    /// candidates of the last [`begin`](Self::begin). `points` are the points that call was given or the first ones of them (the
    /// hair projects its guides after the guides and the segment middles it found the candidates of): the pairs are found in point
    /// order, so those of the first points are the front of the list. Contacts are counted into the world's
    /// [`SecondaryStats`](super::SecondaryStats).
    pub(crate) fn project(&mut self, world: &mut ColliderWorld, set: Points<'_>, alpha: f32) {
        self.project_with(world, set, alpha, None::<fn(usize, f32, Vec3) -> _>, None::<fn(usize, f32, Vec3) -> _>);
    }

    /// Projects with a directional body clearance and an optional surface after the capsules, before the room.
    /// Returns whether a contact moved any point, so repeated passes can stop once the projections settle.
    pub(crate) fn project_with(
        &mut self,
        world: &mut ColliderWorld,
        set: Points<'_>,
        alpha: f32,
        clearance: Option<impl Fn(usize, f32, Vec3) -> f32>,
        mut surface: Option<impl FnMut(usize, f32, Vec3) -> Option<(Vec3, f32)>>,
    ) -> bool {
        let Points { points, previous, radius, .. } = set;
        let lengths = world.lengths;
        let shapes = &self.shapes[..self.shapes.partition_point(|&(_, point)| usize::from(point) < points.len())];
        if shapes.is_empty() && self.volumes.is_empty() && self.skin.is_none() && surface.is_none() {
            return false;
        }
        if !shapes.is_empty() && self.at_alpha != Some(alpha) {
            for (slot, capsule) in self.capsules.iter_mut().enumerate().take(self.count) {
                *capsule = Capsule::of(&Shape::at(&self.from[slot], &self.to[slot], alpha));
            }
            self.at_alpha = Some(alpha);
        }
        let (volumes, near, live) = (&world.volumes, &self.near, &self.live);
        let cloth = self.cloth;
        let allowed = |i: usize, from: Vec3, push: Vec3, r: f32| {
            slots(near[i]).fold(push, |push, slot| slide(volumes[live[slot]].bounds(cloth), r, from, push, &lengths))
        };
        let mut moved = 0;
        let mut dropped = 0;
        let mut intruded = 0;
        // The room is judged by where the point stood at the start of the substep, which the body pass must not disturb.
        let entered = &mut self.entered;
        entered.clear();
        entered.extend_from_slice(previous);
        let mut cursor = 0;
        while cursor < shapes.len() {
            let i = usize::from(shapes[cursor].1);
            let end = cursor + shapes[cursor..].iter().take_while(|pair| usize::from(pair.1) == i).count();
            let r = radius[i];
            let tightness =
                self.skin.map_or(0.0, |hold| hold.tightness) * (1.0 - self.share.get(i).copied().unwrap_or(1.0));
            // The shapes that hold the point add their pushes up (to at most the deepest one's), and the sum is applied once: one shape after the
            // other would throw a point in the crease between two of them across both (a kick its links undo, and
            // again). The sum is cut to what the room allows, and a few rounds follow it out of the shapes.
            for _ in 0..ROUNDS {
                let mut push = [0.0_f32; 3];
                let mut deepest = 0.0_f32;
                for &(slot, _) in &shapes[cursor..end] {
                    let shape = &self.capsules[usize::from(slot)];
                    let q = shape.nearest(points[i]);
                    let away = math::sub(points[i], q);
                    let squared = math::dot(away, away);
                    let bound = shape.radius + r - tightness + lengths.skin;
                    if squared >= bound * bound {
                        continue;
                    }
                    let distance = squared.sqrt();
                    let normal =
                        || if distance > f32::EPSILON { math::scale(away, 1.0 / distance) } else { [0.0, 1.0, 0.0] };
                    // Only a directional clearance needs the normal before we know whether the point will move.
                    let (band, direction) = if let Some(clearance) = &clearance {
                        let n = normal();
                        (shape.radius + clearance(i, r, n) - tightness + lengths.skin, Some(n))
                    } else {
                        (bound, None)
                    };
                    let depth = band - distance;
                    if depth <= 0.0 {
                        continue;
                    }
                    // A push is the whole depth up to half the cap and fades to nothing at the cap: a hard cut would
                    // flip a point sitting on it between being pushed and left every update.
                    // A point the body drags along (not one it left deep before) is let be pushed `drive` deeper.
                    let travel = if depth <= 0.5 * self.max_push {
                        depth
                    } else {
                        let drove = self.drive > 0.0 && {
                            let before = math::sub(entered[i], shape.nearest(entered[i]));
                            band - math::dot(before, before).sqrt() <= 0.5 * self.max_push
                        };
                        let cap = self.max_push + if drove { self.drive } else { 0.0 };
                        if depth <= 0.5 * cap { depth } else { (cap - depth).max(0.0) }
                    };
                    if travel <= 0.0 {
                        continue;
                    }
                    push = math::add(push, math::scale(direction.unwrap_or_else(normal), travel));
                    deepest = deepest.max(travel);
                }
                // Two shapes on the same side must not push twice as far as the deeper one needs.
                let wanted = math::length(push);
                if wanted <= 0.0 {
                    break;
                }
                let push = if wanted > deepest { math::scale(push, deepest / wanted) } else { push };
                let wanted = wanted.min(deepest);
                let slid = allowed(i, points[i], push, r);
                let travelled = math::length(slid);
                if slid != push {
                    dropped += 1;
                    if travelled <= 0.0 {
                        break;
                    }
                }
                let target = math::add(points[i], slid);
                if slots(self.near[i]).any(|slot| {
                    let world = volumes[self.live[slot]].bounds(cloth);
                    contains(world, r - lengths.intruded_slack, target) && !contains(world, r, points[i])
                }) {
                    intruded += 1;
                }
                let normal = math::scale(push, 1.0 / wanted);
                points[i] = target;
                settle(target, &mut previous[i], normal, travelled, self.stick, self.friction);
                moved += 1;
                if travelled <= self.settled {
                    break;
                }
            }
            cursor = end;
        }
        // The skinned body mesh, after the shapes: a point still inside the skin is brought out along the normal of its
        // plane, unless the room cuts the push.
        if let Some(hold) = self.skin {
            let count = points.len();
            for (i, centre, normal, padding) in self.lists.planes().take_while(|&(i, ..)| i < count) {
                let gap = math::dot(math::sub(points[i], centre), normal);
                let depth = hold.offset + radius[i] - gap;
                if depth > lengths.skin_push {
                    continue;
                }
                let share = self.share.get(i).copied().unwrap_or(1.0);
                // The authored padding is not kept against a room volume: a point squeezed between a thigh and a mattress is
                // pushed sideways along the mattress by one plane and back by the next (a shake), and the room cuts the rest.
                let faded = depth * share;
                let padded = padding + radius[i] - gap;
                let mut depth = if padded > faded
                    && !slots(near[i])
                        .any(|slot| contains(volumes[live[slot]].bounds(cloth), radius[i] + lengths.skin, points[i]))
                {
                    padded
                } else {
                    faded
                };
                if depth <= lengths.skin_deadband {
                    continue;
                }
                let mut push = math::scale(normal, depth);
                let mut fits = allowed(i, points[i], push, radius[i]) == push;
                if !fits && depth > faded {
                    // A blocked clearance is optional; the ordinary body contact can still fit.
                    depth = faded;
                    if depth <= lengths.skin_deadband {
                        dropped += 1;
                        continue;
                    }
                    push = math::scale(normal, depth);
                    fits = allowed(i, points[i], push, radius[i]) == push;
                }
                // The room wins: a push it cuts is dropped, not half done (a point caught between the skin and a surface
                // would be shoved back and forth).
                if !fits {
                    dropped += 1;
                    continue;
                }
                points[i] = math::add(points[i], push);
                settle(points[i], &mut previous[i], normal, depth, self.stick, self.friction);
                moved += 1;
            }
        }
        if let Some(surface) = surface.as_mut() {
            for i in 0..points.len() {
                let Some((normal, depth)) = surface(i, radius[i], points[i]) else { continue };
                let push = math::scale(normal, depth);
                let released = |volume| released_by(&self.released, &self.live, i, volume);
                if !world.allows_surface_push(points[i], push, radius[i], released) {
                    dropped += 1;
                    continue;
                }
                points[i] = math::add(points[i], push);
                settle(points[i], &mut previous[i], normal, depth, self.stick, self.friction);
                moved += 1;
            }
        }
        let count = points.len();
        for &(slot, i) in self.volumes.iter().filter(|&&(_, i)| usize::from(i) < count) {
            let i = usize::from(i);
            let volume = &volumes[self.live[usize::from(slot)]];
            let Some((axis, direction, distance)) =
                exit(volume.bounds(cloth), radius[i] + lengths.skin, points[i], entered[i], &lengths)
            else {
                continue;
            };
            let mut normal = [0.0; 3];
            normal[axis] = direction;
            points[i][axis] += direction * distance;
            settle(points[i], &mut previous[i], normal, distance, self.stick, self.friction);
            moved += 1;
        }
        world.count_contacts(moved, dropped, intruded);
        moved != 0
    }
}

/// Whether the volume at `volume` in the world's list is among the live slots that `released` marks for `point`.
fn released_by(released: &[u64], live: &[usize], point: usize, volume: usize) -> bool {
    released.get(point).is_some_and(|&bits| slots(bits).any(|slot| live[slot] == volume))
}

#[cfg(test)]
mod tests {
    use super::super::{BASE_ACTOR_REFERENCE, BASE_GARMENT_REFERENCE};
    use super::*;
    use openosaka_content::physics::ClothProfile;

    #[test]
    fn a_blocked_dress_clearance_does_not_discard_a_body_contact_that_fits() {
        let surface = [[-10.0, -10.0, -10.0], [10.0, 0.0, 10.0]];
        for (volumes, start, expected) in
            [([].as_slice(), 2.0, -1.0), ([surface].as_slice(), 2.0, 0.5), ([surface].as_slice(), 0.5, 0.5)]
        {
            let mut world = ColliderWorld::synthetic(&[], volumes, BASE_ACTOR_REFERENCE);
            let mut garment = Garment::new();
            let mut points = [[0.0, start, 0.0]];
            let mut previous = points;
            let radius = [0.0];
            let mut contact = Contact::of(&ClothProfile::skirt(), BASE_GARMENT_REFERENCE);
            contact.skin = Some(SkinHold { offset: 1.0, rows: 1.0, tightness: 0.0 });
            garment.begin(&world, contact, None, &points, &radius, &[true], &[0.5]);
            garment.lists = GarmentSkin::single_plane([0.0; 3], [0.0, -1.0, 0.0]);
            garment.fit_skin_padding(&[[0.0, -1.0, 0.0]], &radius);
            garment.project(&mut world, Points { points: &mut points, previous: &mut previous, radius: &radius }, 1.0);

            assert_eq!(points[0][1], expected, "start {start}, room: {volumes:?}");
        }
    }
}
