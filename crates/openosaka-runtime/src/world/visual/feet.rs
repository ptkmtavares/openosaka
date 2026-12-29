//! The feet of a transition: they step from where they stand to where the next clip wants them, instead of sliding there.
//!
//! The blend of the joints moves the body smoothly, but a foot at the end of three blending joints slides over the floor
//! for as long as they blend. This layer runs after it, on the presented words. At a boundary between two poses that both
//! stand on the floor it plans the feet: one is held where it stands while the other takes a step, then they swap. Which goes
//! first, how fast and how much the steps overlap is what slides least against the next 0.6 s of the clip. A held foot
//! stays on its ball and turns or lifts its heel, the toes flat, when the body leaves it behind; a stepping foot follows the
//! cubic of [`residual_at`] from its place and velocity to the foot of the source, which may itself be walking, and rises on
//! the way. A foot never passes through the other: it goes around it and, where its goal is taken by the other one, lands
//! beside it. A wide turn takes three steps: the first foot lands half way round. Either way the foot takes one step more
//! once the other has landed. The leg then reaches the foot with an analytic two-bone
//! solution in the plane its knee already bends in ([`solve`]).
//!
//! Between poses that do not both stand (a chair, the bed, a roll) nothing is planned: the leg is what the blend of the
//! joints shows, a foot still away from it returns to it without a jump, and the body is raised by what its legs would go
//! deeper into the floor than at either end ([`Feet::lift`]). With nothing planned and nothing left to
//! return the presented words are untouched, bit for bit, and all this layer does is remember them.
//!
//! Lengths are shares of the leg or units of the game's own body, scaled by the leg of the body at hand, and the floor is
//! where the gameplay instance stands, so a body, a clip or a stage of a mod is planned the same way.

use std::f32::consts::TAU;

use openosaka_core::math::{
    Mat4, Vec3, add, dot, inverse, length, local_matrix, multiply, scale, sub, transform_position,
};
use openosaka_sim::actor::{ChainPose, PoseWords};

use super::foot::{DETOUR_LOOKS, DETOUR_MAX, Foot, Phase, SETTLE_MS, Way};
use super::frames::WorldFrames;
use super::hermite::residual_at;
use super::leg::{
    ANKLE, BALL, Foothold, HELD_REACH, HIP, JOINTS, Places, Shape, TAUT, TOE, TWIST_FREE, bones, eased, rotate, solve,
    span, vector,
};
use super::quat::{Quat, conj, euler_to_quat, exp, mul};
use super::{FRAME_MS, MIN_VELOCITY_DT_MS, VisualEvent, VisualSample, rotation_of};

/// The joints of each leg from the hip down.
const LEGS: [[&str; JOINTS]; 2] =
    [["legL1", "LegL2", "ashiL1", "ashiL2", "ashiL_e"], ["legR1", "LegR2", "ashiR1", "ashiR2", "ashiR_e"]];

/// Length of the thigh and the shin of the game's own body, in units: the size every length below is given for.
const GAME_LEG: f32 = 61.5;
/// Height, in units, below which the sole touches the floor. The clips stand between -2 and 2.5 and the walk swings its
/// foot no higher than 5.3.
const FLOOR_MAX: f32 = 5.5;
/// How far a body that rolls over rises, in units, half of what she is thick, and how fast any is raised, units per millisecond.
const RISE_MAX: f32 = 6.0;
const RISE_SPEED: f32 = 1.2 / FRAME_MS;
/// How far below the floor the clips stand, and how far the floor gives way, in units.
const SUNK_MAX: f32 = 2.0;
/// Share of the leg's length the hip keeps above the foot in a pose that stands.
const STANDING_SHARE: f32 = 0.55;
/// A foot this close to its goal, in units and radians, settles without a step.
const STEP_MIN: f32 = 3.0;
const STEP_MIN_TURN: f32 = 0.3;
/// The least distance, in units, between the lines of two standing feet from the ankle to the toes: the clips never go
/// below 8.8 (measured over their standing and walking poses).
const FEET_APART: f32 = 8.5;
/// Hips turned farther than this from their goal, in radians, may go either way round.
const ABOUT_FACE: f32 = 2.6;
/// How fast a leg straighter than the pose it moves to draws in, units per millisecond.
const RELAX: f32 = 0.2 / FRAME_MS;
/// The fastest a held foot raises its heel, radians per millisecond.
const HEEL_SPEED: f64 = 0.09 / FRAME_MS as f64;
/// A foot of the source faster than this, in units per millisecond, is in the air.
const SWINGING: f32 = 0.5 / FRAME_MS;

/// The words of the nodes of [`Feet::nodes`] as presented in an update.
#[derive(Default)]
struct Past {
    words: Vec<[f32; 9]>,
    instance: [f32; 9],
}

