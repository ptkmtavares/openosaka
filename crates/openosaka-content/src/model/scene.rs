//! The node tree of a GLB: scene nodes and transforms, their parents and roots, and the skin that gives the joint
//! transforms their bind pose.
use super::asset::{NodeReference, SceneNode, TransformNode};
use super::glb::{AccessorRequest, AccessorType, ComponentType, f32_le, parse_f32_array, read_accessor_elements};
use crate::anim::{NODE_TARGET, SKIN_JOINT_TARGET};
use crate::{ContentError, Result};
use serde_json::Value;
/// Default transform attribute when a GLB does not provide one. Source: HGM node attribute.
const DEFAULT_ATTRIBUTE: u32 = 1;
/// Scene-node attribute used for a mesh. Source: HGM node attribute.
const MESH_ATTRIBUTE: u32 = 2;

/// The scene graph read from the document, with the maps from glTF node indices to what they became.
pub(super) struct SceneGraph<'a> {
    gl_nodes: &'a [Value],
    pub(super) nodes: Vec<SceneNode>,
    pub(super) transforms: Vec<TransformNode>,
    pub(super) roots: Vec<usize>,
    is_external: Vec<bool>,
    gl_to_scene_node: Vec<Option<usize>>,
    gl_to_transform: Vec<Option<usize>>,
}

/// Reads the nodes, the transforms, the parent links and the roots, and checks that the hierarchy is acyclic.
pub(super) fn read<'a>(label: &str, json: &'a Value) -> Result<SceneGraph<'a>> {
    let gl_nodes =
        json["nodes"].as_array().ok_or_else(|| ContentError::Format(format!("{label}: missing nodes array")))?;
    let mesh_count = json.get("meshes").and_then(Value::as_array).map_or(0, Vec::len);
    let mut graph = SceneGraph {
        gl_nodes,
        nodes: Vec::new(),
        transforms: Vec::new(),
        roots: Vec::new(),
        is_external: vec![false; gl_nodes.len()],
        gl_to_scene_node: vec![None; gl_nodes.len()],
        gl_to_transform: vec![None; gl_nodes.len()],
    };
    graph.read_nodes(label, mesh_count)?;
    graph.link_children(label)?;
    graph.read_roots(label, json)?;
    check_acyclic(label, &graph.nodes)?;
    Ok(graph)
}

