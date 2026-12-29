//! The presented pose of a run, sampled per frame and bone, and how a frame of it is scored.

use openosaka_core::math::{Mat4, length, local_matrix, multiply, sub};

use super::looks::Anatomy;
use super::{Bones, Capturer, Cfg, Info, Scope, Trace};
use crate::debug::audit::AuditError;
use crate::world::Autonomous;
use crate::world::physics;
use crate::world::transition::PoseBoundary;
use openosaka_content::contract::DYNAMICS_BONE;

impl Trace {
    /// A trace of the bones `names`; `played` says whether the game itself plays what it will hold, so that how it looks is
    /// judged too.
    pub(super) fn new(bones: &Bones, cfg: &Cfg<'_>, played: bool) -> Self {
        let names = &bones.names;
        let body_bone = names.iter().position(|name| name == "koshi").unwrap_or(0);
        // Nobody sees the place of the instance, from which the meshes hang, nor the node the garments are simulated around:
        // only what the hips carry is looked at.
        let mut judged = vec![false; names.len()];
        for bone in 0..names.len() {
            judged[bone] = bone == body_bone
                || names[bone] != DYNAMICS_BONE && bones.parents[bone].is_some_and(|parent| judged[parent]);
        }
        Self {
            bones: names.len(),
            body_bone,
            placed: judged.iter().zip(&bones.skinned).map(|(&judged, &skinned)| judged && skinned).collect(),
            judged,
            anatomy: if played { Anatomy::new(names) } else { None },
            rv: vec![],
            tl: vec![],
            wp: vec![],
            rp: vec![],
            trv: vec![],
            twp: vec![],
            dm: vec![],
            inst: vec![],
            rr: vec![],
            tr: vec![],
            info: vec![],
            reset: vec![],
            cloth: vec![],
            body: vec![],
            plain: cfg.plain,
        }
    }
    pub(super) fn clear(&mut self) {
        for v in [&mut self.rv, &mut self.tl, &mut self.wp, &mut self.rp, &mut self.inst, &mut self.trv, &mut self.twp]
        {
            v.clear();
        }
        self.dm.clear();
        self.rr.clear();
        self.tr.clear();
        self.info.clear();
        self.reset.clear();
        self.cloth.clear();
        self.body.clear();
    }
    /// Reserves room for `frames` more frames of every series, for a run whose length is known.
    pub(super) fn reserve(&mut self, frames: usize) {
        let samples = frames * self.bones;
        for v in [&mut self.rv, &mut self.tl, &mut self.wp, &mut self.rp, &mut self.trv, &mut self.twp] {
            v.reserve(samples);
        }
        self.dm.reserve(samples);
        self.rr.reserve(samples);
        self.tr.reserve(samples);
        self.reset.reserve(samples);
        self.inst.reserve(frames);
        self.info.reserve(frames);
        self.cloth.reserve(frames);
        self.body.reserve(frames);
    }
    pub(super) fn frames(&self) -> usize {
        self.info.len()
    }
    /// How frame `frame` (>= 2) of `bone` is judged. `Full`: a boundary event lies in the second-difference window, so the
    /// layer must have removed the source's pop: the presented metrics count. `Excess`: no event; any source
    /// discontinuity here is motion the layer passes through by design (e.g. the source's own glitch inside a
    /// controller blend), so only what the layer ADDS to the authoritative pose counts ([`Self::excess`]), as far as it shows. `Reset`: an
    /// intended reseed without interpolation (gate/outfit/room/clothing change) is in the window: excluded, counted.
    pub(super) fn scope(&self, frame: usize, bone: usize) -> Scope {
        if self.plain {
            return Scope::Full;
        }
        if self.reset[self.at(frame, bone)] || self.reset[self.at(frame - 1, bone)] {
            return Scope::Reset;
        }
        if (frame - 2..=frame).any(|f| self.info[f].event) { Scope::Full } else { Scope::Excess }
    }
    /// rot_step, pos_step, rot_acc, pos_acc of the layer's displacement alone (presented minus authoritative); the
    /// rotation part uses the displacement rotation itself, so a source step near pi (where rotation vectors flip) cancels.
    pub(super) fn excess(&self, frame: usize, bone: usize) -> [f32; 4] {
        let (i, p, pp) = (self.at(frame, bone), self.at(frame - 1, bone), self.at(frame - 2, bone));
        let (spin, before) = (rel_vec(&self.dm[p], &self.dm[i]), rel_vec(&self.dm[pp], &self.dm[p]));
        let shift = |k: usize| sub(self.wp[k], self.twp[k]);
        let (step, previous) = (sub(shift(i), shift(p)), sub(shift(p), shift(pp)));
        [length(spin), length(step), length(sub(spin, before)), length(sub(step, previous))]
    }
    pub(super) fn at(&self, frame: usize, bone: usize) -> usize {
        frame * self.bones + bone
    }
    /// rot_step, pos_step, rot_acc, pos_acc of a rotation-vector/world-position series at `frame` (>= 2): the path in the room,
    /// which is what a viewer sees whatever the gameplay instance and koshi each do of it.
    fn series(&self, rv: &[[f32; 3]], wp: &[[f32; 3]], frame: usize, bone: usize) -> [f32; 4] {
        let (i, p, pp) = (self.at(frame, bone), self.at(frame - 1, bone), self.at(frame - 2, bone));
        let (step, before) = (sub(wp[i], wp[p]), sub(wp[p], wp[pp]));
        [length(rv[i]), length(step), length(sub(rv[i], rv[p])), length(sub(step, before))]
    }
    /// The authoritative pose's [`Self::series`].
    pub(super) fn authoritative(&self, frame: usize, bone: usize) -> [f32; 4] {
        self.series(&self.trv, &self.twp, frame, bone)
    }
    /// [`METRICS`] and the local translation step of `bone` at `frame` (>= 2).
    pub(super) fn metrics(&self, frame: usize, bone: usize) -> ([f32; 6], f32) {
        let (i, p, pp) = (self.at(frame, bone), self.at(frame - 1, bone), self.at(frame - 2, bone));
        let [rot_step, pos_step, rot_acc, pos_acc] = self.series(&self.rv, &self.wp, frame, bone);
        let rel = sub(self.rp[i], self.rp[p]);
        let rel_before = sub(self.rp[p], self.rp[pp]);
        (
            [rot_step, pos_step, rot_acc, pos_acc, length(rel), length(sub(rel, rel_before))],
            length(sub(self.tl[i], self.tl[p])),
        )
    }
    /// How far the source moves the body (koshi in the room) in `frame` (>= 1).
    pub(super) fn body_step(&self, frame: usize) -> f32 {
        length(sub(self.twp[self.at(frame, self.body_bone)], self.twp[self.at(frame - 1, self.body_bone)]))
    }
    /// The source puts the body somewhere else within the second-difference window of `frame` (>= 2): the layer follows it at
    /// once, so the position metrics of just these frames are not judged (rotation still is).
    pub(super) fn teleporting(&self, frame: usize, limit: f32) -> bool {
        (frame - 2..=frame).any(|f| self.body_step(f.max(1)) > limit)
    }
}