/// The planner and solver of both feet.
pub(in crate::world) struct Feet {
    /// The transforms from the model root down to the hips, then those of each leg.
    nodes: Vec<usize>,
    /// How many of them are above the legs.
    trunk: usize,
    /// The slot in `nodes` of the skeletal root, whose scale the scene fixes.
    root: usize,
    legs: [[usize; JOINTS]; 2],
    feet: [Foot; 2],
    /// The leg of this body over the game's own ([`GAME_LEG`]).
    size: f32,
    /// The last two updates as presented, the newest first; how many of them hold a pose, and the time between them.
    past: [Past; 2],
    known: usize,
    past_ms: f32,
    /// `feet` is behind `past`: the last updates had nothing to do.
    behind: bool,
    /// The joints carry the feet from one pose to another and may swing them through the floor: they are held above it until the
    /// blend ends.
    guarded: bool,
    /// The lowest a leg may go until then, over the floor, and how far the body was lifted for it in the last update.
    lowest: f32,
    lifted: f32,
    /// The height of the hips over the floor where the blend started.
    started: f32,
    /// The pose a plan looks ahead at, kept to allocate nothing.
    ahead: PoseWords,
}

/// Writes over a pose what the clip on its way in poses so many frames after its start; `false` for a clip without a pose.
pub(in crate::world) type Ahead<'a> = dyn Fn(f32, &mut PoseWords) -> bool + 'a;

/// What the feet read of an update.
pub(in crate::world) struct FeetStep<'a> {
    /// The pose the presentation moves to.
    pub(in crate::world) source: &'a PoseWords,
    /// The presented gameplay instance.
    pub(in crate::world) instance: &'a [f32; 9],
    pub(in crate::world) event: VisualEvent,
    /// This boundary is where a source held still starts to move: the feet are already on their way to it.
    pub(in crate::world) starts: bool,
    /// Frames the source is still held for.
    pub(in crate::world) still: f32,
    /// The turn the hips' blend started with, radians, and how long it takes, milliseconds.
    pub(in crate::world) turn: f32,
    pub(in crate::world) turns_ms: f32,
    /// The joints show the source: no blend runs.
    pub(in crate::world) settled: bool,
    pub(in crate::world) dt_ms: f32,
}

impl Feet {
    /// The feet of `pose`; `None` for a body without the legs of the game's own.
    pub(in crate::world) fn new(pose: &ChainPose<'_>) -> Option<Self> {
        let mut legs = [[0; JOINTS]; 2];
        for (bones, names) in legs.iter_mut().zip(LEGS) {
            for (bone, name) in bones.iter_mut().zip(names) {
                *bone = pose.index_of(name)?;
            }
            // The solution turns the thigh, the shin, the ankle and the ball one inside the other.
            if !bones.windows(2).all(|pair| pose.parent(pair[1]) == Some(pair[0])) {
                return None;
            }
        }
        let hips = pose.parent(legs[0][HIP])?;
        if pose.parent(legs[1][HIP]) != Some(hips) {
            return None;
        }
        let mut nodes = vec![hips];
        while let Some(parent) = pose.parent(nodes[nodes.len() - 1]) {
            nodes.push(parent);
        }
        nodes.reverse();
        let trunk = nodes.len();
        let root = pose.index_of("osakaRoot")?;
        let root = nodes.iter().position(|&node| node == root)?;
        nodes.extend(legs.as_flattened());
        let mut feet = Self {
            nodes,
            trunk,
            root,
            legs,
            feet: [Foot::new(), Foot::new()],
            size: 1.0,
            past: [Past::default(), Past::default()],
            known: 0,
            past_ms: 0.0,
            behind: false,
            guarded: false,
            lowest: 0.0,
            lifted: 0.0,
            started: 0.0,
            ahead: PoseWords::default(),
        };
        let still = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let places = feet.places(|slot| *pose.osaka()[feet.nodes[slot]].scalars(), &still);
        feet.size = bones(&places[0]).iter().sum::<f32>() / GAME_LEG;
        (feet.size > 0.0).then_some(feet)
    }

    /// The scalars of `slot` in [`Self::nodes`] that place what hangs from it.
    fn placing(&self, slot: usize, mut scalars: [f32; 9]) -> [f32; 9] {
        if slot == self.root {
            scalars[6..9].copy_from_slice(&openosaka_content::OSAKA_ROOT_SCALE);
        }
        scalars
    }

    /// World positions of the joints of both legs under `instance`; `words` gives the scalars of a slot of [`Self::nodes`].
    fn places(&self, words: impl Fn(usize) -> [f32; 9], instance: &[f32; 9]) -> [Places; 2] {
        let mut hips: Mat4 = local_matrix(instance);
        for slot in 0..self.trunk {
            hips = multiply(&local_matrix(&self.placing(slot, words(slot))), &hips);
        }
        [0, 1].map(|leg| {
            let mut places = [[0.0; 3]; JOINTS];
            let mut parent = hips;
            for (joint, place) in places.iter_mut().enumerate() {
                let scalars = words(self.trunk + leg * JOINTS + joint);
                if joint == TOE {
                    *place = transform_position([scalars[0], scalars[1], scalars[2]], &parent);
                } else {
                    parent = multiply(&local_matrix(&scalars), &parent);
                    *place = [parent[12], parent[13], parent[14]];
                }
            }
            places
        })
    }