impl SceneGraph<'_> {
    /// The scene node each glTF node became, by glTF index; `None` for a node that is none (an external bone).
    pub(super) fn scene_nodes(&self) -> &[Option<usize>] {
        &self.gl_to_scene_node
    }

    fn read_nodes(&mut self, label: &str, mesh_count: usize) -> Result<()> {
        let Self { gl_nodes, nodes, transforms, is_external, gl_to_scene_node, gl_to_transform, .. } = self;
        for (gl_idx, gl_node) in gl_nodes.iter().enumerate() {
            let osaka = &gl_node["extras"]["openosaka"];
            if osaka.get("external_bone").and_then(Value::as_bool) == Some(true) {
                is_external[gl_idx] = true;
                continue;
            }
            gl_to_scene_node[gl_idx] = Some(nodes.len());
            let node_name = gl_node["name"]
                .as_str()
                .ok_or_else(|| ContentError::Format(format!("{label}: node {gl_idx} missing name")))?
                .to_owned();
            let here = format!("{label} node {node_name}");

            let reference = if let Some(mesh_val) = gl_node.get("mesh") {
                let mesh_idx = mesh_val
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or_else(|| ContentError::Format(format!("{here}: invalid mesh index")))?;
                if mesh_idx >= mesh_count {
                    return Err(ContentError::Contract(format!(
                        "{here}: mesh index {mesh_idx} out of range ({mesh_count} meshes)"
                    )));
                }
                NodeReference::Mesh(mesh_idx)
            } else {
                let attr = osaka
                    .get("attribute")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(DEFAULT_ATTRIBUTE);
                let scalars = if let Some(rest) = osaka.get("rest") {
                    parse_f32_array::<9>(&here, rest)?
                } else {
                    if gl_node.get("rotation").is_some() || gl_node.get("matrix").is_some() {
                        return Err(ContentError::Contract(format!(
                            "{here}: rotation or matrix requires extras.openosaka.rest"
                        )));
                    }
                    let t = match gl_node.get("translation") {
                        Some(v) => parse_f32_array::<3>(&here, v)?,
                        None => [0.0, 0.0, 0.0],
                    };
                    let s = match gl_node.get("scale") {
                        Some(v) => parse_f32_array::<3>(&here, v)?,
                        None => [1.0, 1.0, 1.0],
                    };
                    [t[0], t[1], t[2], 0.0, 0.0, 0.0, s[0], s[1], s[2]]
                };
                let t_idx = transforms.len();
                gl_to_transform[gl_idx] = Some(t_idx);
                transforms.push(TransformNode { name: node_name.clone(), attribute: attr, scalars, bind_tail: None });
                NodeReference::Transform(t_idx)
            };

            let node_attr = match reference {
                NodeReference::Mesh(_) => MESH_ATTRIBUTE,
                NodeReference::Transform(_) => NODE_TARGET,
            };
            nodes.push(SceneNode {
                name: node_name,
                attribute: node_attr,
                parent: None,
                children: Vec::new(),
                reference,
            });
        }
        Ok(())
    }

    fn link_children(&mut self, label: &str) -> Result<()> {
        let Self { gl_nodes, nodes, gl_to_scene_node, .. } = self;
        for (gl_idx, gl_node) in gl_nodes.iter().enumerate() {
            let Some(scene_idx) = gl_to_scene_node[gl_idx] else {
                continue;
            };
            if let Some(children) = gl_node.get("children").and_then(Value::as_array) {
                let mut mapped_children = Vec::with_capacity(children.len());
                for child_val in children {
                    let child_gl = child_val
                        .as_u64()
                        .and_then(|v| usize::try_from(v).ok())
                        .ok_or_else(|| ContentError::Format(format!("{label}: invalid child node index")))?;
                    let child_scene = gl_to_scene_node.get(child_gl).copied().flatten().ok_or_else(|| {
                        ContentError::Contract(format!("{label}: child node {child_gl} is not a scene node"))
                    })?;
                    if nodes[child_scene].parent.replace(scene_idx).is_some() {
                        return Err(ContentError::Contract(format!(
                            "{label}: node {} has multiple parents",
                            nodes[child_scene].name
                        )));
                    }
                    mapped_children.push(child_scene);
                }
                nodes[scene_idx].children = mapped_children;
            }
        }
        Ok(())
    }

    /// Reads the scene roots, excluding the external bone placeholders.
    fn read_roots(&mut self, label: &str, json: &Value) -> Result<()> {
        let Self { nodes, roots, is_external, gl_to_scene_node, .. } = self;
        let raw_roots = json["scenes"]
            .as_array()
            .and_then(|s| s.first())
            .and_then(|s| s["nodes"].as_array())
            .ok_or_else(|| ContentError::Format(format!("{label}: missing scenes[0].nodes")))?;
        for root_val in raw_roots {
            let gl_idx = root_val
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{label}: invalid scene root node")))?;
            if *is_external
                .get(gl_idx)
                .ok_or_else(|| ContentError::Format(format!("{label}: scene root {gl_idx} out of bounds")))?
            {
                continue;
            }
            let scene_idx = gl_to_scene_node[gl_idx]
                .ok_or_else(|| ContentError::Format(format!("{label}: scene root {gl_idx} missing scene node")))?;
            if let Some(parent) = nodes[scene_idx].parent {
                return Err(ContentError::Contract(format!(
                    "{label}: scene root {} has parent {}",
                    nodes[scene_idx].name, nodes[parent].name
                )));
            }
            roots.push(scene_idx);
        }
        Ok(())
    }
}

/// Scene traversal starts at the roots; every parent chain must terminate.
fn check_acyclic(label: &str, nodes: &[SceneNode]) -> Result<()> {
    let mut state = vec![0u8; nodes.len()];
    for (start, node) in nodes.iter().enumerate() {
        let mut at = Some(start);
        while let Some(index) = at {
            match state[index] {
                2 => break,
                1 => return Err(ContentError::Contract(format!("{label}: node {} is in a parent cycle", node.name))),
                _ => {
                    state[index] = 1;
                    at = nodes[index].parent;
                }
            }
        }
        at = Some(start);
        while let Some(index) = at {
            if state[index] != 1 {
                break;
            }
            state[index] = 2;
            at = nodes[index].parent;
        }
    }
    Ok(())
}

