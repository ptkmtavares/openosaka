//! Event-triggered local TRS presentation by inertialization; source pose and gameplay remain authoritative.
//!
//! At a boundary the node stores the offset between the presented pose and the new source target plus the
//! velocity difference, and decays both with a cubic Hermite to zero (Bollo, GDC 2018; Holden's
//! "inertialization"). Translation and scale offsets are scalars. Rotation is a unit quaternion
//! (the node's Euler convention is `openosaka_core::math::local_matrix`) whose offset is held as a
//! rotation vector (shortest path, hemisphere-consistent) with an angular-velocity offset; the presented
//! quaternion converts back to the Euler branch nearest the source target, so published angles never jump
//! by a turn. The blend time is per node: the shortest time in `[BLEND_MIN_MS, BLEND_MAX_MS]` whose cubic keeps the
//! peak acceleration of each channel group (translation, rotation, scale) under its comfort bound, so it grows about with
//! the square root of the offset and stays short for small ones. If the presented velocity runs against the offset it
//! is also capped so the cubic cannot overshoot.
//! The Hermite runs on the rotation vector, whose rate is the exact angular velocity only while the offset and the
//! motion share an axis (or the offset is small); for a large offset about another axis the velocity it carries differs
//! from the true angular velocity by a term of order |offset| x |omega|. The blend still starts and ends on the
//! presented value and velocity of the same representation, so it stays continuous; only the physical interpretation
//! of that velocity is approximate (a documented limit, not exact angular-velocity inertialization).
//! The whole-body rotations (the gameplay instance and osakaRoot, which share the heading) use the instance's comfort
//! bound: a joint's world acceleration is the sum of its chain's, and the heading acts on every bone. The legs blend
//! their rotation as world orientations through `WorldFrames` (planted feet stay planted under a blending hip);
//! `world/transition.rs` keeps the gameplay instance translation out of koshi's blended frame (`KoshiShift`).
//!
//! The world owns one preallocated `VisualNode` per actor/prop transform and one
//! `VisualNode::instance` for the gameplay root. No update allocates. Gates and
//! type14 values are deliberately not accepted here: callers forward those unchanged.

use std::f64::consts::{PI, TAU};

use super::HEADING;

/// Words per channel group of a nine-word transform `[translation x3, rotation x3, scale x3]`.
const GROUP: usize = 3;
/// Word range of the translation group.
const TRANSLATION: std::ops::Range<usize> = 0..GROUP;
/// Word range of the rotation group: the Euler angles, with the heading ([`HEADING`]) in the middle.
const ROTATION: std::ops::Range<usize> = GROUP..2 * GROUP;
/// Word range of the scale group.
const SCALE: std::ops::Range<usize> = 2 * GROUP..3 * GROUP;
/// The three rotation word indices, for per-word maps.
const ROTATION_WORDS: [usize; GROUP] = [ROTATION.start, ROTATION.start + 1, ROTATION.start + 2];
const _: () = assert!(ROTATION_WORDS[1] == HEADING, "the heading is the middle rotation word");

/// The three rotation words (Euler angles) of a nine-word transform.
fn rotation_of(words: &[f32; 9]) -> [f32; GROUP] {
    ROTATION_WORDS.map(|word| words[word])
}

/// Shortest and longest blend, milliseconds. Tuning knobs. The floor also bounds the no-overshoot cap, so a velocity
/// running against a small offset can overshoot a little (150 ms measured fewer audit failures than 100 ms).
const BLEND_MIN_MS: f32 = 150.0;
const BLEND_MAX_MS: f32 = 450.0;
/// The audit and the update loop run at 60 Hz; comfort bounds are stated per frame squared.
const FRAME_MS: f32 = 1000.0 / 60.0;
/// Comfort bounds on the acceleration the blend adds, per frame squared: world units for translation, radians for local
/// rotation, scale delta. They sit under the p99.9 of ordinary motion measured by the transition audit (global
/// per bone: torso/hair pos_acc 0.5-2.0 units, limb rot_acc 0.06-0.12 rad).
const TRANSLATION_ACCEL: f32 = 0.75 / (FRAME_MS * FRAME_MS);
const ROTATION_ACCEL: f32 = 0.02 / (FRAME_MS * FRAME_MS);
const SCALE_ACCEL: f32 = 0.01 / (FRAME_MS * FRAME_MS);
/// The gameplay instance carries the whole body: its heading acts on bones up to this many units away, so its
/// rotation bound is the translation bound divided by this reach.
const INSTANCE_REACH: f32 = 150.0;
/// The Hermite from (x0, v0) to rest crosses zero iff `T > -3 x0 / v0` (x0 and v0 of opposite sign).
const NO_OVERSHOOT: f32 = 3.0;
/// A source rotation step per update beyond this (rad) is a source discontinuity, far above ordinary motion (p99.9 <= 0.25).
const POP_RAD: f64 = 1.0;
/// ... and only a residual below this (rad) is dropped there: dropping steps the rotation by its size.
const POP_RESIDUAL: f64 = 0.3;
/// Largest angular velocity carried across a boundary (rad/ms): the largest ordinary per-update rotation (p99.9 <= 0.25 rad).
const MAX_CARRIED_SPIN: f64 = 0.25 / FRAME_MS as f64;
/// A finite-difference velocity over less than this many milliseconds is noise (a tiny dt divides a rounding step
/// into a huge velocity): the measurement stays pending until a longer update arrives.
const MIN_VELOCITY_DT_MS: f32 = 1.0;
/// Growth factor of the candidate blend time while the search for a comfortable acceleration continues (5% per step).
const BLEND_SEARCH_GROWTH: f32 = 1.05;
/// A running blend is moved to world space (restarted from the presented state) only while less than this fraction of
/// its duration has elapsed.
const WORLD_RESTART_WINDOW: f32 = 0.9;
/// Below this magnitude (rad) a rotation is treated as zero: the small-angle limit replaces dividing by it.
const DEGENERATE_ANGLE: f64 = 1e-12;
/// Cosine of the middle Euler angle at or below which the decomposition is gimbal-locked: the outer two angles are
/// not separable and the reference fixes one of them.
const GIMBAL_COS: f64 = 1e-6;

/// Explicit presentation event, detected by the world rather than by clip writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VisualEvent {
    /// Advance an existing residual against the current, evolving source target.
    Continue,
    /// An action/blend/walk boundary: restart from the last presented state.
    Boundary,
    /// Teleport, parent/subtree, gate or outfit change: reseed without interpolation.
    Reset,
}

/// TRS and its publication mask; gate/type14 publication stays with the source.
pub(super) struct VisualSample {
    pub(super) scalars: [f32; 9],
    pub(super) written: bool,
}

/// Unit quaternion `[w, x, y, z]`; rotates like the column-vector transpose of `local_matrix`'s rotation.
type Quat = [f64; 4];

/// Stable history and residual storage for one transform (translation/Euler/scale).
/// In `target_velocity`/`presented_velocity`/`velocity_delta`, channels 3..6 are angular velocity
/// vectors (rad/ms, parent frame), in `offset` a rotation vector (rad); the rest are scalar units/ms.
pub(super) struct VisualNode {
    target: [f32; 9],
    target_q: Quat,
    target_velocity: [f32; 9],
    pub(super) presented: [f32; 9],
    presented_q: Quat,
    presented_velocity: [f32; 9],
    offset: [f32; 9],
    velocity_delta: [f32; 9],
    elapsed_ms: f32,
    /// Blend time per channel group (translation, rotation, scale): a large translation offset must not stretch the
    /// rotation's blend or the other way round.
    duration_ms: [f32; 3],
    active: bool,
    instance: bool,
    /// The rotation turns the whole body (the gameplay instance and the root it shares its heading with): its comfort
    /// bound is the instance's, not a joint's.
    whole_body: bool,
    /// The rotation holds world orientations (`WorldFrames`): a residual there is invariant under the source flipping above it.
    world_space: bool,
    pending_velocity: bool,
    /// A non-finite target was seen: the next finite one reseeds like a Reset instead of differencing against stale history.
    poisoned: bool,
}

