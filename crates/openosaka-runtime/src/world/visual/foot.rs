//! One foot of a transition: where it stands, the way it goes and the arch that takes it over the floor and around the other.

use std::f32::consts::TAU;

use openosaka_core::math::{Vec3, add, length, scale, sub};

use super::MIN_VELOCITY_DT_MS;
use super::hermite::residual_at;
use super::leg::{Foothold, Shape, TWIST_FREE};

/// How long a foot takes to settle, milliseconds.
pub(super) const SETTLE_MS: f32 = 180.0;
/// The shortest time a foot takes to pick up the velocity of a clip that starts, milliseconds.
const START_MS: f32 = 130.0;
/// A step takes this long, plus so much for every unit and radian it covers, within the bounds below, milliseconds.
const STEP_MS: f32 = 150.0;
const STEP_MS_PER_UNIT: f32 = 4.0;
const STEP_MS_PER_RADIAN: f32 = 45.0;
const STEP_LONGEST_MS: f32 = 300.0;
/// Height of a step, in units: a share of the distance and so much for every radian, at most the last.
const LIFT_PER_UNIT: f32 = 0.18;
const LIFT_PER_RADIAN: f32 = 2.0;
const LIFT_MAX: f32 = 6.0;
/// A foot turned farther than this from its goal, in radians, may go either way round.
const HALF_ROUND: f32 = 2.0;
/// The farthest a foot goes around the other, in units, and how many moments of the way are looked at.
pub(super) const DETOUR_MAX: f32 = 12.0;
pub(super) const DETOUR_LOOKS: usize = 6;

/// What a foot does.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Phase {
    /// It is where its goal is, or `short` of it.
    Following,
    /// It stands where it stood for this many more milliseconds.
    Held { left_ms: f32 },
    /// It is on its way to its goal.
    Moving,
}

pub(super) const ORIGIN: Foothold = Foothold { ball: [0.0; 3], turns: [[1.0, 0.0, 0.0, 0.0]; 2] };

/// The state of one foot between updates.
pub(super) struct Foot {
    pub(super) phase: Phase,
    /// The goal is the foot of the source pose; else the foot the blend of the joints shows.
    pub(super) to_source: bool,
    pub(super) shown: Foothold,
    pub(super) shape: Shape,
    /// Velocity of `shown`: units and radians per millisecond.
    pub(super) speed: [Vec3; 3],
    /// The goal of the previous update.
    pub(super) goal: Foothold,
    /// How far from its goal the foot lands ([`Foothold::off_goal`]): beside the other one, or part of the way round.
    pub(super) short: [Vec3; 3],
    /// Offset from the goal and its velocity at the start of the move ([`Foothold::off_goal`]).
    pub(super) offset: [Vec3; 3],
    pub(super) offset_speed: [Vec3; 3],
    pub(super) elapsed_ms: f32,
    pub(super) duration_ms: f32,
    /// How far the way arches from the straight one, up and around the other foot, and how far through it the foot is.
    pub(super) arch: Vec3,
    pub(super) arched_ms: f32,
    pub(super) arch_ms: f32,
    /// The goal's velocity is not known yet: `offset_speed` still lacks it.
    pub(super) pending: bool,
    /// The leg stood on the floor when it was last shown.
    pub(super) stood: bool,
    /// How far the leg reaches before it gives way ([`eased`]): it starts as straight as it was and draws in at [`RELAX`].
    pub(super) taut: f32,
    /// How far the hips may turn over the held foot, radians: at least as far as they were when it was held.
    pub(super) twist: f64,
    /// How far the held foot has raised its heel, radians.
    pub(super) heel: f64,
    /// How far the leg reached when it was last shown.
    pub(super) spanned: f32,
    /// The previous update moved the leg's joints away from the blend's.
    pub(super) solved: bool,
}

/// What happens around a foot on its way, at [`DETOUR_LOOKS`] + 1 moments from where it leaves to where it lands.
pub(super) struct Way {
    /// How long the foot takes, milliseconds, and the velocity it leaves with.
    pub(super) ms: f32,
    pub(super) speed: [Vec3; 3],
    /// How far the hips are from their goal when it leaves, radians.
    pub(super) left: f32,
    /// How far its goal has moved.
    pub(super) goal: [Vec3; DETOUR_LOOKS + 1],
    /// The other foot, and its shape.
    pub(super) other: [Foothold; DETOUR_LOOKS + 1],
    pub(super) shape: Shape,
}

