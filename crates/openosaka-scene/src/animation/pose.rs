#![expect(
    clippy::explicit_auto_deref,
    clippy::collapsible_if,
    reason = "bit-exact source arithmetic: keep the original form"
)]
use std::cell::Cell;
use std::collections::HashMap;

use crate::scene::SceneAssets;
use crate::{SceneError, error::contract};
use openosaka_content::{ModelAsset, NodeReference};
use openosaka_core::math;

/// Source record tag of a plain transform; clip tracks that target a transform declare it as their target type.
pub(super) const PLAIN_TRANSFORM_TAG: u32 = 4;
/// Source record tag of a transform that carries a skin bind tail (`bind_tail`).
pub(super) const BOUND_TRANSFORM_TAG: u32 = 11;

/// Stable index into a pose state's imported and explicitly synthesized nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoseNodeId(usize);

impl PoseNodeId {
    /// Position of the node in the pose state's node list.
    pub const fn index(self) -> usize {
        self.0
    }

    #[cfg(test)]
    pub(crate) const fn for_test(index: usize) -> Self {
        Self(index)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NodeKind {
    Imported { record_tag: u32 },
    MeshGroup,
    IdentityRoot,
    ActorRoot,
}

fn shadow_slot(name: &str) -> Option<usize> {
    match name {
        "koshi" => Some(0),
        "maruKage" => Some(1),
        _ => None,
    }
}

struct PoseNode<'a> {
    asset: usize,
    asset_name: &'a str,
    name: &'a str,
    kind: NodeKind,
    scalars: [f32; 9],
    render_gate: f32,
    texture_selector: Option<f32>,
    bind: Option<math::Mat4>,
    source_parent: Option<usize>,
    actor_parent: Option<usize>,
    local_override: Option<math::Mat4>,
    /// The matrix of `scalars` as of the last time [`PoseState::local_matrix`] needed it, with the bits it was made from: a node
    /// whose words did not move since converts nothing (the matrix is a pure function of them). The cell makes `PoseState`
    /// `Send` but not `Sync`.
    local_cache: Cell<Option<([u32; 9], math::Mat4)>>,
}

/// Reusable source-generated transform state for one selected actor scene.
pub struct PoseState<'a> {
    nodes: Vec<PoseNode<'a>>,
    asset_names: Vec<&'a str>,
    transform_nodes: Vec<Vec<usize>>,
    scene_node_ids: Vec<Vec<usize>>,
    /// Parallel to `nodes`: `(epoch, global)` actor-chain cache.
    global_cache: Vec<Option<(u64, math::Mat4)>>,
    /// Per asset: first `koshi` / `maruKage` node, resolved once for `update_marukage_shadow`.
    shadow_nodes: Vec<[Option<PoseNodeId>; 2]>,
    node_indices: Vec<HashMap<&'a str, PoseNodeId>>,
    transform_indices: Vec<HashMap<&'a str, PoseNodeId>>,
}

impl<'a> PoseState<'a> {
    /// Builds all imported HGM transforms and the source scene graph.
    ///
    /// `actor_root_scalars` are the explicit external `osaka_mdl_root` TRS input;
    /// `osaka_instance_scale` replaces the scale components of imported `osakaRoot`.
    pub fn from_scene_assets(
        assets: &'a SceneAssets,
        actor_root_scalars: [f32; 9],
        osaka_instance_scale: [f32; 3],
    ) -> Result<Self, SceneError> {
        // Without an actor the name matches no model, which `validate_models` refuses.
        let actor = assets.actor_asset.map_or("", |index| assets.assets[index].name.as_str());
        Self::from_models(
            assets.assets.iter().enumerate().map(|(index, asset)| (index, asset.name.as_str(), &asset.model)),
            actor,
            actor_root_scalars,
            osaka_instance_scale,
        )
    }

    fn from_models(
        models: impl IntoIterator<Item = (usize, &'a str, &'a ModelAsset)>,
        actor: &'a str,
        actor_root_scalars: [f32; 9],
        osaka_instance_scale: [f32; 3],
    ) -> Result<Self, SceneError> {
        let models: Vec<_> = models.into_iter().collect();
        let actor_asset = Self::validate_models(&models, actor)?;
        let mut pose = Self::empty_for_models(&models);
        let mut scene_nodes = pose.push_imported_transforms(&models);
        let external_root = pose.push_actor_roots(actor_asset, actor, actor_root_scalars)?;
        pose.link_scene_nodes(&models, &mut scene_nodes)?;
        pose.attach_actor(actor_asset, models[actor_asset].2, external_root, osaka_instance_scale)?;
        pose.scene_node_ids = scene_nodes;
        pose.index_nodes();
        Ok(pose)
    }

    fn validate_models(models: &[(usize, &'a str, &'a ModelAsset)], actor: &str) -> Result<usize, SceneError> {
        if models.is_empty() {
            return Err(contract("pose state requires at least one source model".into()));
        }
        for (expected, (asset, name, _)) in models.iter().enumerate() {
            if *asset != expected {
                return Err(contract(format!(
                    "pose models must retain SceneAssets order: expected asset {expected}, found {asset} ({name})"
                )));
            }
        }
        let mut actor_assets = models.iter().filter(|(_, name, _)| *name == actor);
        let actor_asset = actor_assets
            .next()
            .map(|(index, _, _)| *index)
            .ok_or_else(|| contract("OSAKA asset is required for explicit actor pose inputs".into()))?;
        if actor_assets.next().is_some() {
            return Err(contract("duplicate OSAKA asset in pose source".into()));
        }
        Ok(actor_asset)
    }

