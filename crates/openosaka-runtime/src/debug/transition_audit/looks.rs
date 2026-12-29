//! What looks wrong in a transition although no bone jumps: feet that slide or cross, limbs that pass through each other,
//! poses no clip has, a body that stops half way.
//!
//! Every flaw is one number per transition, in the units a viewer would name it by, of the presented pose and of the source
//! pose. Lengths are given for the game's own body and scaled by the leg of the body at hand. A flaw is measured beyond what
//! the two ends of the transition already show, and once the clip runs alone beyond what the clip shows, so one that brings
//! its hands together is not charged for it.

use std::collections::HashSet;

use openosaka_core::math::{Vec3, add, cross, dot, length, scale, sub};

use super::Trace;

/// The flaws, in the order of [`Looks`].
pub(super) const FLAWS: [&str; FLAW_COUNT] =
    ["slide", "crossed", "pierced", "strange", "stalled", "unbalanced", "sunk"];
const FLAW_COUNT: usize = 7;
const SLIDE: usize = 0;
const CROSSED: usize = 1;
const PIERCED: usize = 2;
const STRANGE: usize = 3;
const STALLED: usize = 4;
const UNBALANCED: usize = 5;
const SUNK: usize = 6;

/// How much of each flaw a transition may show. The transitions just under each value were looked at and pass for natural:
/// * `slide`: units the standing foot travels on the floor in half a second; a third of a leg is seen as skating.
/// * `crossed`: units the lines of two standing feet come nearer than the clips ever put them ([`FEET_APART`]); from seven on
///   one foot stands in the other.
/// * `pierced`: units a limb goes into the body or the other limb ([`TOUCHES`]), and deeper than at either end.
/// * `strange`: distance of a limb from the nearest pose of any clip (bones as unit vectors in the frame of the hips).
/// * `stalled`: units a frame the whole body slows down between two moments it moves faster than that.
/// * `unbalanced`: units the hips go farther out from between the feet than at either end.
/// * `sunk`: units a foot goes deeper into the floor than at either end.
pub(super) const LIMITS: Looks = [20.0, 7.0, 6.0, 0.9, 3.0, 14.0, 3.0];
/// The unit of each flaw scales with the body, but for the pose distance, which has none.
const SCALED: [bool; FLAW_COUNT] = [true, true, true, false, true, true, true];

/// One number per flaw.
pub(super) type Looks = [f32; FLAW_COUNT];

/// Length of the thigh and the shin of the game's own body, units.
const GAME_LEG: f32 = 61.5;
/// The least distance, in units, between the lines of two standing feet from the ankle to the toes in any clip.
const FEET_APART: f32 = 8.8;
/// Units a frame a standing foot may travel unseen: the clips' own walk creeps 0.11.
const CREEP: f32 = 0.15;
/// Frames a slide is summed over: half a second, whatever walk the transition holds.
const SLIDE_FRAMES: usize = 30;
/// Height of a sole on the floor, units.
const SOLE_MAX: f32 = 5.5;
/// Share of the leg's length the hip keeps above the ankle in a pose that stands.
const STANDING_SHARE: f32 = 0.55;
/// Both feet faster than this, units a frame, ride on something.
const RIDDEN: f32 = 0.6;
/// Frames after the last event in which a stall is looked for: later ones are the clip's own pauses.
const STALL_FRAMES: usize = 14;
/// Frames before the first event that show how fast she was.
const LEAD_FRAMES: usize = 6;
/// Cells of [`PoseBook`] per unit of a bone's direction.
const CELLS: f32 = 12.0;
/// A pose is looked up in every second frame.
const POSE_EVERY: usize = 2;
/// Points each limb is sampled at for the distance between two.
const LIMB_POINTS: usize = 5;

/// The bones the flaws are read from.
pub(super) struct Anatomy {
    hips: usize,
    chest: usize,
    head: usize,
    /// Upper arm, forearm, hand and the tips of the fingers.
    arms: [[usize; 4]; 2],
    /// Thigh, shin, ankle, ball and the end of the toes.
    legs: [[usize; 5]; 2],
}

/// The number of limbs a pose is split into, and the most values one has.
const LIMBS: usize = 5;
const LIMB_VALUES: usize = 9;
type Limb = [f32; LIMB_VALUES];

