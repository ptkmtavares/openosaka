//! Mod patches over an already decoded [`ModelAsset`]: `models/<NAME>.rig.toml` moves, hides and adds nodes,
//! `models/<NAME>.meshes.glb` replaces whole meshes and `models/<NAME>.materials.toml` edits materials by name. A layer
//! applies them in that order. The scene never sees a patch, only the merged model.

use crate::contract::validate_model;
pub use crate::rig::{RigPatch, apply_rig_patch};
use crate::shader::parse_maps;
use crate::{ContentError, GeometryDef, MaterialDef, ModelAsset, Result, SubmeshDef, TextureRecord};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// The endings that mark a resource under `models/` as a patch of the model before them, lowercase and in the order a
/// layer applies them: `<MODEL>.rig` (a `.toml`), `<MODEL>.meshes` (a `.glb`) and `<MODEL>.materials` (a `.toml`).
pub const PATCH_SUFFIXES: [&str; 3] = [".rig", ".meshes", ".materials"];

/// Words for a patch-added texture record; their roles are unknown. Source: HGM texture table.
const TEXTURE_RECORD_FIELDS: [u32; 6] = [2, 2, 2, 0, 0, 0];

/// One `[[material]]` entry of `models/<NAME>.materials.toml`; it applies to every material of the model named
/// `name` (a skinned material cloned per bone palette shares its name).
///
/// The renderer reads a material's transparency only from `rgba[3]`: the blend flag is `rgba[3] != 1` and the
/// transparency is `1 - rgba[3]` (`openosaka-scene` `source_material_owner`). The patch therefore has no separate
/// transparency key: `alpha` sets `rgba[3]`, after `rgba` when both are given.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialPatch {
    /// Name of the material or materials the entry applies to.
    pub name: String,
    /// Replacement RGBA color, applied before `alpha`.
    pub rgba: Option<[f32; 4]>,
    /// Replacement alpha, written to `rgba[3]`.
    pub alpha: Option<f32>,
    /// `textures/<name>` of the mod or the base; the caller checks that it exists.
    pub texture: Option<String>,
    /// The shader that draws the material, `<mod>--<slug>` of this mod or an earlier one; the build checks that it exists.
    pub effect: Option<String>,
    /// The textures the shader reads beside the material's own, each as `texture`.
    pub maps: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialsFile {
    #[serde(default)]
    material: Vec<MaterialPatch>,
}

impl MaterialPatch {
    /// Parses and validates a whole `materials.toml`.
    pub fn parse(text: &str) -> Result<Vec<Self>> {
        let file: MaterialsFile =
            toml::from_str(text).map_err(|e| ContentError::Format(format!("materials patch: {e}")))?;
        for patch in &file.material {
            patch.validate()?;
        }
        Ok(file.material)
    }

    /// The texture's logical name without the `textures/` prefix.
    pub fn texture_logical(&self) -> Option<&str> {
        self.texture.as_deref().and_then(|texture| texture.strip_prefix("textures/"))
    }

    /// The logical names of every texture the entry names, its own and its shader's, without the `textures/` prefix.
    pub fn textures(&self) -> impl Iterator<Item = &str> {
        let maps = self.maps.iter().flatten().filter_map(|map| map.strip_prefix("textures/"));
        self.texture_logical().into_iter().chain(maps)
    }

    fn validate(&self) -> Result<()> {
        let here = format!("materials patch `{}`", self.name);
        let unit = |value: f32| (0.0..=1.0).contains(&value);
        if self.name.is_empty() {
            return Err(ContentError::Contract("materials patch: a [[material]] has an empty name".to_owned()));
        }
        if let Some(rgba) = self.rgba
            && (!rgba.iter().all(|v| v.is_finite()) || !unit(rgba[3]))
        {
            return Err(ContentError::Contract(format!("{here}: rgba must be finite with alpha in 0..=1")));
        }
        if let Some(alpha) = self.alpha
            && !unit(alpha)
        {
            return Err(ContentError::Contract(format!("{here}: alpha {alpha} is not in 0..=1")));
        }
        if let Some(texture) = &self.texture {
            match texture.strip_prefix("textures/") {
                Some(rest) if !rest.is_empty() && !rest.contains(['/', '\\']) => {}
                _ => {
                    return Err(ContentError::Contract(format!(
                        "{here}: texture {texture:?} must be `textures/<name>`"
                    )));
                }
            }
        }
        if self.effect.as_deref() == Some("") {
            return Err(ContentError::Contract(format!("{here}: effect is empty")));
        }
        if let Some(maps) = &self.maps {
            parse_maps(&here, maps)?;
        }
        Ok(())
    }
}