/// The height of an arch at the share `done` of the way.
pub(super) fn arch_at(done: f32) -> f32 {
    (done.clamp(0.0, 1.0) * std::f32::consts::PI).sin().powi(2)
}

impl Foot {
    pub(super) fn new() -> Self {
        Self {
            phase: Phase::Following,
            to_source: true,
            shown: ORIGIN,
            shape: Shape::default(),
            speed: [[0.0; 3]; 3],
            goal: ORIGIN,
            short: [[0.0; 3]; 3],
            offset: [[0.0; 3]; 3],
            offset_speed: [[0.0; 3]; 3],
            elapsed_ms: 0.0,
            duration_ms: SETTLE_MS,
            arch: [0.0; 3],
            arched_ms: 0.0,
            arch_ms: SETTLE_MS,
            pending: false,
            stood: false,
            taut: 0.0,
            twist: TWIST_FREE,
            heel: 0.0,
            spanned: 0.0,
            solved: false,
        }
    }

    /// Whether the foot has nothing to do: it is the source's or the blend's, and the joints are left alone.
    pub(super) fn idle(&self) -> bool {
        self.phase == Phase::Following && !self.solved && self.short == [[0.0; 3]; 3]
    }

    pub(super) fn aim(&self, goal: &Foothold) -> Foothold {
        if self.short == [[0.0; 3]; 3] { *goal } else { Foothold::at(goal, &self.short) }
    }

    /// The offset of the foot from `goal`, turned the way the hips turn: half way round is as near either way, and the foot
    /// must not go against them. `left` is how far they still are from their goal, radians.
    pub(super) fn offset_from(&self, goal: &Foothold, left: f32) -> [Vec3; 3] {
        let [off, turns @ ..] = self.shown.off_goal(goal);
        let along = |turn: Vec3| {
            let angle = length(turn);
            if angle < HALF_ROUND {
                return turn;
            }
            let other = scale(turn, 1.0 - TAU / angle);
            if (other[1] - left).abs() < (turn[1] - left).abs() { other } else { turn }
        };
        let [ankle, toes] = turns.map(along);
        [off, ankle, toes]
    }

    /// Starts the way from where the foot is, at `speed`, to `goal`, which moves at `goal_speed`; the hips are `left` radians
    /// from theirs.
    pub(super) fn depart(&mut self, goal: &Foothold, left: f32, speed: [Vec3; 3], goal_speed: [Vec3; 3]) {
        self.phase = Phase::Moving;
        self.offset = self.offset_from(&self.aim(goal), left);
        self.offset_speed = [0, 1, 2].map(|part| sub(speed[part], goal_speed[part]));
        self.elapsed_ms = 0.0;
    }

    /// Starts a step from rest to `goal`, `lift` high, clear of the other foot by `apart`.
    pub(super) fn step(&mut self, goal: &Foothold, goal_speed: [Vec3; 3], way: &Way, apart: f32, lift: f32) {
        let (short, detour) = self.clear(goal, goal, way, apart);
        let far = length(detour);
        let detour = if far > DETOUR_MAX { scale(detour, DETOUR_MAX / far) } else { detour };
        (self.short, self.arch) = (short, [detour[0], lift, detour[2]]);
        self.depart(goal, way.left, [[0.0; 3]; 3], goal_speed);
        (self.pending, self.arched_ms, self.arch_ms) = (false, 0.0, self.duration_ms);
    }

