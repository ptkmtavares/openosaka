//! Where a skirt hangs in a pose: the rest the modern dress is drawn to.
//!
//! Gravity, links and contacts only know where the cloth was. A pose that throws the skirt behind her thighs leaves it there,
//! since every contact on the way back pushes it the wrong way. The hair never gets lost like that: each strand swings around a
//! place the head carries it to. The skirt gets the same: this module says where the hips and thighs carry each loose point,
//! and the solver pulls the point there. The pull is weak enough for gravity and the contacts to shape the cloth, and it never
//! stops, so no pose has a wrong side for long.
//!
//! The rest is the skirt as the hips carry it, bent at the hip joints toward each thigh. A thigh swings freely inside the bell
//! ([`BELL`]) and lifts the cloth beyond it: walking leaves a bell, sitting makes a lap. What the body leaves behind on the way
//! ([`Swing`](openosaka_content::physics::Swing)) leans the rest, the hem the most: she stops, and her skirt arrives half a
//! beat later. Cloth that a thigh would cross hangs over the thigh.
use std::f32::consts::FRAC_PI_2;

use openosaka_core::math::{self, Mat4, Vec3};

use super::DynamicCloth;
use crate::physics::colliders::Shape;
use crate::physics::helper_colliders::ColliderParents;

/// How far a thigh lifts from the line of the hips before it takes the skirt along (radians, 20 degrees): the stride of a walk
/// stays inside the bell of the skirt. Source: modern tuning.
const BELL: f32 = 0.35;
/// Height over which the skirt goes from following the hips to following the thighs, on each side of the hip joints, as a share
/// of the distance between them: about the thickness of a thigh. Source: modern tuning.
const CREASE: f32 = 0.55;
/// Size of a thigh to the cloth over it, as a share of its collider: the flesh swells past the capsule, and the cloth sags
/// between
/// two of its points. Source: modern tuning.
const FLESH: f32 = 1.25;
/// How fast the hold of the thighs sets in under the waist, over the share a point hangs: a quarter of the way down it is
/// whole. The
/// capsules of the thighs reach into the hips, where they would stand the skirt off the waist. Source: modern tuning.
const FREED: f32 = 4.0;
/// How far beside a thigh the cloth it carries still stands off (radii of the thigh): the skirt is stretched between her
/// thighs, not wrapped around each. Source: modern tuning.
const TENT: f32 = 2.5;
/// How far cloth that hangs level falls toward the ground at the hem, as a share of the distance between the hip joints: the
/// skirt
/// of a lying girl lies on her, it does not stand around her legs like a bell. Source: modern tuning.
const SAG: f32 = 0.5;
/// Widest the skirt flares from the line of the hips at rest (radians, 40 degrees): a tutu is drawn as a flat disc, and a disc
/// covers nothing. Source: modern tuning.
const FLARE: f32 = 0.7;

/// One thigh as the skirt sees it: its joint, the turn that takes the skirt from the hips to it, and its shape.
struct Thigh {
    joint: Vec3,
    hinge: Vec3,
    angle: f32,
    /// Sine and cosine of the angle.
    whole: (f32, f32),
    /// The upper end of the thigh, the direction and the length of its bone, and its radius to the cloth.
    top: Vec3,
    bone: Vec3,
    length: f32,
    radius: f32,
}

impl Thigh {
    fn of(leg: &Mat4, down: Vec3, shape: Shape) -> Self {
        let along = axis(leg, [0.0, -1.0, 0.0]);
        let lift = math::dot(down, along).clamp(-1.0, 1.0).acos();
        // A thigh at a right angle to the hips takes the whole turn: the bell is lost gradually, not at once.
        let angle = (lift - BELL).max(0.0) * FRAC_PI_2 / (FRAC_PI_2 - BELL);
        let bone = math::sub(shape.b, shape.a);
        let length = math::length(bone);
        Self {
            joint: math::transform_position([0.0; 3], leg),
            hinge: math::normalize(math::cross(down, along), f32::EPSILON),
            angle,
            whole: angle.sin_cos(),
            top: shape.a,
            bone: math::scale(bone, 1.0 / length.max(f32::EPSILON)),
            length,
            radius: FLESH * shape.radius,
        }
    }

    /// The turn, taken by `share`.
    fn by(&self, share: f32) -> Turn {
        // A thigh in the bell (a girl who stands) turns nothing, whatever the share.
        let (sin, cos) = if share == 1.0 || self.angle == 0.0 { self.whole } else { (self.angle * share).sin_cos() };
        Turn { hinge: self.hinge, joint: self.joint, sin, cos }
    }

    /// `v` less its part along the bone.
    fn level(&self, v: Vec3) -> Vec3 {
        math::sub(v, math::scale(self.bone, math::dot(v, self.bone)))
    }

