//! Actor-level state shared by action objects: instance root, full OSAKA model pose and root-motion
//! accumulator, plus the clip (`004e3650`) and walk (`004e3674`) action objects.
#![expect(
    clippy::useless_conversion,
    clippy::collapsible_if,
    reason = "bit-exact source arithmetic: keep the original form"
)]
use crate::action::{Params, Token};
use crate::callbacks::CallbackEvent;
use crate::controller::{Action, Clip, ControllerError};
use crate::root::{RootAccumulator, contribution};
use crate::walk::{Walk, capture_root, chain_matrix, facing_root, wrap_query};
use openosaka_content::{ClipGroup, ModelAsset};
use openosaka_core::curve::CachedCurve;
use openosaka_core::math::Mat4;
use openosaka_rules::tokens;

mod face;
mod pose_words;
mod props;
mod routine;

pub(crate) use face::valid_face;
mod wait;

pub use pose_words::PoseWords;
pub use wait::WaitAction;

/// One OSAKA group's controls resolved against the model04 HGM transform table.
pub struct GroupTracks {
    channels: Box<[TrackChannel]>,
    period: f32,
    /// Indices into `channels` of the root transform's components 0, 1, 2, 4 (first match).
    root_channels: [Option<usize>; 4],
}

/// The property one channel writes. A world holds tens of thousands of channels, hence the narrow fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackTarget {
    /// A transform's scalar (components 0..=8), render gate (13) or texture selector (14).
    Transform { node: u32, component: u8 },
    /// A component-14 property that is not an HGM transform.
    HeldTextureSelector(u32),
}

#[derive(Debug)]
struct TrackChannel {
    target: TrackTarget,
    curve: CachedCurve,
}

impl GroupTracks {
    /// Resolves a `ClipGroup`'s tracks against `pose`: OSAKA transforms first, then the scene prop
    /// transforms appended by [`ChainPose::with_props`] (e.g. `conga`, `chair`, `doorLocator`),
    /// matched by name and HGM kind (4 plain, 11 bind). Targets absent from the pose are skipped.
    /// The tracks borrow nothing, so the clip may be dropped after construction.
    pub fn new(clip: &ClipGroup, pose: &ChainPose<'_>) -> Option<Self> {
        let period = clip.controller_period()?;
        let root = u32::try_from(pose.root_index).ok()?;
        let mut channels = Vec::with_capacity(clip.tracks.len());
        for track in &clip.tracks {
            let transform = pose
                .transforms
                .iter()
                .position(|transform| transform.name == track.target && track.target_type == transform.kind);
            let component = match track.component {
                component @ (0..=8 | 13 | 14) => component as u8,
                _ => continue,
            };
            let target = match transform {
                Some(node) => TrackTarget::Transform { node: u32::try_from(node).ok()?, component },
                None => {
                    if component != 14 || track.target_type != 3 {
                        continue;
                    }
                    let Some(held) = pose.held_texture_selector.iter().position(|held| held.target == track.target)
                    else {
                        continue;
                    };
                    TrackTarget::HeldTextureSelector(u32::try_from(held).ok()?)
                }
            };
            // The curve's name is for diagnostics, which the channels have none of.
            let curve =
                CachedCurve::from_segments("", track.segments.iter().map(|s| (s.duration, s.delta, s.base))).ok()?;
            channels.push(TrackChannel { target, curve });
        }
        let channels = channels.into_boxed_slice();
        let root_channel = |component| {
            channels.iter().position(|channel| channel.target == TrackTarget::Transform { node: root, component })
        };
        let root_channels = [root_channel(0), root_channel(1), root_channel(2), root_channel(4)];
        Some(GroupTracks { channels, period, root_channels })
    }

    /// Clip group period in frames.
    pub fn period(&self) -> f32 {
        self.period
    }

    /// Root translation x/y/z and yaw (components 0, 1, 2, 4) at `query`; an absent channel is zero.
    fn root_sample(&self, query: f32) -> ([f32; 3], f32) {
        let sample = |slot: Option<usize>| match slot {
            Some(index) => self.channels[index].curve.sample(query),
            None => 0.0,
        };
        let [x, y, z, yaw] = self.root_channels.map(sample);
        ([x, y, z], yaw)
    }

    /// Overwrites the transform scalars this group writes with their values at `query`.
    fn sample_scalars(&self, query: f32, scalars: &mut [[f32; 9]]) {
        for channel in &self.channels {
            if let TrackTarget::Transform { node, component: component @ 0..=8 } = channel.target {
                scalars[node as usize][usize::from(component)] = channel.curve.sample(query);
            }
        }
    }
}

/// Read-only pose values for one transform (OSAKA in model04 HGM order, then scene props).
#[derive(Debug, Clone)]
pub struct TransformPose<'a> {
    name: &'a str,
    scalars: [f32; 9],
    render_gate: f32,
    texture_selector: Option<f32>,
    /// HGA target type of this HGM transform: 11 with bind data, else 4.
    kind: u32,
}

impl TransformPose<'_> {
    /// Node name.
    pub fn name(&self) -> &str {
        self.name
    }
    /// Node scalars: translation, rotation and scale.
    pub fn scalars(&self) -> &[f32; 9] {
        &self.scalars
    }
    /// Render gate value.
    pub fn render_gate(&self) -> f32 {
        self.render_gate
    }
    /// None means this texture_selector property has no known initial or sampled value.
    pub fn texture_selector(&self) -> Option<f32> {
        self.texture_selector
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct TransformBlend {
    weights: [f32; 10],
    queued: [bool; 10],
}

#[derive(Debug, Clone)]
struct HeldTextureSelector<'a> {
    target: &'a str,
    value: Option<f32>,
}