/// Reads the first skin: the names of its joints, and the inverse bind matrices of the joints that are transforms of
/// this model (their `bind_tail`; their scene node becomes a skinned one).
pub(super) fn bind_skin(label: &str, json: &Value, bin: &[u8], graph: &mut SceneGraph<'_>) -> Result<Vec<String>> {
    let SceneGraph { gl_nodes, nodes, transforms, is_external, gl_to_scene_node, gl_to_transform, .. } = graph;
    let mut skin_joint_names: Vec<String> = Vec::new();
    if let Some(skins) = json.get("skins").and_then(Value::as_array)
        && let Some(skin) = skins.first()
    {
        let joints = skin["joints"]
            .as_array()
            .ok_or_else(|| ContentError::Format(format!("{label}: skin missing joints array")))?;
        let ibm_acc = skin["inverseBindMatrices"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| ContentError::Format(format!("{label}: skin missing inverseBindMatrices")))?;
        let ibm_elems = read_accessor_elements(
            label,
            json,
            bin,
            ibm_acc,
            AccessorRequest::new(AccessorType::Mat4, ComponentType::Float),
        )?;
        if ibm_elems.len() != joints.len() {
            return Err(ContentError::Format(format!(
                "{label}: inverseBindMatrices count {} != joints count {}",
                ibm_elems.len(),
                joints.len()
            )));
        }
        skin_joint_names.reserve(joints.len());
        for (joint_val, ibm_bytes) in joints.iter().zip(ibm_elems.iter()) {
            let gl_idx = joint_val
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{label}: invalid skin joint index")))?;
            let gl_node = gl_nodes
                .get(gl_idx)
                .ok_or_else(|| ContentError::Format(format!("{label}: skin joint {gl_idx} out of bounds")))?;
            let joint_name = gl_node["name"]
                .as_str()
                .ok_or_else(|| ContentError::Format(format!("{label}: joint {gl_idx} missing name")))?
                .to_owned();
            skin_joint_names.push(joint_name);

            if !is_external[gl_idx] {
                let t_idx = gl_to_transform[gl_idx].ok_or_else(|| {
                    ContentError::Contract(format!("{label}: non-external joint node {gl_idx} is not a transform"))
                })?;
                let s_idx = gl_to_scene_node[gl_idx].ok_or_else(|| {
                    ContentError::Contract(format!("{label}: non-external joint node {gl_idx} is not a scene node"))
                })?;
                let mut m = [0.0f32; 16];
                for (i, slot) in m.iter_mut().enumerate() {
                    let f = f32_le(ibm_bytes, i * 4);
                    if !f.is_finite() {
                        return Err(ContentError::Format(format!("{label}: non-finite inverseBindMatrix element")));
                    }
                    *slot = f;
                }
                transforms[t_idx].bind_tail =
                    Some([m[0], m[4], m[8], m[12], m[1], m[5], m[9], m[13], m[2], m[6], m[10], m[14]]);
                nodes[s_idx].attribute = SKIN_JOINT_TARGET;
            }
        }
    }
    Ok(skin_joint_names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_chains_terminate_or_report_cycles() {
        let node = |parent| SceneNode {
            name: "node".to_owned(),
            attribute: 4,
            parent,
            children: Vec::new(),
            reference: NodeReference::Transform(0),
        };
        assert!(check_acyclic("model", &[node(None), node(Some(0)), node(Some(1))]).is_ok());
        assert!(check_acyclic("model", &[node(Some(1)), node(Some(2)), node(Some(1))]).is_err());
        assert!(check_acyclic("model", &[node(Some(0))]).is_err());
    }

    #[test]
    fn transforms_without_rest_reject_unconverted_rotation_and_matrix() {
        for property in [serde_json::json!({"rotation": [0, 0, 0, 1]}), serde_json::json!({"matrix": vec![1; 16]})] {
            let mut node = property;
            node["name"] = serde_json::json!("node");
            let document = serde_json::json!({"nodes": [node], "scenes": [{"nodes": [0]}]});
            assert!(read("test", &document).is_err());
        }
    }
}
