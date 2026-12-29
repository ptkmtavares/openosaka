//! The geometry of a leg: where its foot is, how far two feet are apart, and the joints that take a foot to a place.

use openosaka_core::math::{Vec3, add, cross, dot, length, scale, sub};
use openosaka_sim::actor::{ChainPose, PoseWords};

use super::frames::WorldFrames;
use super::quat::{Quat, conj, exp, mul, quat_to_euler, rotation_vector};
use super::{ROTATION, VisualSample, rotation_of};

/// Joints of a leg from the hip down: thigh, shin, ankle, ball and the end of the toes.
pub(super) const JOINTS: usize = 5;
pub(super) const HIP: usize = 0;
pub(super) const KNEE: usize = 1;
pub(super) const ANKLE: usize = 2;
pub(super) const BALL: usize = 3;
pub(super) const TOE: usize = 4;

/// How far a held foot lets the hips turn over it before it starts to turn along on its ball, and at most, radians.
pub(super) const TWIST_FREE: f64 = 0.25;
const TWIST_MAX: f64 = 0.65;
/// How far a held foot raises its heel to stay on the floor under a leaving body, radians.
const HEEL_MAX: f64 = 0.9;
/// Halvings of the heel angle's interval.
const HEEL_STEPS: usize = 10;
/// Share of the leg's length it may reach: a knee never quite straightens.
pub(super) const REACH: f32 = 0.998;
/// Share of the leg's length a held foot lets its hip go before it leaves: a leg that lifts off straighter than this bends its
/// knee by several times what the foot rises.
pub(super) const HELD_REACH: f32 = 0.985;
/// Share of the leg's length from which it gives way instead of straightening ([`eased`]).
pub(super) const TAUT: f32 = 0.95;
/// Distance of the knee from the line of a nearly straight leg, as a share of the leg's length, under which the plane it
/// bends in is read from the foot as well.
const STRAIGHT: f32 = 0.008;

/// World positions of one leg's joints.
pub(super) type Places = [Vec3; JOINTS];

/// Where a foot is in the world: the ball it stands on and the orientations of the ankle and of the toes.
#[derive(Clone, Copy)]
pub(super) struct Foothold {
    pub(super) ball: Vec3,
    pub(super) turns: [Quat; 2],
}

/// The shape of a foot in the frame of its ankle: the ball and the end of the toes from the ankle.
#[derive(Clone, Copy, Default)]
pub(super) struct Shape {
    pub(super) ball: Vec3,
    pub(super) toe: Vec3,
}

impl Shape {
    pub(super) fn new(places: &Places, ankle: &Quat) -> Self {
        let of = |joint: usize| rotate(&conj(ankle), sub(places[joint], places[ANKLE]));
        Self { ball: of(BALL), toe: of(TOE) }
    }
}

pub(super) fn rotate(q: &Quat, v: Vec3) -> Vec3 {
    let v = v.map(f64::from);
    let u = [q[1], q[2], q[3]];
    let t = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]].map(|c| 2.0 * c);
    let w = [u[1] * t[2] - u[2] * t[1], u[2] * t[0] - u[0] * t[2], u[0] * t[1] - u[1] * t[0]];
    [0, 1, 2].map(|i| (v[i] + q[0] * t[i] + w[i]) as f32)
}

pub(super) fn vector(q: &Quat) -> Vec3 {
    rotation_vector(q).map(|c| c as f32)
}

fn unit(v: Vec3) -> Option<Vec3> {
    let n = length(v);
    (n > 1e-5).then(|| scale(v, 1.0 / n))
}

/// The part of `v` across the unit vector `along`.
fn across(v: Vec3, along: Vec3) -> Vec3 {
    sub(v, scale(along, dot(v, along)))
}

/// The rotation from unit `a` to unit `b` about `axis`, a unit vector across both.
fn turn_about(axis: Vec3, a: Vec3, b: Vec3) -> Quat {
    let angle = f64::from(dot(cross(a, b), axis)).atan2(f64::from(dot(a, b)));
    exp(&axis.map(|c| f64::from(c) * angle))
}

/// The rotation that takes the unit bone `from` to `to` and the unit normal of its bending plane `from_normal` to
/// `to_normal`.
fn turn_bone(from: Vec3, from_normal: Vec3, to: Vec3, to_normal: Vec3) -> Quat {
    let swing = match unit(cross(from, to)) {
        Some(axis) => turn_about(axis, from, to),
        None => [1.0, 0.0, 0.0, 0.0],
    };
    mul(&turn_about(to, rotate(&swing, from_normal), to_normal), &swing)
}

impl Foothold {
    pub(super) fn ankle(&self, shape: &Shape) -> Vec3 {
        sub(self.ball, rotate(&self.turns[0], shape.ball))
    }