    fn empty_for_models(models: &[(usize, &'a str, &'a ModelAsset)]) -> Self {
        let transform_count: usize = models.iter().map(|(_, _, model)| model.transforms.len()).sum();
        let scene_count: usize = models.iter().map(|(_, _, model)| model.nodes.len()).sum();
        Self {
            nodes: Vec::with_capacity(transform_count + scene_count + 3),
            asset_names: Vec::with_capacity(models.len()),
            transform_nodes: Vec::with_capacity(models.len()),
            scene_node_ids: Vec::new(),
            global_cache: Vec::new(),
            shadow_nodes: Vec::new(),
            node_indices: Vec::new(),
            transform_indices: Vec::new(),
        }
    }

    fn push_imported_transforms(&mut self, models: &[(usize, &'a str, &'a ModelAsset)]) -> Vec<Vec<usize>> {
        let mut scene_nodes = Vec::with_capacity(models.len());

        for (asset, asset_name, model) in models {
            self.asset_names.push(*asset_name);
            let mut ids = Vec::with_capacity(model.transforms.len());
            for source in &model.transforms {
                let record_tag = if source.bind_tail.is_some() { BOUND_TRANSFORM_TAG } else { PLAIN_TRANSFORM_TAG };
                let id = self.nodes.len();
                self.nodes.push(PoseNode {
                    asset: *asset,
                    asset_name: *asset_name,
                    name: source.name.as_str(),
                    kind: NodeKind::Imported { record_tag },
                    scalars: source.scalars,
                    // CONFIRMED 46188a..4618a1: signed HGM attribute -> SDK+124.
                    render_gate: source.attribute as i32 as f32,
                    texture_selector: None,
                    bind: source.bind_tail.map(|tail| math::bind_matrix(&tail)),
                    source_parent: None,
                    actor_parent: None,
                    local_override: None,
                    local_cache: Cell::new(None),
                });
                ids.push(id);
            }
            self.transform_nodes.push(ids);
            scene_nodes.push(Vec::with_capacity(model.nodes.len()));
        }
        scene_nodes
    }

    /// Adds the three actor roots before connecting the imported attachment. Source: SDK getters 471–475.
    fn push_actor_roots(
        &mut self,
        actor_asset: usize,
        actor: &'a str,
        actor_root_scalars: [f32; 9],
    ) -> Result<usize, SceneError> {
        for name in ["rootTrans", "renderRootMain", "osaka_mdl_root"] {
            if self.transform_nodes[actor_asset].iter().any(|id| self.nodes[*id].name == name) {
                return Err(contract(format!(
                    "OSAKA source transform {name} conflicts with an explicitly synthesized actor root"
                )));
            }
        }
        let identity_scalars = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let external_root = self.nodes.len();
        self.nodes.push(PoseNode {
            asset: actor_asset,
            asset_name: actor,
            name: "osaka_mdl_root",
            kind: NodeKind::ActorRoot,
            scalars: actor_root_scalars,
            render_gate: 1.0,
            texture_selector: None,
            bind: None,
            source_parent: None,
            actor_parent: None,
            local_override: None,
            local_cache: Cell::new(None),
        });
        let root_trans = self.nodes.len();
        for name in ["rootTrans", "renderRootMain"] {
            self.nodes.push(PoseNode {
                asset: actor_asset,
                asset_name: actor,
                name,
                kind: NodeKind::IdentityRoot,
                scalars: identity_scalars,
                render_gate: 1.0,
                texture_selector: None,
                bind: None,
                source_parent: None,
                actor_parent: None,
                local_override: None,
                local_cache: Cell::new(None),
            });
        }
        // CONFIRMED selected SDK ownership: rootTrans -> renderRootMain ->
        // osaka_mdl_root -> imported osaka2002 (v32/v33 getters471..475).
        self.nodes[root_trans + 1].actor_parent = Some(root_trans);
        self.nodes[external_root].actor_parent = Some(root_trans + 1);
        Ok(external_root)
    }

    fn link_scene_nodes(
        &mut self,
        models: &[(usize, &'a str, &'a ModelAsset)],
        scene_nodes: &mut [Vec<usize>],
    ) -> Result<(), SceneError> {
        let identity_scalars = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let mut seen_nodes = vec![false; self.nodes.len()];

        for (asset, _, model) in models {
            let scene_ids = &mut scene_nodes[*asset];
            for source in &model.nodes {
                let id = match source.reference {
                    NodeReference::Transform(transform) => {
                        *self.transform_nodes[*asset].get(transform).ok_or_else(|| {
                            contract(format!(
                                "{}/{}: scene transform index {transform} is absent",
                                self.asset_names[*asset], source.name
                            ))
                        })?
                    }
                    NodeReference::Mesh(_) => {
                        let id = self.nodes.len();
                        self.nodes.push(PoseNode {
                            asset: *asset,
                            asset_name: self.asset_names[*asset],
                            name: source.name.as_str(),
                            kind: NodeKind::MeshGroup,
                            scalars: identity_scalars,
                            render_gate: 1.0,
                            texture_selector: None,
                            bind: None,
                            source_parent: None,
                            actor_parent: None,
                            local_override: None,
                            local_cache: Cell::new(None),
                        });
                        seen_nodes.push(false);
                        id
                    }
                };
                if seen_nodes[id] {
                    return Err(contract(format!(
                        "{}/{}: source transform is referenced by multiple scene nodes",
                        self.asset_names[*asset], source.name
                    )));
                }
                seen_nodes[id] = true;
                scene_ids.push(id);
            }
            for (source_index, source) in model.nodes.iter().enumerate() {
                let id = scene_ids[source_index];
                let parent = source.parent.map(|parent| scene_ids[parent]);
                self.nodes[id].source_parent = parent;
                self.nodes[id].actor_parent = parent;
            }
        }
        Ok(())
    }

