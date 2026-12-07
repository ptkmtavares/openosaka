//! The transition layer: what the actor and her props show, derived from the authoritative pose the simulation poses.
//!
//! The simulation moves the actor from one action to the next with pose pops of its own (a clip starting on another
//! pose, a walk handing its root to the instance, a relocation). This module owns the whole policy for what is
//! presented at such a boundary, behind one interface:
//!
//! * [`Transition::present`]: the authoritative pose and instance of one update and what happened to them
//!   ([`Step`]: a controller boundary, a reset, a gate change, `dt`, whether smoothing is on) in; the presented instance and
//!   the [`BodyEvent`] out (`Glide` while the layer carries the body to the authoritative pose, `Authoritative` when what is
//!   presented is that pose: the dress reads nothing else of the difference), the presented bones through
//!   [`Transition::samples`] and [`Transition::pose`]. Smoothing off shows the authoritative pose bit for bit, always
//!   `Authoritative`.
//! * [`Transition::present_prop`], [`Transition::begin_props`] and [`Transition::reparented`]: the same for the props
//!   (a held item moving to or from a hand resets rather than blends).
//! * [`Transition::request_cut`] and [`Transition::cut_at`]: a forced action cuts instead of blending from the
//!   interrupted pose.
//!
//! What stays behind it: the inertialized node ([`visual::VisualNode`]), the world-frame blend of the legs
//! ([`visual::WorldFrames`]), koshi's and osakaRoot's translation in world space ([`KoshiBasis`], [`KoshiShift`]) and
//! the boundary detection ([`PoseBoundary`]). Everything is allocated at construction; a step is O(bones) over slices.
//! Its input is never changed and nothing it computes reaches the simulation: the camera candidate and the saved
//! camera read the authoritative pose.

use openosaka_core::math::{Mat4, inverse, length, local_matrix, multiply, transform_position};
use openosaka_scene::physics::BodyEvent;
use openosaka_scene::scene::PoseWrite;
use openosaka_sim::{
    actor::{ActorState, ChainPose},
    controller::ControllerMode,
    registry,
    simulation::Simulation,
};

use super::HEADING;
use super::error::WorldError;
use super::visual;

/// What presenting one update's pose gives the scene besides the presented bones ([`Transition::pose`]).
pub(super) struct Presented {
    /// The presented gameplay instance.
    pub(super) instance: [f32; 9],
    /// How the presented body relates to the authoritative one: whether the presentation glides it or shows it as it is.
    pub(super) body: BodyEvent,
}

/// What happened to the actor's pose in one update, and how to present it.
pub(super) struct Step {
    /// The controller's current/pending action, blend state or walk target changed ([`PoseBoundary`]).
    pub(super) boundary: bool,
    /// The presentation restarts from the authoritative pose (clothing change, forced cut).
    pub(super) reset_pose: bool,
    /// The room gate changed.
    pub(super) gate_changed: bool,
    /// A real teleport (a door or teleporter action) is current or pending before or after this update's controller step: a
    /// relocation of the body in it is a cut for every bone ([`Transition::relocated`]); one outside it blends.
    pub(super) teleport: bool,
    /// The update's duration, milliseconds.
    pub(super) dt: f32,
    /// Smoothing on; off presents the authoritative pose untouched.
    pub(super) smooth: bool,
}

/// What the controller exposes of a pose boundary: a change of any field between two updates is a boundary event.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PoseBoundary {
    /// The action the controller runs.
    pub(crate) current: Option<usize>,
    /// The action it blends or hands over to.
    pub(crate) pending: Option<usize>,
    /// The controller's update phase.
    pub(crate) state: ControllerMode,
    /// Whether the current and pending actions are blending.
    pub(crate) blending: bool,
    /// The walk target of the current action and whether the walk has stopped.
    pub(crate) walk: Option<([f32; 3], bool)>,
    /// The current or pending action is one that really teleports Osaka (a door or teleporter clip, see
    /// [`openosaka_sim::registry::teleports`]).
    pub(crate) teleports: bool,
}

impl PoseBoundary {
    pub(crate) fn read(sim: &Simulation<'_>) -> Self {
        let controller = sim.controller();
        Self {
            current: controller.current(),
            pending: controller.pending(),
            state: controller.state(),
            blending: controller.blending(),
            walk: controller
                .current()
                .and_then(|index| sim.objects().walk_motion(index))
                .map(|motion| (motion.target, motion.stopped)),
            teleports: [controller.current(), controller.pending()]
                .into_iter()
                .flatten()
                .any(|index| registry::teleports(sim.objects().name(index))),
        }
    }
}

/// World-space handling of koshi's translation. koshi sits under osakaRoot under the gameplay instance; at a
/// walk arrival or door handoff the source moves the instance and counter-moves koshi's local translation in the
/// same update, so the source composite (world position) is continuous while each local is not. The blend therefore
/// runs on the SOURCE world position (`local * source parent chain`, source instance), and the presented local is
/// recovered through the PRESENTED parent chain and instance (`world * presented parent^-1`), so the composite the
/// renderer builds is that blended world position even while the instance heading itself is blending.
/// Operation order matches `AutonomousScene` FK.
pub(super) struct KoshiBasis {
    /// The world matrix of koshi's parent chain with the source instance (rotation and scale only).
    source: Mat4,
    /// The same with the presented chain and instance.
    presented: Mat4,
    /// The inverse of `presented`.
    presented_inverse: Mat4,
}

