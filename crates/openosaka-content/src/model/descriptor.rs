//! The physics descriptor a GLB carries in the `extras.openosaka.physics` of its materials and nodes.
use super::asset::{MaterialDef, MeshDef};
use crate::physics::{
    CapsuleDef, ClothProfile, MAX_CAPSULES, MAX_CLOTH_PROFILES, MAX_NAME, MAX_VOLUMES, NodePhysics, PhysicsDef,
    VolumeDef,
};
use crate::{ContentError, Result};
use serde_json::Value;
use std::collections::HashSet;

/// The model's physics descriptor assembled from the `extras.openosaka.physics` of its materials (a cloth profile for that
/// material) and nodes (a capsule from the node, a volume of the geometries of its mesh, the body skin = its mesh); `None`
/// when no material or node carries one. The blocks are checked here (ranges, unknown keys) and the result by
/// [`PhysicsDef::validate`](crate::physics::PhysicsDef::validate).
pub(super) fn physics_of(
    label: &str,
    json: &Value,
    materials: &[MaterialDef],
    meshes: &[MeshDef],
) -> Result<Option<PhysicsDef>> {
    // Every count and name is bounded before it is collected: the model is hostile until `validate`, and a model can have
    // 100 000 nodes and primitives.
    let too_many = |here: &str, what: &str, max: usize| {
        ContentError::Contract(format!("{here}: more than {max} {what} in one model (at most {max})"))
    };
    let named = |here: &str, name: &str| {
        if name.len() > MAX_NAME {
            return Err(ContentError::Contract(format!(
                "{here}: the name is {} bytes long, at most {MAX_NAME}",
                name.len()
            )));
        }
        Ok(())
    };
    let mut def = PhysicsDef::default();
    let mut volume_geometries: HashSet<&str> = HashSet::new();
    let mut found = false;
    for gl_mat in json.get("materials").and_then(Value::as_array).into_iter().flatten() {
        let Some(block) = gl_mat.pointer("/extras/openosaka/physics") else { continue };
        found = true;
        let name = gl_mat.get("name").and_then(Value::as_str).unwrap_or_default();
        let here = format!("{label} material {name}: physics");
        named(&here, name)?;
        if def.cloth.len() == MAX_CLOTH_PROFILES {
            return Err(too_many(&here, "cloth profiles", MAX_CLOTH_PROFILES));
        }
        if !materials.iter().any(|material| material.name == name && material.cloth.is_some()) {
            return Err(ContentError::Contract(format!("{here}: only a material with `cloth` has a garment profile")));
        }
        def.cloth.push((name.to_owned(), ClothProfile::parse(block, &here)?));
    }
    for gl_node in json.get("nodes").and_then(Value::as_array).into_iter().flatten() {
        let Some(block) = gl_node.pointer("/extras/openosaka/physics") else { continue };
        found = true;
        let name = gl_node.get("name").and_then(Value::as_str).unwrap_or_default();
        let here = format!("{label} node {name}: physics");
        named(&here, name)?;
        let node = NodePhysics::parse(block, &here)?;
        if let Some(capsule) = node.capsule {
            if def.capsules.len() == MAX_CAPSULES {
                return Err(too_many(&here, "capsules", MAX_CAPSULES));
            }
            def.capsules.push(CapsuleDef {
                from: name.to_owned(),
                to: capsule.to,
                radius: capsule.radius,
                meets: capsule.meets,
                ignore_skin: capsule.ignore_skin,
            });
        }
        if node.volume.is_some() || node.body {
            let mesh = gl_node
                .get("mesh")
                .and_then(Value::as_u64)
                .and_then(|index| usize::try_from(index).ok())
                .and_then(|index| meshes.get(index))
                .ok_or_else(|| {
                    ContentError::Contract(format!("{here}: `volume` and `body` need a node with a mesh"))
                })?;
            if let Some(cut) = node.volume {
                for submesh in &mesh.submeshes {
                    if volume_geometries.insert(submesh.geometry.as_str()) {
                        if def.volumes.len() == MAX_VOLUMES {
                            return Err(too_many(&here, "volumes", MAX_VOLUMES));
                        }
                        named(&here, &submesh.geometry)?;
                        def.volumes.push(VolumeDef { geometry: submesh.geometry.clone(), cut, cloth_sink: 0.0 });
                    }
                }
            }
            named(&here, &mesh.name)?;
            if node.body && def.body_mesh.replace(mesh.name.clone()).is_some() {
                return Err(ContentError::Contract(format!(
                    "{here}: a second `body` mesh (a model has one body skin)"
                )));
            }
        }
    }
    Ok(found.then_some(def))
}