    fn attach_actor(
        &mut self,
        actor_asset: usize,
        osaka_model: &ModelAsset,
        external_root: usize,
        osaka_instance_scale: [f32; 3],
    ) -> Result<(), SceneError> {
        let osaka_root_transform = osaka_model
            .transforms
            .iter()
            .position(|transform| transform.name == "osakaRoot")
            .ok_or_else(|| contract("OSAKA/osakaRoot: required instance-scale transform is missing".into()))?;
        let osaka_root = self.node_for_transform(actor_asset, osaka_root_transform)?;
        self.nodes[osaka_root.0].scalars[6..9].copy_from_slice(&osaka_instance_scale);
        let attachment_transform = osaka_model
            .transforms
            .iter()
            .position(|transform| transform.name == "osaka2002")
            .ok_or_else(|| contract("OSAKA/osaka2002: required actor attachment transform is missing".into()))?;
        let attachment = self.node_for_transform(actor_asset, attachment_transform)?;
        self.nodes[attachment.0].actor_parent = Some(external_root);
        Ok(())
    }

    fn index_nodes(&mut self) {
        self.global_cache = vec![None; self.nodes.len()];
        self.shadow_nodes = vec![[None; 2]; self.asset_names.len()];
        self.node_indices = (0..self.asset_names.len()).map(|_| HashMap::new()).collect();
        for (index, node) in self.nodes.iter().enumerate() {
            let id = PoseNodeId(index);
            if let Some(slot) = shadow_slot(node.name) {
                self.shadow_nodes[node.asset][slot].get_or_insert(id);
            }
            self.node_indices[node.asset].entry(node.name).or_insert(id);
        }
        self.transform_indices = self
            .transform_nodes
            .iter()
            .map(|transforms| {
                let mut map = HashMap::new();
                for &id in transforms {
                    map.entry(self.nodes[id].name).or_insert(PoseNodeId(id));
                }
                map
            })
            .collect();
    }

    /// Looks up an imported or synthesized scene node by name.
    pub fn find_node(&self, asset: usize, name: &str) -> Option<PoseNodeId> {
        self.node_indices.get(asset)?.get(name).copied()
    }

    /// Resolves an imported transform index from a specific source asset.
    pub fn node_for_transform(&self, asset: usize, transform: usize) -> Result<PoseNodeId, SceneError> {
        let ids = self.transform_nodes.get(asset).ok_or(SceneError::OutOfRange { what: "pose asset", index: asset })?;
        ids.get(transform).copied().map(PoseNodeId).ok_or_else(|| {
            contract(format!(
                "{}/transform[{transform}]: source transform index is out of range",
                self.asset_names[asset]
            ))
        })
    }

    /// Resolves the parsed source scene-node index, including mesh groups.
    pub fn node_for_scene_node(&self, asset: usize, scene_node: usize) -> Result<PoseNodeId, SceneError> {
        self.scene_node_ids
            .get(asset)
            .and_then(|ids| ids.get(scene_node))
            .copied()
            .map(PoseNodeId)
            .ok_or_else(|| contract(format!("asset[{asset}]/scene[{scene_node}]: source node is absent")))
    }

    /// Creates a declared instance/light root from scalar inputs, never an observed matrix.
    pub fn add_instance_root(
        &mut self,
        asset: usize,
        name: &'a str,
        scalars: [f32; 9],
        parent: PoseNodeId,
    ) -> Result<PoseNodeId, SceneError> {
        let asset_name = *self
            .asset_names
            .get(asset)
            .ok_or_else(|| contract(format!("instance {name}: asset index {asset} is absent")))?;
        self.node(parent)?;
        if name.is_empty() || self.find_node(asset, name).is_some() || scalars.iter().any(|x| !x.is_finite()) {
            return Err(contract(format!("{asset_name}/{name}: invalid or duplicate source instance scalars/name")));
        }
        let id = PoseNodeId(self.nodes.len());
        self.nodes.push(PoseNode {
            asset,
            asset_name,
            name,
            kind: NodeKind::ActorRoot,
            scalars,
            bind: None,
            render_gate: 1.0,
            texture_selector: None,
            source_parent: None,
            actor_parent: Some(parent.0),
            local_override: None,
            local_cache: Cell::new(None),
        });
        self.global_cache.push(None);
        // `find_node` above proved the name is unused for this asset, so this is its first match.
        if let Some(slot) = shadow_slot(name) {
            self.shadow_nodes[asset][slot] = Some(id);
        }
        if let Some(map) = self.node_indices.get_mut(asset) {
            map.entry(name).or_insert(id);
        }
        Ok(id)
    }

    /// Attaches an imported model root without changing its HGM-owned parentage.
    pub fn attach_model_root(&mut self, asset: usize, scene_root: usize, parent: PoseNodeId) -> Result<(), SceneError> {
        let root = self.node_for_scene_node(asset, scene_root)?;
        if self.node(root)?.source_parent.is_some() {
            return Err(contract(format!("asset[{asset}]/scene[{scene_root}]: expected a source model root")));
        }
        let mut cursor = Some(parent);
        while let Some(id) = cursor {
            if id == root {
                return Err(contract(format!("asset[{asset}]/scene[{scene_root}]: cyclic instance attachment")));
            }
            cursor = self.node(id)?.actor_parent.map(PoseNodeId);
        }
        self.nodes[root.0].actor_parent = Some(parent.0);
        Ok(())
    }

