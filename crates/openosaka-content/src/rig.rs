//! `models/<NAME>.rig.toml`: moves, hides and adds nodes of a decoded model, so a mod can fit another body to the
//! skeleton without shipping the model, which would carry the meshes of the original game.
//!
//! Moving a joint leaves the skin bound to it where it was at rest: a skinned vertex is `vertex * bind * global`, so
//! every joint whose global rest changed gets `bind * old_global * inverse(new_global)` as its new bind.

use crate::anim::{NODE_TARGET, SKIN_JOINT_TARGET};
use crate::model::{DEFAULT_ATTRIBUTE, MESH_ATTRIBUTE, bind_tail};
use crate::mods::RESERVED_NODE_PREFIX;
use crate::physics::{self, PhysicsDef};
use crate::{ContentError, MeshDef, ModelAsset, NodeReference, Result, SceneNode, TransformNode};
use openosaka_core::math::{self, Mat4};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// Most entries of each kind a `rig.toml` holds.
const MAX_ENTRIES: usize = 1024;
/// Longest node name, in bytes.
const MAX_NAME_BYTES: usize = 256;
/// The roots the scene puts above the actor's own; a node of a model with one of these names would clash with them.
const SCENE_ROOTS: [&str; 3] = ["rootTrans", "renderRootMain", "osaka_mdl_root"];
/// The node the game scales ([`crate::OSAKA_ROOT_SCALE`]). The skin would not keep its shape if a rig moved it or what
/// holds it.
const PLACED_ROOT: &str = "osakaRoot";
/// The bind of a new joint until the rest of the model is known.
const UNSET_BIND: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// A parsed `models/<NAME>.rig.toml`: `[[node]]` changes nodes the model has, `[[joint]]` adds joints to its skin and
/// `[[mesh]]` adds meshes, whose triangles the mesh patch of the same layer brings. `[physics]` replaces blocks of what the
/// secondary physics reads about the model.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigPatch {
    #[serde(default, rename = "node")]
    nodes: Vec<RigNode>,
    #[serde(default, rename = "joint")]
    joints: Vec<RigJoint>,
    #[serde(default, rename = "mesh")]
    meshes: Vec<RigMesh>,
    /// Read by [`PhysicsDef::patched`].
    physics: Option<serde_json::Value>,
}

/// What the errors of the `[physics]` table start with.
const PHYSICS: &str = "rig patch: physics";

/// One `[[node]]`: what changes in the rest of a node of the model.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RigNode {
    name: String,
    position: Option<[f32; 3]>,
    rotation: Option<[f32; 3]>,
    scale: Option<[f32; 3]>,
    hidden: Option<bool>,
}

/// One `[[joint]]`: a new joint of the skin.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RigJoint {
    name: String,
    parent: String,
    position: [f32; 3],
    #[serde(default)]
    rotation: [f32; 3],
}

/// One `[[mesh]]`: a new mesh node.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RigMesh {
    name: String,
    parent: Option<String>,
    #[serde(default)]
    hidden: bool,
}

impl RigPatch {
    /// Parses and validates a whole `rig.toml`: known keys, at most 1024 entries of each kind, names of 1 to 256 bytes
    /// listed once per kind, finite numbers and scales above zero.
    ///
    /// # Errors
    ///
    /// The text is not the format above; the message names the entry.
    pub fn parse(text: &str) -> Result<Self> {
        let rig: Self = toml::from_str(text).map_err(|e| ContentError::Format(format!("rig patch: {e}")))?;
        check_names("node", rig.nodes.iter().map(|node| node.name.as_str()))?;
        check_names("joint", rig.joints.iter().map(|joint| joint.name.as_str()))?;
        check_names("mesh", rig.meshes.iter().map(|mesh| mesh.name.as_str()))?;
        for node in &rig.nodes {
            let numbers = [node.position, node.rotation, node.scale];
            if !numbers.iter().flatten().flatten().all(|value| value.is_finite()) {
                return Err(invalid("node", &node.name, "has a number that is not finite"));
            }
            if node.scale.is_some_and(|scale| scale.iter().any(|&value| value <= 0.0)) {
                return Err(invalid("node", &node.name, "has a scale that is not above zero"));
            }
        }
        for joint in &rig.joints {
            if !joint.position.iter().chain(&joint.rotation).all(|value| value.is_finite()) {
                return Err(invalid("joint", &joint.name, "has a number that is not finite"));
            }
            check_name_length("joint", &joint.parent)?;
        }
        for parent in rig.meshes.iter().filter_map(|mesh| mesh.parent.as_deref()) {
            check_name_length("mesh", parent)?;
        }
        if let Some(physics) = &rig.physics {
            PhysicsDef::default().patched(physics, PHYSICS)?;
        }
        Ok(rig)
    }

