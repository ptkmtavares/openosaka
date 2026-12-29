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
//! At a boundary she goes from the pose and the velocity she is shown with to the pose the next action starts from
//! ([`Simulation::incoming_pose`]), which does not wait for the controller to finish its own blend. The hips blend their place
//! and their orientation in the room, the legs their orientations, every other bone its own words; the feet then step to where
//! they have to stand ([`visual::Feet`]). A door and the teleporter are a cut.
//!
//! Most updates blend nothing: then the layer shows the source's words and keeps the last two poses ([`Rest`]). What a blend
//! needs to start from, the orientations and velocities of every node, is made from those two when one does.
//!
//! What stays behind it: the inertialized node ([`visual::VisualNode`]), the orientations in the room
//! ([`visual::WorldFrames`]), koshi's and osakaRoot's translation in it ([`KoshiBasis`]), the feet and
//! the boundary detection ([`PoseBoundary`]). Everything is allocated at construction; a step is O(bones) over slices.
//! Its input is never changed and nothing it computes reaches the simulation: the camera candidate and the saved
//! camera read the authoritative pose.

use openosaka_core::math::{Mat4, inverse, length, local_matrix, multiply, transform_position};
use openosaka_scene::physics::BodyEvent;
use openosaka_scene::scene::PoseWrite;
use openosaka_sim::{
    Tables,
    actor::{ActorState, ChainPose, PoseWords},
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
}

/// `instance`'s rotation and scale as a matrix; [`KoshiBasis`] adds and removes the instance's translation apart.
fn unplaced(instance: &[f32; 9]) -> Mat4 {
    let mut instance = *instance;
    instance[..3].fill(0.0);
    local_matrix(&instance)
}

/// The world matrix of the parent chain of `node` (koshi, or what hangs from a bone) under `instance` without its translation ([`unplaced`]). `root` is
/// osakaRoot's pose index; `scalars_of(node)` gives an ancestor's scalars.
fn above_node(
    pose: &ChainPose<'_>,
    (node, root): (usize, usize),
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
    let first = pose.parent(node).ok_or(WorldError::Contract("OSAKA/koshi has no parent"))?;
    let mut parent = ancestor(first);
    let mut node = pose.parent(first);
    while let Some(index) = node {
        parent = multiply(&parent, &ancestor(index));
        node = pose.parent(index);
    }
    Ok(multiply(&parent, &unplaced(instance)))
}

impl KoshiBasis {
    /// The basis of koshi between `source`, its [`above_node`] matrix in the sim's own pose, and the presented chain:
    /// `presented(node)` gives an ancestor's presented scalars. With `same`, the presented chain is the source's.
    pub(super) fn new(
        pose: &ChainPose<'_>,
        nodes: (usize, usize),
        presented: impl Fn(usize) -> [f32; 9],
        presented_instance: &[f32; 9],
        (source, same): (Mat4, bool),
    ) -> Result<Self, WorldError> {
        let presented = if same { source } else { above_node(pose, nodes, presented, presented_instance)? };
        Ok(Self { source, presented })
    }

    /// The basis of osakaRoot itself: only the instance (without its translation) above it.
    pub(super) fn root(presented_instance: &[f32; 9], source_instance: &[f32; 9]) -> Self {
        let source = unplaced(source_instance);
        let presented =
            if words_differ(presented_instance, source_instance) { unplaced(presented_instance) } else { source };
        Self { source, presented }
    }

    pub(super) fn to_world(&self, local: &[f32; 3]) -> [f32; 3] {
        transform_position(*local, &self.source)
    }

    /// The blended channel: the source world position, instance included. The source often moves the instance by D and the node
    /// by -D in the same update (a walk handing its root over): the place does not move, so nothing blends. Where the instance
    /// starts, stops or turns the place carries on at its velocity and catches up, as a body does.
    fn enter(&self, instance: &[f32; 9], target: &[f32; 9]) -> [f32; 9] {
        let position = self.to_world(&[target[0], target[1], target[2]]);
        let mut world = *target;
        for axis in 0..3 {
            world[axis] = position[axis] + instance[axis];
        }
        world
    }

    /// The presented local translation under the instance `presented` from the blended channel `sample` (entered as `world`
    /// for `target` under `instance`).
    fn leave(
        &self,
        (instance, presented): (&[f32; 9], &[f32; 9]),
        target: &[f32; 9],
        world: &[f32; 9],
        sample: &mut visual::VisualSample,
    ) -> Result<(), WorldError> {
        // Presented and source parents identical and no residual: the source words stay bit-exact.
        if self.source == self.presented && instance[..3] == presented[..3] && sample.scalars[..3] == world[..3] {
            sample.scalars[..3].copy_from_slice(&target[..3]);
        } else {
            let unplaced = [0, 1, 2].map(|axis| sample.scalars[axis] - presented[axis]);
            let local = transform_position(unplaced, &inverse(&self.presented)?);
            sample.scalars[..3].copy_from_slice(&local);
        }
        Ok(())
    }
}