    /// Live `AddChild` (`00462fe0`): moves `child`'s actor-attached parent. HGM-owned `source_parent` is unchanged,
    /// so [`Self::fresh_fk`] stays HGM-relative. Cached globals of the current epoch are dropped: they were
    /// produced under the old parent.
    pub fn reparent(&mut self, child: PoseNodeId, parent: PoseNodeId) -> Result<(), SceneError> {
        let mut cursor = Some(parent);
        while let Some(id) = cursor {
            if id == child {
                return Err(contract(format!(
                    "{}: cyclic reparent under {}",
                    self.node(child)?.name,
                    self.node(parent)?.name
                )));
            }
            cursor = self.node(id)?.actor_parent.map(PoseNodeId);
        }
        self.node_mut(child)?.actor_parent = Some(parent.0);
        self.global_cache.fill(None);
        Ok(())
    }

    /// True when `ancestor` is `id` or one of its actor-attached ancestors.
    pub(crate) fn is_within(&self, id: PoseNodeId, ancestor: PoseNodeId) -> bool {
        let mut cursor = Some(id.0);
        while let Some(index) = cursor {
            if index == ancestor.0 {
                return true;
            }
            cursor = self.nodes[index].actor_parent;
        }
        false
    }

    /// Returns source TRS scalars for an imported or explicitly supplied root node.
    pub fn local_scalars(&self, id: PoseNodeId) -> Result<[f32; 9], SceneError> {
        Ok(self.node(id)?.scalars)
    }
    /// Current SDK type-14 component value for a transform, if one was supplied.
    pub fn texture_selector(&self, id: PoseNodeId) -> Result<Option<f32>, SceneError> {
        Ok(self.node(id)?.texture_selector)
    }

    /// Replaces the SDK type-14 component value without changing TRS or traversal state.
    pub fn set_texture_selector(&mut self, id: PoseNodeId, value: Option<f32>) -> Result<(), SceneError> {
        self.node_mut(id)?.texture_selector = value;
        Ok(())
    }

    /// Tests the SDK traversal gate on this node and its attached ancestors.
    pub(crate) fn render_enabled(&self, id: PoseNodeId) -> Result<bool, SceneError> {
        let mut cursor = Some(id);
        while let Some(id) = cursor {
            let node = self.node(id)?;
            // CONFIRMED 462f84..462f95: equality to zero ends child traversal.
            if node.render_gate == 0.0 || node.render_gate.is_nan() {
                return Ok(false);
            }
            cursor = node.actor_parent.map(PoseNodeId);
        }
        Ok(true)
    }
    pub(crate) fn render_gate(&self, id: PoseNodeId) -> Result<f32, SceneError> {
        Ok(self.node(id)?.render_gate)
    }

    /// Writes SDK property13 without changing any of the nine TRS components.
    pub(crate) fn set_render_gate(&mut self, id: PoseNodeId, value: f32) -> Result<(), SceneError> {
        self.node_mut(id)?.render_gate = value;
        Ok(())
    }

    /// Returns the source name retained by an imported or synthesized graph node.
    pub fn node_name(&self, id: PoseNodeId) -> Result<&str, SceneError> {
        Ok(self.node(id)?.name)
    }

    /// The parent in the hierarchy the actor's matrices follow: the external actor attachment included.
    pub(crate) fn actor_parent(&self, id: PoseNodeId) -> Result<Option<PoseNodeId>, SceneError> {
        Ok(self.node(id)?.actor_parent.map(PoseNodeId))
    }

    /// Returns the HGM-owned parent, excluding the external actor attachment.
    pub fn source_parent(&self, id: PoseNodeId) -> Result<Option<PoseNodeId>, SceneError> {
        Ok(self.node(id)?.source_parent.map(PoseNodeId))
    }

    /// Replaces all nine TRS scalars without invalidating a consumed same-epoch global.
    pub fn set_scalars(&mut self, id: PoseNodeId, scalars: [f32; 9]) -> Result<(), SceneError> {
        let node = self.node_mut(id)?;
        if matches!(node.kind, NodeKind::IdentityRoot | NodeKind::MeshGroup) {
            return Err(contract(format!(
                "{}/{}: explicit identity node does not accept scalar writes",
                node.asset_name, node.name
            )));
        }
        node.scalars = scalars;
        node.local_override = None;
        Ok(())
    }

    /// Sets one source TRS scalar component, indexed 0 through 8.
    pub fn set_component(&mut self, id: PoseNodeId, component: usize, value: f32) -> Result<(), SceneError> {
        let node = self.node_mut(id)?;
        if component >= node.scalars.len() {
            return Err(contract(format!(
                "{}/{}: TRS component {component} is outside 0..9",
                node.asset_name, node.name
            )));
        }
        if matches!(node.kind, NodeKind::IdentityRoot | NodeKind::MeshGroup) {
            return Err(contract(format!(
                "{}/{}: explicit identity node does not accept scalar writes",
                node.asset_name, node.name
            )));
        }
        node.scalars[component] = value;
        node.local_override = None;
        Ok(())
    }

    /// Installs an explicit local matrix override, preserving any consumed G for its epoch.
    pub fn set_local_override(&mut self, id: PoseNodeId, matrix: math::Mat4) -> Result<(), SceneError> {
        let node = self.node_mut(id)?;
        if matches!(node.kind, NodeKind::IdentityRoot | NodeKind::MeshGroup) {
            return Err(contract(format!(
                "{}/{}: explicit identity node does not accept local overrides",
                node.asset_name, node.name
            )));
        }
        node.local_override = Some(matrix);
        Ok(())
    }

    /// Whether `id` currently has a local matrix override (unknown ids have none).
    pub fn has_local_override(&self, id: PoseNodeId) -> bool {
        self.node(id).is_ok_and(|node| node.local_override.is_some())
    }