    /// The move from `goal` to this foothold: the ball's and the turns'.
    pub(super) fn off_goal(&self, goal: &Self) -> [Vec3; 3] {
        let turn = |part: usize| vector(&mul(&self.turns[part], &conj(&goal.turns[part])));
        [sub(self.ball, goal.ball), turn(0), turn(1)]
    }

    /// `goal` moved by `offset`, the inverse of [`Self::off_goal`].
    pub(super) fn at(goal: &Self, offset: &[Vec3; 3]) -> Self {
        let turn = |part: usize| mul(&exp(&offset[part + 1].map(f64::from)), &goal.turns[part]);
        Self { ball: add(goal.ball, offset[0]), turns: [turn(0), turn(1)] }
    }

    /// The foot on the floor, seen from above: from the ankle to the end of the toes.
    fn print(&self, shape: &Shape) -> [[f32; 2]; 2] {
        let ankle = self.ankle(shape);
        let toe = add(ankle, rotate(&self.turns[0], shape.toe));
        [[ankle[0], ankle[2]], [toe[0], toe[2]]]
    }

    /// The way from the nearest point of `other` to this foot, seen from above, and how far that is; between feet that
    /// cross it is the way between their middles and no distance.
    pub(super) fn apart(&self, shape: &Shape, other: &Self, other_shape: &Shape) -> ([f32; 2], f32) {
        let (a, b) = (self.print(shape), other.print(other_shape));
        let minus = |p: [f32; 2], q: [f32; 2]| [p[0] - q[0], p[1] - q[1]];
        let turned = |u: [f32; 2], v: [f32; 2]| u[0] * v[1] - u[1] * v[0];
        // From the nearest point of the segment `s` to `p`.
        let to_point = |p: [f32; 2], s: &[[f32; 2]; 2]| {
            let (along, from) = (minus(s[1], s[0]), minus(p, s[0]));
            let share = (from[0] * along[0] + from[1] * along[1]) / (along[0].powi(2) + along[1].powi(2)).max(1e-6);
            minus(from, along.map(|c| c * share.clamp(0.0, 1.0)))
        };
        let sides = |s: &[[f32; 2]; 2], p: &[[f32; 2]; 2]| {
            p.map(|point| turned(minus(s[1], s[0]), minus(point, s[0]))).iter().product::<f32>() < 0.0
        };
        if sides(&a, &b) && sides(&b, &a) {
            let middle = |s: &[[f32; 2]; 2]| [0, 1].map(|axis| 0.5 * (s[0][axis] + s[1][axis]));
            let way = minus(middle(&a), middle(&b));
            let far = way[0].hypot(way[1]);
            return (if far > 1e-3 { way.map(|c| c / far) } else { [1.0, 0.0] }, 0.0);
        }
        let ways =
            [to_point(a[0], &b), to_point(a[1], &b), to_point(b[0], &a).map(|c| -c), to_point(b[1], &a).map(|c| -c)];
        let (way, far) = ways
            .map(|way| (way, way[0].hypot(way[1])))
            .into_iter()
            .fold(([1.0, 0.0], f32::INFINITY), |best, way| if way.1 < best.1 { way } else { best });
        (if far > 1e-3 { way.map(|c| c / far) } else { [1.0, 0.0] }, far)
    }

    /// How far the hips are turned over this held foot, radians. `ahead` is the way the foot of the source would point under the
    /// presented hips.
    pub(super) fn twist(&self, ahead: &Quat) -> f64 {
        rotation_vector(&mul(&self.turns[0], &conj(ahead)))[1]
    }

    /// This held foot, turned on its ball with the hips: up to `free` radians they turn over it, then it follows more and more,
    /// and they are never more than [`TWIST_MAX`] ahead.
    pub(super) fn twisted(&self, ahead: &Quat, free: f64) -> Self {
        let twist = self.twist(ahead);
        let kept = f64::from(eased(twist.abs() as f32, free as f32, TWIST_MAX as f32));
        let excess = twist - kept.copysign(twist);
        if excess == 0.0 {
            return *self;
        }
        let turn = exp(&[0.0, -excess, 0.0]);
        Self { ball: self.ball, turns: self.turns.map(|q| mul(&turn, &q)) }
    }