    /// The joints and the footholds of a presented update.
    fn recalled(&self, past: &Past) -> ([Places; 2], [Foothold; 2]) {
        let turn = |parent: &Quat, slot: usize| mul(parent, &euler_to_quat(&rotation_of(&past.words[slot])));
        let hips =
            (0..self.trunk).fold(euler_to_quat(&rotation_of(&past.instance)), |parent, slot| turn(&parent, slot));
        let places = self.places(|slot| past.words[slot], &past.instance);
        let feet = [0, 1].map(|leg| {
            let first = self.trunk + leg * JOINTS;
            let ankle = (first..=first + ANKLE).fold(hips, |parent, slot| turn(&parent, slot));
            Foothold { ball: places[leg][BALL], turns: [ankle, turn(&ankle, first + BALL)] }
        });
        (places, feet)
    }

    /// Brings the feet up to the last update after updates in which they had nothing to do.
    fn catch_up(&mut self) {
        if !std::mem::take(&mut self.behind) || self.known == 0 {
            return;
        }
        let floor = self.past[0].instance[1];
        let (places, now) = self.recalled(&self.past[0]);
        let before = (self.known > 1 && self.past_ms >= MIN_VELOCITY_DT_MS).then(|| self.recalled(&self.past[1]).1);
        for (leg, foot) in self.feet.iter_mut().enumerate() {
            (foot.shown, foot.goal) = (now[leg], now[leg]);
            foot.shape = Shape::new(&places[leg], &now[leg].turns[0]);
            foot.stood = stands(&places[leg], floor, self.size);
            foot.spanned = span(&places[leg]);
            foot.speed = before.map_or([[0.0; 3]; 3], |before| {
                now[leg].off_goal(&before[leg]).map(|part| scale(part, 1.0 / self.past_ms))
            });
        }
    }

    /// Whether the feet have nothing to do for as long as nothing blends: an update then only has to be remembered.
    pub(in crate::world) fn rests(&self) -> bool {
        self.behind && self.idles()
    }

    fn idles(&self) -> bool {
        !self.guarded && self.lifted == 0.0 && self.feet.iter().all(Foot::idle)
    }

    /// Remembers what an update presented: `words` gives the scalars of a node.
    pub(in crate::world) fn remember(&mut self, words: impl Fn(usize) -> [f32; 9], instance: &[f32; 9], dt_ms: f32) {
        self.past.swap(0, 1);
        let past = &mut self.past[0];
        past.words.clear();
        past.words.extend(self.nodes.iter().map(|&node| words(node)));
        past.instance = *instance;
        (self.known, self.past_ms) = ((self.known + 1).min(2), dt_ms);
    }

    /// Moves the legs of the presented `samples` so that the feet step or stand (see the module), and remembers them.
    /// `frames` holds the world orientations of this update, before the feet.
    /// `ahead` tells the plan what the source does next.
    pub(in crate::world) fn present(
        &mut self,
        pose: &ChainPose<'_>,
        frames: &WorldFrames,
        step: &FeetStep<'_>,
        ahead: &Ahead<'_>,
        samples: &mut [VisualSample],
    ) {
        self.guarded &= !step.settled;
        if step.event == VisualEvent::Reset {
            for (foot, nodes) in self.feet.iter_mut().zip(&self.legs) {
                for &node in &nodes[..=BALL] {
                    samples[node].written |= foot.solved;
                }
                (foot.phase, foot.short, foot.solved) = (Phase::Following, [[0.0; 3]; 3], false);
                foot.to_source = true;
            }
            (self.known, self.behind) = (0, true);
            // The words of a reset go out whole.
            samples[self.nodes[self.trunk - 1]].written |= self.lifted > 0.0;
            self.lifted = 0.0;
        } else if step.event == VisualEvent::Continue && self.idles() {
            self.behind = true;
        } else {
            self.catch_up();
            self.advance(pose, frames, step, ahead, samples);
        }
        self.remember(|node| samples[node].scalars, step.instance, step.dt_ms);
    }

    /// Whether the body is raised over where the blend has it.
    pub(in crate::world) fn lifts(&self) -> bool {
        self.lifted > 0.0
    }