    /// The names of the joints the patch adds, in file order.
    pub fn joint_names(&self) -> impl Iterator<Item = &str> {
        self.joints.iter().map(|joint| joint.name.as_str())
    }

    /// The names of the meshes the patch adds, in file order.
    pub fn mesh_names(&self) -> impl Iterator<Item = &str> {
        self.meshes.iter().map(|mesh| mesh.name.as_str())
    }

    /// Checks, once the mesh patch of the same layer is applied, that every `[[mesh]]` got triangles.
    ///
    /// # Errors
    ///
    /// A declared mesh that `model` still holds no submesh for.
    pub fn check_filled(&self, model: &ModelAsset) -> Result<()> {
        for entry in &self.meshes {
            if !model.meshes.iter().any(|mesh| mesh.name == entry.name && !mesh.submeshes.is_empty()) {
                return Err(refuse(
                    &model.name,
                    "mesh",
                    &entry.name,
                    "has no triangles: the `.meshes.glb` of the same mod needs a mesh of that name",
                ));
            }
        }
        Ok(())
    }
}

/// Applies a rig patch to `model`: first the `[[node]]` entries, then the `[[joint]]` and the `[[mesh]]` entries in file
/// order, so an entry can name a node that an earlier one added. A new mesh is empty until a mesh patch fills it
/// ([`RigPatch::check_filled`]). A joint that moved leaves its skin where it was, a node that is no joint takes the skin
/// of the joints below it along, and a new joint binds at its rest.
///
/// Returns the names of the model's own nodes whose rest position changed: a clip that writes the position of one puts
/// it back.
///
/// # Errors
///
/// An entry names a node the model lacks or takes a name it has, a parent is unknown or (for a joint) holds no joint
/// above it, or a new rest cannot be inverted. The message names the entry, and nothing changes.
pub fn apply_rig_patch(model: &mut ModelAsset, rig: &RigPatch) -> Result<Vec<String>> {
    let before = rest_globals(&model.nodes, &model.transforms);
    let default_parent = default_mesh_parent(model);
    let mut work = Skeleton::new(model);
    let mut moved = Vec::new();
    for entry in &rig.nodes {
        if work.change(entry)? {
            moved.push(entry.name.clone());
        }
    }
    for joint in &rig.joints {
        work.add_joint(joint)?;
    }
    for (mesh_index, mesh) in (model.meshes.len()..).zip(&rig.meshes) {
        work.add_mesh(mesh, default_parent, mesh_index)?;
    }
    work.rebind(&before, &model.transforms)?;
    let physics = rig.physics.as_ref().map(|blocks| physics::inherited(model).patched(blocks, PHYSICS)).transpose()?;

    let Skeleton { nodes, transforms, roots, .. } = work;
    model.nodes = nodes;
    model.transforms = transforms;
    model.roots = roots;
    if physics.is_some() {
        model.physics = physics;
    }
    model.meshes.extend(rig.meshes.iter().map(|entry| MeshDef { name: entry.name.clone(), submeshes: Vec::new() }));
    Ok(moved)
}

