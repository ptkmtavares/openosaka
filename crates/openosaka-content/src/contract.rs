//! The model contract the scene relies on, checked wherever a model is assembled: the loader, and the
//! mod build for the layers it converts.

use crate::model::{
    GeometryDef, MAX_PALETTE_JOINTS, MaterialDef, MeshDef, SOURCE_TYPE_CLOTH_THREE_LANES, SOURCE_TYPE_CLOTH_TWO_LANES,
    SOURCE_TYPE_SKINNED, SubmeshDef,
};
use crate::physics::MAX_LOOSE_POINTS;
use crate::{ContentError, ModelAsset, Result};
use std::collections::HashSet;

/// The dynamic cloth source types the scene simulates with the vertex stride and influence lanes each reads: the two-lane
/// type has 56-byte vertices and the three-lane type 60-byte ones (`openosaka-scene` `secondary/cloth.rs`:
/// `TYPE6_STRIDE`/`TYPE6_LANES`, `TYPE7_STRIDE`/`TYPE7_LANES`; `DynamicCloth::new` refuses any other layout).
const CLOTH_LAYOUTS: [(u32, u32, u8); 2] =
    [(SOURCE_TYPE_CLOTH_TWO_LANES, 56, 2), (SOURCE_TYPE_CLOTH_THREE_LANES, 60, 3)];

/// The source type of the body material that the body skin of the collider world reads (`openosaka-scene`
/// `body_skin.rs`: `BODY_MATERIAL_TYPE`).
const BODY_TYPE: u32 = SOURCE_TYPE_SKINNED;
/// The vertex stride of the body geometry, four influence lanes (`BodySkin::new` refuses another stride).
const BODY_STRIDE: u32 = 64;

/// The 16 hair guide transforms OSAKA must define; the secondary-motion simulation drives them by name.
pub const HAIR_NAMES: [&str; 16] = [
    "hairMomiL",
    "hairMomiLm",
    "hairMomiLe",
    "hairMomiR",
    "hairMomiRm",
    "hairMomiRe",
    "hairBackLA",
    "hairBackLAe",
    "hairBackRA",
    "hairBackRAe",
    "hairBackLB",
    "hairBackLBe",
    "hairBackRB",
    "hairBackRBe",
    "hairBackC",
    "hairBackCe",
];

/// `osakaRoot` instance scale: `0x418547ae` pushed three times at `0042e5b7/5bc/5c1`; the HGM rest scale is 1.
pub const OSAKA_ROOT_SCALE: [f32; 3] = [16.66; 3];

/// Names OSAKA must define for the scene contract: the actor root, the cloth anchor and the 16 hair
/// guide nodes.
pub fn validate_osaka_model(model: &ModelAsset) -> Result<()> {
    for required in ["osakaRoot", "DynamicsBone"].into_iter().chain(HAIR_NAMES) {
        if !model.nodes.iter().any(|node| node.name == required) {
            return Err(ContentError::Contract(format!(
                "{}: required contract node {required} is missing",
                model.name
            )));
        }
    }
    Ok(())
}

/// What the scene and the renderer assume of any model, whether it came from the base or from patches:
///
/// - every submesh points at an existing material and geometry;
/// - a material's bone palette has at most `MAX_PALETTE_JOINTS` slots (the shader constant block);
/// - when the model carries its own skeleton (a transform with an inverse bind matrix) every palette bone is a
///   joint of it. A model without one is a garment: its bones are `external_bone` placeholders that bind OSAKA's
///   skeleton, so they cannot be checked here;
/// - a cloth material either lists no `groups` (the solver derives its links from the geometry's triangles, so there must be
///   one, and its vertices' indices must exist) or has one group per vertex of each geometry it draws, every target a
///   vertex of it and at least one link; it has at most [`MAX_LOOSE_POINTS`] vertices and its `dynamics_bone` is in its
///   palette (the solver cannot pin or move anything otherwise); a type 6 or 7 material (what the scene simulates as a
///   garment) has the vertex layout the solver reads: 56 bytes (two influences) and 60 bytes (three);
/// - the mesh named as the body skin has the 64-byte, four-influence vertices of the body material the collider world reads;
/// - the model's own physics descriptor, when it has one, refers only to what the model has (see
///   [`PhysicsDef::validate`](crate::physics::PhysicsDef::validate)).
pub fn validate_model(model: &ModelAsset) -> Result<()> {
    let name = &model.name;
    check_unique_names(name, "geometry", model.geometries.iter().map(|geometry| geometry.name.as_str()))?;
    check_unique_names(name, "mesh", model.meshes.iter().map(|mesh| mesh.name.as_str()))?;
    check_palettes(model)?;
    let body = crate::physics::effective(model).body_mesh.as_deref();
    for mesh in &model.meshes {
        for submesh in &mesh.submeshes {
            check_submesh(model, mesh, submesh, body)?;
        }
    }
    if let Some(physics) = &model.physics {
        physics.validate(model)?;
    }
    Ok(())
}