/// An invalid live-tree attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachError {
    /// A transform index is outside the pose.
    InvalidNode(usize),
    /// Attaching the child beneath the parent would create a cycle.
    Cycle {
        /// The proposed parent.
        parent: usize,
        /// The node being attached.
        child: usize,
    },
}

impl std::fmt::Display for AttachError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidNode(node) => write!(f, "invalid pose node {node}"),
            Self::Cycle { parent, child } => write!(f, "attaching node {child} to {parent} would create a cycle"),
        }
    }
}

impl std::error::Error for AttachError {}

/// Full OSAKA HGM pose plus scene prop transforms, with the blend epoch bookkeeping of
/// `0045d780/0045d790`.
#[derive(Debug, Clone)]
pub struct ChainPose<'a> {
    transforms: Vec<TransformPose<'a>>,
    blend: Vec<TransformBlend>,
    held_texture_selector: Vec<HeldTextureSelector<'a>>,
    root_index: usize,
    koshi_index: usize,
    /// Number of OSAKA transforms at the start of `transforms`.
    osaka_len: usize,
    /// Transforms whose TRS properties were written since [`Self::clear_written`]. Every source
    /// property write clears that node's secondary local override (scene `set_component`).
    written: Vec<bool>,
    /// Transforms whose render gate (component 13) an animation wrote since the last clear;
    /// scene props publish gate and TRS writes separately.
    gate_written: Vec<bool>,
    /// Live scene tree (`+3c` child lists) by pose index, in walker order: HGM order at construction, a re-parent
    /// (`00462fe0`) appends the child to the new parent's list.
    children: Vec<Vec<usize>>,
    parents: Vec<Option<usize>>,
    /// Model root nodes in visit order: OSAKA's first (`osaka_roots` of them), then each scene prop model's.
    roots: Vec<usize>,
    osaka_roots: usize,
    /// `attach` calls `(parent, child)` not yet published to the scene.
    reparented: Vec<(usize, usize)>,
}

impl<'a> ChainPose<'a> {
    /// `ModelAsset` rest scalars and attribute gates, with the 16.66f skeletal-root scale initializer.
    pub fn rest(model: &'a ModelAsset) -> Option<Self> {
        let root_index = model.transforms.iter().position(|transform| transform.name == "osakaRoot")?;
        let koshi_index = model.transforms.iter().position(|transform| transform.name == "koshi")?;
        let transforms: Vec<_> = model
            .transforms
            .iter()
            .enumerate()
            .map(|(index, source)| {
                let mut scalars = source.scalars;
                if index == root_index {
                    scalars[6..9].copy_from_slice(&openosaka_content::OSAKA_ROOT_SCALE);
                }
                TransformPose {
                    name: &source.name,
                    scalars,
                    render_gate: source.attribute as i32 as f32,
                    texture_selector: None,
                    kind: if source.bind_tail.is_some() { 11 } else { 4 },
                }
            })
            .collect();
        let blend = vec![TransformBlend::default(); transforms.len()];
        let mut held_texture_selector = vec![HeldTextureSelector { target: "osaka_face", value: None }];
        for mat in &model.materials {
            if let Some(tex) = mat.texture_name.as_deref()
                && !held_texture_selector.iter().any(|h| h.target == tex)
            {
                held_texture_selector.push(HeldTextureSelector { target: tex, value: None });
            }
        }
        let written = vec![true; transforms.len()];
        let gate_written = vec![false; transforms.len()];
        let osaka_len = transforms.len();
        let mut pose = Self {
            transforms,
            blend,
            held_texture_selector,
            root_index,
            koshi_index,
            osaka_len,
            written,
            gate_written,
            children: Vec::new(),
            parents: Vec::new(),
            roots: Vec::new(),
            osaka_roots: 0,
            reparented: Vec::new(),
        };
        pose.add_tree(model, 0);
        pose.osaka_roots = pose.roots.len();
        Some(pose)
    }