/// Applies a `materials.toml` to `model`. Textures are not looked up (a model knows nothing of the store): the
/// loader checks them with [`MaterialPatch::textures`] before applying. Nothing changes on error.
pub fn apply_material_patch(model: &mut ModelAsset, toml: &str) -> Result<()> {
    apply_material_patches(model, &MaterialPatch::parse(toml)?)
}

/// [`apply_material_patch`] for already parsed entries.
pub fn apply_material_patches(model: &mut ModelAsset, patches: &[MaterialPatch]) -> Result<()> {
    for patch in patches {
        if !model.materials.iter().any(|material| material.name == patch.name) {
            return Err(ContentError::Contract(format!(
                "{}: materials patch names {:?}, which is not a material of the model",
                model.name, patch.name
            )));
        }
    }
    for patch in patches {
        let texture = patch.texture_logical().map(|logical| texture_record(model, logical));
        for material in model.materials.iter_mut().filter(|material| material.name == patch.name) {
            if let Some(rgba) = patch.rgba {
                material.rgba = rgba;
            }
            if let Some(alpha) = patch.alpha {
                material.rgba[3] = alpha;
            }
            if let Some(effect) = &patch.effect {
                material.effect = Some(effect.clone());
            }
            if let Some(maps) = &patch.maps {
                material.maps = parse_maps(&patch.name, maps)?;
            }
            if let Some(index) = texture {
                let record = &model.textures[index];
                if let Some(logical) = &record.logical {
                    material.texture_name = Some(logical.clone());
                    material.resource.clone_from(logical);
                    material.source_resource.clone_from(&record.name);
                }
            }
        }
    }
    Ok(())
}

/// Returns the index of the matching texture record, creating one when needed.
fn texture_record(model: &mut ModelAsset, logical: &str) -> usize {
    if let Some(index) = model
        .textures
        .iter()
        .position(|record| record.logical.as_deref().is_some_and(|value| value.eq_ignore_ascii_case(logical)))
    {
        return index;
    }
    let mut name = logical.to_owned();
    while model.textures.iter().any(|record| record.name == name) {
        name.push('_');
    }
    model.textures.push(TextureRecord {
        name,
        filename: format!("{logical}.tga"),
        logical: Some(logical.to_owned()),
        fields: TEXTURE_RECORD_FIELDS,
    });
    model.textures.len() - 1
}

/// Replaces, for every mesh of `patch`, the submeshes of the mesh of `base` with the same name. The patch's
/// geometries, materials and texture records the new submeshes use are brought in and reindexed; a material equal
/// to one of `base` is reused. What the replaced submeshes alone used (their old geometries and materials) is
/// dropped. Everything else of `patch` (nodes, transforms, other materials) is ignored; a mesh `base` lacks is an
/// error, as only a rig patch adds meshes ([`apply_rig_patch`]).
///
/// The patch must satisfy [`validate_model`] on its own and its palette bones must be joints of `base` (checked
/// when `base` carries its own skeleton, see [`validate_model`]); a material of the same name as one still used by
/// another mesh, or a texture record of the same name with other content, is a conflict. Nothing changes on error,
/// and the caller validates the merged model.
pub fn apply_mesh_patch(base: &mut ModelAsset, patch: &ModelAsset) -> Result<()> {
    let here = format!("{} <- {}", base.name, patch.name);
    validate_model(patch)?;
    let targets = patch_targets(base, patch, &here)?;
    let (used_materials, used_geometries) = patch_resources(patch, &targets);
    check_patch_joints(base, patch, &used_materials, &here)?;
    let replaced: HashSet<usize> = targets.iter().map(|&(_, b)| b).collect();
    let (kept_materials, kept_geometries) = kept_resources(base, &replaced);
    let (material_map, new_materials) = map_materials(base, patch, &used_materials, &kept_materials, &here)?;
    let new_records = new_texture_records(base, patch, &used_materials, &here)?;
    let geometry_map = map_geometries(base, patch, &used_geometries, &kept_geometries, &here)?;

    // Nothing can fail from here on.
    let (old_materials, old_geometries): (HashSet<usize>, HashSet<usize>) =
        replaced.iter().flat_map(|&i| &base.meshes[i].submeshes).map(|s| (s.material_index, s.geometry_index)).unzip();
    base.textures.extend(new_records);
    base.materials.extend(new_materials);
    base.geometries.extend(used_geometries.iter().map(|&i| patch.geometries[i].clone()));
    for &(patch_index, base_index) in &targets {
        base.meshes[base_index].submeshes = patch.meshes[patch_index]
            .submeshes
            .iter()
            .map(|submesh| SubmeshDef {
                material: submesh.material.clone(),
                geometry: submesh.geometry.clone(),
                material_index: material_map[&submesh.material_index],
                geometry_index: geometry_map[&submesh.geometry_index],
            })
            .collect();
    }

    compact_resources(base, &old_materials, &old_geometries);
    Ok(())
}