    /// An update in which the feet have something to do.
    fn advance(
        &mut self,
        pose: &ChainPose<'_>,
        frames: &WorldFrames,
        step: &FeetStep<'_>,
        ahead: &Ahead<'_>,
        samples: &mut [VisualSample],
    ) {
        let mut blended = self.places(|slot| samples[self.nodes[slot]].scalars, step.instance);
        let source = self.places(|slot| step.source.scalars[self.nodes[slot]], &step.source.instance);
        let lifted = self.lift(step, &source, &blended, samples);
        for place in blended.iter_mut().flatten() {
            place[1] += lifted;
        }
        let goals = [0, 1].map(|leg| {
            let [.., ankle, ball, _] = self.legs[leg];
            let of = |places: &Places, turns: [&Quat; 2]| Foothold { ball: places[BALL], turns: turns.map(|q| *q) };
            (
                of(&source[leg], [frames.source(ankle), frames.source(ball)]),
                of(&blended[leg], [frames.presented(ankle), frames.presented(ball)]),
            )
        });
        for (leg, foot) in self.feet.iter_mut().enumerate() {
            foot.shape = Shape::new(&blended[leg], &goals[leg].1.turns[0]);
        }
        // The feet of the source are as far apart as this body puts them.
        let shapes = [0, 1].map(|leg| self.feet[leg].shape);
        let apart = goals[0].0.apart(&shapes[0], &goals[1].0, &shapes[1]).1.min(FEET_APART * self.size);
        let hips = self.nodes[self.trunk - 1];
        // How far the hips are from their goal, the way they go: half way round is as near either way.
        let nearest = vector(&mul(frames.presented(hips), &conj(frames.source(hips))))[1];
        let left = if nearest.abs() > ABOUT_FACE && nearest * step.turn < 0.0 {
            nearest - TAU.copysign(nearest)
        } else {
            nearest
        };
        if step.starts {
            for (foot, (source, blended)) in self.feet.iter_mut().zip(&goals) {
                // A foot the joints carry picks the velocity up with them.
                if foot.to_source || !foot.idle() {
                    foot.pick_up(if foot.to_source { source } else { blended }, left, step.dt_ms);
                }
            }
        } else if step.event == VisualEvent::Boundary {
            self.plan(step, ahead, &source, &goals, left, apart);
        }
        let still = step.event != VisualEvent::Continue;
        let timed = step.dt_ms >= MIN_VELOCITY_DT_MS;
        let aims = [0, 1].map(|leg| {
            let foot = &self.feet[leg];
            let goal = if foot.to_source { goals[leg].0 } else { goals[leg].1 };
            let speed = if still || !timed {
                [[0.0; 3]; 3]
            } else {
                goal.off_goal(&foot.goal).map(|part| scale(part, 1.0 / step.dt_ms))
            };
            (goal, speed)
        });
        let resting =
            |foot: &Foot, speed: &[Vec3; 3]| foot.phase == Phase::Following && length(speed[0]) < SWINGING * self.size;
        let rests = [0, 1].map(|leg| resting(&self.feet[leg], &aims[leg].1));
        // A foot that leaves in this update looks where the clip takes its goal meanwhile.
        let leaves = !still
            && self.feet.iter().any(|foot| match foot.phase {
                Phase::Held { left_ms } => left_ms <= step.dt_ms,
                _ => foot.short != [[0.0; 3]; 3] && rests == [true, true],
            });
        let future = leaves.then(|| {
            let mut future = [Look::default(); LOOKS];
            self.look_ahead(step.source, step.still, ahead, &source, &mut future);
            future
        });
        for leg in [0, 1] {
            let places = &blended[leg];
            let (goal, goal_speed) = aims[leg];
            let other = self.feet[1 - leg].shown;
            let foot = &mut self.feet[leg];
            if !still {
                foot.taut = (foot.taut - RELAX * self.size * step.dt_ms).max(bones(places).iter().sum::<f32>() * TAUT);
            }
            let shown = match foot.phase {
                Phase::Following => {
                    let shown = foot.aim(&goal);
                    if foot.short != [[0.0; 3]; 3] && !still {
                        foot.shown = shown;
                        if !rests[leg] {
                            // The clip swings this foot: it lands where the clip has it.
                            (foot.short, foot.arch, foot.duration_ms) = ([[0.0; 3]; 3], [0.0; 3], SETTLE_MS);
                            foot.depart(&goal, left, goal_speed, goal_speed);
                        } else if rests[1 - leg] {
                            let (ms, lift) = Foot::stride(length(foot.short[0]), length(foot.short[1]), self.size);
                            foot.duration_ms = ms;
                            let way = way(
                                future.as_ref(),
                                leg,
                                (ms, [[0.0; 3]; 3]),
                                left,
                                [other; DETOUR_LOOKS + 1],
                                shapes[1 - leg],
                            );
                            foot.step(&goal, goal_speed, &way, apart, lift);
                            // The last step ends at the goal, whatever stands there.
                            foot.short = [[0.0; 3]; 3];
                            foot.depart(&goal, left, [[0.0; 3]; 3], goal_speed);
                        }
                    }
                    shown
                }
                Phase::Held { left_ms } => {
                    // The way the foot of the source would point under the presented hips.
                    let lead = mul(frames.presented(hips), &conj(frames.source(hips)));
                    let ahead = mul(&lead, &goals[leg].0.turns[0]);
                    if still {
                        (foot.twist, foot.heel) = (foot.shown.twist(&ahead).abs().max(TWIST_FREE), 0.0);
                    }
                    let twisted = foot.shown.twisted(&ahead, foot.twist);
                    let reach = bones(places).iter().sum::<f32>() * HELD_REACH;
                    let far = length(sub(twisted.ankle(&foot.shape), places[HIP]));
                    // A hip that would tear the heel up faster than a heel comes up takes the foot along.
                    let most = foot.heel + HEEL_SPEED * f64::from(step.dt_ms);
                    let (held, heel) =
                        twisted.heel_raised(&foot.shape, places[HIP], eased(far, foot.taut, reach), most);
                    foot.heel = heel;
                    let torn = !still && heel > 0.99 * most;
                    let reach = reach.max(foot.taut);
                    let left_ms = if still { left_ms } else { left_ms - step.dt_ms };
                    foot.phase = Phase::Held { left_ms };
                    if left_ms <= 0.0 || torn || length(sub(held.ankle(&foot.shape), places[HIP])) > reach {
                        (foot.shown, foot.taut) = (held, foot.spanned);
                        let way = way(
                            future.as_ref(),
                            leg,
                            (foot.duration_ms, [[0.0; 3]; 3]),
                            left,
                            [other; DETOUR_LOOKS + 1],
                            shapes[1 - leg],
                        );
                        foot.step(&goal, goal_speed, &way, apart, foot.arch[1]);
                    }
                    held
                }
                Phase::Moving => {
                    if !still {
                        if foot.pending && timed {
                            for (offset, goal) in foot.offset_speed.iter_mut().zip(goal_speed) {
                                *offset = sub(*offset, goal);
                            }
                            foot.pending = false;
                        }
                        foot.elapsed_ms += step.dt_ms;
                        foot.arched_ms += step.dt_ms;
                    }
                    if foot.elapsed_ms >= foot.duration_ms {
                        foot.phase = Phase::Following;
                    }
                    foot.moving(&goal)
                }
            };
            let floor = step.instance[1];
            let mut shown = shown;
            // The joints of a leg that does not stand have the foot: folded or along the floor, it would turn right round for a
            // foot that moves a little.
            let upright = upright(places, floor);
            if upright < 1.0 {
                let kept = shown.off_goal(&goals[leg].1).map(|part| scale(part, upright));
                shown = Foothold::at(&goals[leg].1, &kept);
            }
            if !still && timed {
                foot.speed = shown.off_goal(&foot.shown).map(|part| scale(part, 1.0 / step.dt_ms));
            }
            (foot.shown, foot.goal) = (shown, goal);
            let off = shown.off_goal(&goals[leg].1);
            let solved = length(off[0]) > SOLVE_MIN || off[1..].iter().any(|turn| length(*turn) > SOLVE_MIN_TURN);
            if solved {
                // A held foot has given its heel already. Another leg may reach as far as in the pose it moves to, and from as far
                // as it was it draws in little by little.
                let taut = match foot.phase {
                    Phase::Held { .. } => f32::INFINITY,
                    _ => span(if foot.to_source { &source[leg] } else { places }).max(foot.taut),
                };
                foot.spanned = solve(pose, frames, step.source, samples, &self.legs[leg], places, &shown, taut);
            } else {
                foot.spanned = span(places);
            }
            // The scene keeps the last words it was given: those of a solved leg must be written over once it is free.
            for &node in &self.legs[leg][..=BALL] {
                samples[node].written |= solved || foot.solved;
            }
            foot.solved = solved;
            foot.stood = stands(places, floor, self.size);
        }
    }

