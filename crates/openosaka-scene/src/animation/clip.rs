use super::pose::{BOUND_TRANSFORM_TAG, PLAIN_TRANSFORM_TAG, PoseNodeId, PoseState};
use crate::{SceneError, error::contract};
use openosaka_content::ClipGroup;
use openosaka_core::curve::CachedCurve;

/// Number of translation, rotation and scale scalars of a transform; clip components below it drive them.
const TRANSFORM_SCALARS: u32 = 9;
/// Clip component that drives a transform's render gate instead of one of its scalars (SDK property 13).
const RENDER_GATE_COMPONENT: u32 = 13;
/// Clip target type of a material's controls.
const MATERIAL_TARGET_TYPE: u32 = 1;
/// Material component that carries its transparency.
const MATERIAL_TRANSPARENCY_COMPONENT: u32 = 20;
/// Clip target type of a texture's controls.
const TEXTURE_TARGET_TYPE: u32 = 3;
/// Texture component (SDK type 14) that selects the frame of the `osaka_face` texture.
const FACE_SELECTOR_COMPONENT: u32 = 14;
/// First texture component that is a UV channel (`tu`, `tv`, `rw`, `su`, `sv` in order).
pub(crate) const TEXTURE_CHANNEL_FIRST_COMPONENT: u32 = 15;
/// Number of UV channel components of a texture.
pub(crate) const TEXTURE_CHANNEL_COMPONENTS: u32 = 5;

/// Kind of object driven by a source HGA control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// Plain transform.
    Transform,
    /// Transform with a bind matrix.
    BoundTransform,
    /// Material control.
    Material,
    /// Texture control.
    Texture,
    /// Unqualified target type, retaining the source word.
    Other(u32),
}

impl TargetKind {
    fn from_code(code: u32) -> Self {
        match code {
            PLAIN_TRANSFORM_TAG => Self::Transform,
            BOUND_TRANSFORM_TAG => Self::BoundTransform,
            MATERIAL_TARGET_TYPE => Self::Material,
            TEXTURE_TARGET_TYPE => Self::Texture,
            code => Self::Other(code),
        }
    }
}

impl std::fmt::Display for TargetKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Transform => PLAIN_TRANSFORM_TAG,
            Self::BoundTransform => BOUND_TRANSFORM_TAG,
            Self::Material => MATERIAL_TARGET_TYPE,
            Self::Texture => TEXTURE_TARGET_TYPE,
            Self::Other(code) => code,
        }
        .fmt(f)
    }
}

/// Destination channel within an HGA control's target kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Translation, rotation, or scale scalar in source TRS order.
    Trs(usize),
    /// Gates traversal of the transform's subtree. Source: `463550` jump table, entry 13.
    RenderGate,
    /// Selects a face texture frame.
    TextureSelector,
    /// Component of a material, preserving the source word.
    Material(u32),
    /// Unqualified channel, preserving the source word (including the shop's UV channels).
    Other(u32),
}

impl Channel {
    fn from_code(kind: TargetKind, code: u32) -> Self {
        match (kind, code) {
            (TargetKind::Transform | TargetKind::BoundTransform, 0..TRANSFORM_SCALARS) => Self::Trs(code as usize),
            (TargetKind::Transform | TargetKind::BoundTransform, RENDER_GATE_COMPONENT) => Self::RenderGate,
            (TargetKind::Texture, FACE_SELECTOR_COMPONENT) => Self::TextureSelector,
            (TargetKind::Material, code) => Self::Material(code),
            (_, code) => Self::Other(code),
        }
    }

    fn code(self) -> u32 {
        match self {
            Self::Trs(index) => index as u32,
            Self::RenderGate => RENDER_GATE_COMPONENT,
            Self::TextureSelector => FACE_SELECTOR_COMPONENT,
            Self::Material(code) | Self::Other(code) => code,
        }
    }
}

impl std::fmt::Display for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.code().fmt(f)
    }
}

/// Target retained from one clip track (source HGA control).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CachedTarget<'a> {
    /// A node transform scalar: `component` of `node`'s transform is driven.
    Scalar {
        /// Pose node whose transform is driven.
        node: PoseNodeId,
        /// Index of the transform scalar within the node.
        component: usize,
    },
    /// SDK property13: independent scalar gating node/descendant traversal.
    RenderGate {
        /// Pose node whose subtree the gate shows or hides.
        node: PoseNodeId,
    },
    /// Unqualified channels are retained but deliberately have no invented behavior.
    Unsupported {
        /// Name of the source target (node, material or texture).
        target: &'a str,
        /// Kind of source target.
        target_type: TargetKind,
        /// Channel that was not applied to the pose.
        component: Channel,
    },
}