impl VisualNode {
    /// Seed history from the current source pose. Construct once at world creation.
    pub(super) fn new(target: [f32; 9]) -> Self {
        let q = euler_to_quat(&rotation_of(&target));
        Self {
            target,
            target_q: q,
            target_velocity: [0.0; 9],
            presented: target,
            presented_q: q,
            presented_velocity: [0.0; 9],
            offset: [0.0; 9],
            velocity_delta: [0.0; 9],
            elapsed_ms: 0.0,
            duration_ms: [BLEND_MIN_MS; 3],
            active: false,
            instance: false,
            whole_body: false,
            world_space: false,
            pending_velocity: false,
            poisoned: false,
        }
    }

    /// Gameplay instance translation always passes through; heading/scale may blend.
    pub(super) fn instance(target: [f32; 9]) -> Self {
        Self { instance: true, whole_body: true, ..Self::new(target) }
    }

    /// osakaRoot, whose yaw is blended as the composite heading with the gameplay instance (`update_under_heading`).
    pub(super) fn heading_root(target: [f32; 9]) -> Self {
        Self { whole_body: true, ..Self::new(target) }
    }

    /// Publish the source target plus the decaying residual in effective update time.
    ///
    /// Boundary emits at elapsed zero. Its incoming velocity is initially zero:
    /// a discontinuous jump is not a valid finite-difference sample. The first
    /// positive-dt Continue reconciles the residual against actual incoming motion
    /// (and re-derives the blend time) without restarting the window. Zero dt leaves that
    /// measurement pending. A Boundary while a blend runs restarts from the presented pose
    /// and velocity. Reset discards all history before returning the exact current target.
    ///
    /// A residual publishes only when the presented words change; an active window whose
    /// residual is zero must not clear unrelated source-written state (hair overrides).
    /// Inactive Continue calls preserve both target words and the source write mask.
    /// Callers must Reset every affected descendant after a reparent, before pose
    /// consumers run. Disabling modern transitions bypasses this state entirely.
    pub(super) fn update(&mut self, target: &[f32; 9], written: bool, event: VisualEvent, dt_ms: f32) -> VisualSample {
        let was_active = self.active;
        let previous = self.presented;
        // A non-finite target cannot be blended or differenced: publish it untouched, drop the residual and reseed on
        // the next finite one.
        if !target.iter().all(|v| v.is_finite()) {
            self.active = false;
            self.poisoned = true;
            self.offset = [0.0; 9];
            self.velocity_delta = [0.0; 9];
            return VisualSample { scalars: *target, written: true };
        }
        let reseed = std::mem::take(&mut self.poisoned);
        let event = if reseed { VisualEvent::Reset } else { event };
        // A node at rest on a target that did not move (nearly every node on nearly every update) publishes it again; the
        // general path below ends in exactly this state: zero velocity once time has passed, the quaternions it holds, and
        // nothing written.
        if event == VisualEvent::Continue
            && !self.active
            && target.iter().zip(&self.target).all(|(now, last)| now.to_bits() == last.to_bits())
        {
            if dt_ms >= MIN_VELOCITY_DT_MS {
                self.target_velocity = [0.0; 9];
            }
            self.presented = *target;
            self.presented_q = self.target_q;
            self.presented_velocity = self.target_velocity;
            return VisualSample { scalars: *target, written };
        }
        if event == VisualEvent::Reset {
            let (instance, whole_body) = (self.instance, self.whole_body);
            *self = Self::new(*target);
            (self.instance, self.whole_body) = (instance, whole_body);
            // Like the other paths, a dropped residual publishes only when the words actually change; after a
            // non-finite frame the consumer holds garbage, so the finite words always go out.
            return VisualSample {
                scalars: *target,
                written: written || reseed || (was_active && target.map(f32::to_bits) != previous.map(f32::to_bits)),
            };
        }

        let angles = rotation_of(target);
        let rotation_same = angles.map(f32::to_bits) == rotation_of(&self.target).map(f32::to_bits);
        let target_q = if rotation_same {
            self.target_q
        } else {
            let mut q = euler_to_quat(&angles);
            if dot(&q, &self.target_q) < 0.0 {
                q = q.map(|v| -v);
            }
            q
        };
        let spin = if rotation_same { [0.0; 3] } else { rotation_vector(&mul(&target_q, &conj(&self.target_q))) };

        let mut velocity = self.target_velocity;
        if event == VisualEvent::Boundary {
            velocity.fill(0.0);
        } else if dt_ms >= MIN_VELOCITY_DT_MS {
            for channel in TRANSLATION.chain(SCALE) {
                velocity[channel] = (target[channel] - self.target[channel]) / dt_ms;
            }
            for axis in 0..3 {
                velocity[ROTATION.start + axis] = (spin[axis] / dt_ms as f64) as f32;
            }
        }
        // A source rotation step this large is a discontinuity of the source (a limb flipped through pi), not motion. A
        // small residual would be carried across it and swing the subtree by its lever arm (the displacement the layer adds
        // can reach twice its own size), so it is dropped; a residual comparable to the pop is what hides the pop and stays.
        let norm = |v: &[f64]| v.iter().map(|v| v * v).sum::<f64>().sqrt();
        if event == VisualEvent::Continue && self.active && !self.world_space && norm(&spin) > POP_RAD {
            let now = ROTATION_WORDS.map(|c| {
                f64::from(residual_at(self.offset[c], self.velocity_delta[c], self.elapsed_ms, self.duration_ms[1]).0)
            });
            if norm(&now) < POP_RESIDUAL * norm(&spin) {
                self.offset[ROTATION].fill(0.0);
                self.velocity_delta[ROTATION].fill(0.0);
            }
        }

        let first_channel = if self.instance { ROTATION.start } else { TRANSLATION.start };
        if event == VisualEvent::Boundary {
            self.elapsed_ms = 0.0;
            self.active = true;
            self.pending_velocity = true;
            // The presented pose keeps moving through the boundary update: the offset is taken from where it would be
            // one update later at its own velocity, so the boundary does not stall it for a frame.
            let advance = dt_ms.max(0.0);
            // Only ordinary motion is carried across: a source spin beyond the ordinary maximum (a limb whirled by the source)
            // would otherwise be continued, swinging its subtree by the lever arm long after the source stopped it.
            let mut carried = self.presented_velocity;
            let speed = (0..3).map(|axis| f64::from(carried[ROTATION.start + axis]).powi(2)).sum::<f64>().sqrt();
            if speed > MAX_CARRIED_SPIN {
                for axis in 0..3 {
                    carried[ROTATION.start + axis] *= (MAX_CARRIED_SPIN / speed) as f32;
                }
            }
            let angular = [0, 1, 2].map(|axis| (carried[ROTATION.start + axis] * advance) as f64);
            let moved_q = mul(&exp(&angular), &self.presented_q);
            let spin = rotation_vector(&mul(&moved_q, &conj(&target_q)));
            for channel in first_channel..SCALE.end {
                self.offset[channel] = if ROTATION.contains(&channel) {
                    spin[channel - ROTATION.start] as f32
                } else {
                    self.presented[channel] + self.presented_velocity[channel] * advance - target[channel]
                };
                self.velocity_delta[channel] = carried[channel] - velocity[channel];
            }
            self.duration_ms = self.blend_time(first_channel);
        } else if self.active {
            if self.pending_velocity && dt_ms >= MIN_VELOCITY_DT_MS {
                for (channel, value) in velocity.iter().enumerate().skip(first_channel) {
                    self.velocity_delta[channel] -= value;
                }
                self.pending_velocity = false;
                self.duration_ms = self.blend_time(first_channel);
            }
            let longest = self.duration_ms.into_iter().fold(0.0, f32::max);
            self.elapsed_ms = (self.elapsed_ms + dt_ms.max(0.0)).min(longest);
            if self.elapsed_ms >= longest {
                self.active = false;
            }
        }

        self.presented = *target;
        self.presented_q = target_q;
        self.presented_velocity = velocity;
        if self.active {
            let mut spin = [0.0_f64; 3];
            for channel in first_channel..SCALE.end {
                let (residual, derivative) = residual_at(
                    self.offset[channel],
                    self.velocity_delta[channel],
                    self.elapsed_ms,
                    self.duration_ms[channel / GROUP],
                );
                if ROTATION.contains(&channel) {
                    spin[channel - ROTATION.start] = residual as f64;
                } else {
                    self.presented[channel] += residual;
                }
                self.presented_velocity[channel] += derivative;
            }
            if spin != [0.0; 3] {
                self.presented_q = mul(&exp(&spin), &target_q);
                let euler = quat_to_euler(&self.presented_q, &angles);
                self.presented[ROTATION].copy_from_slice(&euler);
            }
        }
        self.target = *target;
        self.target_q = target_q;
        self.target_velocity = velocity;
        VisualSample {
            scalars: self.presented,
            written: written
                || ((was_active || self.active) && self.presented.map(f32::to_bits) != previous.map(f32::to_bits)),
        }
    }