    /// Raises the presented body by what its legs would go deeper into the floor than at either end of the blend, and returns
    /// how far: legs that unfold push the body up, and one that rolls over rises.
    fn lift(
        &mut self,
        step: &FeetStep<'_>,
        source: &[Places; 2],
        blended: &[Places; 2],
        samples: &mut [VisualSample],
    ) -> f32 {
        let low =
            |places: &Places, floor: f32| places.iter().fold(f32::INFINITY, |low, place| low.min(place[1])) - floor;
        let of = |legs: &[Places; 2], floor: f32| low(&legs[0], floor).min(low(&legs[1], floor));
        let hip = |legs: &[Places; 2], floor: f32| 0.5 * (legs[0][HIP][1] + legs[1][HIP][1]) - floor;
        if step.event == VisualEvent::Boundary {
            self.started = hip(blended, step.instance[1]) + self.lifted;
            self.lowest = (of(blended, step.instance[1]) + self.lifted).min(0.0);
        }
        let lowest = self.lowest.min(of(source, step.source.instance[1]));
        let hips = self.nodes[self.trunk - 1];
        // The scene keeps the last words it was given: those of a lifted body must be written over.
        samples[hips].written |= self.lifted > 0.0;
        let wanted = if step.event == VisualEvent::Boundary {
            self.lifted
        } else if self.guarded {
            let needed = borne(lowest - of(blended, step.instance[1]), self.size);
            // Between two poses that sit the legs may unfold through the floor: she does not jump up for that.
            let highest = self.started.max(hip(source, step.source.instance[1])) + RISE_MAX * self.size;
            let room = (highest - hip(blended, step.instance[1])).max(0.0);
            eased(needed, 0.5 * room, room)
        } else {
            0.0
        };
        let most = RISE_SPEED * self.size * step.dt_ms;
        self.lifted = wanted.clamp(self.lifted - most, self.lifted + most);
        if self.lifted > 0.0 {
            let mut above: Mat4 = local_matrix(step.instance);
            for slot in 0..self.trunk - 1 {
                above = multiply(&local_matrix(&self.placing(slot, samples[self.nodes[slot]].scalars)), &above);
            }
            if let Ok(back) = inverse(&above) {
                let hips = &mut samples[hips];
                let mut place = transform_position([hips.scalars[0], hips.scalars[1], hips.scalars[2]], &above);
                place[1] += self.lifted;
                hips.scalars[..3].copy_from_slice(&transform_position(place, &back));
                hips.written = true;
            }
        }
        self.lifted
    }

