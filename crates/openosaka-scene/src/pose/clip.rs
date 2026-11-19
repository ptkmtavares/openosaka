use super::{
    BOUND_TRANSFORM_TAG, CachedCurve, ClipGroup, NodeKind, PLAIN_TRANSFORM_TAG, PoseNodeId, PoseState, SceneError,
    contract,
};

/// Number of translation, rotation and scale scalars of a transform; clip components below it drive them.
const TRANSFORM_SCALARS: u32 = 9;
/// Clip component that drives a transform's render gate instead of one of its scalars (SDK property 13).
const RENDER_GATE_COMPONENT: u32 = 13;
/// Clip target type of a material's controls.
const MATERIAL_TARGET_TYPE: u32 = 1;
/// Material component that carries its transparency.
const MATERIAL_TRANSPARENCY_COMPONENT: u32 = 20;
/// Clip target type of a texture's controls.
pub(crate) const TEXTURE_TARGET_TYPE: u32 = 3;
/// Texture component (SDK type 14) that selects the frame of the `osaka_face` texture.
pub(crate) const FACE_SELECTOR_COMPONENT: u32 = 14;
/// First texture component that is a UV channel (`tu`, `tv`, `rw`, `su`, `sv` in order).
pub(crate) const TEXTURE_CHANNEL_FIRST_COMPONENT: u32 = 15;
/// Number of UV channel components of a texture.
pub(crate) const TEXTURE_CHANNEL_COMPONENTS: u32 = 5;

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
        /// Source target type code (`1` material, `3` texture channel).
        target_type: u32,
        /// Source component code within the target type.
        component: u32,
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
            let target = if matches!(track.target_type, PLAIN_TRANSFORM_TAG | BOUND_TRANSFORM_TAG)
                && (track.component < TRANSFORM_SCALARS || track.component == RENDER_GATE_COMPONENT)
                && !(skip_missing && pose.find_transform(target_asset, &track.target).is_none())
            {
                let node = pose.find_transform(target_asset, &track.target).ok_or_else(|| {
                    contract(format!(
                        "clip {} track {}: {} transform {} is missing from asset {}",
                        clip.name,
                        track.curve_name,
                        track.target_type,
                        track.target,
                        pose.asset_name(target_asset)
                    ))
                })?;
                let actual_tag = match pose.nodes[node.0].kind {
                    NodeKind::Imported { record_tag } => record_tag,
                    _ => {
                        return Err(contract(format!(
                            "clip {} track {}: target {} did not resolve to an imported transform",
                            clip.name, track.curve_name, track.target
                        )));
                    }
                };
                if actual_tag != track.target_type {
                    return Err(contract(format!(
                        "clip {} track {}: target {} declares tag {}, source transform has tag {}",
                        clip.name, track.curve_name, track.target, track.target_type, actual_tag
                    )));
                }
                if track.component == RENDER_GATE_COMPONENT {
                    // CONFIRMED 463550 jump-table[13] -> 46362a: SDK+118 slot.
                    CachedTarget::RenderGate { node }
                } else {
                    CachedTarget::Scalar { node, component: track.component as usize }
                }
            } else {
                CachedTarget::Unsupported {
                    target: &track.target,
                    target_type: track.target_type,
                    component: track.component,
                }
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

    /// Samples the texture-channel controls (`target_type` 3, components 15..19) of one group at
    /// `query`, as `(texture name, component, value)` in source order, into `samples` (emptied first). These are not
    /// applied to the pose.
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
            if let CachedTarget::Unsupported { target, target_type: TEXTURE_TARGET_TYPE, component } = control.target {
                samples.push((target, component, self.curves[control.curve].sample(query)?));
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
                target_type: MATERIAL_TARGET_TYPE,
                component: MATERIAL_TRANSPARENCY_COMPONENT,
            } = control.target
            {
                samples.push((target, self.curves[control.curve].sample(query)?));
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
                    let value = self.curves[control.curve].sample(query)?;
                    pose.set_component(node, component, value)?
                }
                CachedTarget::RenderGate { node } => {
                    let value = self.curves[control.curve].sample(query)?;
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