    /// Blend time per channel group: the shortest within the bounds that keeps the cubic's acceleration comfortable,
    /// capped where the cubic would cross zero.
    fn blend_time(&self, first_channel: usize) -> [f32; 3] {
        let rotation = if self.whole_body { TRANSLATION_ACCEL / INSTANCE_REACH } else { ROTATION_ACCEL };
        [(TRANSLATION, TRANSLATION_ACCEL), (ROTATION, rotation), (SCALE, SCALE_ACCEL)].map(|(range, limit)| {
            // Acceleration of a Hermite is linear in time, so its peak is at an end: (6x + 4Tv)/T^2 at 0, (6x + 2Tv)/T^2 at T.
            let uncomfortable = |time: f32| {
                let (mut start, mut end) = (0.0_f32, 0.0_f32);
                for channel in range.clone().filter(|&c| c >= first_channel) {
                    let (x, v) = (self.offset[channel], self.velocity_delta[channel]);
                    start += (6.0 * x + 4.0 * time * v).powi(2);
                    end += (6.0 * x + 2.0 * time * v).powi(2);
                }
                start.max(end).sqrt() > limit * time * time
            };
            let mut time = BLEND_MIN_MS;
            while time < BLEND_MAX_MS && uncomfortable(time) {
                time *= BLEND_SEARCH_GROWTH;
            }
            for channel in range.filter(|&c| c >= first_channel) {
                let (x, v) = (self.offset[channel], self.velocity_delta[channel]);
                if x * v < 0.0 {
                    time = time.min(-NO_OVERSHOOT * x / v);
                }
            }
            time.clamp(BLEND_MIN_MS, BLEND_MAX_MS)
        })
    }

    /// Update a node whose yaw is blended as the composite heading `target[4] + source_heading` (osakaRoot under
    /// the gameplay instance). At a handoff the source moves instance and root yaw by compensating steps; wrapping
    /// each yaw alone can send the two the same way round (a ~344 degree spin for a ~10 degree source step).
    /// `presented_heading` is the instance yaw published this update. The published yaw is the blended composite minus
    /// it, bit-exact `target[4]` when nothing is blending.
    pub(super) fn update_under_heading(
        &mut self,
        target: &[f32; 9],
        written: bool,
        event: VisualEvent,
        dt_ms: f32,
        source_heading: f32,
        presented_heading: f32,
    ) -> VisualSample {
        let mut composite = *target;
        composite[HEADING] += source_heading;
        let mut sample = self.update(&composite, written, event, dt_ms);
        sample.scalars[HEADING] = if sample.scalars[HEADING].to_bits() == composite[HEADING].to_bits()
            && presented_heading.to_bits() == source_heading.to_bits()
        {
            target[HEADING]
        } else {
            sample.scalars[HEADING] - presented_heading
        };
        sample
    }
}

/// Cubic Hermite from (`offset`, `velocity_delta`) to rest over `duration_ms`, and its derivative.
fn residual_at(offset: f32, velocity_delta: f32, elapsed_ms: f32, duration_ms: f32) -> (f32, f32) {
    let s = (elapsed_ms / duration_ms).clamp(0.0, 1.0);
    let h00 = (2.0 * s - 3.0) * s * s + 1.0;
    let h10 = ((s - 2.0) * s + 1.0) * s;
    let dh00 = 6.0 * s * (s - 1.0) / duration_ms;
    let dh10 = (3.0 * s - 4.0) * s + 1.0;
    (h00 * offset + h10 * duration_ms * velocity_delta, dh00 * offset + dh10 * velocity_delta)
}

/// The (`offset`, `velocity_delta`) whose Hermite has `value` and `derivative` at `elapsed_ms` (s < 1; the 2x2 system's
/// determinant is (1 - s)^4).
fn hermite_fit(value: f32, derivative: f32, elapsed_ms: f32, duration_ms: f32) -> (f32, f32) {
    let s = (elapsed_ms / duration_ms).clamp(0.0, 1.0);
    let u = 1.0 - s;
    let (h00, h10) = (u * u * (1.0 + 2.0 * s), s * u * u);
    let (dh00, dh10) = (-6.0 * s * u / duration_ms, u * (1.0 - 3.0 * s));
    let det = u.powi(4);
    ((value * dh10 - h10 * duration_ms * derivative) / det, (h00 * derivative - dh00 * value) / det)
}

/// World orientation of every node, source and presented, so a node's rotation can be blended in world space.
///
/// A planted foot is a chain whose local pops cancel in world space (a hip that tilts while the legs counter-rotate).
/// Blending each joint's local rotation breaks that cancellation and swings the foot by the lever arm; blending the
/// joint's world orientation keeps it, and the local rotation is recovered through the presented parent
/// (`conj(presented parent) * presented world`), exactly as `KoshiBasis` does for translation. A source that moves the
/// limb rigidly with its parent is the opposite case (local words continuous, world orientation popping), so each
/// boundary picks, per node, the space in which the offset is smaller. Parents must be updated before their children.
/// Composition is `world = parent * local` (the quaternions are of the column-vector transposes).
pub(super) struct WorldFrames {
    source: Vec<Quat>,
    presented: Vec<Quat>,
    /// Local Euler words last published per node, to notice a presented local that moved with its parent alone.
    published: Vec<[f32; 3]>,
    /// `euler_to_quat(published)` per node: the angular velocity of a local needs the one before it, already converted.
    published_q: Vec<Quat>,
    /// The last source words converted per node, as bits, with their quaternion: a node whose words did not move since
    /// its last conversion converts nothing.
    source_q: Vec<Option<([u32; 3], Quat)>>,
    /// Presented angular velocity (rad/ms, left-multiplied delta per update) of the world and local orientation, as of the
    /// last time [`Self::omega_of`] settled it.
    omega: Vec<[[f32; 3]; 2]>,
    /// What the angular velocity of the last publish is made of while nobody has asked for it (a node reads it only when a
    /// boundary moves it between the world and the local space): the world and local orientation before that publish
    /// and its `dt_ms`. The orientations after it are `presented` and `published_q`.
    spin_from: Vec<Option<(Quat, Quat, f32)>>,
    /// The node's `VisualNode` holds world orientations (else local words).
    in_world: Vec<bool>,
    instance: (Quat, Quat),
}