pub(super) fn rot3(m: &Mat4) -> [f32; 9] {
    [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]]
}
/// `a^T b` of orthonormal row-major 3x3 matrices.
fn rel_mat(a: &[f32; 9], b: &[f32; 9]) -> [f32; 9] {
    std::array::from_fn(|k| (0..3).map(|j| a[j * 3 + k / 3] * b[j * 3 + k % 3]).sum())
}

/// Orientation of a world matrix with the scale removed (rows normalised).
fn world_rotation(m: &Mat4) -> [f32; 9] {
    let row = |r: usize| {
        let v = [m[r * 4], m[r * 4 + 1], m[r * 4 + 2]];
        let n = length(v).max(1e-12);
        [v[0] / n, v[1] / n, v[2] / n]
    };
    let (a, b, c) = (row(0), row(1), row(2));
    [a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]]
}

/// Rotation vector (axis * angle) of `a^T b` for orthonormal row-major 3x3 matrices.
pub(super) fn rel_vec(a: &[f32; 9], b: &[f32; 9]) -> [f32; 3] {
    let rel = |r: usize, c: usize| (0..3).map(|k| a[k * 3 + r] * b[k * 3 + c]).sum::<f32>();
    let trace = rel(0, 0) + rel(1, 1) + rel(2, 2);
    let s = [(rel(1, 2) - rel(2, 1)) * 0.5, (rel(2, 0) - rel(0, 2)) * 0.5, (rel(0, 1) - rel(1, 0)) * 0.5];
    let sin = length(s);
    let theta = sin.atan2((trace - 1.0) * 0.5);
    if sin > 1e-7 { [s[0] * theta / sin, s[1] * theta / sin, s[2] * theta / sin] } else { s }
}

pub(super) fn unit_scale(s: &[f32; 9]) -> Mat4 {
    local_matrix(&[s[0], s[1], s[2], s[3], s[4], s[5], 1.0, 1.0, 1.0])
}

impl Capturer {
    pub(super) fn new(bones: usize) -> Self {
        Self {
            previous: vec![[0.0; 9]; bones],
            world: vec![[0.0; 16]; bones],
            relative: vec![[0.0; 16]; bones],
            previous_target: vec![[0.0; 9]; bones],
            target_world: vec![[0.0; 16]; bones],
            gates: vec![0; bones],
            room: None,
            clothing: String::new(),
        }
    }