/// Names that patches, volumes and clips resolve must be unambiguous.
fn check_unique_names<'a>(model: &str, kind: &str, names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for item in names {
        if !seen.insert(item) {
            return Err(ContentError::Contract(format!("{model}: duplicate {kind} name {item:?}")));
        }
    }
    Ok(())
}

/// Palette size, dynamics bone and skin joints of every material.
fn check_palettes(model: &ModelAsset) -> Result<()> {
    let name = &model.name;
    let joints: HashSet<&str> =
        model.transforms.iter().filter(|t| t.bind_tail.is_some()).map(|t| t.name.as_str()).collect();
    for material in &model.materials {
        if material.bone_names.len() > MAX_PALETTE_JOINTS {
            return Err(ContentError::Contract(format!(
                "{name}/{}: palette of {} joints exceeds the {MAX_PALETTE_JOINTS}-joint limit",
                material.name,
                material.bone_names.len()
            )));
        }
        if let Some(cloth) = &material.cloth
            && !material.bone_names.contains(&cloth.dynamics_bone)
        {
            return Err(ContentError::Contract(format!(
                "{name}/{}: the cloth's dynamics bone {} is not in the material's palette (name a joint of the skin that some vertex weights, or the bone the garment hangs from)",
                material.name, cloth.dynamics_bone
            )));
        }
        if !joints.is_empty()
            && let Some(bone) = material.bone_names.iter().find(|bone| !joints.contains(bone.as_str()))
        {
            return Err(ContentError::Contract(format!(
                "{name}/{}: bone {bone} is not a skin joint of the model",
                material.name
            )));
        }
    }
    Ok(())
}

/// One submesh: its material and geometry exist, cloth and body strides match what the scene reads.
fn check_submesh(model: &ModelAsset, mesh: &MeshDef, submesh: &SubmeshDef, body: Option<&str>) -> Result<()> {
    let here = format!("{}/{}", model.name, mesh.name);
    let material = model.materials.get(submesh.material_index).ok_or_else(|| {
        ContentError::Contract(format!(
            "{here}: material index {} out of range ({} materials)",
            submesh.material_index,
            model.materials.len()
        ))
    })?;
    let geometry = model.geometries.get(submesh.geometry_index).ok_or_else(|| {
        ContentError::Contract(format!(
            "{here}: geometry index {} out of range ({} geometries)",
            submesh.geometry_index,
            model.geometries.len()
        ))
    })?;
    check_cloth(&here, material, geometry)?;
    if body.is_some_and(|body| body == mesh.name) && material.source_type == BODY_TYPE && geometry.stride != BODY_STRIDE
    {
        return Err(ContentError::Contract(format!(
            "{here}: the body skin reads {BODY_STRIDE}-byte vertices (four joint weights per vertex), {} ({}) has {} bytes: weight four joints per vertex, or set `extras.openosaka.influences` to 4 on the primitive",
            geometry.name, material.name, geometry.stride
        )));
    }
    Ok(())
}

/// The vertex count, stride, links and groups of a garment geometry.
fn check_cloth(here: &str, material: &MaterialDef, geometry: &GeometryDef) -> Result<()> {
    if material.cloth.is_some() && geometry.vertex_count as usize > MAX_LOOSE_POINTS {
        return Err(ContentError::Contract(format!(
            "{here}: cloth {} has {} vertices, at most {MAX_LOOSE_POINTS}",
            material.name, geometry.vertex_count
        )));
    }
    if let Some(&(_, stride, lanes)) = CLOTH_LAYOUTS.iter().find(|(kind, ..)| *kind == material.source_type)
        && geometry.stride != stride
    {
        return Err(ContentError::Contract(format!(
            "{here}: type {} cloth {} needs {stride}-byte vertices ({lanes} joint weights per vertex), {} has {} bytes: weight at most {lanes} joints per vertex, or set `extras.openosaka.influences` to {lanes} on the primitive",
            material.source_type, material.name, geometry.name, geometry.stride
        )));
    }
    let Some(cloth) = &material.cloth else { return Ok(()) };
    let linked = if cloth.groups.is_empty() {
        geometry.triangles_iter().any(|triangle| triangle.iter().all(|&index| index < geometry.vertex_count))
    } else {
        cloth.groups.iter().any(|group| !group.is_empty())
    };
    if !linked {
        return Err(ContentError::Contract(format!(
            "{here}: cloth {} has no link between vertices (`groups` lists no target and the geometry has no triangle to derive the links from)",
            material.name
        )));
    }
    if !cloth.groups.is_empty()
        && (cloth.groups.len() != geometry.vertex_count as usize
            || cloth.groups.iter().flatten().any(|&target| target >= geometry.vertex_count))
    {
        return Err(ContentError::Contract(format!(
            "{here}: cloth groups of {} do not match the {} vertices of {}",
            material.name, geometry.vertex_count, geometry.name
        )));
    }
    Ok(())
}