impl WorldFrames {
    /// Test probe: nothing has been recorded or begun (the Original path must never reach this state).
    #[cfg(test)]
    pub(super) fn is_untouched(&self) -> bool {
        let identity = [1.0, 0.0, 0.0, 0.0];
        self.instance == (identity, identity) && self.presented.iter().all(|q| *q == identity)
    }
    /// `published`: each node's current local Euler words.
    pub(super) fn new(published: Vec<[f32; 3]>) -> Self {
        let (count, identity) = (published.len(), [1.0, 0.0, 0.0, 0.0]);
        Self {
            source: vec![identity; count],
            presented: vec![identity; count],
            published_q: published.iter().map(euler_to_quat).collect(),
            source_q: vec![None; count],
            published,
            omega: vec![[[0.0; 3]; 2]; count],
            spin_from: vec![None; count],
            in_world: vec![false; count],
            instance: (identity, identity),
        }
    }

    /// Start of an update: the gameplay instance heading above every root.
    pub(super) fn begin(&mut self, source_instance: &[f32; 9], presented_instance: &[f32; 9]) {
        self.instance = (euler_to_quat(&rotation_of(source_instance)), euler_to_quat(&rotation_of(presented_instance)));
    }

    fn parents(&self, parent: Option<usize>) -> (Quat, Quat) {
        parent.map_or(self.instance, |parent| (self.source[parent], self.presented[parent]))
    }

    /// `euler_to_quat(words)` for node `index`, converted only when its words changed since its last conversion.
    fn source_quat(&mut self, index: usize, words: &[f32; 3]) -> Quat {
        let bits = words.map(f32::to_bits);
        match self.source_q[index] {
            Some((cached, quat)) if cached == bits => quat,
            _ => {
                let quat = euler_to_quat(words);
                self.source_q[index] = Some((bits, quat));
                quat
            }
        }
    }

    /// A node blended in local space: record its frames for its children.
    pub(super) fn record(
        &mut self,
        index: usize,
        parent: Option<usize>,
        source: &[f32; 9],
        presented: &[f32; 9],
        dt_ms: f32,
    ) {
        let (source_parent, presented_parent) = self.parents(parent);
        let source_local = self.source_quat(index, &rotation_of(source));
        self.source[index] = mul(&source_parent, &source_local);
        self.publish(index, &presented_parent, rotation_of(presented), dt_ms);
    }

    /// The presented angular velocity of node `index` as of its last publish.
    fn omega_of(&self, index: usize) -> [[f32; 3]; 2] {
        let Some((world, local, dt_ms)) = self.spin_from[index] else { return self.omega[index] };
        let spin =
            |now: &Quat, before: &Quat| rotation_vector(&mul(now, &conj(before))).map(|v| (v / dt_ms as f64) as f32);
        [spin(&self.presented[index], &world), spin(&self.published_q[index], &local)]
    }

    /// Store the presented local words and world orientation of `index`, and what their angular velocities come from.
    fn publish(&mut self, index: usize, presented_parent: &Quat, words: [f32; 3], dt_ms: f32) {
        let unmoved = words.map(f32::to_bits) == self.published[index].map(f32::to_bits);
        let local = if unmoved { self.published_q[index] } else { euler_to_quat(&words) };
        let world = mul(presented_parent, &local);
        if dt_ms >= MIN_VELOCITY_DT_MS {
            self.spin_from[index] = Some((self.presented[index], self.published_q[index], dt_ms));
        } else if self.spin_from[index].is_some() {
            self.omega[index] = self.omega_of(index);
            self.spin_from[index] = None;
        }
        self.presented[index] = world;
        self.published[index] = words;
        self.published_q[index] = local;
    }

    /// A node whose rotation may be blended as a world orientation (translation and scale stay local).
    #[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
    pub(super) fn update(
        &mut self,
        state: &mut VisualNode,
        index: usize,
        parent: Option<usize>,
        target: &[f32; 9],
        written: bool,
        event: VisualEvent,
        dt_ms: f32,
    ) -> VisualSample {
        let (source_parent, presented_parent) = self.parents(parent);
        let local = rotation_of(target);
        let local_q = self.source_quat(index, &local);
        let source_world = mul(&source_parent, &local_q);
        if event == VisualEvent::Boundary {
            let size = |q: &Quat| rotation_vector(q).iter().map(|v| v * v).sum::<f64>();
            let in_local = size(&mul(&self.published_q[index], &conj(&local_q)));
            let in_world = size(&mul(&self.presented[index], &conj(&source_world)));
            let world = in_world < in_local;
            if world != self.in_world[index] {
                // Re-express the node's history in the other space (presented pose and angular velocity).
                let (presented, target) = if world {
                    let target = quat_to_euler(&source_world, &rotation_of(&state.target));
                    (quat_to_euler(&self.presented[index], &target), target)
                } else {
                    (self.published[index], local)
                };
                state.presented[ROTATION].copy_from_slice(&presented);
                state.presented_q = euler_to_quat(&presented);
                state.target[ROTATION].copy_from_slice(&target);
                state.target_q = euler_to_quat(&target);
                state.presented_velocity[ROTATION].copy_from_slice(&self.omega_of(index)[usize::from(!world)]);
                self.in_world[index] = world;
            }
        }
        // The source flips this node's world orientation through a pop above it (the heading, a parent) while its local words
        // stay continuous: a residual in local space would be swung by it, in world space it is invariant. Move it there,
        // restarting the blend from the presented state of the previous update.
        if event == VisualEvent::Continue && !self.in_world[index] && state.active {
            let angle =
                |a: &Quat, b: &Quat| rotation_vector(&mul(a, &conj(b))).iter().map(|v| v * v).sum::<f64>().sqrt();
            if angle(&source_world, &self.source[index]) > POP_RAD
                && state.elapsed_ms < WORLD_RESTART_WINDOW * state.duration_ms[1]
                && angle(&local_q, &euler_to_quat(&rotation_of(&state.target))) <= POP_RAD
            {
                let target = quat_to_euler(&self.source[index], &rotation_of(&state.target));
                let presented = quat_to_euler(&self.presented[index], &target);
                let velocity = ROTATION_WORDS.map(|c| {
                    residual_at(state.offset[c], state.velocity_delta[c], state.elapsed_ms, state.duration_ms[1]).1
                });
                state.target[ROTATION].copy_from_slice(&target);
                state.target_q = euler_to_quat(&target);
                state.presented[ROTATION].copy_from_slice(&presented);
                state.presented_q = euler_to_quat(&presented);
                let spin = rotation_vector(&mul(&state.presented_q, &conj(&state.target_q)));
                for axis in 0..3 {
                    // Same residual and velocity at the current time, so the other channel groups keep their shared clock.
                    (state.offset[ROTATION.start + axis], state.velocity_delta[ROTATION.start + axis]) =
                        hermite_fit(spin[axis] as f32, velocity[axis], state.elapsed_ms, state.duration_ms[1]);
                }
                self.in_world[index] = true;
            }
        }
        state.world_space = self.in_world[index];
        if !self.in_world[index] {
            let sample = state.update(target, written, event, dt_ms);
            self.record(index, parent, target, &sample.scalars, dt_ms);
            return sample;
        }
        let mut world = *target;
        let reference = rotation_of(&state.target);
        world[ROTATION].copy_from_slice(&quat_to_euler(&source_world, &reference));
        let mut sample = state.update(&world, written, event, dt_ms);
        let presented_world = euler_to_quat(&rotation_of(&sample.scalars));
        // Nothing blending here or above: the source words stay bit-exact.
        let words = if !state.active && source_parent == presented_parent {
            local
        } else {
            quat_to_euler(&mul(&conj(&presented_parent), &presented_world), &local)
        };
        sample.written |= words.map(f32::to_bits) != self.published[index].map(f32::to_bits);
        sample.scalars[ROTATION].copy_from_slice(&words);
        self.source[index] = source_world;
        self.publish(index, &presented_parent, words, dt_ms);
        sample
    }
}

fn dot(a: &Quat, b: &Quat) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn conj(q: &Quat) -> Quat {
    [q[0], -q[1], -q[2], -q[3]]
}

