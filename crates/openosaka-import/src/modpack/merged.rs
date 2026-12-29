//! The models a mod replaces or patches, merged the way the runtime merges them and checked before the layer is
//! accepted.

use super::lint::ProvidedModels;
use super::{reject, shader_in};
use crate::Result;
use openosaka_content::contract::{validate_model, validate_osaka_model, validate_shop_model};
use openosaka_content::model::{NO_TEXTURE, decode_glb_model};
use openosaka_content::patch::{
    MaterialPatch, PATCH_SUFFIXES, RigPatch, apply_material_patches, apply_mesh_patch, apply_rig_patch,
};
use openosaka_content::{ContentError, ContentStore, ModelAsset};
use openosaka_rules::scene_node_names;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// Whether `text` ends with `suffix`, ignoring ASCII case.
pub(super) fn ends_with_ci(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len() && text.as_bytes()[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// The model-level files a mod provides for one model, as logical names.
#[derive(Default)]
struct Touched {
    /// The model's name as the mod spells it.
    name: String,
    full: Option<String>,
    rig: Option<String>,
    meshes: Option<String>,
    materials: Option<String>,
}

/// What another model may take from OSAKA: the bones a garment binds and the texture records a material names.
struct Osaka {
    bones: HashSet<String>,
    textures: HashSet<String>,
}

impl Osaka {
    fn of(model: &ModelAsset) -> Self {
        Self {
            bones: model.transforms.iter().map(|t| t.name.clone()).collect(),
            textures: model.textures.iter().map(|record| record.name.clone()).collect(),
        }
    }
}

/// Models the mod replaces or patches, merged the way the runtime merges them (earlier layers first), and checked
/// against the model contract. A material's texture must be a record of the model or of OSAKA, with an image in the
/// content, as the game loads it. Garments (models without a skeleton of their own) must only name bones that OSAKA, as
/// merged by this mod, or the garment itself has.
pub(super) fn validate_models(
    store: &ContentStore,
    dir: &Path,
    outputs: &[(String, &'static str)],
) -> Result<ProvidedModels> {
    let mut touched: BTreeMap<String, Touched> = BTreeMap::new();
    let mut textures: HashSet<String> = HashSet::new();
    for (logical, _) in outputs {
        if let Some(texture) = logical.strip_prefix("textures/") {
            textures.insert(texture.to_ascii_lowercase());
        }
        let Some(rest) = logical.strip_prefix("models/") else { continue };
        let patch = PATCH_SUFFIXES.into_iter().find(|suffix| ends_with_ci(rest, suffix));
        let model = patch.map_or(rest, |suffix| &rest[..rest.len() - suffix.len()]);
        let entry = touched.entry(model.to_ascii_lowercase()).or_default();
        if entry.name.is_empty() {
            model.clone_into(&mut entry.name);
        }
        let slot = match patch {
            Some(".rig") => &mut entry.rig,
            Some(".meshes") => &mut entry.meshes,
            Some(_) => &mut entry.materials,
            None => &mut entry.full,
        };
        *slot = Some(logical.clone());
    }
    let texture_exists = |name: &str| {
        textures.contains(&name.to_ascii_lowercase()) || store.origin(&format!("textures/{name}")).is_some()
    };

    let mut provided = ProvidedModels::default();
    let mut osaka: Option<Osaka> = None;
    let earlier_osaka = |name: &str| {
        let model = store.load_model("OSAKA");
        model.map(|model| Osaka::of(&model)).map_err(|e| reject(format!("models/{name}: could not load OSAKA: {e}")))
    };
    let mut keys: Vec<&String> = touched.keys().collect();
    keys.sort_by_key(|key| key.as_str() != "osaka");
    for key in keys {
        let spec = &touched[key];
        let (model, moved) = assemble(store, dir, &texture_exists, spec)
            .map_err(|why| reject(format!("models/{}: {why}", spec.name)))?;
        if let Some(rig) = &spec.rig {
            provided.moved.extend(moved.into_iter().map(|node| (rig.clone(), node)));
        }
        provided.nodes.insert(key.clone(), scene_node_names(&model).map(str::to_owned).collect());
        if key != "osaka" {
            provided.add_object(&model);
        }
        if let Err(error) = validate_shop_model(&model) {
            provided.shop_problems.insert(key.clone(), error.to_string());
        }
        provided.textures.extend(
            model
                .textures
                .iter()
                .filter_map(|record| record.logical.as_deref())
                .map(|name| format!("textures/{}", name.to_ascii_lowercase())),
        );
        shader_in::check_effects(&spec.name, &model, outputs, store, &mut provided.effects)?;
        for (material, map) in
            model.materials.iter().flat_map(|material| material.maps.iter().map(move |map| (material, map)))
        {
            if !texture_exists(map) {
                return Err(reject(format!(
                    "models/{}: material `{}` has the map `textures/{map}`, which is missing from the mod and all earlier \
                     layers",
                    spec.name, material.name
                )));
            }
            provided.textures.insert(format!("textures/{}", map.to_ascii_lowercase()));
        }
        if key == "osaka" {
            osaka = Some(Osaka::of(&model));
        }
        // A decoration owns every texture it names, which the check of its own files proves.
        let shared = model.materials.iter().filter(|material| material.source_resource != NO_TEXTURE);
        for material in shared.filter(|_| !key.starts_with("openosaka-mod/")) {
            let resource = &material.source_resource;
            let why = match model.textures.iter().find(|record| &record.name == resource) {
                Some(record) => match record.logical.as_deref() {
                    Some(image) if image != NO_TEXTURE && !texture_exists(image) => {
                        format!("`textures/{image}` is missing from the mod and all earlier layers")
                    }
                    _ => continue,
                },
                None => {
                    if osaka.is_none() {
                        osaka = Some(earlier_osaka(&spec.name)?);
                    }
                    if osaka.as_ref().is_some_and(|osaka| osaka.textures.contains(resource)) {
                        continue;
                    }
                    "neither the model nor OSAKA has a texture of that name".to_owned()
                }
            };
            return Err(reject(format!(
                "models/{}: material `{}` names the texture `{resource}`, but {why}; embed the image as its \
                 `baseColorTexture`, or remove `extras.openosaka.resource`",
                spec.name, material.name
            )));
        }
        let own_skeleton = model.transforms.iter().any(|t| t.bind_tail.is_some());
        if own_skeleton || model.materials.iter().all(|m| m.bone_names.is_empty()) {
            continue;
        }
        if osaka.is_none() {
            osaka = Some(earlier_osaka(&spec.name)?);
        }
        let known = osaka.as_ref().map(|osaka| &osaka.bones);
        for material in &model.materials {
            let missing = material.bone_names.iter().find(|bone| {
                !known.is_some_and(|osaka| osaka.contains(bone.as_str()))
                    && !model.transforms.iter().any(|t| &t.name == *bone)
            });
            if let Some(bone) = missing {
                return Err(reject(format!(
                    "models/{}: material `{}` uses bone `{bone}`, which is absent from OSAKA and the model itself",
                    spec.name, material.name
                )));
            }
        }
    }
    Ok(provided)
}

/// The model as the runtime would load it with this mod on top, checked against the contract, and the nodes whose rest
/// position the mod's rig patch changed.
fn assemble(
    store: &ContentStore,
    dir: &Path,
    texture_exists: &dyn Fn(&str) -> bool,
    spec: &Touched,
) -> std::result::Result<(ModelAsset, Vec<String>), String> {
    let read = |logical: &str, ext: &str| {
        std::fs::read(dir.join(format!("{logical}.{ext}"))).map_err(|e| format!("{logical}.{ext}: {e}"))
    };
    let require = |logical: &str| {
        if texture_exists(logical) {
            Ok(())
        } else {
            Err(format!("texture `textures/{logical}` is missing from the mod and all earlier layers"))
        }
    };
    let mut model = match &spec.full {
        Some(logical) => decode_glb_model(&spec.name, &read(logical, "glb")?).map_err(|e| e.to_string())?,
        None => store.load_model(&spec.name).map_err(|e| match e {
            ContentError::Missing(_) => {
                format!("the mod modifies `{}`, which is absent from base content and all earlier mods", spec.name)
            }
            other => format!("cannot load the model from earlier layers: {other}"),
        })?,
    };
    let text = |logical: &str| String::from_utf8(read(logical, "toml")?).map_err(|e| e.to_string());
    let rig = match &spec.rig {
        Some(logical) => Some(RigPatch::parse(&text(logical)?).map_err(|e| e.to_string())?),
        None => None,
    };
    let moved = match &rig {
        Some(rig) => apply_rig_patch(&mut model, rig).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    if let Some(logical) = &spec.meshes {
        let patch =
            decode_glb_model(&format!("{}.meshes", model.name), &read(logical, "glb")?).map_err(|e| e.to_string())?;
        let known = model.textures.len();
        apply_mesh_patch(&mut model, &patch).map_err(|e| e.to_string())?;
        for name in model.textures[known..].iter().filter_map(|record| record.logical.as_deref()) {
            require(name)?;
        }
    }
    if let Some(rig) = &rig {
        rig.check_filled(&model).map_err(|e| e.to_string())?;
    }
    if let Some(logical) = &spec.materials {
        let patches = MaterialPatch::parse(&text(logical)?).map_err(|e| e.to_string())?;
        for name in patches.iter().flat_map(MaterialPatch::textures) {
            require(name)?;
        }
        apply_material_patches(&mut model, &patches).map_err(|e| e.to_string())?;
    }
    validate_model(&model).map_err(|e| e.to_string())?;
    if spec.name.eq_ignore_ascii_case("OSAKA") {
        validate_osaka_model(&model).map_err(|e| e.to_string())?;
    }
    Ok((model, moved))
}