/// koshi's world position, with the gameplay instance, moves by more than this many units between two updates of a real
/// teleport ([`Step::teleport`]): the clip or the instance puts the body somewhere else, and the presentation cuts for
/// every bone, prop and the instance, so nothing is glided or lagged across it and the presenter does not blend the frames
/// either. The pose pop of a clip's first update and the handoff of the instance against koshi move that position far
/// less (under 20 units at a door) and blend like any other boundary. Room size, above those and below the jumps of the
/// teleporter clip (330 units from where a forced run stands, 470 to 2990 through the sky). Source: `world::transition`
/// tests, measured on the real content.
const TELEPORT_JUMP_MIN: f32 = 150.0;

/// A boundary where the gameplay instance moves by more than this many units in one update hands its place to the clip or takes
/// it back: nothing walks that fast.
const HANDOFF_MIN: f32 = 20.0;

/// How far a thing may move, in units, and each of its axes turn, in radians, in an update that only hands its place from one
/// of its transforms to another: more than the rounding of the clips, less than a movement that shows.
const HANDED_OVER_MAX: f32 = 0.5;
const HANDED_OVER_TURN_MAX: f32 = 0.02;

/// Whether two sets of the nine TRS words differ in any bit (a presented bone that has caught up with the authoritative one
/// is bit-exact, not merely close).
fn words_differ(a: &[f32; 9], b: &[f32; 9]) -> bool {
    a.iter().zip(b).any(|(x, y)| x.to_bits() != y.to_bits())
}

/// The updates in which nothing blends: the presented pose is the source's, and the nodes, the frames and the feet stay as the
/// last blend left them until [`Transition::wake`] brings them up to the last update.
#[derive(Default)]
struct Rest {
    /// How many updates the nodes are behind, at most two: older ones leave nothing in them.
    updates: u8,
    /// The duration of the last of them.
    dt: f32,
    /// The source two updates ago.
    older: PoseWords,
    /// Per transform: whether it was reset in the last of them (its gate or its parent changed).
    resets: Vec<bool>,
}