fn mul(a: &Quat, b: &Quat) -> Quat {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// Rotation vector of the shortest-path rotation (angle in [0, pi]).
fn rotation_vector(q: &Quat) -> [f64; 3] {
    let sign = if q[0] < 0.0 { -1.0 } else { 1.0 };
    let (w, v) = (q[0] * sign, [q[1] * sign, q[2] * sign, q[3] * sign]);
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let k = if n < DEGENERATE_ANGLE { 2.0 / w.max(DEGENERATE_ANGLE) } else { 2.0 * n.atan2(w) / n };
    v.map(|c| c * k)
}

fn exp(r: &[f64; 3]) -> Quat {
    let angle = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
    let k = if angle < DEGENERATE_ANGLE { 0.5 } else { (angle * 0.5).sin() / angle };
    [(angle * 0.5).cos(), r[0] * k, r[1] * k, r[2] * k]
}

/// The rotation of `local_matrix`: angles are negated, rows are row-vector images; the quaternion is of the transpose.
fn euler_to_quat(euler: &[f32; 3]) -> Quat {
    let [a, b, c] = euler.map(|v| -(v as f64));
    let (sa, ca, sb, cb, sc, cc) = (a.sin(), a.cos(), b.sin(), b.cos(), c.sin(), c.cos());
    let r = [
        [cc * cb, -sc * cb, sb],
        [cc * sb * sa + sc * ca, cc * ca - sc * sb * sa, -cb * sa],
        [sc * sa - cc * sb * ca, sc * sb * ca + cc * sa, cb * ca],
    ];
    // Column-vector matrix m = r transposed.
    let m = |i: usize, j: usize| r[j][i];
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [s / 4.0, (m(2, 1) - m(1, 2)) / s, (m(0, 2) - m(2, 0)) / s, (m(1, 0) - m(0, 1)) / s]
    } else if m(0, 0) > m(1, 1) && m(0, 0) > m(2, 2) {
        let s = (1.0 + m(0, 0) - m(1, 1) - m(2, 2)).sqrt() * 2.0;
        [(m(2, 1) - m(1, 2)) / s, s / 4.0, (m(0, 1) + m(1, 0)) / s, (m(0, 2) + m(2, 0)) / s]
    } else if m(1, 1) > m(2, 2) {
        let s = (1.0 + m(1, 1) - m(0, 0) - m(2, 2)).sqrt() * 2.0;
        [(m(0, 2) - m(2, 0)) / s, (m(0, 1) + m(1, 0)) / s, s / 4.0, (m(1, 2) + m(2, 1)) / s]
    } else {
        let s = (1.0 + m(2, 2) - m(0, 0) - m(1, 1)).sqrt() * 2.0;
        [(m(1, 0) - m(0, 1)) / s, (m(0, 2) + m(2, 0)) / s, (m(1, 2) + m(2, 1)) / s, s / 4.0]
    };
    let n = dot(&q, &q).sqrt();
    q.map(|v| v / n)
}