fn patch_targets(base: &ModelAsset, patch: &ModelAsset, here: &str) -> Result<Vec<(usize, usize)>> {
    let mut targets = Vec::with_capacity(patch.meshes.len());
    for (patch_index, mesh) in patch.meshes.iter().enumerate() {
        let Some(base_index) = base.meshes.iter().position(|m| m.name == mesh.name) else {
            return Err(ContentError::Contract(format!(
                "{here}: mesh {} is not a mesh of {}; a new mesh needs a [[mesh]] in the mod's rig patch",
                mesh.name, base.name
            )));
        };
        if mesh.submeshes.is_empty() {
            return Err(ContentError::Contract(format!("{here}: mesh {} has no submeshes", mesh.name)));
        }
        if targets.iter().any(|&(_, b)| b == base_index) {
            return Err(ContentError::Contract(format!("{here}: mesh {} appears twice", mesh.name)));
        }
        targets.push((patch_index, base_index));
    }
    if targets.is_empty() {
        return Err(ContentError::Contract(format!("{here}: the patch has no meshes")));
    }
    Ok(targets)
}

/// Resource indices in first-use order.
fn patch_resources(patch: &ModelAsset, targets: &[(usize, usize)]) -> (Vec<usize>, Vec<usize>) {
    let (mut used_materials, mut used_geometries) = (Vec::new(), Vec::new());
    for &(patch_index, _) in targets {
        for submesh in &patch.meshes[patch_index].submeshes {
            if !used_materials.contains(&submesh.material_index) {
                used_materials.push(submesh.material_index);
            }
            if !used_geometries.contains(&submesh.geometry_index) {
                used_geometries.push(submesh.geometry_index);
            }
        }
    }
    (used_materials, used_geometries)
}

fn check_patch_joints(base: &ModelAsset, patch: &ModelAsset, materials: &[usize], here: &str) -> Result<()> {
    let joints: HashSet<&str> =
        base.transforms.iter().filter(|t| t.bind_tail.is_some()).map(|t| t.name.as_str()).collect();
    if !joints.is_empty() {
        for &index in materials {
            let material = &patch.materials[index];
            if let Some(bone) = material.bone_names.iter().find(|bone| !joints.contains(bone.as_str())) {
                return Err(ContentError::Contract(format!(
                    "{here}: material {}: bone {bone} is not a skin joint of {}",
                    material.name, base.name
                )));
            }
        }
    }
    Ok(())
}

fn kept_resources(base: &ModelAsset, replaced: &HashSet<usize>) -> (HashSet<usize>, HashSet<usize>) {
    let (mut kept_materials, mut kept_geometries) = (HashSet::new(), HashSet::new());
    for (_, mesh) in base.meshes.iter().enumerate().filter(|(i, _)| !replaced.contains(i)) {
        for submesh in &mesh.submeshes {
            kept_materials.insert(submesh.material_index);
            kept_geometries.insert(submesh.geometry_index);
        }
    }
    (kept_materials, kept_geometries)
}

fn map_materials(
    base: &ModelAsset,
    patch: &ModelAsset,
    used_materials: &[usize],
    kept_materials: &HashSet<usize>,
    here: &str,
) -> Result<(HashMap<usize, usize>, Vec<MaterialDef>)> {
    let mut material_map = HashMap::new();
    let mut new_materials: Vec<MaterialDef> = Vec::new();
    for &index in used_materials {
        let material = &patch.materials[index];
        if let Some(at) = base.materials.iter().position(|m| m == material) {
            material_map.insert(index, at);
            continue;
        }
        if base.materials.iter().enumerate().any(|(i, m)| m.name == material.name && kept_materials.contains(&i)) {
            return Err(ContentError::Contract(format!(
                "{here}: material {} differs from the material of that name that other meshes of {} still use; \
                 change it with a materials patch instead",
                material.name, base.name
            )));
        }
        material_map.insert(index, base.materials.len() + new_materials.len());
        new_materials.push(material.clone());
    }
    Ok((material_map, new_materials))
}