    /// Decides at a boundary what each foot does to reach the pose `source`; `goals` are the footholds of the source and of
    /// the blend, `left` how far the hips are from their goal, in radians, and `apart` how near the feet may come.
    fn plan(
        &mut self,
        step: &FeetStep<'_>,
        ahead: &Ahead<'_>,
        source: &[Places; 2],
        goals: &[(Foothold, Foothold); 2],
        left: f32,
        apart: f32,
    ) {
        let floor = step.source.instance[1];
        let standing =
            source.iter().zip(&self.feet).all(|(places, foot)| stands(places, floor, self.size) && foot.stood);
        // Steps take her as far as steps go: farther than that the blend itself carries her, feet and all.
        let near = goals
            .iter()
            .zip(&self.feet)
            .all(|((source, _), foot)| length(sub(source.ball, foot.shown.ball)) < WAY_MAX * self.size);
        let planned = standing && near && {
            let mut future = [Look::default(); RIDE_LOOKS];
            // Where the clip carries her on something, its first moments move both feet at once.
            self.look_ahead(step.source, 0.0, ahead, source, &mut future);
            let ridden = RIDDEN * self.size;
            let carried = future.windows(2).all(|looks| {
                let moved = |leg: usize| length(sub(looks[1].balls[leg], looks[0].balls[leg]));
                moved(0).min(moved(1)) > ridden * LOOK_FRAMES * FRAME_MS
            });
            !carried && !self.feet.iter().all(|foot| length(foot.speed[0]) > ridden)
        };
        self.guarded = !planned;
        let mut need = [(0.0_f32, 0.0_f32); 2];
        for (leg, (foot, (source, blended))) in self.feet.iter_mut().zip(goals).enumerate() {
            foot.to_source = planned;
            foot.short = [[0.0; 3]; 3];
            foot.taut = foot.spanned;
            if !planned && foot.idle() {
                // It is where the joints have it, and their blend takes it on.
                foot.phase = Phase::Following;
                continue;
            }
            // The foot moves on through the boundary at its own velocity, as the joints do.
            foot.coast(step.dt_ms);
            let goal = if planned { source } else { blended };
            let [off, turn, _] = foot.offset_from(goal, left);
            need[leg] = (off[0].hypot(off[2]), length(turn));
            foot.duration_ms = SETTLE_MS;
            (foot.arch, foot.arched_ms, foot.arch_ms) = ([0.0; 3], 0.0, SETTLE_MS);
            foot.depart(goal, left, foot.speed, [[0.0; 3]; 3]);
            foot.pending = true;
        }
        if !need.iter().any(|&(far, turn)| planned && (far > STEP_MIN * self.size || turn > STEP_MIN_TURN)) {
            return;
        }
        let mut future = [Look::default(); LOOKS];
        self.look_ahead(step.source, step.still, ahead, source, &mut future);
        let hips = scale(add(source[0][HIP], source[1][HIP]), 0.5);
        // `to` turned back about the hips by a share of the turn.
        let back = |to: &Foothold, share: f32| {
            let turn = exp(&[0.0, f64::from(left * share), 0.0]);
            Foothold { ball: add(hips, rotate(&turn, sub(to.ball, hips))), turns: to.turns.map(|q| mul(&turn, &q)) }
        };
        // The share of the turn the hips have left `ms` from now.
        let unturned = |ms: f32| residual_at(1.0, 0.0, ms, step.turns_ms.max(FRAME_MS)).0;
        // The way from her right to her left `ms` from now.
        let across = |ms: f32| {
            let hips = sub(source[0][HIP], source[1][HIP]);
            let side = rotate(&exp(&[0.0, f64::from(left * unturned(ms)), 0.0]), [hips[0], 0.0, hips[2]]);
            scale(side, 1.0 / length(side).max(1e-3))
        };
        // What happens around the foot `first` when it leaves now for `ms` and the other one is held.
        let round = |first: usize, ms: f32| {
            let held = &self.feet[1 - first];
            let other = std::array::from_fn(|look| {
                let left = unturned(ms * look as f32 / DETOUR_LOOKS as f32);
                held.shown.twisted(&back(&goals[1 - first].0, left).turns[0], TWIST_FREE)
            });
            way(Some(&future), first, (ms, self.feet[first].speed), left, other, held.shape)
        };
        // Every way to take the steps, against what the source does meanwhile: the one that slides least is taken.
        let mut best: Option<Steps> = None;
        for first in [0, 1] {
            let (foot, held) = (&self.feet[first], &self.feet[1 - first]);
            let nominal = Foot::stride(need[first].0, need[first].1, self.size).0;
            let way = round(first, nominal);
            // To the goal, or to where the hips have it when the foot lands.
            let shares = [0.0, unturned(nominal)];
            for &share in &shares[..if left.abs() > WIDE_TURN { 2 } else { 1 }] {
                let goal = &goals[first].0;
                let (short, detour) = foot.clear(goal, &back(goal, share), &way, apart);
                let [off, turn, _] = foot.offset_from(&Foothold::at(goal, &short), left);
                let mut strides = need.map(|(far, turn)| Foot::stride(far, turn, self.size));
                strides[first] = Foot::stride(off[0].hypot(off[2]) + length(detour), length(turn), self.size);
                let base = length(detour) * AROUND_COST
                    + length(held.speed[0]) * HALT_MS
                    + if length(short[0]) > 0.0 { THIRD_STEP_COST * self.size } else { 0.0 };
                for pace in PACES {
                    let ms = strides.map(|(ms, _)| ms * pace);
                    for overlap in OVERLAPS {
                        let cost = self.slide(&future, &across, first, short[0], ms, overlap)
                            + (pace - 1.0).abs() * PACE_COST * self.size
                            + base;
                        if best.as_ref().is_none_or(|best| cost < best.cost) {
                            let lift = strides.map(|(_, lift)| lift);
                            best = Some(Steps { cost, first, share, ms, overlap, lift });
                        }
                    }
                }
            }
        }
        let Some(steps) = best else { return };
        let goal = &goals[steps.first].0;
        let (short, detour) = self.feet[steps.first].clear(
            goal,
            &back(goal, steps.share),
            &round(steps.first, steps.ms[steps.first]),
            apart,
        );
        for (leg, foot) in self.feet.iter_mut().enumerate() {
            (foot.duration_ms, foot.arch_ms) = (steps.ms[leg], steps.ms[leg]);
            foot.arch = [0.0, steps.lift[leg], 0.0];
        }
        let foot = &mut self.feet[steps.first];
        foot.short = short;
        let far = length(detour);
        foot.arch = add(foot.arch, scale(detour, if far > DETOUR_MAX { DETOUR_MAX / far } else { 1.0 }));
        foot.depart(goal, left, foot.speed, [[0.0; 3]; 3]);
        let held = &mut self.feet[1 - steps.first];
        held.phase = Phase::Held { left_ms: steps.ms[steps.first] * steps.overlap };
    }