    /// What a step to `goal` that should land at `landing` lands short of the goal, and how far its way arches aside, to stay
    /// `apart` from the other foot. Both `goal` and `landing` are given where they are now and move along `way`.
    pub(super) fn clear(&self, goal: &Foothold, landing: &Foothold, way: &Way, apart: f32) -> ([Vec3; 3], Vec3) {
        let mut landing = *landing;
        let moved =
            |place: &Foothold, look: usize| Foothold { ball: add(place.ball, way.goal[look]), turns: place.turns };
        // Beside the other foot as it stands when this one lands, and as it stands when it leaves.
        for other in [&way.other[DETOUR_LOOKS], &way.other[DETOUR_LOOKS / 2]] {
            let (aside, far) = moved(&landing, DETOUR_LOOKS).apart(&self.shape, other, &way.shape);
            let miss = (apart - far).max(0.0);
            landing.ball = add(landing.ball, [aside[0] * miss, 0.0, aside[1] * miss]);
        }
        let offset = self.offset_from(&landing, way.left);
        let mut detour = [0.0_f32; 3];
        for look in 1..DETOUR_LOOKS {
            let done = look as f32 / DETOUR_LOOKS as f32;
            let left = [0, 1, 2].map(|part| {
                [0, 1, 2].map(|axis| residual_at(offset[part][axis], way.speed[part][axis], done * way.ms, way.ms).0)
            });
            let mut place = Foothold::at(&moved(&landing, look), &left);
            let arch = arch_at(done);
            place.ball = add(place.ball, scale(detour, arch));
            let (aside, far) = place.apart(&self.shape, &way.other[look], &way.shape);
            let miss = (apart - far).max(0.0) / arch;
            detour = add(detour, [aside[0] * miss, 0.0, aside[1] * miss]);
        }
        (landing.off_goal(goal), detour)
    }

    /// Moves the foot on by `dt_ms` at its own velocity.
    pub(super) fn coast(&mut self, dt_ms: f32) {
        self.shown = Foothold::at(&self.shown, &self.speed.map(|part| scale(part, dt_ms)));
    }

    /// Where the arch has the foot `arched_ms` after it left.
    pub(super) fn arched(&self, arched_ms: f32) -> Vec3 {
        scale(self.arch, arch_at(arched_ms / self.arch_ms))
    }

    /// Takes up the velocity of a goal that starts to move, over the rest of the way the foot is on; the hips are `left` radians
    /// from theirs.
    pub(super) fn pick_up(&mut self, goal: &Foothold, left: f32, dt_ms: f32) {
        let left_ms = match self.phase {
            // It leaves for its goal later, and finds it moving.
            Phase::Held { .. } => return,
            Phase::Moving => self.duration_ms - self.elapsed_ms,
            Phase::Following => {
                self.arch = [0.0; 3];
                0.0
            }
        };
        self.coast(dt_ms);
        self.duration_ms = left_ms.max(START_MS);
        self.depart(goal, left, self.speed, [[0.0; 3]; 3]);
        self.pending = true;
        // The arch goes on by itself: the way holds the rest.
        let before = self.arched(self.arched_ms);
        self.arched_ms += dt_ms;
        let now = self.arched(self.arched_ms);
        self.offset[0] = sub(self.offset[0], now);
        if dt_ms >= MIN_VELOCITY_DT_MS {
            self.offset_speed[0] = sub(self.offset_speed[0], scale(sub(now, before), 1.0 / dt_ms));
        }
    }

    /// The foothold `elapsed_ms` into the move.
    pub(super) fn moving(&self, goal: &Foothold) -> Foothold {
        let left = [0, 1, 2].map(|part| {
            [0, 1, 2].map(|axis| {
                let (offset, speed) = (self.offset[part][axis], self.offset_speed[part][axis]);
                residual_at(offset, speed, self.elapsed_ms, self.duration_ms).0
            })
        });
        let mut foot = Foothold::at(&self.aim(goal), &left);
        foot.ball = add(foot.ball, self.arched(self.arched_ms));
        foot
    }

    /// The time a step over `far` units and `turn` radians takes, and its height, for a body of `size`.
    pub(super) fn stride(far: f32, turn: f32, size: f32) -> (f32, f32) {
        let ms = (STEP_MS + far / size * STEP_MS_PER_UNIT + turn * STEP_MS_PER_RADIAN).min(STEP_LONGEST_MS);
        (ms, (far * LIFT_PER_UNIT + turn * LIFT_PER_RADIAN * size).min(LIFT_MAX * size))
    }
}