    /// Removes a local matrix override without changing the global epoch cache.
    pub fn clear_local_override(&mut self, id: PoseNodeId) -> Result<(), SceneError> {
        self.node_mut(id)?.local_override = None;
        Ok(())
    }

    /// Computes HGM-relative forward kinematics independently of the epoch cache.
    pub fn fresh_fk(&self, id: PoseNodeId) -> Result<math::Mat4, SceneError> {
        self.fresh_inner(id.0, false)
    }

    /// Computes actor-attached forward kinematics independently of the epoch cache.
    pub fn fresh_actor_fk(&self, id: PoseNodeId) -> Result<math::Mat4, SceneError> {
        self.fresh_inner(id.0, true)
    }

    /// [`fresh_actor_fk`](Self::fresh_actor_fk) reusing parent products already in `memo` (node, matrix; chains are
    /// short, so lookup is linear); valid only while no local, override or parent changes between calls sharing it.
    pub fn fresh_actor_fk_memo(
        &self,
        id: PoseNodeId,
        memo: &mut Vec<(usize, math::Mat4)>,
    ) -> Result<math::Mat4, SceneError> {
        self.fresh_memo_inner(id.0, memo)
    }

    /// Returns source global G using the explicit consumer epoch cache contract.
    ///
    /// A same-epoch hit returns the already consumed matrix. Fresh parent products are
    /// stamped; a root's local copy is returned without recording a false epoch hit.
    pub fn global_at(&mut self, id: PoseNodeId, epoch: u64) -> Result<math::Mat4, SceneError> {
        self.global_inner(id.0, epoch)
    }

    /// `global_at` that never stamps the epoch cache: a consumed same-epoch G is returned as consumers will see it,
    /// anything else is computed from the current locals and left uncached (contact queries must not freeze G).
    pub(crate) fn global_peek(&self, id: PoseNodeId, epoch: u64) -> Result<math::Mat4, SceneError> {
        if let Some((stamp, matrix)) = self.global_cache.get(id.0).copied().flatten() {
            if stamp == epoch {
                return Ok(matrix);
            }
        }
        let node = self.node(id)?;
        let local = self.local_matrix(id.0)?;
        match node.actor_parent {
            Some(parent) => Ok(math::multiply(&local, &self.global_peek(PoseNodeId(parent), epoch)?)),
            None => Ok(local),
        }
    }

    /// Returns the source-derived bind matrix for a tag-11 transform.
    pub fn bind(&self, id: PoseNodeId) -> Result<&math::Mat4, SceneError> {
        let node = self.node(id)?;
        node.bind.as_ref().ok_or_else(|| {
            contract(format!("{}/{}: HGM transform has no tag-11 bind matrix", node.asset_name, node.name))
        })
    }

    /// Generates a dynamic (type-6/7) palette entry as source bind times actor global (`B*G`).
    pub fn dynamic_palette(&mut self, id: PoseNodeId, epoch: u64) -> Result<math::Mat4, SceneError> {
        let bind = *self.bind(id)?;
        let global = self.global_at(id, epoch)?;
        Ok(math::multiply(&bind, &global))
    }

    /// Generates one ordered material palette as source `B*(G*V)` entries.
    pub fn material_palette(
        &mut self,
        assets: &SceneAssets,
        asset: usize,
        material: usize,
        view: &math::Mat4,
        epoch: u64,
        output: &mut [math::Mat4],
    ) -> Result<(), SceneError> {
        let source_asset =
            assets.assets.get(asset).ok_or(SceneError::OutOfRange { what: "palette asset", index: asset })?;
        let bindings = source_asset.material_bones.get(material).ok_or_else(|| {
            contract(format!("{}/{material}: material bone binding table is absent", source_asset.name))
        })?;
        if output.len() != bindings.len() {
            return Err(contract(format!(
                "{}/material[{material}]: palette output has {} entries, expected {}",
                source_asset.name,
                output.len(),
                bindings.len()
            )));
        }
        for (index, binding) in bindings.iter().enumerate() {
            let (bone_asset, transform) = (binding.asset, binding.transform);
            let node = self.node_for_transform(bone_asset, transform).map_err(|error| {
                SceneError::within(format!("{}/material[{material}]/bone[{index}]", source_asset.name), error)
            })?;
            let bind = *self.bind(node)?;
            let global = self.global_at(node, epoch)?;
            let global_view = math::multiply(&global, view);
            output[index] = math::multiply(&bind, &global_view);
        }
        Ok(())
    }