    /// This foothold with its heel raised over the ball, the toes flat, until the ankle is within `reach` of the hip, or as far
    /// as that brings it nearer, and at most by `most` radians; and by how much it is raised.
    pub(super) fn heel_raised(&self, shape: &Shape, hip: Vec3, reach: f32, most: f64) -> (Self, f64) {
        let ankle = self.ankle(shape);
        if length(sub(ankle, hip)) <= reach {
            return (*self, 0.0);
        }
        let from_ball = sub(ankle, self.ball);
        let Some(side) = unit(cross(from_ball, [0.0, 1.0, 0.0])) else { return (*self, 0.0) };
        let to_hip = across(sub(hip, self.ball), side);
        let nearest = f64::from(dot(cross(from_ball, to_hip), side)).atan2(f64::from(dot(from_ball, to_hip)));
        let raised = |angle: f64| Self {
            ball: self.ball,
            turns: [mul(&exp(&side.map(|c| f64::from(c) * angle)), &self.turns[0]), self.turns[1]],
        };
        let (mut low, mut high) = (0.0, nearest.clamp(0.0, most.min(HEEL_MAX)));
        for _ in 0..HEEL_STEPS {
            let middle = 0.5 * (low + high);
            if length(sub(raised(middle).ankle(shape), hip)) > reach {
                low = middle;
            } else {
                high = middle;
            }
        }
        (raised(high), high)
    }
}

/// The lengths of the thigh and the shin.
pub(super) fn bones(places: &Places) -> [f32; 2] {
    [length(sub(places[KNEE], places[HIP])), length(sub(places[ANKLE], places[KNEE]))]
}

/// The knee and the normal of the plane the leg bends in, for a hip, an ankle and the direction the knee points.
fn bend(hip: Vec3, ankle: Vec3, towards: Vec3, bones: [f32; 2]) -> Option<(Vec3, Vec3)> {
    let along = unit(sub(ankle, hip))?;
    let out = unit(across(towards, along))?;
    let reach = length(sub(ankle, hip));
    let foot = (bones[0] * bones[0] - bones[1] * bones[1] + reach * reach) / (2.0 * reach);
    let height = (bones[0] * bones[0] - foot * foot).max(0.0).sqrt();
    Some((add(hip, add(scale(along, foot), scale(out, height))), cross(out, along)))
}

/// How much of `far` a leg spans that gives way from `taut` on: up to there all of it, then less and less, never more than
/// `reach`. A leg that straightens at a steady pace of its ends throws the knee into line at the last moment.
pub(super) fn eased(far: f32, taut: f32, reach: f32) -> f32 {
    let slack = reach - taut;
    if far <= taut || slack <= 0.0 { far.min(reach.max(taut)) } else { reach - slack * (-(far - taut) / slack).exp() }
}

/// The distance from the hip to the ankle.
pub(super) fn span(places: &Places) -> f32 {
    length(sub(places[ANKLE], places[HIP]))
}