    /// Append the presented pose of the last callback (`Transition::samples`) and its controller info.
    /// World positions compose the gameplay instance, translation included: at walk arrivals and door handoffs the
    /// source moves the instance and counter-moves koshi, so only the composite is meaningful.
    fn capture(&mut self, world: &Autonomous<'_>, info: Info, trace: &mut Trace) -> Result<(), AuditError> {
        let actor = world.sim.actor();
        let pose = &actor.pose;
        let instance =
            if world.visual.smooth_transitions { world.transition.presented_instance() } else { actor.instance };
        trace.inst.push([instance[0], instance[1], instance[2]]);
        let (target_instance, instance) = (local_matrix(&actor.instance), local_matrix(&instance));
        let first = trace.info.is_empty();
        let frame = trace.info.len();
        let room = world.room_gate;
        let clothing = world.sim.clothing();
        // Out of the room she is not drawn (`roomOut`): whatever she does there, the bath, is not looked at.
        let hidden = actor.room_flag == Some(0.0);
        let all_reset = hidden || !first && (room != self.room || clothing != self.clothing);
        self.room = room;
        self.clothing.clear();
        self.clothing.push_str(clothing);
        for (bone, (target, sample)) in pose.osaka().iter().zip(world.transition.samples()).enumerate() {
            let gate = target.render_gate().to_bits();
            let reset = all_reset || (!first && gate != self.gates[bone]);
            self.gates[bone] = gate;
            let s = sample.scalars;
            let parent_reset = pose.parent(bone).is_some_and(|p| trace.reset[trace.at(frame, p)]);
            trace.reset.push(parent_reset || reset);
            let local = local_matrix(&s);
            let (parent, relative_parent) = match pose.parent(bone) {
                Some(p) => {
                    if p >= bone {
                        return Err(AuditError::Observe {
                            cause: format!("bone {bone}: its parent {p} is not evaluated first"),
                        });
                    }
                    (self.world[p], self.relative[p])
                }
                None => (instance, openosaka_core::math::IDENTITY),
            };
            let matrix = multiply(&local, &parent);
            self.world[bone] = matrix;
            let relative = multiply(&local, &relative_parent);
            self.relative[bone] = relative;
            trace.rp.push([relative[12], relative[13], relative[14]]);
            let rotation = world_rotation(&matrix);
            trace.rv.push(if first { [0.0; 3] } else { rel_vec(&self.previous[bone], &rotation) });
            self.previous[bone] = rotation;
            trace.tl.push([s[0], s[1], s[2]]);
            trace.wp.push([matrix[12], matrix[13], matrix[14]]);
            let t = target.scalars();
            let target_parent = pose.parent(bone).map_or(target_instance, |p| self.target_world[p]);
            let target_matrix = multiply(&local_matrix(t), &target_parent);
            self.target_world[bone] = target_matrix;
            let target_rotation = world_rotation(&target_matrix);
            trace.trv.push(if first { [0.0; 3] } else { rel_vec(&self.previous_target[bone], &target_rotation) });
            trace.dm.push(rel_mat(&target_rotation, &rotation));
            self.previous_target[bone] = target_rotation;
            trace.twp.push([target_matrix[12], target_matrix[13], target_matrix[14]]);
            trace.rr.push(length(rel_vec(&rot3(&unit_scale(t)), &rot3(&unit_scale(&s)))));
            trace.tr.push(length(sub([s[0], s[1], s[2]], [t[0], t[1], t[2]])));
        }
        trace.cloth.push(physics::cloth_pieces(world).iter().map(|piece| piece.reach).fold(0.0, f32::max));
        let body = physics::body_deviation(world);
        trace.body.push([body.mean, body.max]);
        trace.info.push(info);
        Ok(())
    }
}

/// One callback of the world, with its boundary info, appended to `trace`.
pub(super) fn step(world: &mut Autonomous<'_>, capturer: &mut Capturer, trace: &mut Trace) -> Result<(), AuditError> {
    let before = PoseBoundary::read(world.tables, &world.sim);
    world.pass(1, false).map_err(|error| AuditError::Pass { cause: error.to_string() })?;
    let after = PoseBoundary::read(world.tables, &world.sim);
    let c = world.sim.controller();
    let info = Info {
        current: c.current(),
        state: c.state().as_u8(),
        blending: c.blending(),
        event: before != after,
        action_event: before.current != after.current || before.pending != after.pending,
        cut: world.transition.relocated(),
    };
    capturer.capture(world, info, trace)
}