/// The presented pose of the actor and her props, and the memory the blends need between updates.
pub(crate) struct Transition {
    /// World orientations of the presented and source poses, and the nodes (the legs) blended in them.
    frames: visual::WorldFrames,
    /// Per pose bone: whether it is in a leg subtree, which blends as world orientations.
    leg: Vec<bool>,
    /// How far the gameplay instance jumped at the handoffs since the last reset, in world units: its blend leaves that out,
    /// so it jumps with the source.
    handed: [f32; 3],
    /// The body was put somewhere else in this update ([`Presented::relocated`]).
    relocated: bool,
    /// The inertialized node of every actor bone.
    actors: Vec<visual::VisualNode>,
    /// The inertialized node of every prop.
    props: Vec<visual::VisualNode>,
    /// The gameplay instance's node.
    instance: visual::VisualNode,
    /// The instance it presented last.
    shown_instance: [f32; 9],
    /// Pose indices of koshi and osakaRoot, the nodes behind the camera candidate.
    camera_nodes: (usize, usize),
    /// Whether the last blended update showed anything but the authoritative pose.
    differs: bool,
    /// The last update that did not rest found her out of the room.
    away: bool,
    rest: Rest,
    /// `source` is or was in the update before a pose held ahead of the simulation. Any other pose moves only by what the
    /// simulation writes, and it marks that.
    leads: bool,
    /// Per transform, while `leads`: whether `source` moved it since the update before.
    moved: Vec<bool>,
    /// Presented bones of this update, reused to avoid allocation.
    samples: Vec<visual::VisualSample>,
    /// The render gate of each bone, then of each prop, at the previous update: a change resets it. Many clips write the gate
    /// they already have in every update, which is no change.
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
    /// The pose the presentation moves to: the authoritative one or, while the controller blends, the one the pending
    /// action starts from ([`Simulation::incoming_pose`]).
    source: PoseWords,
    /// `source` in the update before.
    before: PoseWords,
    /// The pending action `source` was held at in the update before.
    held: Option<usize>,
    /// The feet; `None` for a body without the legs of the game's own.
    feet: Option<visual::Feet>,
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
        let source = above_node(pose, camera_nodes, |node| *pose.osaka()[node].scalars(), &actor.instance)
            .or_else(|error| if smooth { Err(error) } else { Ok(unplaced(&actor.instance)) })?;
        let actors: Vec<_> = pose
            .osaka()
            .iter()
            .enumerate()
            .map(|(index, bone)| {
                let mut target = *bone.scalars();
                if index == camera_nodes.0 {
                    let world = transform_position([target[0], target[1], target[2]], &source);
                    target[..3].copy_from_slice(&[0, 1, 2].map(|axis| world[axis] + actor.instance[axis]));
                }
                if index == camera_nodes.0 || index == camera_nodes.1 {
                    visual::VisualNode::whole_body(target)
                } else {
                    visual::VisualNode::new(target)
                }
            })
            .collect();
        let props: Vec<_> = pose.props().map(|(prop, _, _)| visual::VisualNode::new(*prop.scalars())).collect();
        let gates = pose.transforms().iter().map(|transform| transform.render_gate().to_bits()).collect();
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
        let frames = visual::WorldFrames::new(
            pose.osaka()
                .iter()
                .map(|bone| {
                    let s = bone.scalars();
                    [s[3], s[4], s[5]]
                })
                .collect(),
            Some(camera_nodes.0),
        );
        Ok(Self {
            frames,
            leg,
            handed: [0.0; 3],
            relocated: false,
            actors,
            props,
            instance: visual::VisualNode::whole_body(actor.instance),
            shown_instance: actor.instance,
            camera_nodes,
            differs: false,
            away: false,
            rest: Rest { resets: vec![false; pose.transforms().len()], ..Rest::default() },
            leads: false,
            moved: vec![false; pose.transforms().len()],
            samples: Vec::with_capacity(bones),
            gates,
            prop_reset,
            ordered: koshi_ordered && bones_ordered,
            initialized: false,
            event: visual::VisualEvent::Reset,
            cut_window: 0,
            placed: false,
            source: PoseWords::default(),
            before: PoseWords::default(),
            held: None,
            feet: visual::Feet::new(pose),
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

    /// koshi's [`above_node`] matrix in the pose `words`.
    fn above(&self, pose: &ChainPose<'_>, words: &PoseWords) -> Result<Mat4, WorldError> {
        above_node(pose, self.camera_nodes, |node| words.scalars[node], &words.instance)
    }

    /// Where the transform `node`, which hangs from a bone, is in the room in the pose `words`.
    fn place(&self, pose: &ChainPose<'_>, node: usize, words: &PoseWords) -> Result<[f32; 3], WorldError> {
        let nodes = (node, self.camera_nodes.1);
        let above = above_node(pose, nodes, |node| words.scalars[node], &words.instance)?;
        let local = words.scalars[node];
        let world = transform_position([local[0], local[1], local[2]], &above);
        Ok([0, 1, 2].map(|axis| world[axis] + words.instance[axis]))
    }

    /// Where the body is in the pose `words`: koshi's position with the gameplay instance.
    fn body_position(&self, pose: &ChainPose<'_>, words: &PoseWords) -> Result<[f32; 3], WorldError> {
        self.place(pose, self.camera_nodes.0, words)
    }

    /// The bone the transform `index` hangs from if her hips do not carry that bone: she stands on such a thing or rides it.
    fn mount(&self, pose: &ChainPose<'_>, index: usize) -> Option<usize> {
        let bone = pose.parent(index).filter(|&parent| parent < self.actors.len())?;
        pose.parent(bone)?;
        let mut node = Some(bone);
        while let Some(index) = node {
            if index == self.camera_nodes.0 {
                return None;
            }
            node = pose.parent(index);
        }
        Some(bone)
    }

    /// Whether the prop `index` hands its place to a part of its own in this update, or takes it from one: both move and the
    /// thing stays where it is. Taking something in the hand does that one update after the change of its parent.
    fn hands_over(&self, pose: &ChainPose<'_>, index: usize) -> bool {
        let moves = |node: usize| words_differ(&self.source.scalars[node], &self.before.scalars[node]);
        let bones = self.actors.len();
        let stays = |part: usize, whole: usize| {
            let placed =
                |words: &PoseWords| multiply(&local_matrix(&words.scalars[part]), &local_matrix(&words.scalars[whole]));
            let (now, before) = (placed(&self.source), placed(&self.before));
            let apart = |row: usize| length([0, 1, 2].map(|column| now[4 * row + column] - before[4 * row + column]));
            apart(3) < HANDED_OVER_MAX && (0..3).all(|row| apart(row) < HANDED_OVER_TURN_MAX)
        };
        if !moves(index) {
            return false;
        }
        let whole = pose.parent(index).filter(|&whole| whole >= bones);
        whole.is_some_and(|whole| moves(whole) && stays(index, whole))
            || (bones..pose.transforms().len())
                .any(|part| pose.parent(part) == Some(index) && moves(part) && stays(part, index))
    }

    /// The prop `index` under `bone` ([`Self::mount`]) in the pose `words`, as seen from the ground she stands on there.
    fn mounted(
        &self,
        pose: &ChainPose<'_>,
        (index, bone): (usize, usize),
        words: &PoseWords,
    ) -> Result<(visual::Ground, [f32; 9]), WorldError> {
        let hips = self.body_position(pose, words)?;
        let ground = visual::Ground::under(hips, self.frames.source(self.camera_nodes.0));
        let place = self.place(pose, index, words)?;
        Ok((ground, ground.enter(&words.scalars[index], place, self.frames.source(bone))))
    }

    /// Presents the prop `index` under `bone` where she is presented: a node of its own would turn it in its own time, and at a
    /// half turn the other way around.
    fn present_mounted(
        &mut self,
        pose: &ChainPose<'_>,
        (index, bone): (usize, usize),
        event: visual::VisualEvent,
        dt: f32,
    ) -> Result<[f32; 9], WorldError> {
        let source = self.source.scalars[index];
        let (ground, seen) = self.mounted(pose, (index, bone), &self.source)?;
        let shown = self.props[index - self.actors.len()].update(&seen, true, event, dt).scalars;
        let instance = &self.shown_instance;
        let (koshi, root) = self.camera_nodes;
        let presented = |node: usize| self.samples[node].scalars;
        let hips = presented(koshi);
        let hips =
            transform_position([hips[0], hips[1], hips[2]], &above_node(pose, (koshi, root), presented, instance)?);
        let hips = [0, 1, 2].map(|axis| hips[axis] + instance[axis]);
        let shown_ground = visual::Ground::under(hips, self.frames.presented(koshi));
        let above = above_node(pose, (index, root), presented, instance)?;
        if shown_ground == ground
            && !words_differ(&shown, &seen)
            && instance[..3] == self.source.instance[..3]
            && above == above_node(pose, (index, root), |node| self.source.scalars[node], &self.source.instance)?
        {
            return Ok(source);
        }
        let (place, turn) = shown_ground.leave(&shown, self.frames.presented(bone), &source);
        let place = [0, 1, 2].map(|axis| place[axis] - instance[axis]);
        let place = transform_position(place, &inverse(&above)?);
        Ok([place[0], place[1], place[2], turn[0], turn[1], turn[2], shown[6], shown[7], shown[8]])
    }

    /// Whether the source moved the transform `index` without the simulation writing it in this update.
    fn led(&self, index: usize) -> bool {
        self.leads && self.moved[index]
    }

    /// Whether nothing blends any more: every node is at the source and the feet are where the joints have them.
    fn settled(&self) -> bool {
        !self.differs
            && !self.instance.running()
            && self.feet.as_ref().is_none_or(visual::Feet::rests)
            && !self.actors.iter().chain(&self.props).any(visual::VisualNode::running)
            && self.frames.all_local()
    }

    /// Whether every transform the simulation wrote is finite: a node keeps what is not out of its history.
    fn finite(&self, written: &[bool]) -> bool {
        let finite = |words: &[f32; 9]| words.iter().all(|word| word.is_finite());
        self.source.scalars.iter().zip(written).all(|(words, &written)| !written || finite(words))
    }

    /// An update in which nothing blends: the source's own words.
    fn pass(&mut self, actor: &ActorState<'_>, dt: f32) -> Presented {
        self.rest.updates = (self.rest.updates + 1).min(2);
        self.rest.dt = dt;
        self.samples.clear();
        for (index, (transform, &written)) in actor.pose.osaka().iter().zip(actor.pose.written()).enumerate() {
            let gate = transform.render_gate().to_bits();
            self.rest.resets[index] = std::mem::replace(&mut self.gates[index], gate) != gate;
            self.samples.push(visual::VisualSample { scalars: self.source.scalars[index], written });
        }
        self.shown_instance = self.source.instance;
        Presented { instance: self.source.instance, body: BodyEvent::Authoritative, relocated: false }
    }

    /// Brings the nodes, the frames and the feet up to the update before this one. A node remembers one pose and the velocity it
    /// came with, so the last two poses hold all of it.
    fn wake(&mut self, pose: &ChainPose<'_>) -> Result<(), WorldError> {
        let behind = std::mem::take(&mut self.rest.updates);
        if behind > 1 {
            let older = std::mem::take(&mut self.rest.older);
            let replayed = self.replay(pose, &older, true);
            self.rest.older = older;
            replayed?;
        }
        if behind > 0 {
            let before = std::mem::take(&mut self.before);
            let replayed = self.replay(pose, &before, false);
            self.before = before;
            replayed?;
        }
        Ok(())
    }

    /// Evaluates the nodes at a pose that was presented as it is; `anew` forgets what they held.
    fn replay(&mut self, pose: &ChainPose<'_>, words: &PoseWords, anew: bool) -> Result<(), WorldError> {
        let (instance, dt) = (&words.instance, self.rest.dt);
        let (koshi, heading_root) = self.camera_nodes;
        let source = self.above(pose, words)?;
        let event =
            |reset: bool| if anew || reset { visual::VisualEvent::Reset } else { visual::VisualEvent::Continue };
        let channel = self.handed_on(instance);
        self.instance.update(&channel, true, event(false), dt);
        self.frames.begin(instance, instance);
        for (index, state) in self.actors.iter_mut().enumerate() {
            let (target, event) = (&words.scalars[index], event(self.rest.resets[index]));
            if index == koshi {
                let world = KoshiBasis { source, presented: source }.enter(instance, target);
                state.update(&world, false, event, dt);
            } else if index == heading_root {
                let world = KoshiBasis::root(instance, instance).enter(instance, target);
                state.update_under_heading(&world, false, event, dt, instance[HEADING], instance[HEADING]);
            } else {
                state.update(target, false, event, dt);
            }
            self.frames.record(state, index, pose.parent(index), target, target, dt);
        }
        let bones = self.actors.len();
        for index in bones..bones + self.props.len() {
            let seen = match self.mount(pose, index) {
                Some(bone) => self.mounted(pose, (index, bone), words)?.1,
                None => words.scalars[index],
            };
            self.props[index - bones].update(&seen, false, event(self.rest.resets[index]), dt);
        }
        if let Some(feet) = &mut self.feet {
            feet.remember(|node| words.scalars[node], instance, dt);
        }
        Ok(())
    }

    /// The gameplay instance without the jumps of its handoffs ([`Self::handed`]): what its node blends.
    fn handed_on(&self, instance: &[f32; 9]) -> [f32; 9] {
        let mut channel = *instance;
        for axis in 0..3 {
            channel[axis] += self.handed[axis];
        }
        channel
    }

    /// Presents the actor's pose of one update: fills [`Self::samples`] and returns the presented instance with the body
    /// event ([`BodyEvent`]): `Glide` when the layer is carrying the body from where it was to the authoritative pose (smoothing
    /// on, the update is no reset of the layer, and the presented instance or some presented bone differs from the
    /// authoritative one), `Authoritative` when what is presented is the authoritative pose bit for bit (smoothing off, a reset
    /// or cut, a glide that has caught up, or she is out of the room and not drawn).
    pub(super) fn present(&mut self, sim: &Simulation<'_>, step: &Step) -> Result<Presented, WorldError> {
        let actor = sim.actor();
        let modern = step.smooth && self.ordered;
        std::mem::swap(&mut self.rest.older, &mut self.before);
        std::mem::swap(&mut self.before, &mut self.source);
        // A cut shows the authoritative pose, in the middle of a blend of the controller too: the next update starts anew from it.
        let restarts = !self.initialized || step.reset_pose || step.gate_changed;
        // Out of the room she is not drawn: her nodes stay as they were reset when she left and are reset again when she is back.
        // The props are still in sight.
        let visible = modern && (restarts || actor.room_flag != Some(0.0));
        let held = if modern && !restarts {
            sim.incoming_pose(&mut self.source)
        } else {
            self.source.copy_from(actor);
            None
        };
        // The controller blends by holding both clips still and sliding from one pose to the other, then starts the second
        // clip from the pose it was held in. The presentation moves to that pose from the start: the source changes once,
        // where it leaves the first clip. Where the second clip starts to move only its velocity changes.
        let starts = held.is_none() && self.held.is_some() && sim.controller().current() == self.held;
        let boundary = starts || if held.is_some() { self.held != held } else { step.boundary };
        self.leads = held.is_some() || self.held.is_some();
        if self.leads {
            for ((moved, now), before) in self.moved.iter_mut().zip(&self.source.scalars).zip(&self.before.scalars) {
                *moved = words_differ(now, before);
            }
        }
        self.held = held;
        // The body of a real teleport jumps room size or more between two updates (a door, the teleporter clip through the sky):
        // that is a cut for every bone, prop and the instance, and for the presenter between the frames. The instance's
        // handoff against koshi and the pose pop of a clip's first update move it far less and blend as any boundary does,
        // as does a relocation outside a door or teleporter action (the bed, a chair).
        let relocated = step.teleport && self.ordered && self.initialized && held.is_none() && {
            let now = self.body_position(&actor.pose, &self.source)?;
            let before = self.body_position(&actor.pose, &self.before)?;
            length([0, 1, 2].map(|axis| now[axis] - before[axis])) > TELEPORT_JUMP_MIN
        };
        self.relocated = relocated;
        let event = if restarts || relocated {
            visual::VisualEvent::Reset
        } else if boundary {
            visual::VisualEvent::Boundary
        } else {
            visual::VisualEvent::Continue
        };
        self.event = event;
        self.initialized = true;
        let calm = modern
            && event == visual::VisualEvent::Continue
            && !self.leads
            && step.dt >= visual::MIN_VELOCITY_DT_MS
            && (self.rest.updates > 0 || self.settled());
        if calm && self.finite(actor.pose.written()) {
            return Ok(self.pass(actor, step.dt));
        }
        self.wake(&actor.pose)?;
        // The instance alone jumps when it hands its place to a clip that is posed in the room's own frame: nothing of the body moves,
        // and what hangs from the instance (the round shadow) goes where the clip has it.
        let instance_moved = [0, 1, 2].map(|axis| self.source.instance[axis] - self.before.instance[axis]);
        let handed = event == visual::VisualEvent::Boundary && length(instance_moved) > HANDOFF_MIN;
        if event == visual::VisualEvent::Reset {
            self.handed = [0.0; 3];
        }
        if handed {
            for (handed, moved) in self.handed.iter_mut().zip(instance_moved) {
                *handed -= moved;
            }
        }
        let dt = step.dt;
        if event == visual::VisualEvent::Boundary {
            let frames = if held.is_some() { sim.controller().bound() - 1.0 } else { 0.0 };
            for state in self.actors.iter_mut().chain(&mut self.props).chain([&mut self.instance]) {
                if starts {
                    state.resume();
                } else {
                    state.stretch(frames * visual::FRAME_MS);
                }
            }
        }
        let target_instance = self.source.instance;
        let instance = if visible {
            let channel = self.handed_on(&target_instance);
            let mut blended = self.instance.update(&channel, true, event, dt).scalars;
            for axis in 0..3 {
                blended[axis] = if blended[axis].to_bits() == channel[axis].to_bits() {
                    target_instance[axis]
                } else {
                    blended[axis] - self.handed[axis]
                };
            }
            blended
        } else {
            actor.instance
        };
        self.shown_instance = instance;
        let mut differs = visible && words_differ(&instance, &actor.instance);
        let (koshi, heading_root) = self.camera_nodes;
        let source = if visible { Some(self.above(&actor.pose, &self.source)?) } else { None };
        // Whether a node evaluated before koshi, among them those above it, is not presented where the source has it.
        let mut above = false;
        self.samples.clear();
        if visible {
            self.frames.begin(&target_instance, &instance);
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
            let target = &self.source.scalars[index];
            // A pose held ahead of the source moves words the source did not write in this update.
            let written = written || (self.leads && self.moved[index]);
            let sample = if !visible {
                visual::VisualSample { scalars: *transform.scalars(), written }
            } else if self.leg[index] {
                // The legs blend as world orientations so a planted foot stays planted (see `WorldFrames`).
                self.frames.update(state, index, parent, target, written, node_event, dt)
            } else if index == koshi
                && let Some(source) = source
            {
                // koshi is where the body is and how it is turned, whatever its presented parents and instance do: its residual
                // lives in world space. (A smoothed pose is an ordered one, so koshi has its source matrix here.)
                let samples = &self.samples;
                let shown = |node: usize| samples[node].scalars;
                let same = !above && !words_differ(&instance, &target_instance);
                let basis = KoshiBasis::new(&actor.pose, self.camera_nodes, shown, &instance, (source, same))?;
                let world = basis.enter(&target_instance, target);
                let mut sample = self.frames.update(state, index, parent, &world, written, node_event, dt);
                basis.leave((&target_instance, &instance), target, &world, &mut sample)?;
                sample
            } else {
                let sample = if index == heading_root {
                    // osakaRoot's yaw blends as the composite heading with the gameplay instance (see the helper),
                    // and its translation like koshi's.
                    let basis = KoshiBasis::root(&instance, &target_instance);
                    let world = basis.enter(&target_instance, target);
                    let mut sample = state.update_under_heading(
                        &world,
                        written,
                        node_event,
                        dt,
                        target_instance[HEADING],
                        instance[HEADING],
                    );
                    basis.leave((&target_instance, &instance), target, &world, &mut sample)?;
                    sample
                } else {
                    state.update(target, written, node_event, dt)
                };
                self.frames.record(state, index, parent, target, &sample.scalars, dt);
                sample
            };
            differs |= visible && words_differ(&sample.scalars, transform.scalars());
            above |= index < koshi && words_differ(&sample.scalars, target);
            self.samples.push(sample);
        }
        if modern && std::mem::replace(&mut self.away, !visible) && visible {
            self.frames.halt();
        }
        if visible && let Some(feet) = &mut self.feet {
            let controller = sim.controller();
            let clip = held.or(controller.current());
            let (turn, turns_ms) = self.actors[koshi].turning();
            let step = visual::FeetStep {
                source: &self.source,
                instance: &instance,
                event,
                starts,
                settled: !differs,
                turn,
                turns_ms,
                still: if held.is_some() { (controller.bound() - controller.progress()).max(0.0) } else { 0.0 },
                dt_ms: dt,
            };
            let ahead = |frames: f32, pose: &mut PoseWords| clip.is_some_and(|clip| sim.pose_ahead(clip, frames, pose));
            feet.present(&actor.pose, &self.frames, &step, &ahead, &mut self.samples);
            differs |= feet.lifts();
        }
        self.differs = differs;
        let body =
            if differs && event != visual::VisualEvent::Reset { BodyEvent::Glide } else { BodyEvent::Authoritative };
        Ok(Presented { instance, body, relocated })
    }

    /// Whether the body was put somewhere else in the last [`Self::present`].
    pub(crate) fn relocated(&self) -> bool {
        self.relocated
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
        self.shown_instance
    }

    /// Whether no world-frame blend ever ran (smoothing off must leave them alone).
    #[cfg(test)]
    pub(super) fn frames_untouched(&self) -> bool {
        self.frames.is_untouched()
    }

    /// Presents prop `slot` of the last [`Self::present`]'s update, whose words and whose gate the simulation has written or not:
    /// a prop whose gate or parent changed resets, as does one that only hands its place over ([`Self::hands_over`]).
    pub(super) fn present_prop(
        &mut self,
        pose: &ChainPose<'_>,
        slot: usize,
        (written, gate_written): (bool, bool),
        step: &Step,
    ) -> Result<visual::VisualSample, WorldError> {
        let index = self.actors.len() + slot;
        let gate_changed = gate_written && {
            let gate = pose.transforms()[index].render_gate().to_bits();
            std::mem::replace(&mut self.gates[index], gate) != gate
        };
        if !step.smooth || !self.ordered {
            return Ok(visual::VisualSample { scalars: *pose.transforms()[index].scalars(), written });
        }
        let written = written || self.led(index);
        let boundary = self.event == visual::VisualEvent::Boundary;
        let reset = gate_changed || self.prop_reset[slot] || (boundary && self.hands_over(pose, index));
        if self.rest.updates > 0 {
            self.rest.resets[index] = reset;
            return Ok(visual::VisualSample { scalars: self.source.scalars[index], written });
        }
        let event = if reset { visual::VisualEvent::Reset } else { self.event };
        // Out of the room she is not blended, and nothing she rides is seen.
        if !self.away
            && let Some(bone) = self.mount(pose, index)
        {
            let scalars = self.present_mounted(pose, (index, bone), event, step.dt)?;
            return Ok(visual::VisualSample { scalars, written: true });
        }
        Ok(self.props[slot].update(&self.source.scalars[index], written, event, step.dt))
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

    /// The source hands her place from the instance to koshi and back in one update: she is where she was, so nothing
    /// blends and the presented words are the source's.
    #[test]
    fn a_handoff_of_the_place_moves_nothing() {
        let pose = |x: f32| [x, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let mut node = VisualNode::whole_body(pose(80.0));
        for (update, (instance, koshi)) in [(80.0, 0.0), (30.0, 50.0), (80.0, 0.0)].into_iter().enumerate() {
            let (instance, target) = (pose(instance), pose(koshi));
            let basis = KoshiBasis::root(&instance, &instance);
            let world = basis.enter(&instance, &target);
            let mut sample = node.update(&world, true, VisualEvent::Boundary, 16.0);
            basis.leave((&instance, &instance), &target, &world, &mut sample).unwrap();
            assert_eq!(sample.scalars, target, "update {update}");
        }
    }

    /// The nodes sleep while nothing blends. Waking them after every update instead of when a blend starts shows the same
    /// frames, bit for bit.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_rest_changes_no_presented_word() {
        /// The presented words of every update and how many updates rested.
        fn play(wakes: bool) -> (Vec<Vec<[u32; 9]>>, usize) {
            let scratch = Scratch::new("rest");
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
                let mut world = input.build()?;
                let (mut shown, mut rested) = (Vec::new(), 0);
                for _ in 0..6000 {
                    world.pass(1, false)?;
                    let layer = &mut world.transition;
                    let words = layer.samples().iter().map(|sample| sample.scalars.map(f32::to_bits));
                    shown.push(words.chain([layer.presented_instance().map(f32::to_bits)]).collect());
                    if layer.rest.updates > 0 {
                        rested += 1;
                        if wakes {
                            // `wake` reads the last pose where the next update finds it.
                            std::mem::swap(&mut layer.before, &mut layer.source);
                            layer.wake(&world.sim.actor().pose)?;
                            std::mem::swap(&mut layer.before, &mut layer.source);
                        }
                    }
                }
                Ok((shown, rested))
            })
            .unwrap()
        }
        let ((slept, rested), (awake, _)) = (play(false), play(true));
        assert!(rested > 1000 && rested < 5900, "the run holds both rest and blends: {rested} of 6000 updates rest");
        let first = slept.iter().zip(&awake).position(|(slept, awake)| slept != awake);
        assert_eq!(first, None, "the first update that differs");
    }

    /// Out of the room nobody sees her: whatever she plays there is the authoritative pose, and so is the one she comes back in.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn nothing_blends_while_she_is_out_of_the_room() {
        let scratch = Scratch::new("out-of-the-room");
        let pointer = CameraPointer::default();
        with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
            let mut world = input.build()?;
            world.sim.set_scripted_only(true);
            for (name, params) in [
                ("stand", ["500t"].as_slice()),
                ("roomOut", &["out"]),
                ("furo00", &["500t"]),
                ("furo02", &["500t"]),
                ("roomOut", &["in"]),
                ("stand", &["500t"]),
            ] {
                assert!(world.sim.push_command(&command(name, params)), "{name}");
            }
            let (mut hidden, mut boundaries, mut back) = (0, 0, false);
            for _ in 0..600 {
                let was_hidden = world.sim.actor().room_flag == Some(0.0);
                world.pass(1, false)?;
                let (actor, layer) = (world.sim.actor(), &world.transition);
                let is_hidden = actor.room_flag == Some(0.0);
                if !was_hidden && !is_hidden {
                    continue;
                }
                hidden += usize::from(is_hidden);
                back |= was_hidden && !is_hidden;
                boundaries += usize::from(layer.event == VisualEvent::Boundary);
                assert_eq!(layer.presented_instance(), actor.instance, "the instance after {hidden} updates");
                for (sample, bone) in layer.samples().iter().zip(actor.pose.osaka()) {
                    let [shown, posed] = [&sample.scalars, bone.scalars()].map(|words| words.map(f32::to_bits));
                    assert_eq!(shown, posed, "{} after {hidden} updates", bone.name());
                }
            }
            assert!(hidden > 30 && boundaries > 1 && back, "{hidden} hidden, {boundaries} boundaries, back: {back}");
            Ok(())
        })
        .unwrap();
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

    /// She gets on the segway and turns half around on it. It hands its place from one of its transforms to another when she
    /// takes it, and its clips write the gate it already has in every update: it stays under her.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn the_segway_stays_under_her_while_she_turns_on_it() {
        let scratch = Scratch::new("segway");
        let pointer = CameraPointer::default();
        let (turned, farthest) = with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
            let mut world = input.build()?;
            world.sim.set_scripted_only(true);
            for (name, params) in [
                ("segwayOn00", &[][..]),
                ("segwayOnL00", &[]),
                ("segwayOnLL00", &[]),
                ("blend", &["0", "30"]),
                ("segway01", &["0", "200"]),
            ] {
                assert!(world.sim.push_command(&command(name, params)));
            }
            let (mut turned, mut farthest, mut last) = (0.0_f32, 0.0_f32, None);
            for _ in 0..700 {
                world.pass(1, false)?;
                let controller = world.sim.controller();
                let on =
                    |index: Option<usize>| index.is_some_and(|index| world.sim.objects().name(index) == "segwayOnLL00");
                if !on(controller.current()) && !on(controller.pending()) {
                    continue;
                }
                let [hips, segway] = ["koshi", "segway"].map(|name| world.scene.node_global(name).unwrap());
                let away = (hips[12] - segway[12]).hypot(hips[14] - segway[14]);
                farthest = farthest.max(away);
                // The way each of them faces, on the floor.
                let faces = |matrix: &Mat4| matrix[8].atan2(matrix[10]);
                let (now, apart) = (faces(&hips), faces(&hips) - faces(&segway));
                let (before, first, near) = *last.get_or_insert((now, apart, away));
                assert!((away - near).abs() < 1.5, "the segway jumps from {near} to {away} units from under her hips");
                assert!(
                    (apart - first).cos() > 0.9,
                    "she faces {apart} from where the segway does, and {first} at first"
                );
                turned += (now - before).sin().abs();
                last = Some((now, first, away));
            }
            Ok((turned, farthest))
        })
        .unwrap();
        assert!(turned > 2.5, "she turns half around: {turned}");
        assert!(farthest < 12.0, "the segway is {farthest} units from under her hips");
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
                let started = world.transition.initialized;
                world.pass(1, false)?;
                let cut = std::mem::take(&mut world.cut);
                let now = world.sim.actor().instance;
                let distance = |a: [f32; 3], b: [f32; 3]| length([0, 1, 2].map(|axis| a[axis] - b[axis]));
                let moved = distance([now[0], now[1], now[2]], [instance[0], instance[1], instance[2]]);
                instance = now;
                let (transition, pose) = (&world.transition, &world.sim.actor().pose);
                let jump = if started {
                    let place = |words: &PoseWords| transition.body_position(pose, words);
                    distance(place(&transition.source)?, place(&transition.before)?)
                } else {
                    0.0
                };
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
                        let presented = world.transition.present(&world.sim, &step)?;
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