    /// Pose index of the transform named `name` (`0045ec40` name lookup).
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.transforms.iter().position(|transform| transform.name == name)
    }

    /// Live children of a transform, in walker order.
    pub fn children(&self, node: usize) -> &[usize] {
        &self.children[node]
    }

    /// Model roots in visit order and how many of them belong to the OSAKA actor model (the first ones).
    pub fn roots(&self) -> (&[usize], usize) {
        (&self.roots, self.osaka_roots)
    }

    /// Current parent of a transform (`+28/+2c` handle), `None` for a model root.
    pub fn parent(&self, node: usize) -> Option<usize> {
        self.parents.get(node).copied().flatten()
    }

    /// `AddChild` (`00462fe0`): unlinks `child` from its current parent (or the root list) and appends it to
    /// `parent`'s child list.
    ///
    /// # Errors
    /// Returns an error for an invalid index or an attachment that would create a cycle.
    pub fn attach(&mut self, parent: usize, child: usize) -> Result<(), AttachError> {
        for node in [parent, child] {
            if node >= self.transforms.len() {
                return Err(AttachError::InvalidNode(node));
            }
        }
        let mut ancestor = Some(parent);
        while let Some(node) = ancestor {
            if node == child {
                return Err(AttachError::Cycle { parent, child });
            }
            ancestor = self.parents[node];
        }
        if let Some(old_parent) = self.parents[child] {
            self.children[old_parent].retain(|&node| node != child);
        }
        if let Some(index) = self.roots.iter().position(|&node| node == child) {
            self.roots.remove(index);
            if index < self.osaka_roots {
                self.osaka_roots -= 1;
            }
        }
        self.children[parent].push(child);
        self.reparented.push((parent, child));
        self.parents[child] = Some(parent);
        Ok(())
    }

    /// Drains the `attach` calls since the last drain, in order, as `(parent, child)` transform names for the
    /// scene to mirror.
    pub fn take_reparented(&mut self) -> Vec<(&'a str, &'a str)> {
        std::mem::take(&mut self.reparented)
            .into_iter()
            .map(|(parent, child)| (self.transforms[parent].name, self.transforms[child].name))
            .collect()
    }

    /// The wrapper hook's property writes after `AddChild` (`00404075..004040b1`): the child's translation X/Y/Z
    /// (`+4c,+64,+7c`) and rotation X/Y/Z (`+94,+ac,+c4`), components 0..5 of the `+4c+0x18·c` scalar blocks, are
    /// set to 0 (scale and gate untouched), each triple followed by the node's dirty vcall `[+130]`. Marks the TRS
    /// written like any property write, so a scene prop publishes it.
    pub fn zero_trs(&mut self, node: usize) {
        self.transforms[node].scalars[..6].fill(0.0);
        self.written[node] = true;
    }

    /// OSAKA transforms in model04 HGM order.
    pub fn osaka(&self) -> &[TransformPose<'a>] {
        &self.transforms[..self.osaka_len]
    }

    /// Scene prop transforms appended by [`Self::with_props`], with their TRS and gate write flags.
    pub fn props(&self) -> impl Iterator<Item = (&TransformPose<'a>, bool, bool)> + '_ {
        self.transforms[self.osaka_len..]
            .iter()
            .zip(self.written[self.osaka_len..].iter().zip(&self.gate_written[self.osaka_len..]))
            .map(|(transform, (&written, &gate_written))| (transform, written, gate_written))
    }

    /// Per-transform TRS write mask since the last [`Self::clear_written`]; initially all set.
    pub fn written(&self) -> &[bool] {
        &self.written
    }

    /// Clears the written and gate-written flags.
    pub fn clear_written(&mut self) {
        self.written.fill(false);
        self.gate_written.fill(false);
    }

    /// Marks the scene prop gates as unwritten, keeping the construction TRS published. The 176 clip
    /// constructions write each prop's t=0 TRS (chair z -17.56, kotatsu y 0;
    /// 40/40 non-actor prop rows bit-exact against a live run) and also their gate component (`Tv` 0,
    /// `tv2003lcdvc` 1). The actor setter `004452a0`, run after the save loads, overwrites exactly those two with
    /// the `ending` ownership (reference save: `Tv` 1, LCD 0), so the drawn state is the HGM attribute plus
    /// the sim's TV logic: native never publishes the invisible t=0 gate state.
    pub fn clear_prop_gate_written(&mut self) {
        self.gate_written[self.osaka_len..].fill(false);
    }

    /// Sets a transform's render gate (`+124`) by name, as receiver virtuals do (`00421740`
    /// wear 1.0, `00421750`/`00421710` 0.0), and marks it written so a scene prop publishes it.
    /// Returns false when no transform has that name.
    pub fn set_gate(&mut self, name: &str, gate: f32) -> bool {
        let Some(index) = self.transforms.iter().position(|transform| transform.name == name) else { return false };
        self.transforms[index].render_gate = gate;
        self.gate_written[index] = true;
        true
    }

    /// All transforms: OSAKA in model04 HGM order, then the scene props.
    pub fn transforms(&self) -> &[TransformPose<'a>] {
        &self.transforms
    }

    /// Gets the pose for one model04 HGM transform index.
    pub fn transform(&self, index: usize) -> Option<&TransformPose<'a>> {
        self.transforms.get(index)
    }

    /// Current value of a component-14 property that is not an HGM transform.
    pub fn held_texture_selector(&self, target: &str) -> Option<f32> {
        self.held_texture_selector.iter().find(|channel| channel.target == target)?.value
    }

    /// Held component-14 values that have been seeded or sampled (e.g. `osaka_face`).
    pub fn held_texture_selector_values(&self) -> impl Iterator<Item = (&'a str, f32)> + '_ {
        self.held_texture_selector.iter().filter_map(|channel| channel.value.map(|value| (channel.target, value)))
    }

    /// Seeds an external held channel from an explicit actor-state boundary.
    pub fn seed_texture_selector(&mut self, target: &str, value: f32) -> bool {
        if let Some(channel) = self.held_texture_selector.iter_mut().find(|channel| channel.target == target) {
            channel.value = Some(value);
            true
        } else {
            false
        }
    }
    pub(crate) fn root_chain(&self) -> [&[f32; 9]; 2] {
        [&self.transforms[self.root_index].scalars, &self.transforms[self.koshi_index].scalars]
    }

    /// Action-object construction (`004030c3..004030fd`): apply the group at time 0
    /// (`0045d3f0(0, 1.0, additive 0)`) to this running construction pose, then return the
    /// chain matrix stored at `+18` (`00402c10`). Construction order therefore matters for
    /// channels a group does not write.
    ///
    /// # Errors
    /// Returns an error if a sampled blend angle cannot be normalized.
    pub fn construct(&mut self, tracks: &GroupTracks) -> Result<Mat4, ControllerError> {
        self.apply(tracks, 0.0, false, 1.0)?;
        Ok(chain_matrix(self.root_chain().into_iter()))
    }

    /// `0045d780`: open a new weight epoch.
    pub fn begin_blend(&mut self) {
        self.blend.fill(TransformBlend::default());
    }

    /// `0045d790`: divide queued properties by their epoch total unless it is 0 or 1.
    pub fn end_blend(&mut self) {
        for (transform, blend) in self.transforms.iter_mut().zip(&mut self.blend) {
            for component in 0..9 {
                normalize_queued(&mut transform.scalars[component], blend.weights[component], blend.queued[component]);
            }
            normalize_queued(&mut transform.render_gate, blend.weights[9], blend.queued[9]);
            blend.queued.fill(false);
        }
    }

    /// Group application `0045d3f0` with dispatch `0045c8a0..0045c925`.
    ///
    /// # Errors
    /// Returns an error if an angular blend cannot be normalized safely.
    pub fn apply(
        &mut self,
        tracks: &GroupTracks,
        query: f32,
        additive: bool,
        weight: f32,
    ) -> Result<(), ControllerError> {
        for channel in &tracks.channels {
            let sample = channel.curve.sample(query);
            match channel.target {
                TrackTarget::Transform { node, component: 14 } => {
                    apply_type14(&mut self.transforms[node as usize].texture_selector, sample, additive, weight);
                }
                TrackTarget::Transform { node, component } => {
                    let index = node as usize;
                    let component = usize::from(component);
                    let slot = if component == 13 { 9 } else { component };
                    let transform = &mut self.transforms[index];
                    let previous = if component == 13 { transform.render_gate } else { transform.scalars[component] };
                    let value =
                        blend_scalar(previous, &mut self.blend[index], slot, sample, component, additive, weight)?;
                    if component == 13 {
                        transform.render_gate = value;
                        self.gate_written[index] = true;
                    } else {
                        transform.scalars[component] = value;
                        self.written[index] = true;
                    }
                }
                TrackTarget::HeldTextureSelector(index) => {
                    apply_type14(&mut self.held_texture_selector[index as usize].value, sample, additive, weight);
                }
            }
        }
        Ok(())
    }

    /// `00403624..00403646`: zero the skeletal root's six T/R properties.
    pub fn zero_root(&mut self) {
        self.transforms[self.root_index].scalars[..6].fill(0.0);
        self.written[self.root_index] = true;
    }
}

