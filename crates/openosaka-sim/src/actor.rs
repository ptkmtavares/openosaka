//! Actor-level state shared by action objects: instance root, full OSAKA model pose and root-motion
//! accumulator, plus the clip (`004e3650`) and walk (`004e3674`) action objects.
#![expect(
    clippy::useless_conversion,
    clippy::collapsible_if,
    reason = "bit-exact source arithmetic: keep the original form"
)]
use crate::action::Token;
use crate::callbacks::CallbackEvent;
use crate::controller::{Action, Clip, ControllerError, group_period};
use crate::root::{RootAccumulator, contribution};
use crate::walk::{Walk, capture_root, chain_matrix, wrap_query};
use openosaka_content::{ClipGroup, ModelAsset};
use openosaka_core::curve::CachedCurve;
use openosaka_core::math::Mat4;

mod actions;
pub use actions::{ClipAction, WaitAction, WalkAction, WrapperAction};

/// Angle literals `40490fd8` (π) and `40c90fd8` (2π) used by the angular blend helper.
const PI: u32 = 0x4049_0fd8;
const TAU: u32 = 0x40c9_0fd8;

/// One OSAKA group's controls resolved against the model04 HGM transform table.
pub struct GroupTracks<'a> {
    channels: Vec<TrackChannel<'a>>,
    period: f32,
    /// Indices into `channels` of the root transform's components 0, 1, 2, 4 (first match).
    root_channels: [Option<usize>; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackTarget {
    Transform(usize),
    HeldType14(usize),
}

#[derive(Debug)]
struct TrackChannel<'a> {
    target: TrackTarget,
    component: usize,
    curve: CachedCurve<'a>,
}

impl GroupTracks<'static> {
    /// Resolves a `ClipGroup`'s tracks against `pose`: OSAKA transforms first, then the scene prop
    /// transforms appended by [`ChainPose::with_props`] (e.g. `conga`, `chair`, `doorLocator`),
    /// matched by name and HGM kind (4 plain, 11 bind). Targets absent from the pose are skipped.
    /// The tracks own their curve names, so the clip may be dropped after construction.
    pub fn new(clip: &ClipGroup, pose: &ChainPose<'_>) -> Option<Self> {
        let period = group_period(clip)?;
        let root_index = pose.root_index;
        let mut channels = Vec::new();
        for track in &clip.tracks {
            let transform = pose
                .transforms
                .iter()
                .position(|transform| transform.name == track.target && track.target_type == transform.kind);
            let component = track.component as usize;
            let target = match component {
                0..=8 | 13 => transform.map(TrackTarget::Transform),
                14 => transform.map(TrackTarget::Transform).or_else(|| {
                    (track.target_type == 3)
                        .then(|| pose.held_type14.iter().position(|held| held.target == track.target))
                        .flatten()
                        .map(TrackTarget::HeldType14)
                }),
                _ => None,
            };
            let Some(target) = target else { continue };
            let curve = CachedCurve::from_segments(
                track.curve_name.clone(),
                track.segments.iter().map(|s| (s.duration, s.delta, s.base)),
            )
            .ok()?;
            channels.push(TrackChannel { target, component, curve });
        }
        let root_channel = |component| {
            channels.iter().position(|channel: &TrackChannel<'_>| {
                channel.target == TrackTarget::Transform(root_index) && channel.component == component
            })
        };
        let root_channels = [root_channel(0), root_channel(1), root_channel(2), root_channel(4)];
        Some(GroupTracks { channels, period, root_channels })
    }
}

impl GroupTracks<'_> {
    /// Clip group period in frames.
    pub fn period(&self) -> f32 {
        self.period
    }

    /// Root translation x/y/z and yaw (components 0, 1, 2, 4) at `query`; an absent channel is zero.
    #[expect(
        clippy::expect_used,
        reason = "GroupTracks::new builds every curve with from_segments, which rejects empty curves; sample is then infallible"
    )]
    fn root_sample(&self, query: f32) -> ([f32; 3], f32) {
        let sample = |slot: Option<usize>| match slot {
            Some(index) => self.channels[index].curve.sample(query).expect("validated cached curve sampling"),
            None => 0.0,
        };
        let [x, y, z, yaw] = self.root_channels.map(sample);
        ([x, y, z], yaw)
    }
}