    /// Updates the OSAKA helper shadow from source-relative `koshi` FK.
    pub fn update_marukage_shadow(&mut self, asset: usize) -> Result<(), SceneError> {
        let [koshi, shadow] = self.shadow_nodes.get(asset).copied().unwrap_or_default();
        let koshi = koshi
            .ok_or_else(|| contract(format!("{}/koshi: source shadow parent is missing", self.asset_name(asset))))?;
        let shadow = shadow
            .ok_or_else(|| contract(format!("{}/maruKage: source shadow helper is missing", self.asset_name(asset))))?;
        let source_global = self.fresh_fk(koshi)?;
        let mut position = math::transform_position([0.0, 0.0, 0.0], &source_global);
        position[1] = 1.0;
        self.set_scalars(shadow, [position[0], position[1], position[2], 0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
    }

    fn fresh_inner(&self, index: usize, actor: bool) -> Result<math::Mat4, SceneError> {
        let node = self.record(index)?;
        let parent = if actor { node.actor_parent } else { node.source_parent };
        let local = self.local_matrix(index)?;
        if let Some(parent) = parent {
            let parent = self.fresh_inner(parent, actor)?;
            Ok(math::multiply(&local, &parent))
        } else {
            Ok(local)
        }
    }

    fn fresh_memo_inner(&self, index: usize, memo: &mut Vec<(usize, math::Mat4)>) -> Result<math::Mat4, SceneError> {
        if let Some(&(_, matrix)) = memo.iter().find(|(node, _)| *node == index) {
            return Ok(matrix);
        }
        let node = self.record(index)?;
        let local = self.local_matrix(index)?;
        let matrix = match node.actor_parent {
            Some(parent) => math::multiply(&local, &self.fresh_memo_inner(parent, memo)?),
            None => local,
        };
        memo.push((index, matrix));
        Ok(matrix)
    }

    fn global_inner(&mut self, index: usize, epoch: u64) -> Result<math::Mat4, SceneError> {
        let node = self.record(index)?;
        if let Some((stamp, matrix)) = self.global_cache[index] {
            if stamp == epoch {
                return Ok(matrix);
            }
        }
        let parent = node.actor_parent;
        let local = self.local_matrix(index)?;
        if let Some(parent) = parent {
            let parent = self.global_inner(parent, epoch)?;
            let global = math::multiply(&local, &parent);
            self.global_cache[index] = Some((epoch, global));
            Ok(global)
        } else {
            Ok(local)
        }
    }

    fn local_matrix(&self, index: usize) -> Result<math::Mat4, SceneError> {
        let node = self.record(index)?;
        if let Some(matrix) = node.local_override {
            return Ok(matrix);
        }
        match node.kind {
            NodeKind::MeshGroup => Ok(math::IDENTITY),
            NodeKind::IdentityRoot | NodeKind::Imported { .. } | NodeKind::ActorRoot => {
                let bits = node.scalars.map(f32::to_bits);
                if let Some((cached, matrix)) = node.local_cache.get()
                    && cached == bits
                {
                    return Ok(matrix);
                }
                let matrix = math::local_matrix(&node.scalars);
                node.local_cache.set(Some((bits, matrix)));
                Ok(matrix)
            }
        }
    }

    fn node(&self, id: PoseNodeId) -> Result<&PoseNode<'a>, SceneError> {
        self.record(id.0)
    }

    // Both lookups build their error only on the way out: these run for every node of every pass, and an error built
    // ahead (`ok_or`) is dropped, a call, on each success.
    fn record(&self, index: usize) -> Result<&PoseNode<'a>, SceneError> {
        let Some(node) = self.nodes.get(index) else {
            return Err(SceneError::OutOfRange { what: "pose node", index });
        };
        Ok(node)
    }

    fn node_mut(&mut self, id: PoseNodeId) -> Result<&mut PoseNode<'a>, SceneError> {
        let Some(node) = self.nodes.get_mut(id.0) else {
            return Err(SceneError::OutOfRange { what: "pose node", index: id.0 });
        };
        Ok(node)
    }

    pub(super) fn imported_record_tag(&self, node: PoseNodeId) -> Option<u32> {
        match self.nodes[node.index()].kind {
            NodeKind::Imported { record_tag } => Some(record_tag),
            _ => None,
        }
    }

    pub(super) fn asset_name(&self, asset: usize) -> &str {
        self.asset_names.get(asset).copied().unwrap_or("unknown-asset")
    }
}