fn normalize_queued(value: &mut f32, total: f32, queued: bool) {
    if queued && total != 0.0 && total != 1.0 {
        *value /= total;
    }
}

fn blend_scalar(
    previous: f32,
    state: &mut TransformBlend,
    slot: usize,
    sample: f32,
    component: usize,
    additive: bool,
    weight: f32,
) -> Result<f32, ControllerError> {
    if !additive {
        return Ok(sample * weight);
    }
    let previous_weight = state.weights[slot];
    let total = previous_weight + weight;
    state.weights[slot] = total;
    state.queued[slot] = true;
    Ok(if previous_weight == 0.0 {
        sample * weight
    } else if (3..=5).contains(&component) {
        fold_angle(sample, previous / total)? * weight + previous
    } else {
        sample * weight + previous
    })
}

fn apply_type14(value: &mut Option<f32>, sample: f32, additive: bool, weight: f32) {
    if !additive {
        *value = Some(sample * weight);
    } else if weight < 0.5 {
        *value = Some(sample);
    }
}

/// A safety bound on iterative normalization, not a property of the original game.
const MAX_ANGLE_FOLDS: usize = 100_000;

/// Angular helper: fold into `(center-π, center+π]` with the original literals.
pub(crate) fn fold_angle(mut sample: f32, center: f32) -> Result<f32, ControllerError> {
    if !sample.is_finite() || !center.is_finite() {
        return Err(ControllerError::InvalidAngle);
    }
    let upper = center + crate::original::PI;
    let lower = center - crate::original::PI;
    if !upper.is_finite() || !lower.is_finite() {
        return Err(ControllerError::InvalidAngle);
    }
    let mut folds = 0;
    while sample > upper {
        let next = sample - crate::original::TAU;
        if folds == MAX_ANGLE_FOLDS || next == sample {
            return Err(ControllerError::InvalidAngle);
        }
        sample = next;
        folds += 1;
    }
    while sample <= lower {
        let next = sample + crate::original::TAU;
        if folds == MAX_ANGLE_FOLDS || next == sample {
            return Err(ControllerError::InvalidAngle);
        }
        sample = next;
        folds += 1;
    }
    Ok(sample)
}

/// Actor state shared by its action objects.
#[derive(Debug, Clone)]
pub struct ActorState<'a> {
    /// Instance element TRS (`model+10`): translation `[0..3]`, rotation Y `[4]`.
    pub instance: [f32; 9],
    /// Chain pose.
    pub pose: ChainPose<'a>,
    /// Instance-root motion accumulator.
    pub accumulator: RootAccumulator,
    /// Callback calls dispatched by the controller (`set` of [`crate::callbacks`]), applied by
    /// `Simulation::step` after its controller update.
    pub callbacks: Vec<CallbackEvent>,
    /// Latest `fadeColor` output, RGBA (the renderer call at `0x4660a0`, color id `0x4a`).
    pub fade_color: Option<[f32; 4]>,
    /// Model `+134` written by `roomOut`: 1.0 in, 0.0 out. Initial value UNKNOWN, so `None`.
    pub room_flag: Option<f32>,
    /// The `face` cues that run (hidden content). Not in the original.
    face_cues: Vec<face::FaceCue>,
    /// The face a developer tool holds, over the cues and the clips. No rule or save carries it.
    held_face: Option<u32>,
}

/// Callback events the actor's buffer holds before it grows. The controller queues a few in one update and `Simulation`
/// applies and clears them right after it.
const CALLBACKS_HINT: usize = 16;

/// `face` cues the actor's buffer holds before it grows: a script queues a few, and the first push of an empty `Vec`
/// would otherwise allocate in the middle of a run.
const FACE_CUES_HINT: usize = 4;