/// The node tree of a model while a rig patch changes it.
struct Skeleton<'a> {
    model: &'a str,
    nodes: Vec<SceneNode>,
    transforms: Vec<TransformNode>,
    roots: Vec<usize>,
    /// The node of the first transform of each name, which is the one the scene finds.
    transform_nodes: HashMap<String, usize>,
    /// Every node and mesh name: a new node may not take one.
    taken: HashSet<String>,
    /// `osakaRoot` and the nodes above it.
    placed: Vec<usize>,
}

impl<'a> Skeleton<'a> {
    fn new(model: &'a ModelAsset) -> Self {
        let mut transform_nodes = HashMap::with_capacity(model.transforms.len());
        for (at, node) in model.nodes.iter().enumerate() {
            if matches!(node.reference, NodeReference::Transform(_)) {
                transform_nodes.entry(node.name.clone()).or_insert(at);
            }
        }
        let taken = model
            .nodes
            .iter()
            .map(|node| node.name.clone())
            .chain(model.meshes.iter().map(|mesh| mesh.name.clone()))
            .collect();
        let placed =
            std::iter::successors(transform_nodes.get(PLACED_ROOT).copied(), |&at| model.nodes[at].parent).collect();
        Self {
            model: &model.name,
            nodes: model.nodes.clone(),
            transforms: model.transforms.clone(),
            roots: model.roots.clone(),
            transform_nodes,
            taken,
            placed,
        }
    }

    /// Applies one `[[node]]`; `true` when its rest position changed.
    fn change(&mut self, entry: &RigNode) -> Result<bool> {
        let refuse = |why: &str| refuse(self.model, "node", &entry.name, why);
        let Some(&at) = self.transform_nodes.get(&entry.name) else {
            return Err(refuse(if self.taken.contains(&entry.name) {
                "is a mesh, not a node that can change; name the node above it"
            } else {
                "is not a node of the model"
            }));
        };
        let NodeReference::Transform(transform) = self.nodes[at].reference else {
            return Err(refuse("is a mesh, not a node that can change; name the node above it"));
        };
        let posed = entry.position.is_some() || entry.rotation.is_some() || entry.scale.is_some();
        if posed && self.placed.contains(&at) {
            return Err(refuse("is placed and scaled by the game; change the nodes below `osakaRoot`"));
        }
        let transform = &mut self.transforms[transform];
        let mut moved = false;
        for (offset, value) in [(0, entry.position), (3, entry.rotation), (6, entry.scale)] {
            let Some(value) = value else { continue };
            moved |= offset == 0 && transform.scalars[..3] != value;
            transform.scalars[offset..offset + 3].copy_from_slice(&value);
        }
        match entry.hidden {
            Some(true) => transform.attribute = 0,
            Some(false) if transform.attribute == 0 => transform.attribute = DEFAULT_ATTRIBUTE,
            _ => {}
        }
        Ok(moved)
    }

    fn add_joint(&mut self, joint: &RigJoint) -> Result<()> {
        self.claim("joint", &joint.name)?;
        let parent = self.parent("joint", &joint.name, &joint.parent)?;
        let in_skin = std::iter::successors(Some(parent), |&at| self.nodes[at].parent).any(|at| {
            matches!(self.nodes[at].reference, NodeReference::Transform(t) if self.transforms[t].bind_tail.is_some())
        });
        if !in_skin {
            let why = format!("has the parent {:?}, which is no joint of the skin and is under none", joint.parent);
            return Err(refuse(self.model, "joint", &joint.name, &why));
        }
        let [x, y, z] = joint.position;
        let [rx, ry, rz] = joint.rotation;
        self.push_transform(
            TransformNode {
                name: joint.name.clone(),
                attribute: DEFAULT_ATTRIBUTE,
                scalars: [x, y, z, rx, ry, rz, 1.0, 1.0, 1.0],
                bind_tail: Some(UNSET_BIND),
            },
            SKIN_JOINT_TARGET,
            Some(parent),
        );
        Ok(())
    }