impl KoshiBasis {
    /// `root` is osakaRoot's pose index. `presented(node)` gives an ancestor's presented scalars; the source ones are
    /// the sim's own.
    pub(super) fn new(
        pose: &ChainPose<'_>,
        (koshi, root): (usize, usize),
        presented: impl Fn(usize) -> [f32; 9],
        presented_instance: &[f32; 9],
        source_instance: &[f32; 9],
    ) -> Result<Self, WorldError> {
        let chain = |scalars_of: &dyn Fn(usize) -> [f32; 9], instance: &[f32; 9]| -> Result<Mat4, WorldError> {
            let ancestor = |index: usize| {
                let mut scalars = scalars_of(index);
                if index == root {
                    scalars[6..9].copy_from_slice(&openosaka_content::OSAKA_ROOT_SCALE);
                }
                local_matrix(&scalars)
            };
            let first = pose.parent(koshi).ok_or(WorldError::Contract("OSAKA/koshi has no parent"))?;
            let mut parent = ancestor(first);
            let mut node = pose.parent(first);
            while let Some(index) = node {
                parent = multiply(&parent, &ancestor(index));
                node = pose.parent(index);
            }
            // The gameplay instance translation is applied by the renderer unblended; keeping it out of the blended frame
            // stops the residual from absorbing its velocity (a stop would otherwise glide on as koshi world velocity).
            let mut instance = *instance;
            instance[..3].fill(0.0);
            Ok(multiply(&parent, &local_matrix(&instance)))
        };
        let source = chain(&|node| *pose.osaka()[node].scalars(), source_instance)?;
        let presented = chain(&presented, presented_instance)?;
        Ok(Self { source, presented, presented_inverse: inverse(&presented)? })
    }

    /// The basis of osakaRoot itself: only the instance (without its translation) above it.
    pub(super) fn root(presented_instance: &[f32; 9], source_instance: &[f32; 9]) -> Result<Self, WorldError> {
        let matrix = |instance: &[f32; 9]| {
            let mut instance = *instance;
            instance[..3].fill(0.0);
            local_matrix(&instance)
        };
        let presented = matrix(presented_instance);
        Ok(Self { source: matrix(source_instance), presented, presented_inverse: inverse(&presented)? })
    }

    pub(super) fn to_world(&self, local: &[f32; 3]) -> [f32; 3] {
        transform_position(*local, &self.source)
    }

    /// The blended channel is the source world position (without the instance translation) plus `shift.offset`.
    fn enter(
        &self,
        shift: &mut KoshiShift,
        instance: &[f32; 9],
        target: &[f32; 9],
        event: visual::VisualEvent,
    ) -> [f32; 9] {
        let position = self.to_world(&[target[0], target[1], target[2]]);
        shift.advance(&position, &[instance[0], instance[1], instance[2]], event);
        let mut world = *target;
        for axis in 0..3 {
            world[axis] = position[axis] + shift.offset[axis];
        }
        world
    }