/// One source-order animation control (clip track).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachedControl<'a> {
    /// Control (track) name as the clip declares it.
    pub name: &'a str,
    /// Index into the clip's curves of the animation curve that drives this control.
    pub curve: usize,
    /// What the curve value is applied to.
    pub target: CachedTarget<'a>,
}

/// Group controls in their original source-declared order.
#[derive(Debug)]
pub struct CachedGroup<'a> {
    name: &'a str,
    control_indices: Vec<usize>,
}

impl CachedGroup<'_> {
    /// Group name as the clip declares it.
    pub fn name(&self) -> &str {
        self.name
    }

    /// Indices into the clip's controls, in source-declared order.
    pub fn control_indices(&self) -> &[usize] {
        &self.control_indices
    }
}

/// Reusable cached curves, controls, and the source-ordered group of one clip group.
#[derive(Debug)]
pub struct CachedClip<'a> {
    curves: Vec<CachedCurve<'a>>,
    controls: Vec<CachedControl<'a>>,
    groups: Vec<CachedGroup<'a>>,
}

impl<'a> CachedClip<'a> {
    /// Resolves transform TRS and traversal-gate tracks against one explicit model asset.
    pub fn new(clip: &'a ClipGroup, pose: &PoseState<'_>, target_asset: usize) -> Result<Self, SceneError> {
        Self::resolve(clip, pose, target_asset, false)
    }

    /// As [`new`](Self::new), but a track whose transform is absent from `target_asset` stays unsupported (it is
    /// skipped on apply) instead of failing: item clips also drive the OSAKA character nodes.
    pub fn new_supported(clip: &'a ClipGroup, pose: &PoseState<'_>, target_asset: usize) -> Result<Self, SceneError> {
        Self::resolve(clip, pose, target_asset, true)
    }

    fn resolve(
        clip: &'a ClipGroup,
        pose: &PoseState<'_>,
        target_asset: usize,
        skip_missing: bool,
    ) -> Result<Self, SceneError> {
        let mut curves = Vec::with_capacity(clip.tracks.len());
        let mut controls = Vec::with_capacity(clip.tracks.len());
        for (curve, track) in clip.tracks.iter().enumerate() {
            curves.push(CachedCurve::from_segments(
                &track.curve_name,
                track.segments.iter().map(|segment| (segment.duration, segment.delta, segment.base)),
            )?);
            let target_type = TargetKind::from_code(track.target_type);
            let component = Channel::from_code(target_type, track.component);
            let transform_target = matches!(component, Channel::Trs(_) | Channel::RenderGate);
            let node = transform_target.then(|| pose.find_transform(target_asset, &track.target)).flatten();
            let target = if transform_target && (!skip_missing || node.is_some()) {
                let node = node.ok_or_else(|| {
                    contract(format!(
                        "clip {} track {}: {} transform {} is missing from asset {}",
                        clip.name,
                        track.curve_name,
                        track.target_type,
                        track.target,
                        pose.asset_name(target_asset)
                    ))
                })?;
                let Some(actual_tag) = pose.imported_record_tag(node) else {
                    return Err(contract(format!(
                        "clip {} track {}: target {} did not resolve to an imported transform",
                        clip.name, track.curve_name, track.target
                    )));
                };
                if actual_tag != track.target_type {
                    return Err(contract(format!(
                        "clip {} track {}: target {} declares tag {}, source transform has tag {}",
                        clip.name, track.curve_name, track.target, track.target_type, actual_tag
                    )));
                }
                match component {
                    Channel::Trs(component) => CachedTarget::Scalar { node, component },
                    _ => CachedTarget::RenderGate { node },
                }
            } else {
                CachedTarget::Unsupported { target: &track.target, target_type, component }
            };
            controls.push(CachedControl { name: &track.curve_name, curve, target });
        }
        Ok(Self {
            curves,
            controls,
            groups: vec![CachedGroup { name: &clip.name, control_indices: (0..clip.tracks.len()).collect() }],
        })
    }

    /// The clip's animation curves.
    pub fn curves(&self) -> &[CachedCurve<'a>] {
        &self.curves
    }

    /// The clip's controls (tracks) in source order.
    pub fn controls(&self) -> &[CachedControl<'a>] {
        &self.controls
    }