/// Every pose of every limb the ordinary motion of the clips shows, in cells of `1 /` [`CELLS`].
#[derive(Clone, Default)]
pub(super) struct PoseBook {
    cells: [HashSet<[i8; LIMB_VALUES]>; LIMBS],
}

impl PoseBook {
    fn add(&mut self, limbs: &[Limb; LIMBS]) {
        for (cells, limb) in self.cells.iter_mut().zip(limbs) {
            cells.insert(limb.map(|value| (value * CELLS).round() as i8));
        }
    }

    pub(super) fn merge(&mut self, other: &Self) {
        for (mine, other) in self.cells.iter_mut().zip(&other.cells) {
            mine.extend(other);
        }
    }

    /// The book in a form that is quick to search.
    pub(super) fn bound(&self) -> BoundBook {
        BoundBook {
            limbs: self
                .cells
                .each_ref()
                .map(|cells| cells.iter().map(|cell| cell.map(|value| f32::from(value) / CELLS)).collect()),
        }
    }
}

/// A [`PoseBook`] to look poses up in.
pub(super) struct BoundBook {
    limbs: [Vec<Limb>; LIMBS],
}

impl BoundBook {
    /// How far `limb` of kind `kind` is from the nearest pose in the book; 0 with an empty book.
    fn far(&self, kind: usize, limb: &Limb) -> f32 {
        let nearest = self.limbs[kind]
            .iter()
            .map(|known| known.iter().zip(limb).map(|(a, b)| (a - b) * (a - b)).sum::<f32>())
            .fold(f32::INFINITY, f32::min);
        if nearest.is_finite() { nearest.sqrt() } else { 0.0 }
    }
}

/// A pose to look at: world joint positions of one frame.
#[derive(Clone, Copy)]
struct Pose<'a>(&'a [Vec3]);

fn unit(v: Vec3) -> Vec3 {
    scale(v, 1.0 / length(v).max(1e-6))
}

fn flat(v: Vec3) -> Vec3 {
    [v[0], 0.0, v[2]]
}

/// The least distance between two limbs, each a line from one joint to another.
fn between(a: [Vec3; 2], b: [Vec3; 2]) -> f32 {
    let point = |limb: [Vec3; 2], index: usize| {
        let share = index as f32 / (LIMB_POINTS - 1) as f32;
        add(scale(limb[0], 1.0 - share), scale(limb[1], share))
    };
    let mut nearest = f32::INFINITY;
    for i in 0..LIMB_POINTS {
        for j in 0..LIMB_POINTS {
            nearest = nearest.min(length(sub(point(a, i), point(b, j))));
        }
    }
    nearest
}

/// The pairs of limbs that may pass through each other, and the distance under which they touch, units.
const TOUCHES: [f32; 7] = [5.0, 7.0, 9.0, 9.0, 5.0, 6.0, 6.0];

impl Anatomy {
    /// The anatomy of a pose with the bones `names`; `None` for a body that lacks one of the game's own.
    pub(super) fn new(names: &[String]) -> Option<Self> {
        let index = |name: &str| names.iter().position(|bone| bone == name);
        let arm = |side: char| {
            Some([
                index(&format!("ude{side}1"))?,
                index(&format!("ude{side}2"))?,
                index(&format!("te{side}"))?,
                index(&format!("te{side}_e"))?,
            ])
        };
        let leg = |side: char| {
            Some([
                index(&format!("leg{side}1"))?,
                index(&format!("Leg{side}2"))?,
                index(&format!("ashi{side}1"))?,
                index(&format!("ashi{side}2"))?,
                index(&format!("ashi{side}_e"))?,
            ])
        };
        Some(Self {
            hips: index("koshi")?,
            chest: index("spine2")?,
            head: index("head")?,
            arms: [arm('L')?, arm('R')?],
            legs: [leg('L')?, leg('R')?],
        })
    }

    /// The leg of the body in `pose` over the game's own.
    fn size(&self, pose: Pose<'_>) -> f32 {
        let [hip, knee, ankle, ..] = self.legs[0].map(|joint| pose.0[joint]);
        ((length(sub(knee, hip)) + length(sub(ankle, knee))) / GAME_LEG).max(1e-3)
    }