    /// Where the balls and the hips of the source are over the time `future` covers, for a source held for `still` frames.
    fn look_ahead(
        &mut self,
        source: &PoseWords,
        still: f32,
        ahead: &Ahead<'_>,
        now: &[Places; 2],
        future: &mut [Look],
    ) {
        let mut pose = std::mem::take(&mut self.ahead);
        pose.scalars.clone_from(&source.scalars);
        pose.instance = source.instance;
        for (index, look) in future.iter_mut().enumerate() {
            let frames = index as f32 * LOOK_FRAMES - still;
            let places = if frames > 0.0 && ahead(frames, &mut pose) {
                self.places(|slot| pose.scalars[self.nodes[slot]], &pose.instance)
            } else {
                *now
            };
            *look = Look { balls: places.map(|leg| leg[BALL]), hips: places.map(|leg| leg[HIP]) };
        }
        self.ahead = pose;
    }

    /// How far the standing foot would slide, in units, if `first` stepped before the other to `short` of its goal, in `ms`
    /// each and the second leaving at `overlap` of the first step; a foot held farther from its hip than the leg spans, one
    /// that moves faster than she walks and one on the other side of the hips count too. `across` is the way from her right to
    /// her left so many milliseconds from now.
    fn slide(
        &self,
        future: &[Look; LOOKS],
        across: &dyn Fn(f32) -> Vec3,
        first: usize,
        short: Vec3,
        ms: [f32; 2],
        overlap: f32,
    ) -> f32 {
        let from = [0, 1].map(|leg| self.feet[leg].shown.ball);
        let leaves = [0, 1].map(|leg| if leg == first { 0.0 } else { ms[first] * overlap });
        let mut before = from;
        let mut cost = 0.0;
        for (index, look) in future.iter().enumerate().skip(1) {
            let time = index as f32 * LOOK_FRAMES * FRAME_MS;
            let mut moved = [0.0; 2];
            let side = across(time);
            let middle = scale(add(look.hips[0], look.hips[1]), 0.5);
            for leg in [0, 1] {
                let left = residual_at(1.0, 0.0, (time - leaves[leg]).max(0.0), ms[leg]).0;
                let goal = if leg == first { add(look.balls[leg], short) } else { look.balls[leg] };
                let now = [0, 1, 2].map(|axis| goal[axis] + (from[leg][axis] - goal[axis]) * left);
                moved[leg] = (now[0] - before[leg][0]).hypot(now[2] - before[leg][2]);
                let stride = (now[0] - look.hips[leg][0]).hypot(now[2] - look.hips[leg][2]);
                cost += (stride - STRIDE_MAX * self.size).max(0.0) * STRIDE_COST;
                cost += (moved[leg] - SWING_MAX * LOOK_FRAMES * self.size).max(0.0);
                let out = dot(sub(now, middle), side) * if leg == 0 { 1.0 } else { -1.0 };
                cost += (OWN_SIDE_MIN * self.size - out).max(0.0) * WRONG_SIDE_COST;
                before[leg] = now;
            }
            cost += moved[0].min(moved[1]);
        }
        cost
    }
}

