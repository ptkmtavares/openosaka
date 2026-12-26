//! The nodes of a glTF: a transform per node, a mesh node under it for a node with a mesh, the skin, and the `physics`
//! block split between the bone and its mesh.

use super::accessor::COMPONENT_FLOAT;
use super::extras::{IDENTITY, finite, flag, is_identity, osaka_extras, rest_of};
use super::ir::{Kind, MeshOut, NodeOut, SkinOut};
use super::limits::{MAX_JOINTS, MAX_PALETTE};
use super::reader::Reader;
use crate::Result;
use crate::modpack::anim_in::index;
use crate::modpack::reject;
use openosaka_content::model::LightDef;
use openosaka_content::physics::NodePhysics;
use serde_json::{Map, Value};
use std::collections::HashSet;

struct Hierarchy {
    nodes: Vec<NodeOut>,
    roots: Vec<usize>,
    mapped: Vec<Option<usize>>,
}

impl Reader<'_, '_> {
    /// The runtime's nodes: a transform per glTF node, and a mesh node (under a transform) per node with a mesh.
    pub(super) fn nodes(&self, meshes: &[MeshOut]) -> Result<(Vec<NodeOut>, Vec<usize>, Option<SkinOut>)> {
        let doc = self.doc;
        let input = doc.array("nodes");
        let n = input.len();
        let mesh_count = doc.array("meshes").len();
        let skin_count = doc.array("skins").len();
        let name_of = |i: usize| {
            input[i]
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("node{i}"), str::to_owned)
        };

        let (skin_index, parent) = self.validate_hierarchy(input, mesh_count, skin_count, &name_of)?;
        let skinned_mesh = meshes.iter().any(|m| m.prims.iter().any(|p| p.skin.is_some()));
        let skin_json = match (skin_index, skinned_mesh) {
            (Some(s), _) => doc.array("skins").get(s),
            (None, true) => return Err(reject("primitives use JOINTS_0, but no mesh node has `skin`")),
            (None, false) => None,
        };
        let joint_nodes: Vec<usize> = match skin_json {
            Some(skin) if skinned_mesh => {
                let joints =
                    skin.get("joints").and_then(Value::as_array).ok_or_else(|| reject("skin has no `joints`"))?;
                if joints.is_empty() || joints.len() > MAX_JOINTS {
                    return Err(reject(format!("skin has {} joints; expected 1 to {MAX_JOINTS}", joints.len())));
                }
                joints
                    .iter()
                    .map(|j| {
                        index(Some(j))
                            .filter(|&j| j < n)
                            .ok_or_else(|| reject(format!("skin references missing node {j}")))
                    })
                    .collect::<Result<_>>()?
            }
            _ => Vec::new(),
        };
        let joint_set: HashSet<usize> = joint_nodes.iter().copied().collect();
        // A skin whose joints all exist in OSAKA's skeleton is a garment: every joint is an external bone, flagged or
        // not. The actor itself (`OSAKA`, or its mesh patch) is never one: a replacement body has exactly those joints.
        let actor = self.name.eq_ignore_ascii_case("OSAKA") || self.name.eq_ignore_ascii_case("OSAKA.meshes");
        let garment = if joint_nodes.is_empty() || actor {
            false
        } else {
            let names: Vec<String> = joint_nodes.iter().map(|&j| name_of(j)).collect();
            (self.osaka_joints)(&names)?
        };