    /// The directions of the bones of every limb in the frame of the hips: both arms, both legs, then the head and how upright
    /// she is.
    fn limbs(&self, pose: Pose<'_>) -> [Limb; LIMBS] {
        let at = |bone: usize| pose.0[bone];
        let up = unit(sub(at(self.chest), at(self.hips)));
        let across = sub(at(self.legs[0][0]), at(self.legs[1][0]));
        let side = unit(sub(across, scale(up, dot(across, up))));
        let front = cross(side, up);
        let own = |v: Vec3| [dot(v, side), dot(v, up), dot(v, front)];
        let chain = |joints: &[usize]| {
            let mut limb = [0.0; LIMB_VALUES];
            for (values, pair) in limb.as_chunks_mut::<3>().0.iter_mut().zip(joints.windows(2)) {
                values.copy_from_slice(&own(unit(sub(at(pair[1]), at(pair[0])))));
            }
            limb
        };
        let mut trunk = [0.0; LIMB_VALUES];
        trunk[..3].copy_from_slice(&own(unit(sub(at(self.head), at(self.chest)))));
        trunk[3..6].copy_from_slice(&own([0.0, 1.0, 0.0]));
        [
            chain(&self.arms[0][..3]),
            chain(&self.arms[1][..3]),
            chain(&self.legs[0][..4]),
            chain(&self.legs[1][..4]),
            trunk,
        ]
    }

    pub(super) fn note(&self, trace: &Trace, frame: usize, book: &mut PoseBook) {
        book.add(&self.limbs(presented(trace, frame)));
    }

    /// The height of the lower end of each foot.
    fn soles(&self, pose: Pose<'_>) -> [f32; 2] {
        self.legs.map(|leg| pose.0[leg[3]][1].min(pose.0[leg[4]][1]))
    }

    fn stands(&self, pose: Pose<'_>, size: f32) -> bool {
        let soles = self.soles(pose);
        self.legs.iter().zip(soles).all(|(leg, sole)| {
            sole < SOLE_MAX * size && pose.0[leg[0]][1] - pose.0[leg[2]][1] > STANDING_SHARE * GAME_LEG * size
        })
    }

    /// The least distance between the lines of the feet.
    fn feet_apart(&self, pose: Pose<'_>) -> f32 {
        let line = |leg: &[usize; 5]| [pose.0[leg[2]], pose.0[leg[4]]];
        between(line(&self.legs[0]), line(&self.legs[1]))
    }

    /// How far each pair of [`TOUCHES`] is apart: the shins, the thighs, each arm and the trunk, the arms, each arm and its thigh.
    fn limbs_apart(&self, pose: Pose<'_>) -> [f32; 7] {
        let line = |from: usize, to: usize| [pose.0[from], pose.0[to]];
        let (legs, arms) = (&self.legs, &self.arms);
        let trunk = line(self.hips, self.chest);
        let forearm = |side: usize| line(arms[side][1], arms[side][3]);
        let thigh = |side: usize| line(legs[side][0], legs[side][1]);
        [
            between(line(legs[0][1], legs[0][2]), line(legs[1][1], legs[1][2])),
            between(thigh(0), thigh(1)),
            between(forearm(0), trunk),
            between(forearm(1), trunk),
            between(forearm(0), forearm(1)),
            between(forearm(0), thigh(0)),
            between(forearm(1), thigh(1)),
        ]
    }