impl<'a> ActorState<'a> {
    /// Cold start: instance translation from actor construction `00444a8e` (200, 0, 200).
    pub fn cold_start(pose: ChainPose<'a>) -> Self {
        Self {
            instance: [200.0, 0.0, 200.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pose,
            accumulator: RootAccumulator::default(),
            callbacks: Vec::with_capacity(CALLBACKS_HINT),
            fade_color: None,
            room_flag: None,
            face_cues: Vec::with_capacity(FACE_CUES_HINT),
            held_face: None,
        }
    }
}

/// Shared clip tail after the cursor step (`00403507..0040375a`).
fn query_tail(
    clip: &Clip,
    tracks: &GroupTracks,
    position: [f32; 3],
    yaw: f32,
    additive: bool,
    weight: f32,
    actor: &mut ActorState<'_>,
) -> Result<(), ControllerError> {
    actor.pose.apply(tracks, wrap_query(clip.query_time(), tracks.period), additive, weight)?;
    if !additive {
        actor.instance[..3].copy_from_slice(&position);
        actor.instance[4] = yaw;
        return Ok(());
    }
    let frame = (clip.query_time() as i32 % clip.frames()) as f32;
    let (root_t, root_ry) = tracks.root_sample(frame);
    actor.pose.zero_root();
    let (origin, contribution_yaw) = contribution(position, yaw, root_t, root_ry);
    actor.accumulator.add(weight, origin, contribution_yaw)?;
    Ok(())
}

/// `00403420(1)` / `00403440(1)`: open/commit instance-root accumulation during blends.
fn begin_root(blending: bool, actor: &mut ActorState<'_>) {
    if blending {
        actor.accumulator.begin();
    }
}
fn commit_root(blending: bool, actor: &mut ActorState<'_>) {
    if blending {
        if let Some((x, z, yaw)) = actor.accumulator.commit() {
            actor.instance[0] = x;
            actor.instance[2] = z;
            actor.instance[4] = yaw;
        }
    }
}

/// Setter root capture: `+10` objects zero it, `continue` copies the instance, else `capture_root`.
///
/// # Errors
/// The action's stored construction chain has no inverse ([`ControllerError::NonInvertibleRoot`]); that comes from the
/// model the action was built on, not from the queued command.
fn setter_root(
    tokens_continue: bool,
    zero_root: bool,
    stored: &Mat4,
    actor: &ActorState<'_>,
) -> Result<([f32; 3], f32), ControllerError> {
    if zero_root {
        Ok(([0.0; 3], 0.0))
    } else if tokens_continue {
        Ok(([actor.instance[0], actor.instance[1], actor.instance[2]], actor.instance[4]))
    } else {
        let chain = actor.pose.root_chain();
        capture_root(&actor.instance, chain.into_iter(), stored).ok_or(ControllerError::NonInvertibleRoot)
    }
}

/// The clip timing a walk sets: `infinit`, and `continue` when the walk carries on from the one before.
const TIMING: Params = Params::words(&[tokens::INFINITE]);
const TIMING_CONTINUED: Params = Params::words(&[tokens::INFINITE, tokens::CONTINUE]);
fn words(cursor: f32, position: [f32; 3], yaw: f32, stopped: bool, remaining: f32) -> [u32; 7] {
    [
        cursor.to_bits(),
        position[0].to_bits(),
        position[1].to_bits(),
        position[2].to_bits(),
        yaw.to_bits(),
        u32::from(stopped),
        remaining.to_bits(),
    ]
}

/// Clip action object (vtable `004e3650`).
pub struct ClipAction {
    /// Clip playing this action.
    pub clip: Clip,
    tracks: GroupTracks,
    stored: Mat4,
    zero_root: bool,
    /// Position `[f32; 3]`.
    pub position: [f32; 3],
    /// Yaw.
    pub yaw: f32,
}

impl ClipAction {
    /// Constructor `00403040`; `stored` from [`ChainPose::construct`], `zero_root` is byte `+10`.
    pub fn new(tracks: GroupTracks, stored: Mat4, zero_root: bool) -> Self {
        Self { clip: Clip::new(tracks.period), tracks, stored, zero_root, position: [0.0; 3], yaw: 0.0 }
    }
}

impl Action for ClipAction {
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        self.clip.set_params(params)?;
        let continued = params.get(1).and_then(Token::as_text) == Some(tokens::CONTINUE);
        (self.position, self.yaw) = match params.facing() {
            // A clip that goes on where it was keeps the way she faces.
            Some(facing) if !self.zero_root && !continued => {
                facing_root(&actor.instance, actor.pose.root_chain().into_iter(), &self.stored, facing)
            }
            _ => setter_root(continued, self.zero_root, &self.stored, actor)?,
        };
        Ok(())
    }
    fn prepare(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        begin_root(blending, actor);
    }
    fn update(
        &mut self,
        dt: f32,
        additive: bool,
        weight: f32,
        actor: &mut ActorState<'_>,
    ) -> Result<bool, ControllerError> {
        let keep = self.clip.advance(dt);
        query_tail(&self.clip, &self.tracks, self.position, self.yaw, additive, weight, actor)?;
        Ok(keep)
    }
    fn finish(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        commit_root(blending, actor);
    }
    fn words(&self) -> [u32; 7] {
        words(self.clip.cursor(), self.position, self.yaw, false, 0.0)
    }
    fn hold(&self, ahead: f32, pose: &mut PoseWords) -> bool {
        pose.hold(&self.clip, ahead, &self.tracks, self.position, self.yaw);
        true
    }
    fn clip_cursor(&self) -> Option<f32> {
        Some(self.clip.cursor())
    }
    fn clip_period(&self) -> Option<f32> {
        Some(self.tracks.period())
    }
    fn routine_state(&self) -> Option<[u32; 16]> {
        let mut state = [0; 16];
        state[..3].copy_from_slice(&self.clip.routine_words());
        for (dst, value) in state[3..6].iter_mut().zip(self.position) {
            *dst = value.to_bits();
        }
        state[6] = self.yaw.to_bits();
        Some(state)
    }
    fn restore_routine_state(&mut self, state: [u32; 16]) -> bool {
        if !self.clip.restore_routine_words([state[0], state[1], state[2]]) {
            return false;
        }
        self.position = [f32::from_bits(state[3]), f32::from_bits(state[4]), f32::from_bits(state[5])];
        self.yaw = f32::from_bits(state[6]);
        self.position.iter().all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
            && self.yaw.is_finite()
            && self.yaw.abs() <= 10_000.0
    }
}