    /// The presented local translation from the blended channel `sample` (entered as `world` for `target`).
    fn leave(&self, shift: &KoshiShift, target: &[f32; 9], world: &[f32; 9], sample: &mut visual::VisualSample) {
        // Presented and source parents identical and no residual: the source words stay bit-exact.
        if self.source == self.presented && sample.scalars[..3] == world[..3] {
            sample.scalars[..3].copy_from_slice(&target[..3]);
        } else {
            let unshifted = [0, 1, 2].map(|axis| sample.scalars[axis] - shift.offset[axis]);
            let local = transform_position(unshifted, &self.presented_inverse);
            sample.scalars[..3].copy_from_slice(&local);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
    fn update(
        &self,
        shift: &mut KoshiShift,
        instance: &[f32; 9],
        state: &mut visual::VisualNode,
        target: &[f32; 9],
        written: bool,
        event: visual::VisualEvent,
        dt: f32,
    ) -> visual::VisualSample {
        let world = self.enter(shift, instance, target, event);
        let mut sample = state.update(&world, written, event, dt);
        self.leave(shift, target, &world, &mut sample);
        sample
    }
}

/// The gameplay instance translation passes through unblended and is kept out of koshi's blended frame, so a stop
/// of the instance does not leave its velocity in the residual. A handoff is the exception: the source moves the
/// instance by D and counter-moves koshi's world position by -D in the same update, leaving the composite continuous,
/// so the extra instance step is added to the blended channel and the counter-move is followed, not blended away.
/// Only the change of the steps counts: a walk that counter-moves koshi every update is steady motion, not a handoff.
pub(super) struct KoshiShift {
    /// The residual the blended koshi channel carries: the sum of the handoff counter-moves it follows, in world units.
    pub(super) offset: [f32; 3],
    /// Last source koshi world position and instance translation.
    pub(super) last: ([f32; 3], [f32; 3]),
    /// The steady steps of koshi's world position and of the instance translation: what the next boundary differences
    /// against.
    pub(super) steps: ([f32; 3], [f32; 3]),
}

/// A change of koshi's source world step at a boundary counts as a handoff counter-move when it exceeds this many
/// units and the change of the instance step cancels at least half of it.
const HANDOFF_MIN: f32 = 0.5;

/// Fraction of koshi's step change that may remain after adding the instance's step change for it to count as a
/// handoff counter-move: the instance step change must cancel at least `1 - HANDOFF_RESIDUAL` of it.
const HANDOFF_RESIDUAL: f32 = 0.5;

/// A boundary where the gameplay instance itself moves by more than this many units in one update, with koshi's world
/// position popping as much, is a relocation of the body, not an animation pop to blend.
const TELEPORT_MIN: f32 = 20.0;

/// An update where the gameplay instance moves by more than this many units beyond its steady step is a relocation of the
/// body of room size. For a real teleport (a door or teleporter action, [`Step::teleport`]) the presentation cuts for every
/// bone, prop and the instance, so nothing is glided or lagged across it and the presented pose is the authoritative one;
/// any other relocation (the bed, a chair) blends. Larger than every walk arrival's and handoff's instance step and smaller
/// than every door, bed, chair and teleporter relocation; `transition_audit` (`crate::debug::transition_audit`) reports the
/// measured margins.
pub(crate) const RELOCATION_MIN: f32 = 150.0;

/// A koshi pop this large with the instance in place is no pose of any action: the clip itself puts the body out of the
/// room (the teleporter clip leaves for the sky and `doorIn00` brings it back, a pop of thousands of units that a glide
/// would fly across the screen). Larger than any pose pop inside the room, which stays a blend; `transition_audit`
/// (`crate::debug::transition_audit`) reports the margin. Only a real teleport is tested for it.
pub(crate) const OFF_STAGE_MIN: f32 = 1000.0;

impl KoshiShift {
    pub(super) fn new(position: [f32; 3], instance: [f32; 3]) -> Self {
        Self { offset: [0.0; 3], last: (position, instance), steps: ([0.0; 3], [0.0; 3]) }
    }

    /// Follows one update of koshi's world position and the instance translation: a handoff (or relocation) moves the
    /// residual `offset`, and `steps` keep the motion that counts as steady.
    pub(super) fn advance(&mut self, position: &[f32; 3], instance: &[f32; 3], event: visual::VisualEvent) {
        let step = [0, 1, 2].map(|axis| position[axis] - self.last.0[axis]);
        let moved = [0, 1, 2].map(|axis| instance[axis] - self.last.1[axis]);
        let jump = [0, 1, 2].map(|axis| step[axis] - self.steps.0[axis]);
        let extra = [0, 1, 2].map(|axis| moved[axis] - self.steps.1[axis]);
        // The instance's step change cancels most of koshi's: the source moved one and counter-moved the other.
        let handoff = length(jump) > HANDOFF_MIN
            && length([0, 1, 2].map(|axis| jump[axis] + extra[axis])) < HANDOFF_RESIDUAL * length(jump);
        // The steps are the steady motion the next boundary differences against. A one-shot step (a handoff counter-move,
        // a teleport) is not steady: remembering it would make the next boundary see its negative as a second handoff.
        let steady = match event {
            visual::VisualEvent::Reset => {
                self.offset = [0.0; 3];
                ([0.0; 3], [0.0; 3])
            }
            visual::VisualEvent::Boundary | visual::VisualEvent::Continue if handoff => {
                for axis in 0..3 {
                    self.offset[axis] += extra[axis];
                }
                // At a boundary the exchange is one-shot. Inside a running blend (the instance stops or speeds up while
                // the counter-move stops or grows with it, e.g. a scripted approach ending) the blended channel must not
                // read the stop as a velocity change of its own, or its inertial velocity glides on against the instance
                // that has stopped: the new steps are steady from here on.
                if event == visual::VisualEvent::Boundary { self.steps } else { (step, moved) }
            }
            // The source puts the body in another place (e.g. into the bath): blending the koshi pop would slide the
            // character across the room, so its channel follows the relocation at once. A big pose pop without the
            // instance relocating (lying down, ...) is still blended. A real teleport never gets here: it is a Reset event
            // for every bone ([`Transition::present`]).
            visual::VisualEvent::Boundary if length(jump) > TELEPORT_MIN && length(extra) > TELEPORT_MIN => {
                for axis in 0..3 {
                    self.offset[axis] -= jump[axis];
                }
                self.steps
            }
            _ => (step, moved),
        };
        self.last = (*position, *instance);
        self.steps = steady;
    }

    /// The gameplay instance moved by more than [`RELOCATION_MIN`] beyond its steady step this update, whether koshi's pop
    /// cancels it (a door) or adds to it. Changes no state.
    pub(super) fn instance_leaps(&self, instance: &[f32; 3]) -> bool {
        let extra = [0, 1, 2].map(|axis| instance[axis] - self.last.1[axis] - self.steps.1[axis]);
        extra[0] * extra[0] + extra[1] * extra[1] + extra[2] * extra[2] > RELOCATION_MIN * RELOCATION_MIN
    }

    /// Koshi's source world position pops by more than [`OFF_STAGE_MIN`] beyond its steady step this update: the clip puts the
    /// body out of the room. Changes no state.
    pub(super) fn leaves_the_room(&self, position: &[f32; 3]) -> bool {
        let jump = [0, 1, 2].map(|axis| position[axis] - self.last.0[axis] - self.steps.0[axis]);
        jump[0] * jump[0] + jump[1] * jump[1] + jump[2] * jump[2] > OFF_STAGE_MIN * OFF_STAGE_MIN
    }
}

/// Whether two sets of the nine TRS words differ in any bit (a presented bone that has caught up with the authoritative one
/// is bit-exact, not merely close).
fn words_differ(a: &[f32; 9], b: &[f32; 9]) -> bool {
    a.iter().zip(b).any(|(x, y)| x.to_bits() != y.to_bits())
}

/// The presented pose of the actor and her props, and the memory the blends need between updates.
pub(crate) struct Transition {
    /// World orientations of the presented and source poses, and the nodes (the legs) blended in them.
    frames: visual::WorldFrames,
    /// Per pose bone: whether it is in a leg subtree, which blends as world orientations.
    leg: Vec<bool>,
    /// koshi's translation residual in world space.
    koshi_shift: KoshiShift,
    /// osakaRoot's translation residual in world space.
    root_shift: KoshiShift,
    /// The inertialized node of every actor bone.
    actors: Vec<visual::VisualNode>,
    /// The inertialized node of every prop.
    props: Vec<visual::VisualNode>,
    /// The gameplay instance's node.
    instance: visual::VisualNode,
    /// Pose indices of koshi and osakaRoot, the nodes behind the camera candidate.
    camera_nodes: (usize, usize),
    /// Presented bones of this update, reused to avoid allocation.
    samples: Vec<visual::VisualSample>,
    /// The render gate of each bone at the previous update: a change resets the bone.
    gates: Vec<u32>,
    /// Props whose parent changed this update: they reset instead of blending.
    prop_reset: Vec<bool>,
    /// Whether the pose can be evaluated in index order (every parent before its child, koshi's ancestors before koshi):
    /// smoothing needs it and is a no-op without it.
    ordered: bool,
    /// Constructor placement is not a motion sample; history starts at the first evaluated source pose.
    initialized: bool,
    /// The event of the update being presented.
    event: visual::VisualEvent,
    /// Updates left in which a controller boundary is a cut (see [`Self::request_cut`]); it counts updates, not
    /// boundaries.
    cut_window: u8,
    /// A real teleport's action ended and the controller has not started another one yet ([`Self::teleport_step`]).
    teleport_gap: bool,
}

impl Transition {
    /// The layer for the pose `sim` starts from. With `smooth` the pose must be evaluable in index order (every parent
    /// before its child, koshi's ancestors before koshi), else this fails; without `smooth` an unordered pose is
    /// accepted and smoothing stays a no-op for it ([`Self::request_reset`] cannot enable it).
    pub(super) fn new(sim: &Simulation<'_>, smooth: bool) -> Result<Self, WorldError> {
        let actor = sim.actor();
        let pose = &actor.pose;
        let camera_nodes = (
            pose.index_of("koshi").ok_or(WorldError::Contract("OSAKA/koshi missing from the source pose"))?,
            pose.index_of("osakaRoot").ok_or(WorldError::Contract("OSAKA/osakaRoot missing from the source pose"))?,
        );
        // Presented ancestors are evaluated before koshi in index order, which the smoother relies on.
        let mut koshi_ordered = true;
        let mut ancestor = pose.parent(camera_nodes.0);
        while let Some(index) = ancestor {
            koshi_ordered &= index < camera_nodes.0;
            ancestor = pose.parent(index);
        }
        if smooth && !koshi_ordered {
            return Err(WorldError::Contract("OSAKA/koshi has an ancestor that is not evaluated before it"));
        }
        // The koshi node blends its translation in world space (see `KoshiBasis`), so it is seeded the same way.
        let bones = pose.osaka().len();
        let basis =
            KoshiBasis::new(pose, camera_nodes, |node| *pose.osaka()[node].scalars(), &actor.instance, &actor.instance)
                .or_else(
                    |error| if smooth { Err(error) } else { KoshiBasis::root(&actor.instance, &actor.instance) },
                )?;
        let actors: Vec<_> = pose
            .osaka()
            .iter()
            .enumerate()
            .map(|(index, bone)| {
                let mut target = *bone.scalars();
                if index == camera_nodes.0 {
                    let world_position = basis.to_world(&[target[0], target[1], target[2]]);
                    target[..3].copy_from_slice(&world_position);
                }
                if index == camera_nodes.1 {
                    visual::VisualNode::heading_root(target)
                } else {
                    visual::VisualNode::new(target)
                }
            })
            .collect();
        let props: Vec<_> = pose.props().map(|(prop, _, _)| visual::VisualNode::new(*prop.scalars())).collect();
        let gates = pose.osaka().iter().map(|bone| bone.render_gate().to_bits()).collect();
        let prop_reset = vec![false; props.len()];
        // World-frame composition needs every parent evaluated before its children (index order); the legs are the
        // subtrees of legL1/legR1.
        let mut leg = vec![false; bones];
        let mut bones_ordered = true;
        for index in 0..bones {
            let parent = pose.parent(index);
            bones_ordered &= parent.is_none_or(|parent| parent < index);
            leg[index] =
                matches!(pose.osaka()[index].name(), "legL1" | "legR1") || parent.is_some_and(|parent| leg[parent]);
        }
        if smooth && !bones_ordered {
            return Err(WorldError::Contract("OSAKA pose has a parent that is not evaluated before its child"));
        }
        let instance_translation = [actor.instance[0], actor.instance[1], actor.instance[2]];
        let translation = |node: usize| {
            let s = pose.osaka()[node].scalars();
            [s[0], s[1], s[2]]
        };
        let koshi_shift = KoshiShift::new(basis.to_world(&translation(camera_nodes.0)), instance_translation);
        let root_shift = KoshiShift::new(
            KoshiBasis::root(&actor.instance, &actor.instance)?.to_world(&translation(camera_nodes.1)),
            instance_translation,
        );
        let frames = visual::WorldFrames::new(
            pose.osaka()
                .iter()
                .map(|bone| {
                    let s = bone.scalars();
                    [s[3], s[4], s[5]]
                })
                .collect(),
        );
        Ok(Self {
            frames,
            leg,
            koshi_shift,
            root_shift,
            actors,
            props,
            instance: visual::VisualNode::instance(actor.instance),
            camera_nodes,
            samples: Vec::with_capacity(bones),
            gates,
            prop_reset,
            ordered: koshi_ordered && bones_ordered,
            initialized: false,
            event: visual::VisualEvent::Reset,
            cut_window: 0,
            teleport_gap: false,
        })
    }

    /// Whether this update is part of a real teleport: a door or teleporter action is current or pending around the controller
    /// step (`before` and `after`), or one ended in the update before and no action has started since (the controller idles
    /// for an update between `doorIn00` and the next action, and the instance leaps in the first update of that next action).
    pub(super) fn teleport_step(&mut self, before: &PoseBoundary, after: &PoseBoundary) -> bool {
        let teleport = before.teleports || after.teleports || self.teleport_gap;
        self.teleport_gap = teleport && after.current.is_none();
        teleport
    }

    /// The next `updates` updates may hold a controller boundary that is cut: a forced action lands within an update or
    /// two of its command, and the presentation then does not blend the interrupted pose into it.
    pub(super) fn request_cut(&mut self, updates: u8) {
        self.cut_window = updates;
    }

    /// Whether this update's `boundary` is the forced cut that [`Self::request_cut`] asked for. Every call inside the
    /// window spends one update of it, whether or not it holds a boundary.
    pub(super) fn cut_at(&mut self, boundary: bool) -> bool {
        self.cut_window > 0 && {
            self.cut_window -= 1;
            boundary
        }
    }

    /// Restarts the presentation from the authoritative pose at the next update (smoothing was just switched on: the
    /// nodes still hold the construction pose and would read the distance to it as a velocity).
    pub(super) fn request_reset(&mut self) {
        self.initialized = false;
    }

    /// Whether smoothing can run on this pose (see [`Self::new`]).
    pub(crate) fn evaluable(&self) -> bool {
        self.ordered
    }

    /// Starts an update's reparenting: no prop is reset yet.
    pub(super) fn begin_props(&mut self) {
        self.prop_reset.fill(false);
    }

    /// A wrapper moved `child` to another parent this update: the props below it (itself included) reset.
    pub(super) fn reparented(&mut self, pose: &ChainPose<'_>, child: &str) {
        let Some(root) = pose.index_of(child) else { return };
        let offset = pose.osaka().len();
        for (slot, reset) in self.prop_reset.iter_mut().enumerate() {
            let mut node = Some(offset + slot);
            while let Some(index) = node {
                if index == root {
                    *reset = true;
                    break;
                }
                node = pose.parent(index);
            }
        }
    }

    /// The body of a real teleport is somewhere else this update: the gameplay instance leaps room size, or (at a controller
    /// boundary) the clip puts koshi out of the room with the instance in place (the teleporter). Changes no state.
    fn relocated(&self, actor: &ActorState<'_>, boundary: bool) -> Result<bool, WorldError> {
        let instance = [actor.instance[0], actor.instance[1], actor.instance[2]];
        if self.koshi_shift.instance_leaps(&instance) {
            return Ok(true);
        }
        if !boundary {
            return Ok(false);
        }
        // The source chain alone gives koshi's position; the presented side of the basis is not read.
        let basis = KoshiBasis::new(
            &actor.pose,
            self.camera_nodes,
            |node| *actor.pose.osaka()[node].scalars(),
            &actor.instance,
            &actor.instance,
        )?;
        let koshi = actor.pose.osaka()[self.camera_nodes.0].scalars();
        Ok(self.koshi_shift.leaves_the_room(&basis.to_world(&[koshi[0], koshi[1], koshi[2]])))
    }

    /// Presents the actor's pose of one update: fills [`Self::samples`] and returns the presented instance with the body
    /// event ([`BodyEvent`]): `Glide` when the layer is carrying the body from where it was to the authoritative pose (smoothing
    /// on, the update is no reset of the layer, and the presented instance or some presented bone differs from the
    /// authoritative one), `Authoritative` when what is presented is the authoritative pose bit for bit (smoothing off, a reset
    /// or cut, or a glide that has caught up).
    pub(super) fn present(&mut self, actor: &ActorState<'_>, step: &Step) -> Result<Presented, WorldError> {
        let modern = step.smooth && self.ordered;
        let relocated = modern
            && self.initialized
            && !step.reset_pose
            && !step.gate_changed
            && step.teleport
            && self.relocated(actor, step.boundary)?;
        // A real teleport that relocates the body is a cut for every bone, prop and the instance: nothing is glided or lagged
        // across it. Any other relocation (the bed, a chair, ...) blends as before.
        let event = if !self.initialized || step.reset_pose || step.gate_changed || relocated {
            visual::VisualEvent::Reset
        } else if step.boundary {
            visual::VisualEvent::Boundary
        } else {
            visual::VisualEvent::Continue
        };
        self.event = event;
        self.initialized = true;
        let dt = step.dt;
        let instance =
            if modern { self.instance.update(&actor.instance, true, event, dt).scalars } else { actor.instance };
        let mut differs = modern && words_differ(&instance, &actor.instance);
        let (koshi, heading_root) = self.camera_nodes;
        self.samples.clear();
        if modern {
            self.frames.begin(&actor.instance, &instance);
        }
        for (index, ((transform, &written), (state, previous_gate))) in actor
            .pose
            .osaka()
            .iter()
            .zip(actor.pose.written())
            .zip(self.actors.iter_mut().zip(self.gates.iter_mut()))
            .enumerate()
        {
            let gate = transform.render_gate().to_bits();
            let node_event = if gate != *previous_gate { visual::VisualEvent::Reset } else { event };
            *previous_gate = gate;
            let parent = actor.pose.parent(index);
            let sample = if !modern {
                visual::VisualSample { scalars: *transform.scalars(), written }
            } else if self.leg[index] {
                // The legs blend as world orientations so a planted foot stays planted (see `WorldFrames`).
                self.frames.update(state, index, parent, transform.scalars(), written, node_event, dt)
            } else {
                let sample = if index == koshi {
                    // koshi's translation moves with its presented parents and instance: its residual lives in world space.
                    let samples = &self.samples;
                    let basis = KoshiBasis::new(
                        &actor.pose,
                        self.camera_nodes,
                        |node| samples[node].scalars,
                        &instance,
                        &actor.instance,
                    )?;
                    basis.update(
                        &mut self.koshi_shift,
                        &actor.instance,
                        state,
                        transform.scalars(),
                        written,
                        node_event,
                        dt,
                    )
                } else if index == heading_root {
                    // osakaRoot's yaw blends as the composite heading with the gameplay instance (see the helper),
                    // and its translation like koshi's: the source counter-moves it against the instance at a handoff.
                    let basis = KoshiBasis::root(&instance, &actor.instance)?;
                    let world = basis.enter(&mut self.root_shift, &actor.instance, transform.scalars(), node_event);
                    let mut sample = state.update_under_heading(
                        &world,
                        written,
                        node_event,
                        dt,
                        actor.instance[HEADING],
                        instance[HEADING],
                    );
                    basis.leave(&self.root_shift, transform.scalars(), &world, &mut sample);
                    sample
                } else {
                    state.update(transform.scalars(), written, node_event, dt)
                };
                self.frames.record(index, parent, transform.scalars(), &sample.scalars, dt);
                sample
            };
            differs |= modern && words_differ(&sample.scalars, transform.scalars());
            self.samples.push(sample);
        }
        let body =
            if differs && event != visual::VisualEvent::Reset { BodyEvent::Glide } else { BodyEvent::Authoritative };
        Ok(Presented { instance, body })
    }

    /// The presented bones of the last [`Self::present`] as the scene installs them: the presented words and publication mask,
    /// the authoritative gate and type-14 value of each.
    pub(super) fn pose<'a>(&'a self, actor: &'a ActorState<'_>) -> impl ExactSizeIterator<Item = PoseWrite> + 'a {
        actor.pose.osaka().iter().zip(&self.samples).map(|(transform, sample)| PoseWrite {
            scalars: sample.scalars,
            gate: transform.render_gate(),
            texture_selector: transform.texture_selector(),
            written: sample.written,
        })
    }

