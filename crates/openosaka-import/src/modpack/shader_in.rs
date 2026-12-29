//! The WGSL shaders of a mod (`shaders/<mod>--<slug>.wgsl`): their text, their names and count, and the materials that
//! name them. Whether one compiles is only known on the card that draws it.

use super::build::content_error;
use super::reject;
use crate::Result;
use openosaka_content::shader::{MAX_SHADERS, check_shader_source, is_shader_name};
use openosaka_content::{ContentStore, ModelAsset};

/// The directory of a mod's WGSL fragment shaders.
pub(super) const DIR: &str = "shaders";

/// Checks the text of `shaders/<stem>.wgsl`.
pub(super) fn check_text(stem: &str, bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| reject("not UTF-8"))?;
    check_shader_source(&format!("{DIR}/{stem}.wgsl"), text).map_err(content_error)
}

/// The shaders among `files` of the mod `id` are its own, and no more than [`MAX_SHADERS`].
pub(super) fn check_names(id: &str, files: &[String]) -> Result<()> {
    let names = files.iter().filter_map(|rel| Some((rel, rel.strip_prefix("shaders/")?)));
    for (count, (rel, name)) in names.enumerate() {
        if !name.rsplit_once('.').is_some_and(|(stem, _)| is_shader_name(stem, id)) {
            return Err(reject(format!(
                "{rel}: expected {DIR}/{id}--<slug>.wgsl, the slug in lowercase letters, digits, `-` and `_`"
            )));
        }
        if count >= MAX_SHADERS {
            return Err(reject(format!("{rel}: a mod may have at most {MAX_SHADERS} shaders")));
        }
    }
    Ok(())
}

/// Every effect a material of `model` names is a shader of the mod (`outputs`) or of an earlier layer; each is added to
/// `used` by its logical name.
pub(super) fn check_effects(
    name: &str,
    model: &ModelAsset,
    outputs: &[(String, &'static str)],
    store: &ContentStore,
    used: &mut std::collections::HashSet<String>,
) -> Result<()> {
    for material in &model.materials {
        let Some(effect) = &material.effect else {
            if material.maps.is_empty() {
                continue;
            }
            return Err(reject(format!(
                "models/{name}: material `{}` has `maps` but no `effect` to read them",
                material.name
            )));
        };
        let logical = format!("{DIR}/{effect}");
        if !outputs.iter().any(|(output, _)| *output == logical)
            && !store.mod_shaders().iter().any(|shader| shader.name == *effect)
        {
            return Err(reject(format!(
                "models/{name}: material `{}` has the effect `{effect}`, but `{logical}.wgsl` is in neither the mod \
                 nor an earlier layer",
                material.name
            )));
        }
        used.insert(logical);
    }
    Ok(())
}