    /// The way out of this thigh for cloth that hangs on the `outward` side of it, and how much of the hold that side
    /// takes: none where the cloth runs along the thigh.
    fn way(&self, outward: Vec3) -> (Vec3, f32) {
        let way = self.level(outward);
        let steep = math::length(way);
        (math::scale(way, 1.0 / steep.max(f32::EPSILON)), ramp(steep))
    }

    /// How far `point` moves along a [`way`](Self::way) to lie on this thigh, and zero for cloth clear of the thigh.
    fn lift(&self, point: Vec3, (way, steep): (Vec3, f32)) -> Vec3 {
        let off = math::sub(point, self.top);
        let to_bone = math::scale(self.level(off), -1.0);
        let ahead = math::dot(to_bone, way);
        // In front of the whole thigh: clear of it.
        if ahead <= -self.radius {
            return [0.0; 3];
        }
        let beside = (math::dot(to_bone, to_bone) - ahead * ahead).max(0.0).sqrt();
        let round = (self.radius * self.radius - beside * beside).max(0.0).sqrt();
        let tent = ramp((TENT * self.radius - beside) / ((TENT - 1.0) * self.radius));
        // Past the knee, and where the cloth runs along the thigh, it lies on nothing.
        let on = ramp((self.length + self.radius - math::dot(off, self.bone)) / self.radius) * steep;
        math::scale(way, (tent * ahead + round).max(0.0) * on)
    }
}

/// A part of the turn from the hips to a thigh.
struct Turn {
    hinge: Vec3,
    joint: Vec3,
    sin: f32,
    cos: f32,
}

impl Turn {
    fn turn(&self, arm: Vec3) -> Vec3 {
        // She stands, or the cloth is above her hip joints.
        if self.sin == 0.0 {
            return arm;
        }
        let along = math::dot(self.hinge, arm) * (1.0 - self.cos);
        let turned = math::add(math::scale(arm, self.cos), math::scale(math::cross(self.hinge, arm), self.sin));
        math::add(turned, math::scale(self.hinge, along))
    }

    /// `point` turned about the hip joint.
    fn carry(&self, point: Vec3) -> Vec3 {
        math::add(self.joint, self.turn(math::sub(point, self.joint)))
    }
}

impl DynamicCloth {
    /// Finds the rest of every loose point: where the `dynamic` bone carries it and, for a garment with a drape, bent over the
    /// `thighs` of `parents`, leaned by `lean` at the hem and by nothing at the waist (units), and hung outside the thighs.
    pub(super) fn find_rest(&mut self, dynamic: &Mat4, parents: &ColliderParents, thighs: [Shape; 2], lean: Vec3) {
        for (index, vertex) in self.vertices.iter().enumerate() {
            let carried =
                math::scale(math::transform_position(self.modern.hung[index], dynamic), vertex.dynamic_weight);
            self.modern.rest[index] = math::add(self.current_baseline[index], carried);
        }
        if self.modern.profile.drape.is_none() {
            return;
        }
        let down = axis(&parents.koshi, [0.0, -1.0, 0.0]);
        let left = Thigh::of(&parents.leg_l1, down, thighs[0]);
        let right = Thigh::of(&parents.leg_r1, down, thighs[1]);
        let across = math::sub(right.joint, left.joint);
        let middle = math::scale(math::add(left.joint, right.joint), 0.5);
        let width = math::length(across).max(self.modern.reference);
        let across = math::scale(across, 1.0 / width);
        for (index, _) in self.loose.iter().enumerate().filter(|(_, loose)| **loose) {
            let point = self.modern.rest[index];
            let from = math::sub(point, middle);
            let below = ramp(0.5 + math::dot(from, down) / (2.0 * CREASE * width));
            let side = ramp(0.5 + math::dot(from, across) / width);
            let (by_left, by_right) = (left.by(below), right.by(below));
            let mut hung = math::lerp(by_left.carry(point), by_right.carry(point), side);
            let hangs = math::lerp(by_left.turn(down), by_right.turn(down), side);
            hung[1] -= SAG * width * self.modern.hang[index] * (1.0 - hangs[1].abs()).max(0.0);
            // Cloth lying on a lap does not swing.
            let lifted = (left.angle * (1.0 - side) + right.angle * side) / FRAC_PI_2;
            let lean = math::scale(lean, self.modern.hang[index] * (1.0 - lifted).max(0.0));
            let leaned = math::add(hung, lean);
            let held = below * ramp(FREED * self.modern.hang[index]);
            let ways = (held != 0.0).then(|| {
                let outward = math::normalize(math::sub(from, math::scale(down, math::dot(from, down))), f32::EPSILON);
                let outward = math::lerp(by_left.turn(outward), by_right.turn(outward), side);
                (left.way(outward), right.way(outward))
            });
            let onto_thighs = |point: Vec3| {
                let Some((way_left, way_right)) = ways else { return [0.0; 3] };
                let (on_left, on_right) = (left.lift(point, way_left), right.lift(point, way_right));
                let more = if math::dot(on_left, on_left) > math::dot(on_right, on_right) { on_left } else { on_right };
                math::scale(more, held)
            };
            self.modern.lean[index] = lean;
            self.modern.rest[index] = math::add(leaned, onto_thighs(leaned));
            self.modern.crossed[index] = onto_thighs(self.points[index]);
        }
    }
}