/// The [`Way`] of the foot `leg` that leaves now for `ms`, for what the source does in `future`.
fn way(
    future: Option<&[Look; LOOKS]>,
    leg: usize,
    (ms, speed): (f32, [Vec3; 3]),
    left: f32,
    other: [Foothold; DETOUR_LOOKS + 1],
    shape: Shape,
) -> Way {
    let goal = std::array::from_fn(|look| {
        let Some(future) = future else { return [0.0; 3] };
        let at = ms * look as f32 / DETOUR_LOOKS as f32 / (LOOK_FRAMES * FRAME_MS);
        let index = (at as usize).min(LOOKS - 2);
        let share = (at - index as f32).min(1.0);
        let ball = |index: usize| sub(future[index].balls[leg], future[0].balls[leg]);
        add(scale(ball(index), 1.0 - share), scale(ball(index + 1), share))
    });
    Way { ms, speed, left, goal, other, shape }
}

/// A way to take the steps of a transition.
struct Steps {
    cost: f32,
    /// The foot that leaves first, and the share of the turn it lands short of.
    first: usize,
    share: f32,
    ms: [f32; 2],
    overlap: f32,
    lift: [f32; 2],
}

/// The source at one moment of the time a plan covers.
#[derive(Clone, Copy, Default)]
struct Look {
    balls: [Vec3; 2],
    hips: [Vec3; 2],
}

/// The moments a plan looks at and the frames between two: 0.6 s, the longest pair of steps.
const LOOKS: usize = 13;
const LOOK_FRAMES: f32 = 3.0;
/// The moments over which both feet have to move for her to be carried: 0.2 s.
const RIDE_LOOKS: usize = 5;
/// Both feet faster than this, in units per millisecond, are carried by what she stands on.
const RIDDEN: f32 = 0.6 / FRAME_MS;
/// The paces a pair of steps may take, against the nominal one, and what leaving the nominal one costs, in units of slide.
const PACES: [f32; 3] = [0.75, 1.0, 1.3];
const PACE_COST: f32 = 4.0;
/// When the second foot leaves the floor, as a share of the first step.
const OVERLAPS: [f32; 3] = [0.7, 0.85, 1.0];
/// What stopping a foot that is already swinging costs: the slide of so many milliseconds at its speed.
const HALT_MS: f32 = 120.0;
/// What a unit of going around the other foot and what a third step costs, in units of slide.
const AROUND_COST: f32 = 1.0;
const THIRD_STEP_COST: f32 = 2.0;
/// A turn of the hips wider than this, in radians, may be taken in three steps: beyond it one foot reaches its goal only
/// across the other.
const WIDE_TURN: f32 = 1.0;
/// The fastest a foot of her walk swings, in units a frame (the 99th percentile of the clips).
const SWING_MAX: f32 = 3.7;
/// How far a foot stands from below its hip before the leg is a stretch, in units, and the slide a unit more counts for.
const STRIDE_MAX: f32 = 20.0;
const STRIDE_COST: f32 = 0.3;
/// How far out on its own side of the hips a foot stands before the legs cross, in units, and the slide a unit less counts for.
const OWN_SIDE_MIN: f32 = 2.0;
const WRONG_SIDE_COST: f32 = 0.4;

/// The farthest a foot goes in the steps of one transition, in units: two long strides.
const WAY_MAX: f32 = 80.0;

/// The share of its length a leg has the hip above the ankle and the floor under which the joints have its foot: she kneels at 0.3. The foot
/// has the leg from [`STANDING_SHARE`] on.
const LYING: f32 = 0.35;

/// A foot this near the blend's, in units and radians, is the blend's.
const SOLVE_MIN: f32 = 1e-3;
const SOLVE_MIN_TURN: f32 = 1e-4;

/// How much of `depth` below the lowest it may go the floor takes from a body of `size`: it gives way, less and less, by as much
/// as the clips sink. Stopped dead there a leg that comes down fast would jerk the body.
fn borne(depth: f32, size: f32) -> f32 {
    if depth > 0.0 { depth - eased(depth, 0.0, SUNK_MAX * size) } else { 0.0 }
}

/// How far a leg with its joints at `places` stands on the `floor`: 0 folded or lying, 1 upright.
fn upright(places: &Places, floor: f32) -> f32 {
    let share = (places[HIP][1] - places[ANKLE][1].max(floor)) / bones(places).iter().sum::<f32>();
    ((share - LYING) / (STANDING_SHARE - LYING)).clamp(0.0, 1.0)
}

/// Whether a leg stands: the sole on the `floor` and the hip well above it, for a body of `size`.
fn stands(places: &Places, floor: f32, size: f32) -> bool {
    let bones = bones(places);
    places[BALL][1].min(places[TOE][1]) - floor < FLOOR_MAX * size
        && places[HIP][1] - places[ANKLE][1] > STANDING_SHARE * (bones[0] + bones[1])
}