fn new_texture_records(
    base: &ModelAsset,
    patch: &ModelAsset,
    used_materials: &[usize],
    here: &str,
) -> Result<Vec<TextureRecord>> {
    let mut new_records: Vec<TextureRecord> = Vec::new();
    for &index in used_materials {
        let Some(record) = patch.textures.iter().find(|r| r.name == patch.materials[index].source_resource) else {
            continue;
        };
        match base.textures.iter().find(|r| r.name == record.name) {
            Some(existing) if existing == record => {}
            Some(_) => {
                return Err(ContentError::Contract(format!(
                    "{here}: texture record {} differs from the record of that name in {}",
                    record.name, base.name
                )));
            }
            None if new_records.contains(record) => {}
            None => new_records.push(record.clone()),
        }
    }
    Ok(new_records)
}

fn map_geometries(
    base: &ModelAsset,
    patch: &ModelAsset,
    used_geometries: &[usize],
    kept_geometries: &HashSet<usize>,
    here: &str,
) -> Result<HashMap<usize, usize>> {
    let mut geometry_map = HashMap::new();
    for &index in used_geometries {
        let name = &patch.geometries[index].name;
        if base.geometries.iter().enumerate().any(|(i, g)| g.name == *name && kept_geometries.contains(&i)) {
            return Err(ContentError::Contract(format!(
                "{here}: geometry {name} has the name of a geometry other meshes of {} still use",
                base.name
            )));
        }
        geometry_map.insert(index, base.geometries.len() + geometry_map.len());
    }
    Ok(geometry_map)
}

fn compact_resources(base: &mut ModelAsset, old_materials: &HashSet<usize>, old_geometries: &HashSet<usize>) {
    let (mut used_material, mut used_geometry) = (HashSet::new(), HashSet::new());
    for submesh in base.meshes.iter().flat_map(|m| &m.submeshes) {
        used_material.insert(submesh.material_index);
        used_geometry.insert(submesh.geometry_index);
    }
    let material_remap = drop_unused(&mut base.materials, old_materials, &used_material);
    let geometry_remap = drop_unused::<GeometryDef>(&mut base.geometries, old_geometries, &used_geometry);
    for submesh in base.meshes.iter_mut().flat_map(|m| &mut m.submeshes) {
        submesh.material_index = material_remap[submesh.material_index];
        submesh.geometry_index = geometry_remap[submesh.geometry_index];
    }
}

/// Removes the `candidates` that are not in `used`; returns each old index's new index.
fn drop_unused<T>(items: &mut Vec<T>, candidates: &HashSet<usize>, used: &HashSet<usize>) -> Vec<usize> {
    let mut remap = Vec::with_capacity(items.len());
    let (mut old, mut kept) = (0, 0);
    items.retain(|_| {
        let keep = !candidates.contains(&old) || used.contains(&old);
        remap.push(kept);
        old += 1;
        kept += usize::from(keep);
        keep
    });
    remap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_patch_checks_values_and_texture_paths() {
        for (text, accepted) in [
            ("[[material]]\nname = 'body'\nalpha = 0.5", true),
            ("[[material]]\nname = 'body'\ntexture = 'textures/coat'", true),
            ("[[material]]\nname = ''", false),
            ("[[material]]\nname = 'body'\nalpha = 1.5", false),
            ("[[material]]\nname = 'body'\nrgba = [nan, 1.0, 1.0, 1.0]", false),
            ("[[material]]\nname = 'body'\ntexture = 'textures/../coat'", false),
            ("[[material]]\nname = 'body'\nunknown = 1", false),
            ("[[material]]\nname = 'body'\neffect = 'neon--glow'\nmaps = ['textures/a', 'textures/b']", true),
            ("[[material]]\nname = 'body'\neffect = ''", false),
            ("[[material]]\nname = 'body'\nmaps = ['a']", false),
            ("[[material]]\nname = 'body'\nmaps = ['textures/a', 'textures/b', 'textures/c']", false),
        ] {
            assert_eq!(MaterialPatch::parse(text).is_ok(), accepted, "{text}");
        }
    }
}
