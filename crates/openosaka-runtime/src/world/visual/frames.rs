//! World orientation of every node, so a rotation can be blended in world space (planted feet stay planted).

use super::hermite::{hermite_fit, residual_at};
use super::quat::{Quat, conj, euler_to_quat, mul, quat_to_euler, rotation_vector};
use super::{
    MIN_VELOCITY_DT_MS, POP_RAD, ROTATION, ROTATION_WORDS, VisualEvent, VisualNode, VisualSample, WORLD_RESTART_WINDOW,
    rotation_of,
};

/// World orientation of every node, source and presented, so a node's rotation can be blended in world space.
///
/// A planted foot is a chain whose local pops cancel in world space (a hip that tilts while the legs counter-rotate).
/// Blending each joint's local rotation breaks that cancellation and swings the foot by the lever arm; blending the
/// joint's world orientation keeps it, and the local rotation is recovered through the presented parent
/// (`conj(presented parent) * presented world`), exactly as `KoshiBasis` does for translation. A source that moves the
/// limb rigidly with its parent is the opposite case (local words continuous, world orientation popping), so each
/// boundary picks, per node, the space in which the offset is smaller. Parents must be updated before their children.
/// Composition is `world = parent * local` (the quaternions are of the column-vector transposes).
pub(in crate::world) struct WorldFrames {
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
    /// The node that turns the body: its orientation always blends in world space. The source turns the nodes above it against
    /// it in one update, and blends of their own, each as long as its own turn, would swing her past her new heading and back.
    body: Option<usize>,
}