    /// Adds a transform of the mesh's name, which a rule or a clip can show and hide, with the mesh node under it.
    fn add_mesh(&mut self, mesh: &RigMesh, default_parent: Option<usize>, mesh_index: usize) -> Result<()> {
        self.claim("mesh", &mesh.name)?;
        let parent = match &mesh.parent {
            Some(parent) => Some(self.parent("mesh", &mesh.name, parent)?),
            None => default_parent,
        };
        let holder = self.push_transform(
            TransformNode {
                name: mesh.name.clone(),
                attribute: if mesh.hidden { 0 } else { DEFAULT_ATTRIBUTE },
                scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                bind_tail: None,
            },
            NODE_TARGET,
            parent,
        );
        self.push_node(mesh.name.clone(), MESH_ATTRIBUTE, Some(holder), NodeReference::Mesh(mesh_index));
        Ok(())
    }

    /// Refuses a new name the model or the scene already has.
    fn claim(&mut self, kind: &str, name: &str) -> Result<()> {
        if SCENE_ROOTS.contains(&name) || name.starts_with(RESERVED_NODE_PREFIX) {
            return Err(refuse(self.model, kind, name, "has a name the game reserves"));
        }
        if !self.taken.insert(name.to_owned()) {
            return Err(refuse(self.model, kind, name, "is a name the model already has"));
        }
        Ok(())
    }

    fn parent(&self, kind: &str, name: &str, parent: &str) -> Result<usize> {
        self.transform_nodes.get(parent).copied().ok_or_else(|| {
            refuse(self.model, kind, name, &format!("has the parent {parent:?}, which is not a node of the model"))
        })
    }

    fn push_transform(&mut self, transform: TransformNode, attribute: u32, parent: Option<usize>) -> usize {
        let name = transform.name.clone();
        let reference = NodeReference::Transform(self.transforms.len());
        self.transforms.push(transform);
        let at = self.push_node(name.clone(), attribute, parent, reference);
        self.transform_nodes.insert(name, at);
        at
    }

    fn push_node(&mut self, name: String, attribute: u32, parent: Option<usize>, reference: NodeReference) -> usize {
        let at = self.nodes.len();
        self.nodes.push(SceneNode { name, attribute, parent, children: Vec::new(), reference });
        match parent {
            Some(parent) => self.nodes[parent].children.push(at),
            None => self.roots.push(at),
        }
        at
    }

    /// Gives every joint whose global rest differs from `before` (the rest the model had, by node) its new bind, and
    /// every new joint its first one. The skin of a joint goes along with the nearest node above it that is no joint and
    /// that the patch changed from `rests`, the transforms the model had: her hats, the skinned ones too, move with the
    /// node that carries them.
    fn rebind(&mut self, before: &[Mat4], rests: &[TransformNode]) -> Result<()> {
        let after = rest_globals(&self.nodes, &self.transforms);
        for (at, (node, global)) in self.nodes.iter().zip(&after).enumerate() {
            let NodeReference::Transform(transform) = node.reference else { continue };
            let Some(tail) = self.transforms[transform].bind_tail else { continue };
            let old = before.get(at);
            if old == Some(global) {
                continue;
            }
            let unusable = || {
                ContentError::Contract(format!(
                    "{}: rig patch: the rest of the joint {:?} cannot be inverted (a zero or extreme scale at or above \
                     it)",
                    self.model, node.name
                ))
            };
            let inverse = math::inverse(global).map_err(|_| unusable())?;
            let bind = match old {
                Some(old) => {
                    let mut skin = math::multiply(&math::bind_matrix(&tail), old);
                    if let Some(carrier) = self.changed_carrier(at, rests) {
                        let undone = math::inverse(&before[carrier]).map_err(|_| unusable())?;
                        skin = math::multiply(&math::multiply(&skin, &undone), &after[carrier]);
                    }
                    math::multiply(&skin, &inverse)
                }
                None => inverse,
            };
            if !bind.iter().all(|value| value.is_finite()) {
                return Err(unusable());
            }
            self.transforms[transform].bind_tail = Some(bind_tail(&bind));
        }
        Ok(())
    }