    /// The presented bones of the last [`Self::present`], in pose order.
    pub(crate) fn samples(&self) -> &[visual::VisualSample] {
        &self.samples
    }

    /// The presented instance of the last [`Self::present`] with smoothing on (the authoritative one otherwise).
    pub(crate) fn presented_instance(&self) -> [f32; 9] {
        self.instance.presented
    }

    /// Whether no world-frame blend ever ran (smoothing off must leave them alone).
    #[cfg(test)]
    pub(super) fn frames_untouched(&self) -> bool {
        self.frames.is_untouched()
    }

    /// Presents prop `slot` of the last [`Self::present`]'s update: a prop whose gate or parent changed resets.
    pub(super) fn present_prop(
        &mut self,
        slot: usize,
        scalars: &[f32; 9],
        written: bool,
        gate_written: bool,
        step: &Step,
    ) -> visual::VisualSample {
        if !step.smooth || !self.ordered {
            return visual::VisualSample { scalars: *scalars, written };
        }
        let event = if gate_written || self.prop_reset[slot] { visual::VisualEvent::Reset } else { self.event };
        self.props[slot].update(scalars, written, event, step.dt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::{command, real_spec};
    use crate::world::{CameraPointer, with_world};
    use openosaka_sim::action::Command;
    use openosaka_testkit::Scratch;
    use visual::{VisualEvent, VisualNode};

    /// F5: a handoff (or teleport) step is one-shot; the next boundary must not read its negative as a second
    /// counter-move.
    #[test]
    fn koshi_shift_does_not_remember_a_one_shot_step_as_steady_motion() {
        let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
        shift.advance(&[-50.0, 0.0, 0.0], &[50.0, 0.0, 0.0], VisualEvent::Boundary);
        assert_eq!(shift.offset[0], 50.0, "the handoff is followed");
        shift.advance(&[-50.0, 0.0, 0.0], &[50.0, 0.0, 0.0], VisualEvent::Boundary);
        assert_eq!(shift.offset[0], 50.0, "a following boundary without motion must not undo it");
        // Reset (teleport): koshi +100 and the instance -100 in one update, then a still boundary.
        let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
        shift.advance(&[100.0, 0.0, 0.0], &[-100.0, 0.0, 0.0], VisualEvent::Reset);
        shift.advance(&[100.0, 0.0, 0.0], &[-100.0, 0.0, 0.0], VisualEvent::Boundary);
        assert_eq!(shift.offset, [0.0; 3], "the reset step was counted as a handoff by the next boundary");
    }

    /// The instance stopping while koshi's counter-move stops with it, inside a running blend, is an exchange between
    /// the two, not a velocity change of the blended channel.
    #[test]
    fn koshi_shift_follows_an_exchange_with_the_instance_inside_a_blend() {
        let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
        for k in 1..=3 {
            shift.advance(&[-2.25 * k as f32, 0.0, 0.0], &[2.25 * k as f32, 0.0, 0.0], VisualEvent::Continue);
        }
        // The start of the counter-move is the first exchange; the steady motion after it adds nothing.
        assert!((shift.offset[0] - 2.25).abs() < 1e-5, "{:?}", shift.offset);
        shift.advance(&[-6.75, 0.0, 0.0], &[6.75, 0.0, 0.0], VisualEvent::Continue);
        assert!(shift.offset[0].abs() < 1e-5, "the stop was read as koshi's own velocity change: {:?}", shift.offset);
    }

    /// A relocation of room size (the instance steps by hundreds of units, with koshi's pop cancelling it as at a door or
    /// adding to it as into the bed) is recognised so that every bone is cut; a walk arrival's instance step (3 to 125
    /// units in natural play) and a koshi pop with the instance in place are not. A smaller relocation (a koshi pop with
    /// an instance move of 60 units that does not cancel it) is still followed by koshi's channel alone. A koshi pop
    /// larger than any place in the room, with the instance in place, is the clip putting the body somewhere else (the
    /// teleporter clip leaves for the sky and `doorIn00` brings it back: 2993 units); a pop inside the room (770 units
    /// in the forced matrix) stays a blend.
    #[test]
    fn a_relocation_is_told_from_a_pose_pop_and_a_handoff() {
        /// `(case, the instance's step, whether it is a relocation)`.
        const LEAPS: [(&str, [f32; 3], bool); 4] = [
            ("into the bed or through a door", [-210.0, 0.0, 313.0], true),
            ("a pose pop with the instance in place", [0.0; 3], false),
            ("a walk arrival's handoff", [3.0, 0.0, 0.0], false),
            ("the largest natural handoff (a TV chair)", [96.0, 0.0, 0.0], false),
        ];
        let shift = KoshiShift::new([0.0; 3], [0.0; 3]);
        for (case, step, leaps) in LEAPS {
            assert_eq!(shift.instance_leaps(&step), leaps, "{case}");
        }
        let mut steady = KoshiShift::new([0.0; 3], [0.0; 3]);
        steady.advance(&[0.0; 3], &[1.6, 0.0, 0.0], VisualEvent::Continue);
        steady.advance(&[0.0; 3], &[3.2, 0.0, 0.0], VisualEvent::Continue);
        assert!(!steady.instance_leaps(&[4.8, 0.0, 0.0]), "a steady walking step is not an instance leap");
        let mut moved = KoshiShift::new([0.0; 3], [0.0; 3]);
        moved.advance(&[80.0, 0.0, -20.0], &[0.0, 0.0, 60.0], VisualEvent::Boundary);
        assert_eq!(moved.offset, [-80.0, 0.0, 20.0]);

        /// `(case, koshi's place before the pop, the pop, whether it leaves the room)`.
        const POPS: [(&str, [f32; 3], [f32; 3], bool); 2] = [
            ("the teleporter clip", [2003.0, 2072.0, 69.0], [-210.0, 72.0, 316.0], true),
            ("a pop inside the room", [0.0; 3], [770.0, 0.0, 0.0], false),
        ];
        for (case, position, pop, leaves) in POPS {
            assert_eq!(KoshiShift::new(position, [0.0; 3]).leaves_the_room(&pop), leaves, "{case}");
        }
    }

    /// The gameplay instance translation passes through unblended and is kept out of koshi's blended frame: a stop of
    /// the instance leaves nothing in the residual (blending in a frame that includes it carried its velocity on for
    /// ~20 units), while a handoff (instance +D, koshi world -D) stays continuous in the composite.
    #[test]
    fn koshi_blend_frame_ignores_instance_stop_and_follows_handoff() {
        let pose = |x: f32| [x, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        // `include_instance`: the control that blends the composite (koshi + instance) as one channel.
        let run = |include_instance: bool, handoff: bool| {
            let mut instance = 0.0_f32;
            let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
            let mut node = VisualNode::new(pose(0.0));
            let (mut worst_stop, mut worst_step, mut previous) = (0.0_f32, 0.0_f32, 0.0_f32);
            for update in 1..=120 {
                // The instance runs at 5 units/update, stops at update 40 (a boundary), and hands off at update 80.
                let mut event = VisualEvent::Continue;
                let mut koshi = 0.0_f32;
                if update < 40 {
                    instance += 5.0;
                }
                if update == 40 {
                    event = VisualEvent::Boundary;
                }
                if update >= 80 && handoff {
                    koshi = -50.0;
                }
                if update == 80 && handoff {
                    event = VisualEvent::Boundary;
                    instance += 50.0;
                }
                shift.advance(&[koshi, 0.0, 0.0], &[instance, 0.0, 0.0], event);
                let channel = if include_instance { koshi + instance } else { koshi + shift.offset[0] };
                let presented = node.update(&pose(channel), true, event, 16.667).scalars[0];
                // World position the renderer builds: the blended channel, plus the instance when it is not in it.
                let composite = if include_instance { presented } else { presented - shift.offset[0] + instance };
                if (40..70).contains(&update) {
                    worst_stop = worst_stop.max((composite - instance).abs());
                }
                if update >= 80 {
                    worst_step = worst_step.max((composite - previous).abs());
                }
                previous = composite;
            }
            (worst_stop, worst_step)
        };
        let (glide, _) = run(true, false);
        assert!(glide > 5.0, "the control (instance in the blended frame) must glide, got {glide}");
        let (stop, _) = run(false, false);
        assert!(stop < 0.01, "composite strayed {stop} units from the instance after its stop");
        let (_, step) = run(false, true);
        assert!(step < 0.01, "handoff moved the composite by {step} units");
    }

    /// A repeated clip (`A, A` with or without a blend marker) is a visible source discontinuity: the controller
    /// retires the first run (current -> none) and `set` restarts the object, so `PoseBoundary` changes at the restart
    /// and the layer sees a Boundary. Read-only observation of the controller: nothing in the simulation is altered.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_repeated_clip_is_seen_as_a_boundary_with_and_without_a_blend_marker() {
        use openosaka_sim::{
            action::Params,
            registry::{Kind, base_entries},
        };
        let scratch = Scratch::new("repeated-clip");
        let entry = base_entries().iter().position(|e| matches!(e.kind, Kind::Clip { .. })).expect("a clip entry");
        for blend in [false, true] {
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
                let mut world = input.build()?;
                world.sim.set_scripted_only(true);
                let name = base_entries()[entry].action;
                let play = Params::words(&["300t"]);
                assert!(world.sim.push_command(&Command { name: name.into(), params: play }));
                if blend {
                    assert!(
                        world.sim.push_command(&Command { name: "blend".into(), params: Params::words(&["0", "30"]) })
                    );
                }
                assert!(world.sim.push_command(&Command { name: name.into(), params: play }));
                let (mut starts, mut restart_boundary, mut gap) = (0, false, false);
                for _ in 0..600 {
                    let before = PoseBoundary::read(&world.sim);
                    world.pass(1, false)?;
                    let c = world.sim.controller();
                    if c.state() == openosaka_sim::controller::ControllerMode::Idle {
                        gap = true;
                    }
                    if c.state() != openosaka_sim::controller::ControllerMode::Idle
                        && c.current() == Some(entry)
                        && (starts == 0 || gap)
                    {
                        starts += 1;
                        if starts == 2 {
                            restart_boundary = before != PoseBoundary::read(&world.sim);
                            break;
                        }
                        gap = false;
                    }
                }
                assert_eq!(starts, 2, "blend {blend}: the clip must start twice");
                assert!(restart_boundary, "blend {blend}: the restart of the same clip must change PoseBoundary");
                Ok(())
            })
            .unwrap();
        }
    }