    /// How far the hips are out from between the feet, from above.
    fn lean(&self, pose: Pose<'_>) -> f32 {
        let hips = flat(pose.0[self.hips]);
        let between = [0, 2].map(|axis| {
            let feet = self.legs.iter().flat_map(|leg| [pose.0[leg[2]][axis], pose.0[leg[3]][axis]]);
            let (low, high) =
                feet.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), at| (low.min(at), high.max(at)));
            hips[axis] - hips[axis].clamp(low, high)
        });
        between[0].hypot(between[1])
    }

    /// The speed of the whole body between two poses, units a frame: the root mean square of her joints.
    fn speed(&self, before: Pose<'_>, now: Pose<'_>) -> f32 {
        let joints = [self.hips, self.head]
            .into_iter()
            .chain(self.arms.iter().flat_map(|arm| [arm[1], arm[2]]))
            .chain(self.legs.iter().flat_map(|leg| [leg[1], leg[2]]));
        let (sum, count) = joints.fold((0.0, 0), |(sum, count), joint| {
            (sum + length(sub(now.0[joint], before.0[joint])).powi(2), count + 1)
        });
        (sum / count as f32).sqrt()
    }

    /// The flaws of the transition whose events lie in `start..=last`, watched until the frame `end`, of the poses `pose` gives;
    /// `own` gives those of the clips.
    fn flaws<'a>(
        &self,
        pose: impl Fn(usize) -> Pose<'a>,
        own: impl Fn(usize) -> Pose<'a>,
        (start, last, end): (usize, usize, usize),
        book: Option<&BoundBook>,
    ) -> Looks {
        let mut looks: Looks = [0.0; FLAW_COUNT];
        let before = start - 1;
        let size = self.size(pose(before));
        let ends = |of: &dyn Fn(Pose<'a>) -> f32| [of(pose(before)), of(pose(end))];
        let balls = |frame: usize| self.legs.map(|leg| flat(pose(frame).0[leg[3]]));
        let steps = |frame: usize| {
            let (now, before) = (balls(frame), balls(frame - 1));
            [0, 1].map(|foot| length(sub(now[foot], before[foot])))
        };
        let rides = |frame: usize| steps(frame).iter().all(|step| *step > RIDDEN * size);
        let stands = [before, end].iter().all(|&frame| self.stands(pose(frame), size)) && !rides(before) && !rides(end);
        if stands {
            let (apart, lean) = (|pose| self.feet_apart(pose), |pose| self.lean(pose));
            let [near, far] = ends(&apart);
            let allowed = near.min(far).min(FEET_APART * size);
            let leant = ends(&lean).into_iter().fold(0.0, f32::max);
            // The slide of each frame, as the sum up to it.
            let mut slid_to = vec![0.0_f32];
            for frame in start..=end {
                let (soles, steps) = (self.soles(pose(frame)), steps(frame));
                let standing = [0, 1].into_iter().filter(|&foot| soles[foot] < SOLE_MAX * size).map(|foot| steps[foot]);
                let slid = standing.fold(f32::INFINITY, f32::min);
                let slid = if slid.is_finite() { (slid - CREEP * size).max(0.0) } else { 0.0 };
                let sum = slid_to[slid_to.len() - 1] + slid;
                slid_to.push(sum);
                looks[SLIDE] = looks[SLIDE].max(sum - slid_to[slid_to.len().saturating_sub(SLIDE_FRAMES + 1)]);
                let alone = frame > last;
                let allowed = if alone { allowed.min(self.feet_apart(own(frame))) } else { allowed };
                let leant = if alone { leant.max(self.lean(own(frame))) } else { leant };
                looks[CROSSED] = looks[CROSSED].max(allowed - self.feet_apart(pose(frame)));
                looks[UNBALANCED] = looks[UNBALANCED].max(self.lean(pose(frame)) - leant);
            }
        }
        let depth = |pose| self.soles(pose).into_iter().fold(f32::INFINITY, f32::min);
        let floor = ends(&depth).into_iter().fold(0.0, f32::min);
        let apart = [before, end].map(|frame| self.limbs_apart(pose(frame)));
        for frame in start..=end {
            let alone = (frame > last).then(|| own(frame));
            looks[SUNK] = looks[SUNK].max(alone.map_or(floor, |own| floor.min(depth(own))) - depth(pose(frame)));
            let clip = alone.map(|own| self.limbs_apart(own));
            for (pair, now) in self.limbs_apart(pose(frame)).into_iter().enumerate() {
                let ends = apart[0][pair].min(apart[1][pair]).min(TOUCHES[pair] * size);
                looks[PIERCED] = looks[PIERCED].max(clip.map_or(ends, |clip| ends.min(clip[pair])) - now);
            }
        }
        if let Some(book) = book {
            let far = |frame: usize| {
                let limbs = self.limbs(pose(frame));
                std::array::from_fn::<f32, LIMBS, _>(|kind| book.far(kind, &limbs[kind]))
            };
            let known = [before, end].map(far);
            for frame in (start..end).step_by(POSE_EVERY) {
                for (kind, now) in far(frame).into_iter().enumerate() {
                    looks[STRANGE] = looks[STRANGE].max(now - known[0][kind].max(known[1][kind]));
                }
            }
        }
        let first = start.saturating_sub(LEAD_FRAMES).max(1);
        let speeds: Vec<f32> = (first..=(last + STALL_FRAMES).min(end))
            .map(|frame| self.speed(pose(frame - 1), pose(frame)))
            .collect::<Vec<_>>()
            .windows(3)
            .map(|near| near.iter().sum::<f32>() / 3.0)
            .collect();
        // What she rides stops to turn.
        looks[STALLED] = if rides(before) || rides(end) { 0.0 } else { stall(&speeds) };
        for (look, scaled) in looks.iter_mut().zip(SCALED) {
            if scaled {
                *look /= size;
            }
        }
        looks
    }

    /// The flaws of a transition as presented and in the source ([`Self::flaws`]).
    pub(super) fn judge(&self, trace: &Trace, frames: (usize, usize, usize), book: Option<&BoundBook>) -> [Looks; 2] {
        let source = |frame: usize| Pose(&trace.twp[trace.at(frame, 0)..trace.at(frame + 1, 0)]);
        [self.flaws(|frame| presented(trace, frame), source, frames, book), self.flaws(source, source, frames, book)]
    }
}