    /// The nearest node above `at` that is no joint and whose own rest differs from the one it has in `rests`.
    fn changed_carrier(&self, at: usize, rests: &[TransformNode]) -> Option<usize> {
        std::iter::successors(self.nodes[at].parent, |&above| self.nodes[above].parent).find(|&above| {
            let NodeReference::Transform(index) = self.nodes[above].reference else { return false };
            let transform = &self.transforms[index];
            transform.bind_tail.is_none() && rests.get(index).is_some_and(|rest| rest.scalars != transform.scalars)
        })
    }
}

/// The global rest of every node: its local matrix times its parent's global. A mesh node has no transform of its own.
fn rest_globals(nodes: &[SceneNode], transforms: &[TransformNode]) -> Vec<Mat4> {
    let mut globals: Vec<Option<Mat4>> = vec![None; nodes.len()];
    let mut path = Vec::new();
    for start in 0..nodes.len() {
        let mut at = Some(start);
        while let Some(index) = at
            && globals[index].is_none()
        {
            path.push(index);
            at = nodes[index].parent;
        }
        let mut parent = at.and_then(|index| globals[index]);
        while let Some(index) = path.pop() {
            let local = match nodes[index].reference {
                NodeReference::Transform(transform) => math::local_matrix(&transforms[transform].scalars),
                NodeReference::Mesh(_) => math::IDENTITY,
            };
            let global = parent.map_or(local, |parent| math::multiply(&local, &parent));
            globals[index] = Some(global);
            parent = Some(global);
        }
    }
    globals.into_iter().map(|global| global.unwrap_or(math::IDENTITY)).collect()
}

/// Where a new mesh goes when its entry names no parent: beside the holder of the first skinned mesh of the model
/// (OSAKA's body and hair hang beside `osakaRoot`), else under the first root.
fn default_mesh_parent(model: &ModelAsset) -> Option<usize> {
    let skinned = model.nodes.iter().find(|node| {
        let NodeReference::Mesh(mesh) = node.reference else { return false };
        model.meshes.get(mesh).is_some_and(|mesh| {
            mesh.submeshes.iter().any(|submesh| {
                model.materials.get(submesh.material_index).is_some_and(|material| !material.bone_names.is_empty())
            })
        })
    });
    match skinned {
        Some(mesh) => mesh.parent.and_then(|holder| model.nodes[holder].parent),
        None => model.roots.first().copied(),
    }
}

/// An error about the entry `[[kind]] name` of the file.
fn invalid(kind: &str, name: &str, why: &str) -> ContentError {
    ContentError::Contract(format!("rig patch: [[{kind}]] {name:?} {why}"))
}

/// [`invalid`], naming the model the entry was applied to.
fn refuse(model: &str, kind: &str, name: &str, why: &str) -> ContentError {
    ContentError::Contract(format!("{model}: rig patch: [[{kind}]] {name:?} {why}"))
}

fn check_name_length(kind: &str, name: &str) -> Result<()> {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return Err(ContentError::Contract(format!(
            "rig patch: a [[{kind}]] has a name of {} bytes (names are 1 to {MAX_NAME_BYTES} bytes)",
            name.len()
        )));
    }
    Ok(())
}

/// The count, length and uniqueness of the names of one kind of entry.
fn check_names<'a>(kind: &str, names: impl ExactSizeIterator<Item = &'a str>) -> Result<()> {
    if names.len() > MAX_ENTRIES {
        return Err(ContentError::Contract(format!(
            "rig patch: {} [[{kind}]] entries (at most {MAX_ENTRIES})",
            names.len()
        )));
    }
    let mut seen = HashSet::with_capacity(names.len());
    for name in names {
        check_name_length(kind, name)?;
        if !seen.insert(name) {
            return Err(invalid(kind, name, "is listed twice"));
        }
    }
    Ok(())
}