/// Inverse of `euler_to_quat`, on the equivalent Euler triple nearest `reference` (no turn jumps).
fn quat_to_euler(q: &Quat, reference: &[f32; 3]) -> [f32; 3] {
    let [w, x, y, z] = *q;
    // Row-vector matrix entries r[i][j] = column-vector matrix [j][i].
    let r00 = 1.0 - 2.0 * (y * y + z * z);
    let r01 = 2.0 * (x * y + w * z);
    let r02 = 2.0 * (x * z - w * y);
    let r10 = 2.0 * (x * y - w * z);
    let r11 = 1.0 - 2.0 * (x * x + z * z);
    let r12 = 2.0 * (y * z + w * x);
    let r22 = 1.0 - 2.0 * (x * x + y * y);
    let [ra, rb, rc] = reference.map(|v| -(v as f64));
    let cos_b = r00.hypot(r01);
    let b = r02.atan2(cos_b);
    let (a, c) = if cos_b > GIMBAL_COS {
        ((-r12).atan2(r22), (-r01).atan2(r00))
    } else if r02 > 0.0 {
        (r10.atan2(r11) - rc, rc)
    } else {
        (rc - r10.atan2(r11), rc)
    };
    let wrap = |reference: f64, v: f64| reference + (v - reference + PI).rem_euclid(TAU) - PI;
    let near = [wrap(ra, a), wrap(rb, b), wrap(rc, c)];
    let alt = [wrap(ra, a + PI), wrap(rb, PI - b), wrap(rc, c + PI)];
    let cost = |e: &[f64; 3]| (e[0] - ra).abs() + (e[1] - rb).abs() + (e[2] - rc).abs();
    let best = if cost(&alt) < cost(&near) { alt } else { near };
    best.map(|v| -v as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{PI, TAU};

    fn angle_delta(from: f32, to: f32) -> f32 {
        (to - from + PI).rem_euclid(TAU) - PI
    }

    fn pose(x: f32, yaw: f32) -> [f32; 9] {
        [x, 0.0, 0.0, 0.0, yaw, 0.0, 1.0, 1.0, 1.0]
    }

    fn close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
    }

    #[test]
    fn turn_crosses_wrap_by_short_path_and_reaches_exact_endpoint() {
        let from = pose(0.0, 179.0_f32.to_radians());
        let target = pose(0.0, (-179.0_f32).to_radians());
        let mut node = VisualNode::new(from);
        let start = node.update(&target, true, VisualEvent::Boundary, 10.0);
        close(angle_delta(from[HEADING], start.scalars[HEADING]), 0.0);
        let middle = node.update(&target, false, VisualEvent::Continue, 75.0);
        let turn = angle_delta(from[HEADING], middle.scalars[HEADING]);
        assert!(turn > 0.0 && turn < 3.0_f32.to_radians());
        assert!(middle.written);
        let end = node.update(&target, false, VisualEvent::Continue, 75.0);
        assert_eq!(end.scalars, target);
        assert!(end.written);
        close(node.presented_velocity[HEADING], 0.0);
        assert!(!node.update(&target, false, VisualEvent::Continue, 10.0).written);
    }

    #[test]
    fn unmoved_node_through_a_boundary_never_publishes_a_write() {
        // Hair roots keep a constant target; publishing them would clear their solver override.
        let target = pose(3.0, 0.5);
        let mut node = VisualNode::new(target);
        assert!(!node.update(&target, false, VisualEvent::Boundary, 0.0).written);
        for _ in 0..12 {
            assert!(!node.update(&target, false, VisualEvent::Continue, 16.0).written);
        }
    }

    #[test]
    fn stop_keeps_velocity_even_when_position_residual_is_zero() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        let target = pose(1.0, 0.0);
        node.update(&target, true, VisualEvent::Continue, 100.0);
        let start = node.update(&target, false, VisualEvent::Boundary, 10.0);
        // The presented pose moves one update (10 ms at 0.01/ms) through the boundary instead of stalling for it.
        close(start.scalars[0], 1.1);
        close(node.presented_velocity[0], 0.01);
        let middle = node.update(&target, false, VisualEvent::Continue, 75.0);
        assert!(middle.scalars[0] > target[0]);
        assert!(middle.written);
        let end = node.update(&target, false, VisualEvent::Continue, 75.0);
        assert_eq!(end.scalars, target);
        close(node.presented_velocity[0], 0.0);
    }

    #[test]
    fn moving_to_stationary_boundary_preserves_actual_displayed_trajectory_velocity() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        node.update(&pose(1.0, 0.0), true, VisualEvent::Continue, 100.0);
        let target = pose(11.0, 0.0);
        let start = node.update(&target, true, VisualEvent::Boundary, 10.0);
        close(start.scalars[0], 1.1);
        close(node.presented_velocity[0], 0.01);
        let quiet = node.update(&target, false, VisualEvent::Continue, 0.0);
        assert_eq!(quiet.scalars, start.scalars);
        close(node.presented_velocity[0], 0.01);
        let epsilon = node.update(&target, false, VisualEvent::Continue, MIN_VELOCITY_DT_MS);
        assert!(((epsilon.scalars[0] - start.scalars[0]) / MIN_VELOCITY_DT_MS - 0.01).abs() < 0.004);
        let end = node.update(&target, false, VisualEvent::Continue, BLEND_MAX_MS);
        assert_eq!(end.scalars, target);
        close(node.presented_velocity[0], 0.0);
    }

    #[test]
    fn first_incoming_motion_sample_reconciles_without_restarting_boundary_duration() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        node.update(&pose(1.0, 0.0), true, VisualEvent::Continue, 100.0);
        let target = pose(11.0, 0.0);
        let start = node.update(&target, true, VisualEvent::Boundary, 10.0);
        let epsilon = node.update(&pose(11.0002, 0.0), true, VisualEvent::Continue, MIN_VELOCITY_DT_MS);
        assert!(((epsilon.scalars[0] - start.scalars[0]) / MIN_VELOCITY_DT_MS - 0.01).abs() < 0.004);
        let end_target = pose(14.0, 0.0);
        let end = node.update(&end_target, false, VisualEvent::Continue, BLEND_MAX_MS);
        assert_eq!(end.scalars, end_target);
        assert!(end.written);
    }

    #[test]
    fn interruption_restarts_from_current_presented_position_and_velocity() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        let first = pose(10.0, 0.0);
        node.update(&first, true, VisualEvent::Boundary, 0.0);
        let before = node.update(&first, false, VisualEvent::Continue, 75.0);
        let velocity = node.presented_velocity[0];
        let second = pose(-5.0, 0.0);
        let after = node.update(&second, true, VisualEvent::Boundary, 0.0);
        close(after.scalars[0], before.scalars[0]);
        close(node.presented_velocity[0], velocity);
        let epsilon = node.update(&second, false, VisualEvent::Continue, MIN_VELOCITY_DT_MS);
        assert!(((epsilon.scalars[0] - after.scalars[0]) / MIN_VELOCITY_DT_MS - velocity).abs() < 0.004);
        let end = node.update(&second, false, VisualEvent::Continue, BLEND_MAX_MS);
        assert_eq!(end.scalars, second);
        close(node.presented_velocity[0], 0.0);
    }

    #[test]
    fn tiny_dt_keeps_the_velocity_measurement_pending() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        node.update(&pose(1.0, 0.0), true, VisualEvent::Continue, 100.0);
        node.update(&pose(11.0, 0.0), true, VisualEvent::Boundary, 10.0);
        // A rounding-sized step over 0.01 ms would be a 0.02 units/ms velocity: not a sample.
        node.update(&pose(11.0002, 0.0), true, VisualEvent::Continue, 0.01);
        assert!(node.pending_velocity);
        assert_eq!(node.target_velocity[0], 0.0);
        node.update(&pose(11.0002, 0.0), true, VisualEvent::Continue, FRAME_MS);
        assert!(!node.pending_velocity);
        assert!(node.target_velocity[0].abs() < 1e-4);
    }

    #[test]
    fn non_finite_target_publishes_untouched_then_reseeds_without_residual() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        node.update(&pose(10.0, 0.0), true, VisualEvent::Boundary, FRAME_MS);
        for bad in [[f32::NAN, 0.0], [0.0, f32::INFINITY]] {
            let mut node_bad = pose(bad[0], bad[1]);
            node_bad[6] = 1.0;
            let sample = node.update(&node_bad, false, VisualEvent::Continue, FRAME_MS);
            assert!(sample.written && !node.active);
            assert_eq!(sample.scalars.map(f32::to_bits), node_bad.map(f32::to_bits));
            let good = pose(3.0, 0.2);
            let back = node.update(&good, false, VisualEvent::Continue, FRAME_MS);
            assert_eq!(back.scalars, good);
            assert!(back.written && !node.active);
            assert!(node.presented.iter().chain(&node.presented_velocity).all(|v| v.is_finite()));
            assert!(!node.update(&good, false, VisualEvent::Continue, FRAME_MS).written);
            node.update(&pose(10.0, 0.0), true, VisualEvent::Boundary, FRAME_MS);
        }
    }

    #[test]
    fn reset_inside_a_blend_window_writes_only_changed_words() {
        let started = || {
            let mut node = VisualNode::new(pose(0.0, 0.0));
            node.update(&pose(1.0, 0.0), true, VisualEvent::Boundary, 0.0);
            assert!(node.active);
            node
        };
        let mut node = started();
        let presented = node.presented;
        assert!(
            !node.update(&presented, false, VisualEvent::Reset, FRAME_MS).written,
            "same words: no write (hair overrides)"
        );
        let mut node = started();
        assert!(node.update(&pose(1.0, 0.0), false, VisualEvent::Reset, FRAME_MS).written);
    }

    #[test]
    fn steady_clip_has_no_lag_and_preserves_quiet_writer_mask_and_words() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        for index in 1..100 {
            let mut target = pose(index as f32 * 0.1, index as f32 * 0.03);
            target[2] = -0.0;
            let sample = node.update(&target, index % 2 == 0, VisualEvent::Continue, 10.0);
            assert_eq!(sample.scalars.map(f32::to_bits), target.map(f32::to_bits));
            assert_eq!(sample.written, index % 2 == 0);
        }
    }

    #[test]
    fn moving_target_does_not_restart_residual_on_each_clip_write() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        node.update(&pose(10.0, 0.0), true, VisualEvent::Boundary, 0.0);
        let middle = node.update(&pose(11.0, 0.0), true, VisualEvent::Continue, 75.0);
        assert!(middle.scalars[0] > 0.0 && middle.scalars[0] < 11.0);
        let target = pose(12.0, 0.0);
        let end = node.update(&target, true, VisualEvent::Continue, BLEND_MAX_MS);
        assert_eq!(end.scalars, target);
        close(node.presented_velocity[0], 1.0 / BLEND_MAX_MS);
    }

    #[test]
    fn reset_discards_incompatible_parent_history_and_instance_never_lags_gameplay() {
        let mut node = VisualNode::new(pose(0.0, 0.0));
        node.update(&pose(10.0, 1.0), true, VisualEvent::Boundary, 0.0);
        node.update(&pose(10.0, 1.0), false, VisualEvent::Continue, 75.0);
        let reset_target = pose(90.0, -2.0);
        let reset = node.update(&reset_target, false, VisualEvent::Reset, 10.0);
        assert_eq!(reset.scalars, reset_target);
        assert!(reset.written);
        assert_eq!(node.presented_velocity, [0.0; 9]);
        assert!(!node.update(&reset_target, false, VisualEvent::Continue, 10.0).written);

        let mut instance = VisualNode::instance(pose(0.0, 0.0));
        let target = pose(50.0, 1.0);
        let start = instance.update(&target, true, VisualEvent::Boundary, 0.0);
        assert_eq!(start.scalars[TRANSLATION], target[TRANSLATION]);
        close(start.scalars[HEADING], 0.0);
        let moving = pose(60.0, 1.0);
        let middle = instance.update(&moving, true, VisualEvent::Continue, 75.0);
        assert_eq!(middle.scalars[TRANSLATION], moving[TRANSLATION]);
        assert!(middle.scalars[HEADING] > 0.0 && middle.scalars[HEADING] < 1.0);
    }

    /// Seed 1791895437 updates 3768..3790 (chair ride): instance yaw -3.165 -> 0 and osakaRoot yaw 0 -> -3.348 in
    /// consecutive Boundary updates (composite -3.165 -> -3.348, a 10.5 degree source step).
    #[test]
    fn compensated_heading_handoff_keeps_the_composite_on_the_short_path() {
        let mut instance = VisualNode::instance(pose(0.0, -3.074));
        let mut root = VisualNode::new(pose(0.0, -3.074)); // seeded with the composite, as the world's Reset does
        let steps = [
            (-3.074, 0.0, VisualEvent::Continue),
            (-3.165, 0.0, VisualEvent::Boundary),
            (0.0, -3.348, VisualEvent::Boundary),
        ]
        .into_iter()
        .chain((0..30).map(|_| (0.0, -3.348, VisualEvent::Continue)));
        let (mut previous, mut path, mut worst) = (None, 0.0_f32, 0.0_f32);
        let mut last = (0.0, 0.0);
        for (source_instance, source_root, event) in steps {
            let presented_instance =
                instance.update(&pose(0.0, source_instance), true, event, 16.666666).scalars[HEADING];
            let presented_root = root
                .update_under_heading(
                    &pose(0.0, source_root),
                    true,
                    event,
                    16.666666,
                    source_instance,
                    presented_instance,
                )
                .scalars[HEADING];
            let composite = presented_root + presented_instance;
            path += previous.map_or(0.0, |p| angle_delta(p, composite).abs());
            worst = worst.max(angle_delta(source_root + source_instance, composite).abs());
            previous = Some(composite);
            last = (presented_instance, presented_root);
        }
        // Per-channel blending of the same handoff measured 7.07 rad of composite path (the long way round).
        assert!(path < 0.35 && worst < 0.35, "composite heading path {path} rad, worst error {worst} rad");
        assert_eq!(last.0.to_bits(), 0.0_f32.to_bits());
        assert_eq!(last.1.to_bits(), (-3.348_f32).to_bits());
    }

    fn full(x: f32, rx: f32, ry: f32, rz: f32) -> [f32; 9] {
        [x, 0.0, 0.0, rx, ry, rz, 1.0, 1.0, 1.0]
    }

    /// Geodesic angle between the rotations of two Euler triples.
    fn rotation_gap(a: &[f32; 9], b: &[f32; 9]) -> f64 {
        let qa = euler_to_quat(&rotation_of(a));
        let qb = euler_to_quat(&rotation_of(b));
        2.0 * dot(&qa, &qb).abs().min(1.0).acos()
    }

    #[test]
    #[expect(clippy::approx_constant, reason = "deliberate near-pi/2 test inputs, not the constant")]
    fn euler_quaternion_round_trip_is_nearest_branch() {
        for euler in
            [[0.3, -0.7, 1.1], [3.0, -3.3, 0.1], [0.4, 1.5707, -2.0], [-0.4, -1.5707, 2.5], [0.2, 1.5707964, 0.9]]
        {
            let back = quat_to_euler(&euler_to_quat(&euler), &euler);
            assert!(
                rotation_gap(&full(0.0, euler[0], euler[1], euler[2]), &full(0.0, back[0], back[1], back[2])) < 1e-5
            );
            for axis in 0..3 {
                assert!((back[axis] - euler[axis]).abs() < 1e-3 || axis != 1, "{euler:?} -> {back:?}");
            }
        }
    }

    #[test]
    #[expect(clippy::needless_range_loop, reason = "index loop over parallel fixed-size arrays")]
    fn boundary_is_continuous_in_value_and_velocity() {
        let mut node = VisualNode::new(full(0.0, 0.1, 0.2, 0.0));
        let mut state = full(0.0, 0.1, 0.2, 0.0);
        for _ in 0..10 {
            state[0] += 0.16;
            state[HEADING] += 0.004;
            node.update(&state, true, VisualEvent::Continue, 16.0);
        }
        let before = node.presented;
        let velocity = node.presented_velocity;
        let jump = full(40.0, -1.0, 2.0, 0.5);
        let start = node.update(&jump, true, VisualEvent::Boundary, 16.0);
        // The boundary update advances the presented pose by one update at its own velocity.
        close(start.scalars[0], before[0] + velocity[0] * 16.0);
        let spin = velocity[ROTATION].iter().map(|v| v * v).sum::<f32>().sqrt() * 16.0;
        assert!((rotation_gap(&start.scalars, &before) as f32 - spin).abs() < 1e-4);
        for channel in 0..9 {
            assert!((node.presented_velocity[channel] - velocity[channel]).abs() < 1e-5, "channel {channel}");
        }
        let next = node.update(&jump, false, VisualEvent::Continue, 0.01);
        assert!(((next.scalars[0] - start.scalars[0]) / 0.01 - velocity[0]).abs() < 0.001);
    }

    #[test]
    fn no_overshoot_when_velocity_opposes_or_follows_the_offset() {
        // Presented moves +x at 0.01/ms; boundary target is ahead (opposed) or behind (aligned).
        // The blend floor (150 ms) can exceed the no-overshoot time (120 ms here) by a hair: bounded, not zero.
        for target_x in [1.5_f32, 0.5] {
            let mut node = VisualNode::new(pose(0.0, 0.0));
            node.update(&pose(1.0, 0.0), true, VisualEvent::Continue, 100.0);
            let target = pose(target_x, 0.0);
            node.update(&target, true, VisualEvent::Boundary, 10.0);
            let sign = (1.0 - target_x).signum();
            for _ in 0..400 {
                let sample = node.update(&target, false, VisualEvent::Continue, 1.0);
                assert!(sign * (sample.scalars[0] - target_x) >= -1e-2, "overshoot to {}", sample.scalars[0]);
            }
            assert_eq!(node.presented, target);
        }
    }

    #[test]
    fn blend_time_scales_with_offset_and_stays_bounded() {
        let small = {
            let mut n = VisualNode::new(pose(0.0, 0.0));
            n.update(&pose(0.05, 0.0), true, VisualEvent::Boundary, 0.0);
            n.duration_ms[0]
        };
        let large = {
            let mut n = VisualNode::new(pose(0.0, 0.0));
            n.update(&pose(500.0, 0.0), true, VisualEvent::Boundary, 0.0);
            n.duration_ms[0]
        };
        assert!(small < large && small >= BLEND_MIN_MS && large <= BLEND_MAX_MS);
    }

    #[test]
    #[expect(clippy::approx_constant, reason = "deliberate near-pi/2 test inputs, not the constant")]
    fn rotation_blends_by_shortest_path_including_half_turn_and_gimbal() {
        let cases = [
            (full(0.0, 0.0, 0.0, 0.0), full(0.0, 0.0, PI, 0.0)),
            (full(0.0, 0.0, 3.0, 0.0), full(0.0, 0.0, -3.0, 0.0)),
            (full(0.0, 0.3, 1.5707, 0.2), full(0.0, -0.3, 1.5707, 0.9)),
            (full(0.0, 0.3, -1.5707, 0.2), full(0.0, -0.3, 1.5707, 0.2)),
        ];
        for (from, to) in cases {
            let mut node = VisualNode::new(from);
            let mut last = node.update(&to, true, VisualEvent::Boundary, 10.0).scalars;
            assert!(rotation_gap(&last, &from) < 1e-4);
            let total = rotation_gap(&from, &to);
            let mut path = 0.0;
            for _ in 0..(BLEND_MAX_MS as usize + 50) {
                let next = node.update(&to, false, VisualEvent::Continue, 1.0).scalars;
                assert!(next.iter().all(|v| v.is_finite()));
                let step = rotation_gap(&last, &next);
                assert!(step < 0.05, "step {step}");
                path += step;
                last = next;
            }
            assert_eq!(last, to);
            assert!(path < total + 0.05, "rotation took the long way: {path} vs {total}");
        }
    }

    #[test]
    fn rotation_interruption_restarts_from_presented_pose() {
        let mut node = VisualNode::new(full(0.0, 0.0, 0.0, 0.0));
        let first = full(0.0, 0.0, 2.0, 0.0);
        node.update(&first, true, VisualEvent::Boundary, 0.0);
        let before = node.update(&first, false, VisualEvent::Continue, 40.0);
        let after = node.update(&full(0.0, 1.0, -1.0, 0.0), true, VisualEvent::Boundary, 0.0);
        assert!(rotation_gap(&before.scalars, &after.scalars) < 1e-4);
    }

    #[test]
    fn zero_offset_boundary_publishes_nothing_and_reset_is_exact() {
        let target = full(3.0, 0.4, -2.0, 1.0);
        let mut node = VisualNode::new(target);
        let sample = node.update(&target, false, VisualEvent::Boundary, 16.0);
        assert_eq!(sample.scalars.map(f32::to_bits), target.map(f32::to_bits));
        assert!(!sample.written);
        let reseed = full(-9.0, 2.0, 3.0, -3.0);
        let reset = node.update(&reseed, false, VisualEvent::Reset, 16.0);
        assert_eq!(reset.scalars.map(f32::to_bits), reseed.map(f32::to_bits));
        assert_eq!(node.presented_velocity, [0.0; 9]);
        assert!(!node.update(&reseed, false, VisualEvent::Continue, 16.0).written);
    }

    #[test]
    fn random_updates_stay_finite_and_converge() {
        let mut seed = 0x2545_f491_u32;
        let mut random = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        let mut node = VisualNode::new(pose(0.0, 0.0));
        let mut target = pose(0.0, 0.0);
        for _ in 0..20_000 {
            let event = match random() {
                r if r < 0.03 => VisualEvent::Reset,
                r if r < 0.15 => VisualEvent::Boundary,
                _ => VisualEvent::Continue,
            };
            if random() < 0.4 {
                for value in target.iter_mut().take(6) {
                    *value = (random() - 0.5) * 14.0;
                }
                target[6] = 0.5 + random();
                target[7] = 0.5 + random();
                target[8] = 0.5 + random();
            }
            let dt = if random() < 0.1 { 0.0 } else { random() * 40.0 };
            let sample = node.update(&target, random() < 0.5, event, dt);
            assert!(sample.scalars.iter().chain(node.presented_velocity.iter()).all(|v| v.is_finite()));
        }
        node.update(&target, false, VisualEvent::Continue, BLEND_MAX_MS * 2.0);
        node.update(&target, false, VisualEvent::Continue, BLEND_MAX_MS * 2.0);
        assert_eq!(node.presented, target);
    }
    /// A planted limb: the parent tilts about z at the boundary while the child counter-rotates, so the child's world
    /// orientation is continuous. Blended in world space the child stays put while the parent glides (a local blend
    /// would swing it by the parent's offset), and the source words return bit-exactly.
    #[test]
    fn world_blended_child_stays_planted_under_a_blending_parent() {
        let mut frames = WorldFrames::new(vec![[0.0; 3]; 2]);
        let (mut parent, mut child) = (VisualNode::new(pose(0.0, 0.0)), VisualNode::new(pose(0.0, 0.0)));
        let still = [0.0_f32; 9];
        let (tilt_parent, tilt_child) =
            ([0.0, 0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 0.0, 0.0, -0.4, 1.0, 1.0, 1.0]);
        let step = |frames: &mut WorldFrames,
                    parent: &mut VisualNode,
                    child: &mut VisualNode,
                    p: &[f32; 9],
                    c: &[f32; 9],
                    event,
                    dt| {
            frames.begin(&still, &still);
            let presented_parent = parent.update(p, true, event, dt);
            frames.record(0, None, p, &presented_parent.scalars, dt);
            let presented_child = frames.update(child, 1, Some(0), c, true, event, dt);
            (presented_parent.scalars, presented_child)
        };
        let rest = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        step(&mut frames, &mut parent, &mut child, &rest, &rest, VisualEvent::Continue, 16.0);
        step(&mut frames, &mut parent, &mut child, &tilt_parent, &tilt_child, VisualEvent::Boundary, 16.0);
        let mut worst_world = 0.0_f64;
        let mut saw_parent_offset = false;
        for _ in 0..40 {
            let (p, c) =
                step(&mut frames, &mut parent, &mut child, &tilt_parent, &tilt_child, VisualEvent::Continue, 16.0);
            let world = mul(&euler_to_quat(&rotation_of(&p)), &euler_to_quat(&rotation_of(&c.scalars)));
            worst_world = worst_world.max(rotation_vector(&world).iter().map(|v| v * v).sum::<f64>().sqrt());
            saw_parent_offset |= (p[ROTATION_WORDS[2]] - tilt_parent[ROTATION_WORDS[2]]).abs() > 0.05;
        }
        assert!(saw_parent_offset, "the parent must be blending");
        assert!(worst_world < 1e-3, "the child's world orientation drifted by {worst_world} rad");
        let (p, c) = step(
            &mut frames,
            &mut parent,
            &mut child,
            &tilt_parent,
            &tilt_child,
            VisualEvent::Continue,
            BLEND_MAX_MS * 2.0,
        );
        assert_eq!(p.map(f32::to_bits), tilt_parent.map(f32::to_bits));
        assert_eq!(c.scalars.map(f32::to_bits), tilt_child.map(f32::to_bits));
    }
    #[test]
    fn small_residual_is_dropped_at_a_source_pop_and_large_one_is_kept() {
        let flip = |residual: f32| {
            let mut node = VisualNode::new(full(0.0, 0.0, 0.0, 0.0));
            node.update(&full(0.0, residual, 0.0, 0.0), true, VisualEvent::Boundary, 16.0);
            node.update(&full(0.0, residual, 0.0, 0.0), true, VisualEvent::Continue, 16.0);
            // Source pops by 2 rad on the same axis while the residual is still running.
            let sample = node.update(&full(0.0, residual + 2.0, 0.0, 0.0), true, VisualEvent::Continue, 16.0);
            // Distance of the presented rotation from the source target after the pop.
            rotation_gap(&sample.scalars, &full(0.0, residual + 2.0, 0.0, 0.0))
        };
        assert!(flip(0.1) < 1e-6, "a small residual must not be carried across a pop");
        assert!(flip(1.5) > 0.5, "a residual comparable to the pop is what hides it");
    }

    #[test]
    fn residual_is_dropped_by_pop_size_for_the_whole_body_too() {
        let mut node = VisualNode::heading_root(full(0.0, 0.0, 0.0, 0.0));
        node.update(&full(0.0, 0.0, 0.5, 0.0), true, VisualEvent::Boundary, 16.0);
        node.update(&full(0.0, 0.0, 0.5, 0.0), true, VisualEvent::Continue, 16.0);
        // A 2 rad pop with a 0.5 rad residual running: the residual must not swing the body across the pop.
        let sample = node.update(&full(0.0, 0.0, 2.5, 0.0), true, VisualEvent::Continue, 16.0);
        assert!(rotation_gap(&sample.scalars, &full(0.0, 0.0, 2.5, 0.0)) < 1e-6);
    }

    #[test]
    fn only_ordinary_spin_is_carried_across_a_boundary() {
        let mut node = VisualNode::new(full(0.0, 0.0, 0.0, 0.0));
        let mut yaw = 0.0;
        for _ in 0..10 {
            yaw += 0.8;
            node.update(&full(0.0, 0.0, yaw, 0.0), true, VisualEvent::Continue, 16.667);
        }
        let before = node.presented;
        let start = node.update(&full(0.0, 0.0, yaw, 0.0), true, VisualEvent::Boundary, 16.667);
        assert!(
            rotation_gap(&start.scalars, &before) < 0.25 + 1e-4,
            "a 0.8 rad/update source spin was carried through the boundary"
        );
    }

    #[test]
    fn hermite_fit_reproduces_value_and_derivative() {
        let (offset, velocity) = hermite_fit(0.3, -0.002, 120.0, 300.0);
        let (value, derivative) = residual_at(offset, velocity, 120.0, 300.0);
        assert!((value - 0.3).abs() < 1e-5 && (derivative + 0.002).abs() < 1e-7, "{value} {derivative}");
    }
}