/// Item wrapper action (`00403e90`, vtable `004e3698`): the clip path plus `AddChild(parent=+7c, child=+80)`
/// (`00462fe0`). Byte `+0x78` (argument 7) selects the moment: `0` re-parents in the setter (`00404060`), nonzero in
/// the retire hook `vt+0c` (`004040d0`), which the controller calls on the retired action (`00402403`). The
/// `+7c/+80` nodes are the constructor's resolved names (`Tables::wrappers`, observed live); `None` when a name
/// is not an HGM transform of the loaded scene (e.g. the instance element `osaka_mdl_root`): the child's TRS zeroing
/// still runs, the unmodelled parent only skips the list move.
pub struct WrapperAction {
    clip: ClipAction,
    bind: (Option<usize>, Option<usize>),
    at_set: bool,
    /// The hand node that takes the child, and its rest scalars.
    grip: Option<(usize, [f32; 9])>,
}

impl WrapperAction {
    /// Constructs a wrapper around `clip` with its bind pair and set/retire flag. `grip` is the parent when it is a hand
    /// node, with its rest scalars: it goes back to them as the action starts, before the clip writes its own. The clips
    /// of the original never write a hand node, so one that a mod's clip turned would keep that turn for whatever she
    /// takes next.
    pub fn new(
        clip: ClipAction,
        bind: (Option<usize>, Option<usize>),
        at_set: bool,
        grip: Option<(usize, [f32; 9])>,
    ) -> Self {
        Self { clip, bind, at_set, grip }
    }

    fn reparent(&self, actor: &mut ActorState<'_>) -> Result<(), AttachError> {
        let (parent, child) = self.bind;
        if let Some(child) = child {
            if child >= actor.pose.transforms.len() {
                return Err(AttachError::InvalidNode(child));
            }
            if let Some(parent) = parent {
                actor.pose.attach(parent, child)?;
            }
            actor.pose.zero_trs(child);
        }
        Ok(())
    }
}

impl Action for WrapperAction {
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        self.clip.set(params, actor)?;
        if let Some((node, rest)) = self.grip {
            actor.pose.transforms[node].scalars = rest;
            actor.pose.written[node] = true;
        }
        if self.at_set {
            self.reparent(actor)?;
        }
        Ok(())
    }
    fn prepare(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        self.clip.prepare(blending, actor);
    }
    fn update(
        &mut self,
        dt: f32,
        additive: bool,
        weight: f32,
        actor: &mut ActorState<'_>,
    ) -> Result<bool, ControllerError> {
        self.clip.update(dt, additive, weight, actor)
    }
    fn finish(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        self.clip.finish(blending, actor);
    }
    fn retire(&mut self, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        if !self.at_set {
            self.reparent(actor)?;
        }
        Ok(())
    }
    fn words(&self) -> [u32; 7] {
        self.clip.words()
    }
    fn hold(&self, ahead: f32, pose: &mut PoseWords) -> bool {
        self.clip.hold(ahead, pose)
    }
    fn releases(&self) -> Option<usize> {
        self.bind.1.filter(|_| !self.at_set)
    }
    fn clip_cursor(&self) -> Option<f32> {
        self.clip.clip_cursor()
    }
    fn clip_period(&self) -> Option<f32> {
        self.clip.clip_period()
    }
    fn routine_state(&self) -> Option<[u32; 16]> {
        self.clip.routine_state()
    }
    fn restore_routine_state(&mut self, state: [u32; 16]) -> bool {
        self.clip.restore_routine_state(state)
    }
}

/// Walk action object (vtable `004e3674`).
pub struct WalkAction {
    /// Walk state.
    pub walk: Walk,
    tracks: GroupTracks,
    stored: Mat4,
}

impl WalkAction {
    /// Constructor `004037a0`; `stored` from [`ChainPose::construct`], `rate` is argument5 (`+8c`).
    pub fn new(tracks: GroupTracks, stored: Mat4, rate: f32) -> Self {
        let walk = Walk {
            clip: Clip::new(tracks.period),
            position: [0.0; 3],
            yaw: 0.0,
            stopped: false,
            direction: [0.0; 3],
            remaining: 0.0,
            rate,
            target: [0.0; 3],
        };
        Self { walk, tracks, stored }
    }
}