    /// Plays `commands` (scripted only, real content, smoothing on) and returns, for every update in which the gameplay
    /// instance moves by more than room size, how many presented bones differ from the authoritative pose (and whether
    /// the presented instance does): `(update, moved, differing)`; a cut update has `differing == 0`.
    fn relocation_updates(commands: &[Command], watch: &[&str], updates: u32) -> Vec<(u32, f32, usize)> {
        let scratch = Scratch::new("relocation");
        let pointer = CameraPointer::default();
        with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
            let mut world = input.build()?;
            world.sim.set_scripted_only(true);
            for command in commands {
                assert!(world.sim.push_command(command));
            }
            let mut instance = world.sim.actor().instance;
            let mut current = world.sim.controller().current();
            let mut found = Vec::new();
            for update in 0..updates {
                world.pass(1, false)?;
                let now = world.sim.actor().instance;
                let moved = (0..3).map(|axis| (now[axis] - instance[axis]).powi(2)).sum::<f32>().sqrt();
                instance = now;
                let started = world.sim.controller().current();
                let watched = started != current
                    && started
                        .is_some_and(|index| watch.contains(&openosaka_sim::registry::base_entries()[index].action));
                current = started;
                if moved <= RELOCATION_MIN && !watched {
                    continue;
                }
                let bits = |scalars: &[f32; 9]| scalars.map(f32::to_bits);
                let differing = world
                    .transition
                    .samples()
                    .iter()
                    .zip(world.sim.actor().pose.osaka())
                    .filter(|(sample, transform)| bits(&sample.scalars) != bits(transform.scalars()))
                    .count();
                let differing = differing + usize::from(bits(&world.transition.presented_instance()) != bits(&now));
                found.push((update, moved, differing));
            }
            Ok(found)
        })
        .unwrap()
    }

    /// A real teleport, Osaka leaving through the door or coming back in, or the teleporter item (the clips that take
    /// her away and bring her back), is a cut for every bone, prop and the instance: nothing is glided or lagged across
    /// it, so at that update the presented pose is the authoritative one.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_door_and_a_teleporter_are_cut_for_every_bone() {
        let door = [
            command("stand", &["300t"]),
            command("doorOut00", &[]),
            command("roomOut", &["out"]),
            command("doorIn00", &[]),
            command("stand", &["300t"]),
        ];
        let teleporter = [
            command("stand", &["300t"]),
            command("teleporter00", &[]),
            command("teleporter02", &[]),
            command("wait", &["300t"]),
            command("doorIn00", &[]),
            command("stand", &["300t"]),
        ];
        // `doorIn00` after the wait puts koshi 2993 units away with the instance in place: no instance leap.
        for (name, commands, watch, updates) in
            [("door", &door[..], &[][..], 900), ("teleporter", &teleporter[..], &["doorIn00"][..], 1500)]
        {
            let found = relocation_updates(commands, watch, updates);
            assert!(!found.is_empty(), "{name}: the sequence must relocate the body, else the test proves nothing");
            for (update, moved, differing) in &found {
                assert_eq!(
                    *differing, 0,
                    "{name}, update {update}: instance moved {moved}, {differing} presented bones differ"
                );
            }
        }
    }

    /// Going into the bed relocates the body too, but it is no teleport: the presentation keeps blending it, so at the
    /// update of the relocation the presented pose is not the authoritative one.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_bed_entry_is_not_cut() {
        let found = relocation_updates(
            &[command("stand", &["600t"]), command("sleepIn", &["4000t"]), command("sleep", &["12000t"])],
            &[],
            400,
        );
        assert!(!found.is_empty(), "the bed entry must relocate the body, else the test proves nothing");
        for (update, moved, differing) in &found {
            assert!(
                *differing > 0,
                "update {update}: instance moved {moved} into the bed and the presentation was cut"
            );
        }
    }

    /// The body event of [`Transition::present`] is `Glide` exactly while the layer carries the body: smoothing on, no
    /// reset of the layer, and a presented instance or bone that is not the authoritative one bit for bit. After every
    /// update of a scripted-only run (real content) `present` is called again with no boundary and no time (a
    /// continuation), and with a reset: the first must agree with the words it presented, the second must present the
    /// authoritative pose, `Authoritative`. With smoothing off the event is always `Authoritative`; the run must contain
    /// updates the layer glided in.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn the_body_event_is_a_glide_exactly_while_the_layer_carries_the_body() {
        const UPDATES: u32 = 2400;
        let scratch = Scratch::new("body-event");
        for smooth in [false, true] {
            let pointer = CameraPointer::default();
            let glides = with_world::<_, WorldError>(real_spec(&scratch, &pointer, smooth), |input| {
                let mut world = input.build()?;
                let bits = |scalars: &[f32; 9]| scalars.map(f32::to_bits);
                let mut glides = 0_u32;
                for _ in 0..UPDATES {
                    world.pass(1, false)?;
                    for reset_pose in [false, true] {
                        let step =
                            Step { boundary: false, reset_pose, gate_changed: false, teleport: false, dt: 0.0, smooth };
                        let presented = world.transition.present(world.sim.actor(), &step)?;
                        let actor = world.sim.actor();
                        let differing = bits(&presented.instance) != bits(&actor.instance)
                            || world
                                .transition
                                .samples()
                                .iter()
                                .zip(actor.pose.osaka())
                                .any(|(sample, transform)| bits(&sample.scalars) != bits(transform.scalars()));
                        let expected = if smooth && !reset_pose && differing {
                            BodyEvent::Glide
                        } else {
                            BodyEvent::Authoritative
                        };
                        assert_eq!(
                            presented.body, expected,
                            "smooth {smooth}, reset {reset_pose}, differing {differing}"
                        );
                        assert!(!(reset_pose && differing), "a reset presents the authoritative pose");
                        glides += u32::from(presented.body == BodyEvent::Glide);
                    }
                }
                Ok(glides)
            })
            .unwrap();
            assert_eq!(glides > 0, smooth, "smooth {smooth}: {glides} glides");
        }
    }
}