/// Turns the thigh, the shin, the ankle and the ball of the presented `samples`, whose joints are at `places`, so that the
/// foot is at `foot`, and returns how far the leg reaches. From `taut` on it gives way ([`eased`]).
#[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
pub(super) fn solve(
    pose: &ChainPose<'_>,
    frames: &WorldFrames,
    source: &PoseWords,
    samples: &mut [VisualSample],
    nodes: &[usize; JOINTS],
    places: &Places,
    foot: &Foothold,
    taut: f32,
) -> f32 {
    let (hip, knee, ankle) = (places[HIP], places[KNEE], places[ANKLE]);
    let lengths = bones(places);
    let shape = Shape::new(places, frames.presented(nodes[ANKLE]));
    let goal = foot.ankle(&shape);
    let Some(along) = unit(sub(ankle, hip)) else { return length(sub(ankle, hip)) };
    let bent = across(sub(knee, hip), along);
    // A straight leg has no plane of its own: the knee points where the foot does.
    let straight = (1.0 - length(bent) / (STRAIGHT * (lengths[0] + lengths[1]))).max(0.0);
    let forward = sub(places[TOE], places[ANKLE]);
    let towards = add(bent, scale(across(forward, along), straight / length(forward).max(1e-3)));
    let Some(way) = unit(sub(goal, hip)) else { return length(sub(ankle, hip)) };
    let whole = lengths[0] + lengths[1];
    let reach = eased(length(sub(goal, hip)), taut.max(TAUT * whole), REACH * whole)
        .max((lengths[0] - lengths[1]).abs() * 1.02 + 1e-3);
    let target = add(hip, scale(way, reach));
    // The plane turns with the line from the hip to the foot.
    let carried = match unit(cross(along, way)) {
        Some(axis) => rotate(&turn_about(axis, along, way), towards),
        None => towards,
    };
    let Some((new_knee, new_normal)) = bend(hip, target, carried, lengths) else { return length(sub(ankle, hip)) };
    let Some(out) = unit(across(towards, along)) else { return length(sub(ankle, hip)) };
    let normal = cross(out, along);
    let bone = |from: Vec3, to: Vec3, new_from: Vec3, new_to: Vec3| {
        let (old, new) = (unit(sub(to, from))?, unit(sub(new_to, new_from))?);
        Some(turn_bone(old, unit(across(normal, old))?, new, unit(across(new_normal, new))?))
    };
    let (Some(thigh), Some(shin)) = (bone(hip, knee, hip, new_knee), bone(knee, ankle, new_knee, target)) else {
        return length(sub(ankle, hip));
    };
    let Some(hips) = pose.parent(nodes[HIP]) else { return length(sub(ankle, hip)) };
    let thigh = mul(&thigh, frames.presented(nodes[HIP]));
    let shin = mul(&shin, frames.presented(nodes[KNEE]));
    let chain = [
        (nodes[HIP], *frames.presented(hips), thigh),
        (nodes[KNEE], thigh, shin),
        (nodes[ANKLE], shin, foot.turns[0]),
        (nodes[BALL], foot.turns[0], foot.turns[1]),
    ];
    for (node, parent, world) in chain {
        let words = quat_to_euler(&mul(&conj(&parent), &world), &rotation_of(&source.scalars[node]));
        samples[node].scalars[ROTATION].copy_from_slice(&words);
    }
    reach
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: Quat = [1.0, 0.0, 0.0, 0.0];
    /// The ball 13 units in front of the ankle and 7 below it, the toes 7 farther on.
    const FOOT: Shape = Shape { ball: [0.0, -7.0, 13.0], toe: [0.0, -7.0, 20.0] };

    fn standing() -> Foothold {
        Foothold { ball: [0.0; 3], turns: [LEVEL; 2] }
    }

    /// A leg reaches as far as it is asked to up to `taut`, then gives way without a corner and never beyond `reach`.
    #[test]
    fn a_leg_gives_way_smoothly_before_it_is_straight() {
        let (taut, reach) = (58.0, 61.0);
        let at = |far: f32| eased(far, taut, reach);
        assert_eq!(at(40.0), 40.0);
        let mut last = at(57.0);
        let mut pace = 0.1_f32;
        for step in 1..200 {
            let now = at(57.0 + 0.1 * step as f32);
            assert!(now >= last && now <= reach, "{now} after {last}");
            assert!((now - last - pace).abs() < 0.01, "the pace jumps from {pace} to {}", now - last);
            (pace, last) = (now - last, now);
        }
        assert!(at(500.0) > reach - 1e-3);
        // A leg already straighter than it may be stays where it is and does not snap back.
        assert_eq!(eased(62.0, 61.5, reach), 61.5);
    }

    /// A hip that leaves raises the heel of the foot it leaves behind: the ball stays, the angle follows without a jump, and
    /// no farther than it brings the ankle nearer.
    #[test]
    fn a_heel_rises_over_a_ball_that_stays() {
        let foot = standing();
        let mut last = 0.0;
        for step in 0..60 {
            let hip = [0.0, 62.0, -13.0 + 0.5 * step as f32];
            let (raised, heel) = foot.heel_raised(&FOOT, hip, 56.0, 10.0);
            assert_eq!(raised.ball, foot.ball);
            assert!(heel <= HEEL_MAX && (heel - last).abs() < 0.12, "hip {hip:?}: {last} to {heel}");
            assert!(length(sub(raised.ankle(&FOOT), hip)) <= length(sub(foot.ankle(&FOOT), hip)) + 1e-3);
            last = heel;
        }
        assert!(last > 0.2, "the heel never rose: {last}");
        assert!(foot.heel_raised(&FOOT, [0.0, 62.0, 20.0], 40.0, 0.05).1 <= 0.05, "faster than allowed");
    }

    /// The hips turn freely over a held foot, then take it along, and it never lags by more than [`TWIST_MAX`].
    #[test]
    fn a_held_foot_follows_hips_that_turn_far() {
        let foot = standing();
        for turn in [0.1, 0.24, 0.4, 0.8, 1.5, -0.8] {
            let ahead = exp(&[0.0, turn, 0.0]);
            let lag = foot.twisted(&ahead, TWIST_FREE).twist(&ahead).abs();
            assert!(lag <= turn.abs().min(TWIST_MAX) + 1e-6, "{turn}: {lag}");
            assert!(turn.abs() > TWIST_FREE || (lag - turn.abs()).abs() < 1e-6, "{turn}: {lag}");
        }
    }

    #[test]
    fn feet_that_cross_have_no_distance() {
        let (foot, shape) = (standing(), FOOT);
        let beside = |x: f32, turn: f64| Foothold { ball: [x, 0.0, 0.0], turns: [exp(&[0.0, turn, 0.0]); 2] };
        let (way, far) = foot.apart(&shape, &beside(-9.0, 0.0), &shape);
        assert!((far - 9.0).abs() < 1e-3 && (way[0] - 1.0).abs() < 1e-3, "{way:?} {far}");
        assert_eq!(foot.apart(&shape, &beside(-3.0, -0.5), &shape).1, 0.0);
    }
}
