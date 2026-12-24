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
    Tables,
    actor::{ActorState, ChainPose},
    controller::ControllerMode,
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
    /// The body is somewhere else than in the update before (a real teleport): nothing may be blended across it, neither by
    /// this layer nor by the presenter between the frames it separates. Never set for a pose that cannot be evaluated in
    /// index order (`Transition::evaluable`).
    pub(super) relocated: bool,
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
    /// jump of the body in it is a cut ([`Transition::present`]); one outside it blends.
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
    /// [`Tables::teleports`]).
    pub(crate) teleports: bool,
}

impl PoseBoundary {
    pub(crate) fn read(tables: &Tables<'_>, sim: &Simulation<'_>) -> Self {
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
                .any(|index| tables.teleports(sim.objects().name(index))),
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

/// `instance`'s rotation and scale as a matrix. The gameplay instance translation is applied by the renderer unblended;
/// keeping it out of the blended frame stops the residual from absorbing its velocity (a stop would otherwise glide on
/// as koshi world velocity).
fn unplaced(instance: &[f32; 9]) -> Mat4 {
    let mut instance = *instance;
    instance[..3].fill(0.0);
    local_matrix(&instance)
}

/// The world matrix of koshi's parent chain under `instance` without its translation ([`unplaced`]). `root` is
/// osakaRoot's pose index; `scalars_of(node)` gives an ancestor's scalars.
fn above_koshi(
    pose: &ChainPose<'_>,
    (koshi, root): (usize, usize),
    scalars_of: impl Fn(usize) -> [f32; 9],
    instance: &[f32; 9],
) -> Result<Mat4, WorldError> {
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
    Ok(multiply(&parent, &unplaced(instance)))
}

impl KoshiBasis {
    /// The basis of koshi between `source`, its [`above_koshi`] matrix in the sim's own pose, and the presented chain:
    /// `presented(node)` gives an ancestor's presented scalars.
    pub(super) fn new(
        pose: &ChainPose<'_>,
        nodes: (usize, usize),
        presented: impl Fn(usize) -> [f32; 9],
        presented_instance: &[f32; 9],
        source: Mat4,
    ) -> Result<Self, WorldError> {
        let presented = above_koshi(pose, nodes, presented, presented_instance)?;
        Ok(Self { source, presented, presented_inverse: inverse(&presented)? })
    }

    /// The basis of osakaRoot itself: only the instance (without its translation) above it.
    pub(super) fn root(presented_instance: &[f32; 9], source_instance: &[f32; 9]) -> Result<Self, WorldError> {
        let presented = unplaced(presented_instance);
        Ok(Self { source: unplaced(source_instance), presented, presented_inverse: inverse(&presented)? })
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

/// koshi's world position, with the gameplay instance, moves by more than this many units between two updates of a real
/// teleport ([`Step::teleport`]): the clip or the instance puts the body somewhere else, and the presentation cuts for
/// every bone, prop and the instance, so nothing is glided or lagged across it and the presenter does not blend the frames
/// either. The pose pop of a clip's first update and the handoff of the instance against koshi move that position far
/// less (under 20 units at a door) and blend like any other boundary. Room size, above those and below the jumps of the
/// teleporter clip (330 units from where a forced run stands, 470 to 2990 through the sky). Source: `world::transition`
/// tests, measured on the real content.
const TELEPORT_JUMP_MIN: f32 = 150.0;

/// A boundary where the gameplay instance itself moves by more than this many units in one update, with koshi's world
/// position popping as much, is a relocation of the body, not an animation pop to blend.
const TELEPORT_MIN: f32 = 20.0;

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
    /// The actor was put somewhere else: the next update is a cut ([`Self::request_placement_cut`]).
    placed: bool,
    /// Where the body was at the previous update: koshi's world position with the gameplay instance
    /// ([`Self::body_position`]); `None` until a pose is presented, and for a pose that cannot be evaluated in order.
    body: Option<[f32; 3]>,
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
        let source = above_koshi(pose, camera_nodes, |node| *pose.osaka()[node].scalars(), &actor.instance)
            .or_else(|error| if smooth { Err(error) } else { Ok(unplaced(&actor.instance)) })?;
        let actors: Vec<_> = pose
            .osaka()
            .iter()
            .enumerate()
            .map(|(index, bone)| {
                let mut target = *bone.scalars();
                if index == camera_nodes.0 {
                    let world_position = transform_position([target[0], target[1], target[2]], &source);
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
        let koshi_shift =
            KoshiShift::new(transform_position(translation(camera_nodes.0), &source), instance_translation);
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
            placed: false,
            body: None,
        })
    }

    /// The next `updates` updates may hold a controller boundary that is cut: a forced action lands within an update or
    /// two of its command, and the presentation then does not blend the interrupted pose into it.
    pub(super) fn request_cut(&mut self, updates: u8) {
        self.cut_window = updates;
    }

    /// The next update is a cut whether or not it holds a boundary: the actor was put somewhere else.
    pub(super) fn request_placement_cut(&mut self) {
        self.placed = true;
    }

    /// Whether this update's `boundary` is the forced cut that [`Self::request_cut`] asked for. Every call inside the
    /// window spends one update of it, whether or not it holds a boundary.
    pub(super) fn cut_at(&mut self, boundary: bool) -> bool {
        let forced = self.cut_window > 0 && {
            self.cut_window -= 1;
            boundary
        };
        std::mem::take(&mut self.placed) || forced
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

    /// Where the body is: koshi's position under `source` (its [`above_koshi`] matrix in the sim's pose) with the
    /// gameplay instance.
    fn body_position(&self, actor: &ActorState<'_>, source: &Mat4) -> [f32; 3] {
        let koshi = actor.pose.osaka()[self.camera_nodes.0].scalars();
        let world = transform_position([koshi[0], koshi[1], koshi[2]], source);
        [0, 1, 2].map(|axis| world[axis] + actor.instance[axis])
    }

    /// Presents the actor's pose of one update: fills [`Self::samples`] and returns the presented instance with the body
    /// event ([`BodyEvent`]): `Glide` when the layer is carrying the body from where it was to the authoritative pose (smoothing
    /// on, the update is no reset of the layer, and the presented instance or some presented bone differs from the
    /// authoritative one), `Authoritative` when what is presented is the authoritative pose bit for bit (smoothing off, a reset
    /// or cut, or a glide that has caught up).
    pub(super) fn present(&mut self, actor: &ActorState<'_>, step: &Step) -> Result<Presented, WorldError> {
        let modern = step.smooth && self.ordered;
        // The body of a real teleport jumps room size or more between two updates (a door, the teleporter clip through the sky):
        // that is a cut for every bone, prop and the instance, and for the presenter between the frames. The instance's
        // handoff against koshi and the pose pop of a clip's first update move it far less and blend as any boundary does,
        // as does a relocation outside a door or teleporter action (the bed, a chair).
        let source = if self.ordered {
            let scalars_of = |node: usize| *actor.pose.osaka()[node].scalars();
            Some(above_koshi(&actor.pose, self.camera_nodes, scalars_of, &actor.instance)?)
        } else {
            None
        };
        let body = source.map(|source| self.body_position(actor, &source));
        let relocated = step.teleport
            && self.initialized
            && body.zip(self.body).is_some_and(|(now, before)| {
                length([0, 1, 2].map(|axis| now[axis] - before[axis])) > TELEPORT_JUMP_MIN
            });
        self.body = body;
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
                // A smoothed pose is an ordered one, so koshi has its source matrix here.
                let sample = if index == koshi
                    && let Some(source) = source
                {
                    // koshi's translation moves with its presented parents and instance: its residual lives in world space.
                    let samples = &self.samples;
                    let basis = KoshiBasis::new(
                        &actor.pose,
                        self.camera_nodes,
                        |node| samples[node].scalars,
                        &instance,
                        source,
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
        Ok(Presented { instance, body, relocated })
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
        use openosaka_sim::{action::Params, registry::Kind};
        let scratch = Scratch::new("repeated-clip");
        let tables = Tables::of(openosaka_rules::Ruleset::builtin());
        let entries = tables.base_entries();
        let entry = entries.iter().position(|e| matches!(e.kind, Kind::Clip { .. })).expect("a clip entry");
        for blend in [false, true] {
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
                let mut world = input.build()?;
                world.sim.set_scripted_only(true);
                let name = entries[entry].action;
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
                    let before = PoseBoundary::read(world.tables, &world.sim);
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
                            restart_boundary = before != PoseBoundary::read(world.tables, &world.sim);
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

    /// An instance step of room size: the walk-to-door handoff and the bed entry are of this order, an ordinary step is not.
    const ROOM_STEP: f32 = 150.0;

    /// One update of a scripted run in which the body or the instance moved room size.
    struct Moved {
        update: u32,
        /// How far koshi's world position, with the instance, jumped.
        jump: f32,
        /// How far the gameplay instance moved.
        instance: f32,
        /// Presented bones, and the presented instance, that differ from the authoritative pose.
        differing: usize,
        /// The frame of this update is told not to blend with the one before.
        cut: bool,
    }

    /// Plays `commands` (scripted only, real content) and returns every update in which the body jumps more than
    /// [`TELEPORT_JUMP_MIN`] or the gameplay instance moves room size.
    fn moved_updates(commands: &[Command], smooth: bool, updates: u32) -> Vec<Moved> {
        let scratch = Scratch::new("relocation");
        let pointer = CameraPointer::default();
        with_world::<_, WorldError>(real_spec(&scratch, &pointer, smooth), |input| {
            let mut world = input.build()?;
            world.sim.set_scripted_only(true);
            for command in commands {
                assert!(world.sim.push_command(command));
            }
            let mut instance = world.sim.actor().instance;
            let mut found = Vec::new();
            for update in 0..updates {
                let before = world.transition.body;
                world.pass(1, false)?;
                let cut = std::mem::take(&mut world.cut);
                let now = world.sim.actor().instance;
                let distance = |a: [f32; 3], b: [f32; 3]| length([0, 1, 2].map(|axis| a[axis] - b[axis]));
                let moved = distance([now[0], now[1], now[2]], [instance[0], instance[1], instance[2]]);
                instance = now;
                let jump = before.zip(world.transition.body).map_or(0.0, |(before, after)| distance(after, before));
                if moved <= ROOM_STEP && jump <= TELEPORT_JUMP_MIN {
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
                let differing =
                    differing + usize::from(smooth && bits(&world.transition.presented_instance()) != bits(&now));
                found.push(Moved { update, jump, instance: moved, differing, cut });
            }
            Ok(found)
        })
        .unwrap()
    }

    /// A real teleport, the teleporter clips through the sky and `doorIn00` bringing her back, is a cut where the body
    /// jumps: for every bone, prop and the instance (the presented pose is the authoritative one), and for the presenter
    /// (the frame does not blend with the one before), with smoothing on or off. Leaving through the door is no jump: the
    /// instance hands over to koshi at `doorOut00` and the update blends like any other clip start.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_teleporter_is_cut_where_the_body_jumps_and_a_door_blends() {
        let door = [
            command("walk", &["-209.85", "311.93"]),
            command("doorOut00", &[]),
            command("roomOut", &["out"]),
            command("doorIn00", &[]),
            command("wait", &["30t"]),
            command("doorOut00", &[]),
            command("roomOut", &["in"]),
            command("doorIn00", &[]),
            command("stand", &["60t"]),
        ];
        let teleporter = [
            command("walk", &["-190.0", "135.0"]),
            command("teleporter00", &[]),
            command("teleporter02", &[]),
            command("wait", &["60t"]),
            command("doorIn00", &[]),
            command("stand", &["300t"]),
        ];
        // A jump of the body is a cut of the frame and, with smoothing on, of every bone, prop and the instance.
        let check = |name: &str, smooth: bool, found: &[Moved]| {
            for moved in found.iter().filter(|moved| moved.jump > TELEPORT_JUMP_MIN) {
                assert!(
                    moved.cut,
                    "{name}, smooth {smooth}, update {}: the body jumped {} and the frame blends",
                    moved.update, moved.jump
                );
                assert!(
                    !smooth || moved.differing == 0,
                    "{name}, update {}: {} bones differ",
                    moved.update,
                    moved.differing
                );
            }
        };
        for smooth in [true, false] {
            let found = moved_updates(&teleporter, smooth, 900);
            let jumps = found.iter().filter(|moved| moved.jump > TELEPORT_JUMP_MIN).count();
            assert!(jumps >= 3, "smooth {smooth}: the teleporter must jump the body, found {jumps}");
            check("teleporter", smooth, &found);
            // Through `doorIn00` after `roomOut`: the hidden body comes back where it left.
            let found = moved_updates(&door, smooth, 950);
            check("door", smooth, &found);
            let handoffs: Vec<_> =
                found.iter().filter(|moved| moved.instance > ROOM_STEP && moved.jump <= TELEPORT_JUMP_MIN).collect();
            assert!(
                !handoffs.is_empty(),
                "smooth {smooth}: the door must hand the instance over, else the test proves nothing"
            );
            for moved in handoffs {
                assert!(!moved.cut, "smooth {smooth}, update {}: the door's handoff cut the frame", moved.update);
                assert_eq!(
                    moved.differing > 0,
                    smooth,
                    "smooth {smooth}, update {}: {} bones differ",
                    moved.update,
                    moved.differing
                );
            }
        }
    }

    /// Going into the bed relocates the body too, but it is no teleport: the presentation keeps blending it, so at the
    /// update of the relocation the presented pose is not the authoritative one and the frame is not cut.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_bed_entry_is_not_cut() {
        let found = moved_updates(
            &[command("stand", &["600t"]), command("sleepIn", &["4000t"]), command("sleep", &["12000t"])],
            true,
            400,
        );
        assert!(!found.is_empty(), "the bed entry must relocate the body, else the test proves nothing");
        for moved in &found {
            assert!(
                moved.differing > 0 && !moved.cut,
                "update {}: instance moved {} into the bed and the presentation was cut",
                moved.update,
                moved.instance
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