impl Action for WalkAction {
    /// Setter `004039b0`: target X/Z from tokens (Y 0), clip `infinit` (+`continue` from the
    /// third token), stopped cleared, then the clip setter's root capture.
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        let number = |index: usize| params.get(index).map_or(0.0, Token::number);
        self.walk.target = [number(0), 0.0, number(1)];
        let continued = params.get(2).and_then(Token::as_text) == Some(tokens::CONTINUE);
        self.walk.stopped = false;
        self.walk.clip.set_params(if continued { &TIMING_CONTINUED } else { &TIMING })?;
        (self.walk.position, self.walk.yaw) = setter_root(continued, false, &self.stored, actor)?;
        Ok(())
    }
    fn prepare(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        let instance = actor.instance;
        let chain = actor.pose.root_chain();
        self.walk.prepare(chain.into_iter(), &instance);
        begin_root(blending, actor);
    }
    fn update(
        &mut self,
        dt: f32,
        additive: bool,
        weight: f32,
        actor: &mut ActorState<'_>,
    ) -> Result<bool, ControllerError> {
        let keep = self.walk.update(dt);
        query_tail(&self.walk.clip, &self.tracks, self.walk.position, self.walk.yaw, additive, weight, actor)?;
        Ok(keep)
    }
    fn finish(&mut self, blending: bool, actor: &mut ActorState<'_>) {
        commit_root(blending, actor);
    }
    fn walk_motion(&self) -> Option<crate::controller::WalkMotion> {
        Some(crate::controller::WalkMotion {
            target: self.walk.target,
            direction: self.walk.direction,
            stopped: self.walk.stopped,
        })
    }
    fn words(&self) -> [u32; 7] {
        let walk = &self.walk;
        words(walk.clip.cursor(), walk.position, walk.yaw, walk.stopped, walk.remaining)
    }
    fn hold(&self, ahead: f32, pose: &mut PoseWords) -> bool {
        let walk = &self.walk;
        let way = if walk.stopped { 0.0 } else { (walk.rate * ahead).min(walk.remaining).max(0.0) };
        let position = std::array::from_fn(|axis| walk.position[axis] + walk.direction[axis] * way);
        pose.hold(&walk.clip, ahead, &self.tracks, position, walk.yaw);
        true
    }
    fn clip_cursor(&self) -> Option<f32> {
        Some(self.walk.clip.cursor())
    }
    fn clip_period(&self) -> Option<f32> {
        Some(self.tracks.period())
    }
    fn routine_state(&self) -> Option<[u32; 16]> {
        let mut state = [0; 16];
        state[..3].copy_from_slice(&self.walk.clip.routine_words());
        for (dst, value) in state[3..6].iter_mut().zip(self.walk.position) {
            *dst = value.to_bits();
        }
        state[6] = self.walk.yaw.to_bits();
        state[7] = u32::from(self.walk.stopped);
        for (dst, value) in state[8..11].iter_mut().zip(self.walk.direction) {
            *dst = value.to_bits();
        }
        state[11] = self.walk.remaining.to_bits();
        state[12] = self.walk.rate.to_bits();
        for (dst, value) in state[13..16].iter_mut().zip(self.walk.target) {
            *dst = value.to_bits();
        }
        Some(state)
    }
    fn restore_routine_state(&mut self, state: [u32; 16]) -> bool {
        if state[7] > 1 || !self.walk.clip.restore_routine_words([state[0], state[1], state[2]]) {
            return false;
        }
        if state[3..7].iter().chain(&state[8..]).any(|word| {
            let value = f32::from_bits(*word);
            !value.is_finite() || value.abs() > 1_000_000.0
        }) || f32::from_bits(state[6]).abs() > 10_000.0
        {
            return false;
        }
        self.walk.position = [f32::from_bits(state[3]), f32::from_bits(state[4]), f32::from_bits(state[5])];
        self.walk.yaw = f32::from_bits(state[6]);
        self.walk.stopped = state[7] != 0;
        self.walk.direction = [f32::from_bits(state[8]), f32::from_bits(state[9]), f32::from_bits(state[10])];
        self.walk.remaining = f32::from_bits(state[11]);
        self.walk.rate = f32::from_bits(state[12]);
        self.walk.target = [f32::from_bits(state[13]), f32::from_bits(state[14]), f32::from_bits(state[15])];
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angular_blend_rejects_unusable_samples() {
        let mut pose = ChainPose {
            transforms: vec![TransformPose {
                name: "node",
                scalars: [0.0; 9],
                render_gate: 1.0,
                texture_selector: None,
                kind: 4,
            }],
            blend: vec![TransformBlend::default()],
            held_texture_selector: Vec::new(),
            root_index: 0,
            koshi_index: 0,
            osaka_len: 1,
            written: vec![false],
            gate_written: vec![false],
            children: vec![vec![]],
            parents: vec![None],
            roots: vec![0],
            osaka_roots: 1,
            reparented: Vec::new(),
        };
        let tracks = |sample| GroupTracks {
            channels: Box::new([TrackChannel {
                target: TrackTarget::Transform { node: 0, component: 3 },
                curve: CachedCurve::from_segments("rotation", [(1.0, 0.0, sample)]).unwrap(),
            }]),
            period: 1.0,
            root_channels: [None; 4],
        };
        pose.begin_blend();
        pose.apply(&tracks(0.0), 0.0, true, 0.5).unwrap();
        pose.apply(&tracks(4.0), 0.0, true, 0.5).unwrap();
        pose.end_blend();
        assert_eq!(pose.transforms[0].scalars[3], (4.0 - crate::original::TAU) * 0.5);

        for sample in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30, 1.0e7] {
            pose.begin_blend();
            pose.apply(&tracks(0.0), 0.0, true, 0.5).unwrap();
            assert!(matches!(pose.apply(&tracks(sample), 0.0, true, 0.5), Err(ControllerError::InvalidAngle)));
        }
        pose.begin_blend();
        pose.apply(&tracks(1.0), 0.0, true, 0.5).unwrap();
        assert!(matches!(pose.apply(&tracks(0.0), 0.0, true, -0.5), Err(ControllerError::InvalidAngle)));
    }

    #[test]
    fn chain_pose_parent_and_attach() {
        let mut pose = ChainPose {
            transforms: (0..4)
                .map(|_| TransformPose {
                    name: "node",
                    scalars: [0.0; 9],
                    render_gate: 1.0,
                    texture_selector: None,
                    kind: 4,
                })
                .collect(),
            blend: Vec::new(),
            held_texture_selector: Vec::new(),
            root_index: 0,
            koshi_index: 0,
            osaka_len: 0,
            written: Vec::new(),
            gate_written: Vec::new(),
            children: vec![vec![1, 2], vec![3], vec![], vec![]],
            parents: vec![None, Some(0), Some(0), Some(1)],
            roots: vec![0],
            osaka_roots: 1,
            reparented: Vec::new(),
        };

        assert_eq!(pose.parent(0), None);
        assert_eq!(pose.parent(1), Some(0));
        assert_eq!(pose.parent(2), Some(0));
        assert_eq!(pose.parent(3), Some(1));
        assert_eq!(pose.parent(4), None);
        assert_eq!(pose.parent(999), None);

        // attach 3 to 2 (was child of 1)
        pose.attach(2, 3).unwrap();
        assert_eq!(pose.parent(3), Some(2));
        assert_eq!(pose.children(1), &[] as &[usize]);
        assert_eq!(pose.children(2), &[3]);

        // Verify old search result equals new vector entry
        let search_parent = pose.children.iter().position(|list| list.contains(&3));
        assert_eq!(pose.parent(3), search_parent);
        assert_eq!(pose.attach(99, 3), Err(AttachError::InvalidNode(99)));
        assert_eq!(pose.attach(2, 99), Err(AttachError::InvalidNode(99)));
        assert_eq!(pose.attach(3, 0), Err(AttachError::Cycle { parent: 3, child: 0 }));
        assert_eq!(pose.parent(3), Some(2));
        assert_eq!(pose.children(2), &[3]);
        assert_eq!(pose.roots(), (&[0][..], 1));
        pose.transforms[0].scalars[0] = 42.0;
        let mut actor = ActorState::cold_start(pose);
        let tracks = GroupTracks { channels: Box::default(), period: 1.0, root_channels: [None; 4] };
        let clip = ClipAction::new(tracks, openosaka_core::math::IDENTITY, false);
        let mut wrapper = WrapperAction::new(clip, (Some(3), Some(0)), false, None);
        assert!(wrapper.retire(&mut actor).is_err());
        assert_eq!(actor.pose.transforms[0].scalars[0], 42.0);
        assert_eq!(actor.pose.roots(), (&[0][..], 1));
    }

    #[test]
    fn taking_an_object_puts_a_turned_hand_node_back_to_rest() {
        let node = |name| TransformPose {
            name,
            scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            render_gate: 1.0,
            texture_selector: None,
            kind: 4,
        };
        let turn = |sample| GroupTracks {
            channels: Box::new([TrackChannel {
                target: TrackTarget::Transform { node: 1, component: 4 },
                curve: CachedCurve::from_segments("turn", [(1.0, 0.0, sample)]).unwrap(),
            }]),
            period: 1.0,
            root_channels: [None; 4],
        };
        let still = || GroupTracks { channels: Box::default(), period: 1.0, root_channels: [None; 4] };
        for (case, at_set, tracks, expected) in [
            ("taken as it starts", true, still(), 0.5),
            ("taken as it ends", false, still(), 0.5),
            ("turned by the clip that takes it", true, turn(0.25), 0.25),
        ] {
            let pose = ChainPose {
                transforms: vec![node("root"), node("hand"), node("object")],
                blend: vec![TransformBlend::default(); 3],
                held_texture_selector: Vec::new(),
                root_index: 0,
                koshi_index: 0,
                osaka_len: 2,
                written: vec![false; 3],
                gate_written: vec![false; 3],
                children: vec![vec![1], vec![], vec![]],
                parents: vec![None, Some(0), None],
                roots: vec![0, 2],
                osaka_roots: 1,
                reparented: Vec::new(),
            };
            let mut actor = ActorState::cold_start(pose);
            actor.pose.apply(&turn(2.0), 0.0, false, 1.0).unwrap();
            let rest = [0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 1.0, 1.0, 1.0];
            let clip = ClipAction::new(tracks, openosaka_core::math::IDENTITY, true);
            let mut take = WrapperAction::new(clip, (Some(1), Some(2)), at_set, Some((1, rest)));
            take.set(&Params::NONE, &mut actor).unwrap();
            take.update(1.0, false, 1.0, &mut actor).unwrap();
            take.retire(&mut actor).unwrap();
            assert_eq!(actor.pose.transforms[1].scalars[4], expected, "{case}");
            assert_eq!(actor.pose.parent(2), Some(1), "{case}");
        }
    }

    #[test]
    fn attaching_actor_root_keeps_prop_roots_classified() {
        let mut pose = ChainPose {
            transforms: ["actor", "actor2", "prop"]
                .into_iter()
                .map(|name| TransformPose {
                    name,
                    scalars: [0.0; 9],
                    render_gate: 1.0,
                    texture_selector: None,
                    kind: 4,
                })
                .collect(),
            blend: Vec::new(),
            held_texture_selector: Vec::new(),
            root_index: 0,
            koshi_index: 0,
            osaka_len: 2,
            written: Vec::new(),
            gate_written: Vec::new(),
            children: vec![vec![], vec![], vec![]],
            parents: vec![None; 3],
            roots: vec![0, 1, 2],
            osaka_roots: 2,
            reparented: Vec::new(),
        };
        pose.attach(2, 0).unwrap();
        assert_eq!(pose.roots(), (&[1, 2][..], 1));
        assert_eq!(pose.children(2), &[0]);
        assert_eq!(pose.take_reparented(), vec![("prop", "actor")]);
        pose.attach(1, 2).unwrap();
        assert_eq!(pose.roots(), (&[1][..], 1));
    }
}