/// Read-only pose values for one transform (OSAKA in model04 HGM order, then scene props).
#[derive(Debug, Clone)]
pub struct TransformPose<'a> {
    name: &'a str,
    scalars: [f32; 9],
    render_gate: f32,
    type14: Option<f32>,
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
    /// None means this type14 property has no known initial or sampled value.
    pub fn type14(&self) -> Option<f32> {
        self.type14
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct TransformBlend {
    weights: [f32; 10],
    queued: [bool; 10],
}

#[derive(Debug, Clone)]
struct HeldType14<'a> {
    target: &'a str,
    value: Option<f32>,
}

/// Full OSAKA HGM pose plus scene prop transforms, with the blend epoch bookkeeping of
/// `0045d780/0045d790`.
#[derive(Debug, Clone)]
pub struct ChainPose<'a> {
    transforms: Vec<TransformPose<'a>>,
    blend: Vec<TransformBlend>,
    held_type14: Vec<HeldType14<'a>>,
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
                    type14: None,
                    kind: if source.bind_tail.is_some() { 11 } else { 4 },
                }
            })
            .collect();
        let blend = vec![TransformBlend::default(); transforms.len()];
        let mut held_type14 = vec![HeldType14 { target: "osaka_face", value: None }];
        for mat in &model.materials {
            if let Some(tex) = mat.texture_name.as_deref()
                && !held_type14.iter().any(|h| h.target == tex)
            {
                held_type14.push(HeldType14 { target: tex, value: None });
            }
        }
        let written = vec![true; transforms.len()];
        let gate_written = vec![false; transforms.len()];
        let osaka_len = transforms.len();
        let mut pose = Self {
            transforms,
            blend,
            held_type14,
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

    /// Adds `model`'s scene tree for the transforms it owns (pose index `>= start`).
    fn add_tree(&mut self, model: &'a ModelAsset, start: usize) {
        use openosaka_content::NodeReference;
        self.children.resize(self.transforms.len(), Vec::new());
        let index = |this: &Self, node: usize| match model.nodes[node].reference {
            NodeReference::Transform(_) => this.index_of(&model.nodes[node].name).filter(|&pose| pose >= start),
            NodeReference::Mesh(_) => None,
        };
        for (node, definition) in model.nodes.iter().enumerate() {
            let Some(pose) = index(&*self, node) else { continue };
            self.children[pose] = definition.children.iter().filter_map(|&child| index(&*self, child)).collect();
        }
        let roots: Vec<usize> = model.roots.iter().filter_map(|&root| index(&*self, root)).collect();
        self.roots.extend(roots);
        self.parents.resize(self.transforms.len(), None);
        self.parents.fill(None);
        for (parent_index, list) in self.children.iter().enumerate() {
            for &child in list {
                if child < self.parents.len() && self.parents[child].is_none() {
                    self.parents[child] = Some(parent_index);
                }
            }
        }
    }

    /// Appends the transforms of scene prop models (rest values and attribute gates) that actor groups also
    /// animate, e.g. `conga` in CONGA or `chair` in CHAIR (group controls target transforms by name,
    /// `0045d4c0`). Names already present keep their first owner.
    pub fn with_props(mut self, props: &[&'a ModelAsset]) -> Self {
        for model in props {
            let start = self.transforms.len();
            for source in &model.transforms {
                if self.transforms.iter().any(|transform| transform.name == source.name) {
                    continue;
                }
                self.transforms.push(TransformPose {
                    name: &source.name,
                    scalars: source.scalars,
                    render_gate: source.attribute as i32 as f32,
                    type14: None,
                    kind: if source.bind_tail.is_some() { 11 } else { 4 },
                });
                self.blend.push(TransformBlend::default());
                self.written.push(true);
                self.gate_written.push(false);
            }
            self.add_tree(model, start);
        }
        self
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
    pub fn attach(&mut self, parent: usize, child: usize) {
        for list in &mut self.children {
            list.retain(|&node| node != child);
        }
        self.roots.retain(|&node| node != child);
        self.children[parent].push(child);
        self.reparented.push((parent, child));
        if child >= self.parents.len() {
            self.parents.resize(child + 1, None);
        }
        self.parents[child] = Some(parent);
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
    /// the `ending` ownership (distributed save: `Tv` 1, LCD 0), so the drawn state is the HGM attribute plus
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
    pub fn held_type14(&self, target: &str) -> Option<f32> {
        self.held_type14.iter().find(|channel| channel.target == target)?.value
    }

    /// Held component-14 values that have been seeded or sampled (e.g. `osaka_face`).
    pub fn held_type14_values(&self) -> impl Iterator<Item = (&'a str, f32)> + '_ {
        self.held_type14.iter().filter_map(|channel| channel.value.map(|value| (channel.target, value)))
    }

    /// Seeds an external held channel from an explicit actor-state boundary.
    pub fn seed_type14(&mut self, target: &str, value: f32) -> bool {
        if let Some(channel) = self.held_type14.iter_mut().find(|channel| channel.target == target) {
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
    pub fn construct(&mut self, tracks: &GroupTracks<'_>) -> Mat4 {
        self.apply(tracks, 0.0, false, 1.0);
        chain_matrix(self.root_chain().into_iter())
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
    #[expect(
        clippy::expect_used,
        reason = "GroupTracks::new builds every curve with from_segments, which rejects empty curves; sample is then infallible"
    )]
    pub fn apply(&mut self, tracks: &GroupTracks<'_>, query: f32, additive: bool, weight: f32) {
        for channel in &tracks.channels {
            let sample = channel.curve.sample(query).expect("validated cached curve sampling");
            match channel.target {
                TrackTarget::Transform(index) if channel.component < 9 || channel.component == 13 => {
                    let slot = if channel.component == 13 { 9 } else { channel.component };
                    let transform = &mut self.transforms[index];
                    let previous = if channel.component == 13 {
                        transform.render_gate
                    } else {
                        transform.scalars[channel.component]
                    };
                    let value = blend_scalar(
                        previous,
                        &mut self.blend[index],
                        slot,
                        sample,
                        channel.component,
                        additive,
                        weight,
                    );
                    if channel.component == 13 {
                        transform.render_gate = value;
                        self.gate_written[index] = true;
                    } else {
                        transform.scalars[channel.component] = value;
                        self.written[index] = true;
                    }
                }
                TrackTarget::Transform(index) => {
                    apply_type14(&mut self.transforms[index].type14, sample, additive, weight);
                }
                TrackTarget::HeldType14(index) => {
                    apply_type14(&mut self.held_type14[index].value, sample, additive, weight);
                }
            }
        }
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
) -> f32 {
    if !additive {
        return sample * weight;
    }
    let previous_weight = state.weights[slot];
    let total = previous_weight + weight;
    state.weights[slot] = total;
    state.queued[slot] = true;
    if previous_weight == 0.0 {
        sample * weight
    } else if (3..=5).contains(&component) {
        fold_angle(sample, previous / total) * weight + previous
    } else {
        sample * weight + previous
    }
}

fn apply_type14(value: &mut Option<f32>, sample: f32, additive: bool, weight: f32) {
    if !additive {
        *value = Some(sample * weight);
    } else if weight < 0.5 {
        *value = Some(sample);
    }
}

/// Angular helper: fold into `(center-π, center+π]` with the original literals.
fn fold_angle(mut sample: f32, center: f32) -> f32 {
    let upper = center + f32::from_bits(PI);
    let lower = center - f32::from_bits(PI);
    while sample > upper {
        sample -= f32::from_bits(TAU);
    }
    while sample <= lower {
        sample += f32::from_bits(TAU);
    }
    sample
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
}

/// Callback events the actor's buffer holds before it grows. The controller queues a few in one update and `Simulation`
/// applies and clears them right after it.
const CALLBACKS_HINT: usize = 16;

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
        }
    }
}

/// Shared clip tail after the cursor step (`00403507..0040375a`).
fn query_tail(
    clip: &Clip,
    tracks: &GroupTracks<'_>,
    position: [f32; 3],
    yaw: f32,
    additive: bool,
    weight: f32,
    actor: &mut ActorState<'_>,
) {
    actor.pose.apply(tracks, wrap_query(clip.query_time(), tracks.period), additive, weight);
    if !additive {
        actor.instance[..3].copy_from_slice(&position);
        actor.instance[4] = yaw;
        return;
    }
    let frame = (clip.query_time() as i32 % clip.frames()) as f32;
    let (root_t, root_ry) = tracks.root_sample(frame);
    actor.pose.zero_root();
    let (origin, contribution_yaw) = contribution(position, yaw, root_t, root_ry);
    actor.accumulator.add(weight, origin, contribution_yaw);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_pose_parent_and_attach() {
        let mut pose = ChainPose {
            transforms: Vec::new(),
            blend: Vec::new(),
            held_type14: Vec::new(),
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
        pose.attach(2, 3);
        assert_eq!(pose.parent(3), Some(2));
        assert_eq!(pose.children(1), &[] as &[usize]);
        assert_eq!(pose.children(2), &[3]);

        // Verify old search result equals new vector entry
        let search_parent = pose.children.iter().position(|list| list.contains(&3));
        assert_eq!(pose.parent(3), search_parent);
    }
}