/// The direction of `local` under `matrix`.
fn axis(matrix: &Mat4, local: Vec3) -> Vec3 {
    math::normalize(math::transform_normal(local, matrix), f32::EPSILON)
}

/// Goes from 0 to 1 over the unit interval, level at both ends.
fn ramp(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The garment in its bind pose with nothing flared wider than [`FLARE`]: each point keeps its distance from the pin it
/// hangs from
/// (`pins`, by point; `None` for a point no link leads to a pin from, which stays) and is turned down.
pub(super) fn hung(positions: &[Vec3], pins: &[Option<usize>]) -> Vec<Vec3> {
    let hang = |(point, pin): (&Vec3, &Option<usize>)| {
        let Some(pin) = pin.map(|pin| positions[pin]) else { return *point };
        let arm = math::sub(*point, pin);
        let (length, wide) = (math::length(arm), arm[0].hypot(arm[2]));
        if wide <= length * FLARE.sin() && arm[1] <= 0.0 || wide <= f32::EPSILON {
            return *point;
        }
        let out = length * FLARE.sin() / wide;
        math::add(pin, [arm[0] * out, -length * FLARE.cos(), arm[2] * out])
    };
    positions.iter().zip(pins).map(hang).collect()
}

/// How far down the skirt each point hangs: 0 in the two rows under the pins, 1 at the hem, squared so that the waist stays
/// put.
/// `rows` is the number of links from the pins (`None` for a point no link reaches, which hangs like the hem).
pub(super) fn hang(rows: &[Option<u32>]) -> Vec<f32> {
    let last = rows.iter().flatten().copied().max().unwrap_or(0).max(3);
    rows.iter()
        .map(|row| {
            let share = row.map_or(1.0, |row| row.saturating_sub(2) as f32 / (last - 2) as f32);
            share * share
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::colliders::{BASE_ACTOR_REFERENCE, ColliderWorld};
    use crate::physics::helper_colliders::{DEFAULT_FORCE, source_colliders};
    use crate::physics::tests::{cloth_fixture, vertex, vertex_bytes, words};
    use crate::physics::{BodyEvent, ClothFrame};
    use openosaka_content::physics::ClothProfile;

    /// Points of a strip of the skirt, the first of them pinned.
    const POINTS: usize = 9;
    /// Units of the room per unit of the helpers, as on the base actor.
    const SCALE: f32 = 16.66;
    /// Distance of a hip joint from the middle.
    const HIP: f32 = 7.0;

    /// A hip or thigh node at `z` whose leg is raised toward +X by `angle`.
    fn node(z: f32, angle: f32) -> Mat4 {
        let (sin, cos) = (angle.sin() * SCALE, angle.cos() * SCALE);
        [cos, sin, 0.0, 0.0, -sin, cos, 0.0, 0.0, 0.0, 0.0, SCALE, 0.0, 0.0, 0.0, z, 1.0]
    }

    /// She stands facing +X with the left and the right thigh raised by `raised`.
    fn pose(raised: [f32; 2]) -> ColliderParents {
        ColliderParents { koshi: node(0.0, 0.0), leg_l1: node(-HIP, raised[0]), leg_r1: node(HIP, raised[1]) }
    }

    /// A strip of skirt hanging at `x` over the right thigh, from the waist to above the knee.
    fn strip(x: f32) -> DynamicCloth {
        let rows: [[f32; 15]; POINTS] =
            std::array::from_fn(|i| vertex([x, 6.0 - 5.0 * i as f32, HIP], [1.0, 0.0, 0.0], [u32::from(i > 0), 0, 0]));
        let mut groups: Vec<u32> = (1..POINTS as u32).flat_map(|next| [next, u32::MAX]).collect();
        groups.push(u32::MAX);
        let (geometry, mut material) = cloth_fixture(&vertex_bytes(&rows), &words(&groups));
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap()
    }

    fn at_rest(cloth: &mut DynamicCloth, parents: ColliderParents) -> Vec<Vec3> {
        let palettes = [math::IDENTITY; 2];
        cloth.initialize_with_pose(&palettes, Some(parents)).unwrap();
        cloth.modern.rest.clone()
    }

    /// The front of the skirt lies on the thigh from the bell to a seat, and never jumps on the way.
    #[test]
    fn the_front_of_the_skirt_rides_on_a_raising_thigh() {
        let mut cloth = strip(12.0);
        let mut before: Option<Vec<Vec3>> = None;
        for degree in 0..=100_u8 {
            let parents = pose([0.0, f32::from(degree).to_radians()]);
            let rest = at_rest(&mut cloth, parents);
            let thigh = source_colliders(parents, &mut [0.0; 3], [false; 2])[1];
            let (joint, bone) = (thigh.vectors[0], math::sub(thigh.vectors[1], thigh.vectors[0]));
            let along = math::normalize(bone, f32::EPSILON);
            // From the row where the thigh has the skirt in full hold to the hem.
            for (index, point) in rest.iter().enumerate().skip(POINTS / 2 + 1) {
                let off = math::sub(*point, joint);
                let away = math::sub(off, math::scale(along, math::dot(off, along)));
                let up = [f32::from(degree).to_radians().cos(), f32::from(degree).to_radians().sin(), 0.0];
                assert!(
                    math::dot(away, up) >= thigh.scalars[0] * 0.9,
                    "{degree} degrees: point {index} is {away:?} off the bone, inside the thigh"
                );
            }
            for (index, (now, was)) in rest.iter().zip(before.iter().flatten()).enumerate() {
                let step = math::length(math::sub(*now, *was));
                assert!(step < 2.5, "{degree} degrees: point {index} jumps {step} units for one degree");
            }
            before = Some(rest);
        }
    }

    /// The bell: the skirt hangs from the hips until a thigh reaches it, and the cloth behind her never answers to a thigh that
    /// goes forward inside it.
    #[test]
    fn a_short_step_leaves_the_skirt_hanging() {
        for (x, raised) in [(20.0, 0.0), (20.0, 0.15), (-20.0, 0.0), (-20.0, 0.3)] {
            let rest = at_rest(&mut strip(x), pose([0.0, raised]));
            for (index, point) in rest.iter().enumerate().skip(1) {
                let hanging = [x, 6.0 - 5.0 * index as f32, HIP];
                let off = math::length(math::sub(*point, hanging));
                assert!(off < 1e-3, "strip at {x}, thigh at {raised}: point {index} is {off} units off");
            }
        }
    }

    /// Whatever threw the front of the skirt behind her thighs, it is back in front within a second, standing or sitting.
    #[test]
    fn a_skirt_on_the_wrong_side_of_her_thighs_comes_back() {
        let palettes = [math::IDENTITY; 2];
        for (case, raised) in [("standing", 0.0), ("sitting", 1.5)] {
            let parents = pose([raised; 2]);
            let mut cloth = strip(12.0);
            let rest = at_rest(&mut cloth, parents);
            let mut world = ColliderWorld::synthetic(&[], &[], BASE_ACTOR_REFERENCE);
            let colliders = source_colliders(parents, &mut [0.0; 3], [false; 2]);
            // Mirrored through the hip joints: behind the thighs when she stands, under them when she sits.
            for point in cloth.points.iter_mut().skip(1) {
                *point = [-point[0], point[1] - 2.0 * point[1].max(0.0), point[2]];
            }
            cloth.previous.copy_from_slice(&cloth.points);
            for _ in 0..60 {
                let frame = ClothFrame { palettes: &palettes, parents, elapsed_ms: 16.0 };
                cloth
                    .update_modern(frame, BodyEvent::Authoritative, DEFAULT_FORCE, &colliders, true, &mut world)
                    .unwrap();
            }
            for (index, (point, rest)) in cloth.points.iter().zip(&rest).enumerate().skip(1) {
                let off = math::length(math::sub(*point, *rest));
                assert!(off < 9.0, "{case}: point {index} is still {off} units off its place, at {point:?}");
            }
        }
    }

    /// A tutu drawn as a disc hangs as a bell; a skirt that hangs already is left as it was drawn.
    #[test]
    fn only_a_garment_flared_too_wide_is_turned_down() {
        let pins = [Some(0); 3];
        let drawn = [[0.0, 10.0, 0.0], [3.0, 0.0, 4.0], [12.0, 10.0, 0.0]];
        let hung = hung(&drawn, &pins);
        assert_eq!(hung[..2], drawn[..2], "within the bell");
        let arm = math::sub(hung[2], drawn[0]);
        assert!((math::length(arm) - 12.0).abs() < 1e-4, "it keeps its length: {arm:?}");
        assert!((arm[0].atan2(-arm[1]) - FLARE).abs() < 1e-4 && arm[2] == 0.0, "turned down to the flare: {arm:?}");
        assert_eq!(super::hung(&drawn[2..], &[None]), drawn[2..], "a point no pin holds stays");
    }
}