        let scene = doc.json.get("scene").and_then(Value::as_u64).map_or(0, |s| s as usize);
        let listed: Vec<usize> = match doc.array("scenes").get(scene) {
            Some(s) => s
                .get("nodes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|r| {
                    index(Some(r))
                        .filter(|&r| r < n)
                        .ok_or_else(|| reject(format!("scene references missing node {r}")))
                })
                .collect::<Result<_>>()?,
            None if doc.array("scenes").is_empty() => (0..n).filter(|&i| parent[i].is_none()).collect(),
            None => return Err(reject(format!("scene {scene} does not exist"))),
        };

        let Hierarchy { nodes, roots, mapped } = self.build_hierarchy(input, &listed, garment, &joint_set, &name_of)?;
        let skin = match skin_json {
            Some(skin) if skinned_mesh => {
                let mut joints = Vec::with_capacity(joint_nodes.len());
                for &j in &joint_nodes {
                    let at =
                        mapped[j].ok_or_else(|| reject(format!("skin joint `{}` is not in the scene", name_of(j))))?;
                    joints.push(at);
                }
                let inverse_binds = match index(skin.get("inverseBindMatrices")) {
                    Some(a) => {
                        let raw = doc.accessor(a, &["MAT4"], MAX_JOINTS, "skin, inverseBindMatrices")?;
                        if raw.component != COMPONENT_FLOAT || raw.count != joints.len() {
                            return Err(reject(format!(
                                "skin: inverseBindMatrices must be MAT4 FLOAT with {} matrices",
                                joints.len()
                            )));
                        }
                        doc.floats(&raw, "skin, inverseBindMatrices")?
                            .as_chunks::<16>()
                            .0
                            .iter()
                            .map(|m| std::array::from_fn(|k| m[k]))
                            .collect()
                    }
                    None => vec![
                        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
                        joints.len()
                    ],
                };
                Some(SkinOut { joints, inverse_binds })
            }
            _ => None,
        };
        Ok((nodes, roots, skin))
    }

    fn validate_hierarchy(
        &self,
        input: &[Value],
        mesh_count: usize,
        skin_count: usize,
        name_of: &impl Fn(usize) -> String,
    ) -> Result<(Option<usize>, Vec<Option<usize>>)> {
        let n = input.len();
        // Which skin the model uses: the one its mesh nodes name (one per model).
        let mut skin_index: Option<usize> = None;
        let mut parent: Vec<Option<usize>> = vec![None; n];
        for (i, node) in input.iter().enumerate() {
            let what = format!("node `{}`", name_of(i));
            if let Some(mesh) = node.get("mesh") {
                index(Some(mesh))
                    .filter(|&m| m < mesh_count)
                    .ok_or_else(|| reject(format!("{what}: mesh {mesh} does not exist")))?;
            }
            if let Some(skin) = node.get("skin") {
                let skin = index(Some(skin))
                    .filter(|&s| s < skin_count)
                    .ok_or_else(|| reject(format!("{what}: skin {skin} does not exist")))?;
                if node.get("mesh").is_some() && skin_index.replace(skin).is_some_and(|previous| previous != skin) {
                    return Err(reject(
                        "model uses more than one skin; the runtime uses one per model (combine the skeletons)",
                    ));
                }
            }
            for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
                let c = index(Some(child))
                    .filter(|&c| c < n)
                    .ok_or_else(|| reject(format!("{what}: child {child} does not exist")))?;
                if parent[c].replace(i).is_some() {
                    return Err(reject(format!(
                        "node `{}` has two parents (`{}` and another)",
                        name_of(c),
                        name_of(i)
                    )));
                }
            }
        }
        // A node chain that closes on itself is unreachable from any root: find it with one walk per node.
        let mut state = vec![0u8; n];
        for start in 0..n {
            let (mut path, mut at) = (Vec::new(), Some(start));
            while let Some(a) = at {
                match state[a] {
                    1 => return Err(reject(format!("node `{}` is part of a node cycle", name_of(a)))),
                    2 => break,
                    _ => {}
                }
                state[a] = 1;
                path.push(a);
                at = parent[a];
            }
            for a in path {
                state[a] = 2;
            }
        }
        Ok((skin_index, parent))
    }

    fn build_hierarchy(
        &self,
        input: &[Value],
        listed: &[usize],
        garment: bool,
        joint_set: &HashSet<usize>,
        name_of: &impl Fn(usize) -> String,
    ) -> Result<Hierarchy> {
        let n = input.len();
        // Depth-first from the roots (explicit stack: a hostile chain must not overflow the call stack).
        let mut out: Vec<NodeOut> = Vec::new();
        let mut roots = Vec::new();
        let mut mapped: Vec<Option<usize>> = vec![None; n];
        let mut stack: Vec<(usize, Option<usize>, bool)> = listed.iter().rev().map(|&r| (r, None, false)).collect();
        while let Some((i, parent_out, has_transform)) = stack.pop() {
            if mapped[i].is_some() {
                return Err(reject(format!("node `{}` appears more than once in the hierarchy", name_of(i))));
            }
            let node = &input[i];
            let name = name_of(i);
            let what = format!("node `{name}`");
            let extras = osaka_extras(node.get("extras"), &what)?;
            let extras = extras.as_ref();
            let physics = match extras.and_then(|e| e.get("physics")) {
                Some(block) => {
                    NodePhysics::parse(block, &format!("{what}: physics")).map_err(|e| reject(e.to_string()))?;
                    Some(block.clone())
                }
                None => None,
            };
            let light = match extras.and_then(|e| e.get("light")) {
                Some(block) => {
                    LightDef::parse(0, block, &what).map_err(|e| reject(e.to_string()))?;
                    Some(block.clone())
                }
                None => None,
            };
            let children: Vec<usize> = node
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| index(Some(c)))
                .collect();
            let attach = |out: &mut Vec<NodeOut>, roots: &mut Vec<usize>, id: usize| match parent_out {
                Some(p) => out[p].children.push(id),
                None => roots.push(id),
            };
            if extras.and_then(|e| e.get("external_bone")).is_some_and(flag) || (garment && joint_set.contains(&i)) {
                // A garment's armature may nest its bones: they all become external roots.
                if !children.is_empty() && !garment {
                    return Err(reject(format!("{what}: an external bone (`external_bone`) cannot have children")));
                }
                if physics.is_some() {
                    return Err(reject(format!("{what}: an external bone has no `physics` (it is a bone of OSAKA's)")));
                }
                if light.is_some() {
                    return Err(reject(format!("{what}: an external bone has no `light` (it is a bone of OSAKA's)")));
                }
                out.push(NodeOut { name, kind: Kind::External, children: Vec::new(), physics: None, light: None });
                mapped[i] = Some(out.len() - 1);
                roots.push(out.len() - 1);
                stack.extend(children.iter().rev().map(|&c| (c, None, false)));
                continue;
            }
            let rest = match finite::<9>(extras.and_then(|e| e.get("rest")), &format!("{what}: extras.openosaka.rest"))?
            {
                Some(rest) => rest,
                None if node.get("skin").is_some() && node.get("mesh").is_some() => IDENTITY, // a skinned mesh ignores its node's transform
                None => rest_of(node, &what)?,
            };
            let attribute = extras.and_then(|e| e.get("attribute")).and_then(Value::as_u64).unwrap_or(1);
            let carries_mesh = node.get("mesh").is_some();
            let (inner, outer) = if carries_mesh {
                let mesh = index(node.get("mesh")).unwrap_or_default();
                let needs_transform =
                    !is_identity(&rest) || !has_transform || joint_set.contains(&i) || light.is_some();
                if needs_transform {
                    // The capsule belongs to the bone (the transform), the volume and the body to the mesh under it.
                    let (bone, shape) = split_physics(physics);
                    out.push(NodeOut {
                        name: name.clone(),
                        kind: Kind::Transform { rest, attribute },
                        children: Vec::new(),
                        physics: bone,
                        light,
                    });
                    let transform = out.len() - 1;
                    out.push(NodeOut {
                        name: format!("{name}Shape"),
                        kind: Kind::Mesh(mesh),
                        children: Vec::new(),
                        physics: shape,
                        light: None,
                    });
                    let shape = out.len() - 1;
                    out[transform].children.push(shape);
                    (transform, transform)
                } else {
                    out.push(NodeOut { name, kind: Kind::Mesh(mesh), children: Vec::new(), physics, light: None });
                    (out.len() - 1, out.len() - 1)
                }
            } else {
                let of_mesh = |block: &Value| ["volume", "body", "head"].iter().any(|key| block.get(key).is_some());
                if physics.as_ref().is_some_and(of_mesh) {
                    return Err(reject(format!(
                        "{what}: `volume`, `body` and `head` of `physics` need a node with a mesh"
                    )));
                }
                out.push(NodeOut {
                    name,
                    kind: Kind::Transform { rest, attribute },
                    children: Vec::new(),
                    physics,
                    light,
                });
                (out.len() - 1, out.len() - 1)
            };
            attach(&mut out, &mut roots, outer);
            mapped[i] = Some(inner);
            let below = has_transform || matches!(out[inner].kind, Kind::Transform { .. });
            for &child in children.iter().rev() {
                stack.push((child, Some(inner), below));
            }
        }
        Ok(Hierarchy { nodes: out, roots, mapped })
    }

    /// Weighted joints are joints of the skin, and one primitive's palette fits the shader's constant block.
    pub(super) fn check_skin(&self, meshes: &[MeshOut], skin: Option<&SkinOut>) -> Result<()> {
        for mesh in meshes.iter() {
            for (p, prim) in mesh.prims.iter().enumerate() {
                let Some((joints, weights)) = &prim.skin else { continue };
                let name = prim.geometry.clone().unwrap_or_else(|| format!("{}[{p}]", mesh.name));
                let here = format!("mesh `{}` primitive {p} (`{name}`)", mesh.name);
                let Some(skin) = skin else {
                    return Err(reject(format!("{here}: uses JOINTS_0 but the model has no skin")));
                };
                let mut used: HashSet<u16> = HashSet::new();
                for (v, (lane_joints, lane_weights)) in joints.iter().zip(weights).enumerate() {
                    for (lane, (&joint, &weight)) in lane_joints.iter().zip(lane_weights).enumerate() {
                        if weight < 0.0 {
                            return Err(reject(format!("{here}: negative weight at vertex {v}, lane {lane}")));
                        }
                        if weight != 0.0 {
                            if usize::from(joint) >= skin.joints.len() {
                                return Err(reject(format!(
                                    "{here}: vertex {v}, lane {lane}: joint {joint} does not exist (skin has {})",
                                    skin.joints.len()
                                )));
                            }
                            used.insert(joint);
                        }
                    }
                }
                if used.len() > MAX_PALETTE {
                    return Err(reject(format!(
                        "{here}: primitive uses {} distinct joints, exceeding the limit of {MAX_PALETTE} per primitive (split the mesh into parts)",
                        used.len()
                    )));
                }
            }
        }
        Ok(())
    }
}

/// The `physics` of a node that becomes a transform with a mesh under it: the `capsule` stays on the transform (the bone), the
/// `volume`, `body` and `head` go to the mesh node.
fn split_physics(physics: Option<Value>) -> (Option<Value>, Option<Value>) {
    let Some(Value::Object(block)) = physics else { return (None, None) };
    if block.is_empty() {
        // The explicit empty override (`{"physics": {}}`) has to reach the decoder: it lives on the mesh node.
        return (None, Some(Value::Object(block)));
    }
    let (mut bone, mut shape) = (Map::new(), Map::new());
    for (key, value) in block {
        if key == "capsule" {
            bone.insert(key, value)
        } else {
            shape.insert(key, value)
        };
    }
    let wrap = |map: Map<String, Value>| (!map.is_empty()).then_some(Value::Object(map));
    (wrap(bone), wrap(shape))
}