impl PoseState<'_> {
    pub(super) fn find_transform(&self, asset: usize, name: &str) -> Option<PoseNodeId> {
        self.transform_indices.get(asset)?.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{CachedClip, CachedTarget, Channel, TargetKind as ClipTargetKind};
    use crate::scene::{Asset, BoneBinding, SceneAssets};
    use openosaka_content::{ClipGroup, CurveSegment, MeshDef, ScalarTrack, SceneNode, TargetKind, TransformNode};
    use openosaka_core::curve::CachedCurve;

    fn transform(name: &str, attribute: u32, x: f32, bind_tail: Option<[f32; 12]>) -> TransformNode {
        let mut scalars = [x, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        if name == "osakaRoot" {
            scalars[6] = 2.0;
        }
        TransformNode { name: name.into(), attribute, scalars, bind_tail }
    }

    fn node(
        name: &str,
        attribute: u32,
        parent: Option<usize>,
        children: Vec<usize>,
        reference: NodeReference,
    ) -> SceneNode {
        SceneNode { name: name.into(), attribute, parent, children, reference }
    }

    /// A minimal OSAKA: transforms `osakaRoot`, `osaka2002` (tag 11, identity bind), `extra`, `koshi`, `maruKage`
    /// and `meshGroup`; scene nodes `osakaRoot > osaka2002`, the mesh group `meshGroup > extra`, `koshi`,
    /// `maruKage`. The `meshGroup` transform is referenced by no scene node.
    fn osaka_model() -> ModelAsset {
        let identity_bind = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        ModelAsset {
            name: "OSAKA".into(),
            transforms: vec![
                transform("osakaRoot", 4, 1.0, None),
                transform("osaka2002", 11, 2.0, Some(identity_bind)),
                transform("extra", 4, 5.0, None),
                transform("koshi", 4, 3.0, None),
                transform("maruKage", 4, 0.0, None),
                transform("meshGroup", 4, 100.0, None),
            ],
            nodes: vec![
                node("osakaRoot", 4, None, vec![1], NodeReference::Transform(0)),
                node("osaka2002", 11, Some(0), Vec::new(), NodeReference::Transform(1)),
                node("meshGroup", 2, None, vec![3], NodeReference::Mesh(0)),
                node("extra", 4, Some(2), Vec::new(), NodeReference::Transform(2)),
                node("koshi", 4, None, Vec::new(), NodeReference::Transform(3)),
                node("maruKage", 4, None, Vec::new(), NodeReference::Transform(4)),
            ],
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: vec![MeshDef { name: "meshGroup".into(), submeshes: Vec::new() }],
            roots: vec![0, 3, 4],
            textures: Vec::new(),
            physics: Default::default(),
            lights: Vec::new(),
        }
    }

    fn source_state(model: &ModelAsset) -> PoseState<'_> {
        PoseState::from_models(
            [(0, "OSAKA", model)],
            "OSAKA",
            [10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            [2.0, 3.0, 4.0],
        )
        .unwrap()
    }

    /// One clip group `ordered` of constant tracks `(curve, target, target_type, component, value)`, applied in
    /// slice order.
    fn clip(tracks: &[(&str, &str, u32, u32, f32)]) -> ClipGroup {
        ClipGroup {
            name: "ordered".into(),
            period: 10.0,
            tracks: tracks
                .iter()
                .map(|&(curve_name, target, target_type, component, value)| ScalarTrack {
                    target: target.into(),
                    target_kind: if target_type == 3 { TargetKind::Texture } else { TargetKind::Node },
                    target_type,
                    component,
                    curve_name: curve_name.into(),
                    segments: vec![CurveSegment { duration: 10.0, delta: 0.0, base: value }],
                })
                .collect(),
        }
    }

    fn scene_with_model(model: ModelAsset, material_bones: Vec<Vec<BoneBinding>>) -> SceneAssets {
        SceneAssets {
            assets: vec![Asset {
                name: "OSAKA".into(),
                model,
                resources: Vec::new(),
                material_bones,
                material_resources: Vec::new(),
                layer: openosaka_content::Origin::Base,
                geometry_bounds: Vec::new(),
            }],
            textures: Vec::new(),
            texture_file_indices: Default::default(),
            texture_name_indices: Default::default(),
            decorations: Vec::new(),
            source_asset_count: 1,
            worn_start: 1,
            speeches: false,
            actor_asset: Some(0),
            effects: Vec::new(),
        }
    }

    #[test]
    fn curve_uses_inclusive_boundaries_and_extrapolates_from_the_final_segment() {
        let cached = CachedCurve::from_segments("boundary", [(2.0, 4.0, 1.0), (3.0, 6.0, 10.0)]).unwrap();

        assert_eq!(cached.segments()[1].start, 2.0);
        assert_eq!(cached.sample(2.0).to_bits(), 10.0_f32.to_bits());
        assert_eq!(cached.sample(5.0).to_bits(), 16.0_f32.to_bits());
    }

    #[test]
    fn imported_tree_keeps_unbound_nodes_and_explicit_actor_roots() {
        let model = osaka_model();
        let mut pose = PoseState::from_models(
            [(0, "OSAKA", &model)],
            "OSAKA",
            [10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            [2.0, 3.0, 4.0],
        )
        .unwrap();
        let actor = pose.find_node(0, "osaka_mdl_root").unwrap();
        let root_trans = pose.find_node(0, "rootTrans").unwrap();
        let render_root = pose.find_node(0, "renderRootMain").unwrap();
        let osaka_root = pose.find_node(0, "osakaRoot").unwrap();
        let actor_node = pose.find_node(0, "osaka2002").unwrap();
        let extra = pose.find_node(0, "extra").unwrap();
        let mesh_group = pose.source_parent(extra).unwrap().unwrap();
        let mesh_group_transform = pose.node_for_transform(0, 5).unwrap();

        assert_ne!(actor, root_trans);
        assert_ne!(root_trans, render_root);
        assert_eq!(pose.node_name(mesh_group).unwrap(), "meshGroup");
        assert_ne!(mesh_group, mesh_group_transform);
        assert_eq!(pose.fresh_fk(root_trans).unwrap(), openosaka_core::math::IDENTITY);
        assert_eq!(pose.fresh_fk(render_root).unwrap(), openosaka_core::math::IDENTITY);
        assert_eq!(pose.fresh_actor_fk(actor).unwrap()[12], 10.0);
        assert_eq!(pose.node_for_transform(0, 2).unwrap(), extra);
        assert!(pose.bind(pose.node_for_transform(0, 2).unwrap()).is_err());
        assert_eq!(pose.fresh_fk(extra).unwrap()[12], 5.0);
        assert_eq!(pose.fresh_fk(actor_node).unwrap()[12], 5.0);
        assert_eq!(pose.fresh_actor_fk(actor_node).unwrap()[12], 12.0);
        assert_eq!(pose.fresh_fk(osaka_root).unwrap()[12], 1.0);
        assert_eq!(pose.global_at(actor_node, 4).unwrap()[12], 12.0);
        assert_eq!(pose.local_scalars(osaka_root).unwrap()[6..9], [2.0, 3.0, 4.0]);
    }

    #[test]
    fn same_epoch_keeps_consumed_global_after_scalar_and_local_override_writes() {
        let model = osaka_model();
        let mut pose = source_state(&model);
        let actor_node = pose.find_node(0, "osaka2002").unwrap();
        let consumed = pose.global_at(actor_node, 7).unwrap();

        pose.set_local_override(
            actor_node,
            openosaka_core::math::local_matrix(&[40.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
        )
        .unwrap();
        assert_eq!(pose.global_at(actor_node, 7).unwrap(), consumed);
        assert_eq!(pose.fresh_actor_fk(actor_node).unwrap()[12], 50.0);
        assert_eq!(pose.global_at(actor_node, 8).unwrap()[12], 50.0);

        pose.set_component(actor_node, 0, 5.0).unwrap();
        assert_eq!(pose.global_at(actor_node, 8).unwrap()[12], 50.0);
        assert_eq!(pose.global_at(actor_node, 9).unwrap()[12], 15.0);
    }

    #[test]
    fn uncached_root_does_not_claim_the_epoch_and_shadow_uses_source_relative_fk() {
        let model = osaka_model();
        let mut pose = source_state(&model);
        let koshi = pose.find_node(0, "koshi").unwrap();
        let shadow = pose.find_node(0, "maruKage").unwrap();

        assert_eq!(pose.global_at(koshi, 3).unwrap()[12], 3.0);
        pose.set_component(koshi, 0, 7.0).unwrap();
        assert_eq!(pose.global_at(koshi, 3).unwrap()[12], 7.0);
        pose.update_marukage_shadow(0).unwrap();
        let shadow_scalars = pose.local_scalars(shadow).unwrap();
        openosaka_testkit::assert_words_close_to_original(&[shadow_scalars[0].to_bits()], &[0x40df_ffff], "shadow x");
        assert_eq!(shadow_scalars[1..], [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn clip_applies_group_controls_in_source_order_and_retains_unsupported_targets() {
        let model = osaka_model();
        let mut pose = PoseState::from_models(
            [(0, "OSAKA", &model)],
            "OSAKA",
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            [1.0; 3],
        )
        .unwrap();
        let ordered = clip(&[("secondCurve", "osaka2002", 11, 0, 20.0), ("firstCurve", "osaka2002", 11, 0, 10.0)]);
        let cached = CachedClip::new(&ordered, &pose, 0).unwrap();

        cached.apply_group(&mut pose, "ordered", 1.0).unwrap();
        let actor_node = pose.find_node(0, "osaka2002").unwrap();
        assert_eq!(pose.fresh_actor_fk(actor_node).unwrap()[12], 10.0);
        assert_eq!(cached.curves()[0].segments().len(), 1);

        let unsupported_clip = clip(&[("faceCurve", "osakaFace", 3, 14, 1.0)]);
        let unsupported = CachedClip::new(&unsupported_clip, &pose, 0).unwrap();
        assert!(matches!(
            unsupported.controls()[0].target,
            CachedTarget::Unsupported {
                target: "osakaFace",
                target_type: ClipTargetKind::Texture,
                component: Channel::TextureSelector
            }
        ));
        let error = unsupported.apply_group(&mut pose, "ordered", 1.0).unwrap_err().to_string();
        assert!(error.contains("faceCurve"));
        assert!(error.contains("osakaFace"));
        let missing = clip(&[("missingCurve", "absentBone", 11, 3, 1.0)]);
        let error = CachedClip::new(&missing, &pose, 0).unwrap_err().to_string();
        assert!(error.contains("missingCurve"));
        assert!(error.contains("absentBone"));
    }

    #[test]
    fn component13_gates_descendants_without_replacing_their_pose() {
        let mut model = osaka_model();
        let root_index = model.transforms.iter().position(|transform| transform.name == "osakaRoot").unwrap();
        model.transforms[root_index].attribute = 0;
        // extra beneath osakaRoot, not the actor attachment.
        let root_node = model.nodes.iter().position(|node| node.name == "osakaRoot").unwrap();
        let extra_node = model.nodes.iter().position(|node| node.name == "extra").unwrap();
        model.nodes[extra_node].parent = Some(root_node);
        let mut pose = PoseState::from_models(
            [(0, "OSAKA", &model)],
            "OSAKA",
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            [1.0; 3],
        )
        .unwrap();
        let root = pose.find_node(0, "osakaRoot").unwrap();
        let child = pose.find_node(0, "extra").unwrap();
        let consumed = pose.global_at(child, 7).unwrap();
        let scalars = pose.local_scalars(root).unwrap();
        assert!(!pose.render_enabled(child).unwrap());

        let gate = clip(&[("gateCurve", "osakaRoot", 4, 13, 1.0)]);
        let cached = CachedClip::new(&gate, &pose, 0).unwrap();
        cached.apply_group(&mut pose, "ordered", 1.0).unwrap();
        assert!(pose.render_enabled(child).unwrap());
        assert_eq!(pose.local_scalars(root).unwrap(), scalars);
        assert_eq!(pose.global_at(child, 7).unwrap(), consumed);
        assert_eq!(pose.global_at(child, 8).unwrap(), consumed);

        let hidden_clip = clip(&[("hiddenCurve", "osakaRoot", 4, 13, 0.0)]);
        let hidden = CachedClip::new(&hidden_clip, &pose, 0).unwrap();
        hidden.apply_group(&mut pose, "ordered", 1.0).unwrap();
        assert!(!pose.render_enabled(child).unwrap());
        assert_eq!(pose.global_at(child, 9).unwrap(), consumed);
    }

    #[test]
    fn material_palette_is_bind_times_global_times_view_and_type7_omits_view() {
        let model = osaka_model();
        let assets = scene_with_model(model, vec![vec![BoneBinding { asset: 0, transform: 1 }]]);
        let mut pose =
            PoseState::from_scene_assets(&assets, [10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [1.0; 3]).unwrap();
        let bone = pose.node_for_transform(0, 1).unwrap();
        let view = [1.0, 2.0, 0.0, 0.0, 0.0, 1.0, 3.0, 0.0, 4.0, 0.0, 1.0, 0.0, 5.0, 6.0, 7.0, 1.0];
        let global = pose.global_at(bone, 11).unwrap();
        let bind = *pose.bind(bone).unwrap();
        let expected = openosaka_core::math::multiply(&bind, &openosaka_core::math::multiply(&global, &view));
        let expected_type7 = openosaka_core::math::multiply(&bind, &global);
        let mut palette = [[0.0; 16]; 1];

        pose.material_palette(&assets, 0, 0, &view, 11, &mut palette).unwrap();
        assert_eq!(palette[0], expected);
        assert_eq!(pose.dynamic_palette(bone, 11).unwrap(), expected_type7);
    }
}