    /// Samples unsupported texture-target controls of one group at `query`, as
    /// `(texture name, component, value)` in source order, into `samples` (emptied first). These are not applied to the pose.
    pub(crate) fn texture_channels_into(
        &self,
        group_name: &str,
        query: f32,
        samples: &mut Vec<(&'a str, u32, f32)>,
    ) -> Result<(), SceneError> {
        let group = self
            .groups
            .iter()
            .find(|group| group.name == group_name)
            .ok_or_else(|| contract(format!("HGA group {group_name} is missing")))?;
        samples.clear();
        for &index in &group.control_indices {
            let control = self.controls[index];
            if let CachedTarget::Unsupported { target, target_type: TargetKind::Texture, component } = control.target {
                samples.push((target, component.code(), self.curves[control.curve].sample(query)));
            }
        }
        Ok(())
    }

    /// Samples the material-transparency controls (`target_type` 1, component 20) of one group at `query`,
    /// as `(material name, transparency)` in source order. A material's colour alpha is `1 - transparency`
    /// (c78 alpha). These are not applied to the pose.
    pub fn material_transparency(&self, group_name: &str, query: f32) -> Result<Vec<(&'a str, f32)>, SceneError> {
        let mut samples = Vec::new();
        self.material_transparency_into(group_name, query, &mut samples)?;
        Ok(samples)
    }

    pub(crate) fn material_transparency_into(
        &self,
        group_name: &str,
        query: f32,
        samples: &mut Vec<(&'a str, f32)>,
    ) -> Result<(), SceneError> {
        let group = self
            .groups
            .iter()
            .find(|group| group.name == group_name)
            .ok_or_else(|| contract(format!("HGA group {group_name} is missing")))?;
        samples.clear();
        for &index in &group.control_indices {
            let control = self.controls[index];
            if let CachedTarget::Unsupported {
                target,
                target_type: TargetKind::Material,
                component: Channel::Material(MATERIAL_TRANSPARENCY_COMPONENT),
            } = control.target
            {
                samples.push((target, self.curves[control.curve].sample(query)));
            }
        }
        Ok(())
    }

    /// The clip's groups; each lists its controls by index.
    pub fn groups(&self) -> &[CachedGroup<'a>] {
        &self.groups
    }

    /// Samples and applies one source group in its declared control order.
    pub fn apply_group(&self, pose: &mut PoseState<'_>, group_name: &str, query: f32) -> Result<(), SceneError> {
        self.apply(pose, group_name, query, false)
    }

    /// [`apply_group`](Self::apply_group) that leaves controls on unsupported targets unchanged.
    /// Used for the sale board, whose texture-frame channels (component 17 on `shopping_*`) have
    /// no decoded cadence; those planes keep their bound frame.
    pub fn apply_supported_group(
        &self,
        pose: &mut PoseState<'_>,
        group_name: &str,
        query: f32,
    ) -> Result<(), SceneError> {
        self.apply(pose, group_name, query, true)
    }

    fn apply(
        &self,
        pose: &mut PoseState<'_>,
        group_name: &str,
        query: f32,
        skip_unsupported: bool,
    ) -> Result<(), SceneError> {
        let group = self
            .groups
            .iter()
            .find(|group| group.name == group_name)
            .ok_or_else(|| contract(format!("HGA group {group_name} is missing")))?;
        if !skip_unsupported {
            for &index in &group.control_indices {
                if let CachedTarget::Unsupported { target, target_type, component } = self.controls[index].target {
                    return Err(contract(format!(
                        "HGA group {} control {}: unsupported target {} type {} component {}",
                        group.name, self.controls[index].name, target, target_type, component
                    )));
                }
            }
        }
        for &index in &group.control_indices {
            let control = self.controls[index];
            match control.target {
                CachedTarget::Scalar { node, component } => {
                    let value = self.curves[control.curve].sample(query);
                    pose.set_component(node, component, value)?
                }
                CachedTarget::RenderGate { node } => {
                    let value = self.curves[control.curve].sample(query);
                    pose.set_render_gate(node, value)?
                }
                CachedTarget::Unsupported { .. } if skip_unsupported => {}
                CachedTarget::Unsupported { target, target_type, component } => {
                    return Err(contract(format!(
                        "HGA group {} control {}: unsupported target {target} type {target_type} component {component}",
                        group.name, control.name
                    )));
                }
            }
        }
        Ok(())
    }
}