impl WorldFrames {
    /// Test probe: nothing has been recorded or begun (the Original path must never reach this state).
    #[cfg(test)]
    pub(in crate::world) fn is_untouched(&self) -> bool {
        let identity = [1.0, 0.0, 0.0, 0.0];
        self.instance == (identity, identity) && self.presented.iter().all(|q| *q == identity)
    }
    /// `published`: each node's current local Euler words; `body`: the node that turns the body.
    pub(in crate::world) fn new(published: Vec<[f32; 3]>, body: Option<usize>) -> Self {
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
            body,
        }
    }

    /// Whether every node follows its source's own words: none is blended as a world orientation.
    pub(in crate::world) fn all_local(&self) -> bool {
        !self.in_world.contains(&true)
    }

    /// Start of an update: the gameplay instance heading above every root.
    pub(in crate::world) fn begin(&mut self, source_instance: &[f32; 9], presented_instance: &[f32; 9]) {
        self.instance = (euler_to_quat(&rotation_of(source_instance)), euler_to_quat(&rotation_of(presented_instance)));
    }

    /// End of the update in which she comes back into the room, every node reset: she did not turn from where she was when she
    /// left to this pose.
    pub(in crate::world) fn halt(&mut self) {
        self.omega.fill([[0.0; 3]; 2]);
        self.spin_from.fill(None);
    }

    /// World orientation of node `index` in the source pose of this update.
    pub(in crate::world) fn source(&self, index: usize) -> &Quat {
        &self.source[index]
    }

    /// World orientation of node `index` as presented in this update.
    pub(in crate::world) fn presented(&self, index: usize) -> &Quat {
        &self.presented[index]
    }

    fn parents(&self, parent: Option<usize>) -> (Quat, Quat) {
        parent.map_or(self.instance, |parent| (self.source[parent], self.presented[parent]))
    }

    /// `euler_to_quat(words)` for node `index`, converted only when neither `state` nor the last call has converted them.
    fn source_quat(&mut self, index: usize, words: &[f32; 3], state: &VisualNode) -> Quat {
        let bits = words.map(f32::to_bits);
        match self.source_q[index] {
            Some((cached, quat)) if cached == bits => quat,
            _ => {
                let quat = state.converted(words).unwrap_or_else(|| euler_to_quat(words));
                self.source_q[index] = Some((bits, quat));
                quat
            }
        }
    }

    /// A node blended in local space, by `state`: record its frames for its children.
    pub(in crate::world) fn record(
        &mut self,
        state: &VisualNode,
        index: usize,
        parent: Option<usize>,
        source: &[f32; 9],
        presented: &[f32; 9],
        dt_ms: f32,
    ) {
        let (source_parent, presented_parent) = self.parents(parent);
        let words = rotation_of(source);
        let source_local = self.source_quat(index, &words, state);
        self.source[index] = mul(&source_parent, &source_local);
        self.publish(index, &presented_parent, rotation_of(presented), (&words, &source_local), dt_ms);
    }

    /// The presented angular velocity of node `index` as of its last publish.
    fn omega_of(&self, index: usize) -> [[f32; 3]; 2] {
        let Some((world, local, dt_ms)) = self.spin_from[index] else { return self.omega[index] };
        let spin =
            |now: &Quat, before: &Quat| rotation_vector(&mul(now, &conj(before))).map(|v| (v / dt_ms as f64) as f32);
        [spin(&self.presented[index], &world), spin(&self.published_q[index], &local)]
    }

    /// Store the presented local words and world orientation of `index`, and what their angular velocities come from.
    /// `source` is the source's local rotation, converted: with nothing blending it is the presented one.
    fn publish(
        &mut self,
        index: usize,
        presented_parent: &Quat,
        words: [f32; 3],
        source: (&[f32; 3], &Quat),
        dt_ms: f32,
    ) {
        let bits = words.map(f32::to_bits);
        let local = if bits == self.published[index].map(f32::to_bits) {
            self.published_q[index]
        } else if bits == source.0.map(f32::to_bits) {
            *source.1
        } else {
            euler_to_quat(&words)
        };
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
    pub(in crate::world) fn update(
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
        let local_q = self.source_quat(index, &local, state);
        let source_world = mul(&source_parent, &local_q);
        if event == VisualEvent::Boundary {
            let size = |q: &Quat| rotation_vector(q).iter().map(|v| v * v).sum::<f64>();
            let in_local = size(&mul(&self.published_q[index], &conj(&local_q)));
            let in_world = size(&mul(&self.presented[index], &conj(&source_world)));
            let world = self.body == Some(index) || in_world < in_local;
            if world != self.in_world[index] {
                // Re-express the node's history in the other space (presented pose and angular velocity).
                let (presented, target) = if world {
                    let target = quat_to_euler(&source_world, &rotation_of(&state.target));
                    (quat_to_euler(&self.presented[index], &target), target)
                } else {
                    (self.published[index], local)
                };
                state.disturb();
                state.presented[ROTATION].copy_from_slice(&presented);
                state.presented_q = euler_to_quat(&presented);
                state.target[ROTATION].copy_from_slice(&target);
                state.target_q = euler_to_quat(&target);
                state.presented_velocity[ROTATION].copy_from_slice(&self.omega_of(index)[usize::from(!world)]);
                self.in_world[index] = world;
            }
        }
        // Once its blend is over and nothing above it blends either, a node follows the source's own words again: they are
        // the presented ones.
        if event == VisualEvent::Continue
            && self.in_world[index]
            && !state.active
            && source_parent == presented_parent
            && self.source[index] == self.presented[index]
        {
            let velocity = self.omega_of(index)[1];
            state.disturb();
            state.target[ROTATION].copy_from_slice(&self.published[index]);
            state.presented[ROTATION].copy_from_slice(&self.published[index]);
            (state.target_q, state.presented_q) = (self.published_q[index], self.published_q[index]);
            state.target_velocity[ROTATION].copy_from_slice(&velocity);
            state.presented_velocity[ROTATION].copy_from_slice(&velocity);
            self.in_world[index] = false;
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
                state.disturb();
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
            self.record(state, index, parent, target, &sample.scalars, dt_ms);
            return sample;
        }
        let mut world = *target;
        let reference = rotation_of(&state.target);
        world[ROTATION].copy_from_slice(&quat_to_euler(&source_world, &reference));
        let mut sample = state.update(&world, written, event, dt_ms);
        // Nothing blending here or above: the source words stay bit-exact.
        let words = if !state.active && source_parent == presented_parent {
            local
        } else {
            quat_to_euler(&mul(&conj(&presented_parent), &state.presented_q), &local)
        };
        sample.written |= words.map(f32::to_bits) != self.published[index].map(f32::to_bits);
        sample.scalars[ROTATION].copy_from_slice(&words);
        self.source[index] = source_world;
        self.publish(index, &presented_parent, words, (&local, &local_q), dt_ms);
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reset puts her in another pose: the clip that starts right after it blends from rest, not from a turn she never made.
    #[test]
    fn a_blend_right_after_a_reset_starts_from_rest() {
        let pose = |yaw: f32| [0.0, 0.0, 0.0, 0.0, yaw, 0.0, 1.0, 1.0, 1.0];
        let (mut frames, mut node) = (WorldFrames::new(vec![[0.0; 3]], Some(0)), VisualNode::whole_body(pose(0.0)));
        let still = pose(0.0);
        let events = [VisualEvent::Continue, VisualEvent::Reset, VisualEvent::Boundary]
            .into_iter()
            .chain([VisualEvent::Continue; 8]);
        for (update, event) in events.enumerate() {
            let target = pose(if update == 0 { 0.0 } else { 1.2 });
            frames.begin(&still, &still);
            let sample = frames.update(&mut node, 0, None, &target, true, event, 16.0);
            if event == VisualEvent::Reset {
                frames.halt();
            }
            assert!((sample.scalars[4] - target[4]).abs() < 1e-5, "update {update}: at {}", sample.scalars[4]);
        }
    }
}