fn presented(trace: &Trace, frame: usize) -> Pose<'_> {
    Pose(&trace.wp[trace.at(frame, 0)..trace.at(frame + 1, 0)])
}

/// The deepest valley of `speeds`: how far one lies below both a moment before and a moment after it.
fn stall(speeds: &[f32]) -> f32 {
    let mut after = vec![0.0_f32; speeds.len() + 1];
    for (index, speed) in speeds.iter().enumerate().rev() {
        after[index] = after[index + 1].max(*speed);
    }
    let mut before = 0.0_f32;
    let mut deepest = 0.0_f32;
    for (index, &speed) in speeds.iter().enumerate() {
        before = before.max(speed);
        deepest = deepest.max(before.min(after[index]) - speed);
    }
    deepest
}

/// Whether the presentation shows `flaw` more than it may: over the limit, and not merely what is left of a flaw of the source it
/// took more than half away of.
pub(super) fn flawed([presented, source]: &[Looks; 2], flaw: usize) -> bool {
    presented[flaw] > LIMITS[flaw] && presented[flaw] > 0.5 * source[flaw]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body standing at `x`, `z`: hips at 72, feet 15 apart, arms at the sides.
    fn standing(x: f32, z: f32) -> Vec<Vec3> {
        let mut joints = vec![[x, 72.0, z], [x, 95.0, z], [x, 115.0, z]];
        for side in [1.0, -1.0] {
            joints.extend([90.0, 72.0, 55.0, 48.0].map(|y| [x + side * 18.0, y, z]));
        }
        for side in [1.0, -1.0] {
            let at = x + side * 7.5;
            joints.extend([[at, 68.0, z], [at, 38.0, z + 0.5], [at, 7.5, z], [at, 0.0, z + 13.0], [at, 0.0, z + 20.0]]);
        }
        joints
    }

    const BODY: Anatomy = Anatomy {
        hips: 0,
        chest: 1,
        head: 2,
        arms: [[3, 4, 5, 6], [7, 8, 9, 10]],
        legs: [[11, 12, 13, 14, 15], [16, 17, 18, 19, 20]],
    };
    const LEFT_FOOT: std::ops::RangeInclusive<usize> = 13..=15;

    fn watch(frames: &[Vec<Vec3>], book: Option<&BoundBook>) -> Looks {
        let still = standing(0.0, 0.0);
        BODY.flaws(|frame| Pose(&frames[frame]), |_| Pose(&still), (8, 10, frames.len() - 1), book)
    }

    #[test]
    fn a_body_that_stands_still_has_no_flaw() {
        let mut book = PoseBook::default();
        book.add(&BODY.limbs(Pose(&standing(0.0, 0.0))));
        assert_eq!(watch(&vec![standing(0.0, 0.0); 40], Some(&book.bound())), [0.0; FLAW_COUNT]);
    }

    /// Both feet on the floor while the body moves is a slide; one foot lifted at a time is a step.
    #[test]
    fn feet_that_glide_slide_and_feet_that_step_do_not() {
        let glide: Vec<_> = (0..40).map(|frame| standing((frame as f32 - 8.0).clamp(0.0, 20.0), 0.0)).collect();
        let slide = watch(&glide, None)[SLIDE];
        assert!((16.0..20.0).contains(&slide), "20 units but for the unseen creep: {slide}");
        let stepped: Vec<_> = (0..40)
            .map(|frame| {
                let far = |from: f32| ((frame as f32 - from) * 2.0).clamp(0.0, 20.0);
                let (left, right) = (far(8.0), far(18.0));
                let mut body = standing(0.5 * (left + right), 0.0);
                for (leg, to) in BODY.legs.iter().zip([left, right]) {
                    for &joint in &leg[2..] {
                        body[joint][0] += to - 0.5 * (left + right);
                        body[joint][1] += if to > 0.0 && to < 20.0 { 6.0 } else { 0.0 };
                    }
                }
                body
            })
            .collect();
        assert!(watch(&stepped, None)[SLIDE] < 0.1, "{:?}", watch(&stepped, None));
    }

    #[test]
    fn a_foot_through_the_other_is_crossed() {
        let frames: Vec<_> = (0..40)
            .map(|frame| {
                let mut body = standing(0.0, 0.0);
                if (15..20).contains(&frame) {
                    body[13..=15].iter_mut().for_each(|joint| joint[0] -= 14.0);
                }
                body
            })
            .collect();
        assert_eq!(LEFT_FOOT, 13..=15);
        assert!(flawed(&[watch(&frames, None), [0.0; FLAW_COUNT]], CROSSED), "{:?}", watch(&frames, None));
    }

    #[test]
    fn a_hand_through_the_belly_is_pierced_and_strange() {
        let mut book = PoseBook::default();
        book.add(&BODY.limbs(Pose(&standing(0.0, 0.0))));
        let frames: Vec<_> = (0..40)
            .map(|frame| {
                let mut body = standing(0.0, 0.0);
                if (15..25).contains(&frame) {
                    body[5] = [2.0, 80.0, 0.0];
                    body[6] = [-3.0, 80.0, 0.0];
                }
                body
            })
            .collect();
        let looks = watch(&frames, Some(&book.bound()));
        assert!(
            flawed(&[looks, [0.0; FLAW_COUNT]], PIERCED) && flawed(&[looks, [0.0; FLAW_COUNT]], STRANGE),
            "{looks:?}"
        );
    }

    /// One bell of speed is a movement; a body that stops half way and goes on is two.
    #[test]
    fn a_stop_half_way_is_a_stall() {
        let travel = |rate: fn(usize) -> f32| {
            let mut x = 0.0;
            (0..40)
                .map(|frame| {
                    x += rate(frame);
                    // She leans: with the feet along she would be riding on something.
                    let mut body = standing(0.0, 0.0);
                    body[..=10].iter_mut().for_each(|joint| joint[0] += x);
                    body
                })
                .collect::<Vec<_>>()
        };
        let bell = travel(|frame| (4.0 - (frame as f32 - 14.0).abs()).max(0.0));
        assert!(watch(&bell, None)[STALLED] < 0.01, "{:?}", watch(&bell, None));
        let halting = travel(|frame| if (4..12).contains(&frame) || (18..24).contains(&frame) { 3.0 } else { 0.0 });
        assert!(watch(&halting, None)[STALLED] > 2.0, "{:?}", watch(&halting, None));
    }

    #[test]
    fn the_same_flaw_of_a_larger_body_measures_the_same() {
        let frames: Vec<_> = (0..40)
            .map(|frame| {
                let mut body = standing(0.0, 0.0);
                if (15..20).contains(&frame) {
                    body[13..=15].iter_mut().for_each(|joint| joint[0] -= 14.0);
                }
                body
            })
            .collect();
        let grown: Vec<Vec<Vec3>> =
            frames.iter().map(|body| body.iter().map(|&joint| scale(joint, 1.5)).collect()).collect();
        let (own, large) = (watch(&frames, None), watch(&grown, None));
        assert!(own.iter().zip(large).all(|(a, b)| (a - b).abs() < 1e-2), "{own:?} {large:?}");
    }
}
