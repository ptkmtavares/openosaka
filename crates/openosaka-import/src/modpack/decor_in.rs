//! The room decorations of a mod (`decor/<slug>.toml` and `decor/<slug>.particles.toml`): their declarations, and which
//! models, clips and images of the private folders belong to one.

use super::build::{MODEL_COMPANIONS, in_file, is_particles, source_extension};
use super::install::ModSource;
use super::{places_in, reject};
use crate::Result;
use openosaka_content::Places;
use openosaka_content::mods::{MAX_DECORATION_BYTES, MAX_DECORATIONS, RoomDecoration, parse_decoration};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The decorations of a mod, before anything is converted.
#[derive(Default)]
pub(super) struct Decorations {
    /// By slug. That of a particle file has only its name and model until the file is converted.
    pub(super) declared: BTreeMap<String, RoomDecoration>,
    /// The declaration of each as the layer holds it, by slug; none for a particle file.
    pub(super) texts: HashMap<String, Vec<u8>>,
    /// The particle files with their slugs.
    pub(super) particles: Vec<(String, String)>,
    /// The model of each clip of a decoration, by the clip's path.
    pub(super) clips: HashMap<String, String>,
    /// The paths of the models of the decorations.
    models: HashSet<String>,
}

/// Reads the declarations among the `files` of the mod `id` and checks that each has its model and clips, and that every
/// file in a private folder has its decoration.
pub(super) fn read(id: &str, files: &[String], source: &mut ModSource, places: &Places) -> Result<Decorations> {
    let mut found = Decorations::default();
    for rel in files.iter().filter(|rel| rel.starts_with("decor/")) {
        let slug = rel
            .strip_prefix("decor/")
            .and_then(|s| s.rsplit_once('.'))
            .filter(|(slug, ext)| !slug.contains('/') && ext.eq_ignore_ascii_case("toml"))
            .map(|(slug, _)| slug)
            .ok_or_else(|| reject(format!("{rel}: expected decor/<slug>.toml or decor/<slug>.particles.toml")))?;
        let particles = is_particles(slug);
        let slug = if particles { &slug[..slug.len() - ".particles".len()] } else { slug };
        if found.declared.len() >= MAX_DECORATIONS {
            return Err(reject(format!("{rel}: a pack may contain at most {MAX_DECORATIONS} decorations")));
        }
        if found.declared.contains_key(slug) {
            return Err(reject(format!("{rel}: another file of decor/ declares the decoration `{id}:{slug}`")));
        }
        if particles {
            // Its declaration comes out of the conversion; until then only its name and model are needed.
            let decor =
                parse_decoration(id, slug, "position = [0, 0, 0]").map_err(|e| reject(format!("{rel}: {e}")))?;
            found.declared.insert(slug.to_owned(), decor);
            found.particles.push((rel.clone(), slug.to_owned()));
            continue;
        }
        let bytes = source.read(rel)?;
        if bytes.len() > MAX_DECORATION_BYTES {
            return Err(reject(format!("{rel}: declaration exceeds {MAX_DECORATION_BYTES} bytes")));
        }
        let text = String::from_utf8(bytes).map_err(|_| reject(format!("{rel}: not UTF-8")))?;
        let text = places_in::into_decoration(text, places).map_err(|e| in_file(rel, e))?;
        let decor = parse_decoration(id, slug, &text).map_err(|e| reject(format!("{rel}: {e}")))?;
        let model_stem = format!("models/{}", decor.model);
        let shapes_stem = format!("{model_stem}.shapes");
        let models: Vec<_> = files
            .iter()
            .filter(|path| {
                source_extension(path, &model_stem, "glb")
                    || source_extension(path, &model_stem, "gltf")
                    || source_extension(path, &shapes_stem, "toml")
            })
            .collect();
        if models.len() != 1 {
            return Err(reject(format!(
                "{rel}: expected exactly one companion model {model_stem}.glb, .gltf or .shapes.toml"
            )));
        }
        found.models.insert(models[0].clone());
        if let Some(cycle) = &decor.animation {
            for variant in &cycle.variants {
                let stem = format!("anims/{}", variant.clip);
                let clips: Vec<_> = files.iter().filter(|path| source_extension(path, &stem, "glb")).collect();
                if clips.len() != 1 {
                    return Err(reject(format!(
                        "{rel}: expected exactly one animation {stem}.glb for {}",
                        decor.model
                    )));
                }
                found.clips.insert(clips[0].clone(), decor.model.clone());
            }
        }
        found.declared.insert(slug.to_owned(), decor);
        found.texts.insert(slug.to_owned(), text.into_bytes());
    }
    for rel in files {
        for prefix in ["models/openosaka-mod/", "anims/openosaka-mod/", "textures/openosaka-mod/"] {
            if rel.to_ascii_lowercase().starts_with(prefix) {
                let owned = found.declared.values().any(|decor| {
                    found.models.contains(rel)
                        || found.clips.contains_key(rel)
                        || (prefix == "textures/openosaka-mod/"
                            && rel.starts_with(&format!("textures/{}/", decor.model)))
                        || (prefix == "models/openosaka-mod/"
                            && decor
                                .model
                                .rsplit_once('/')
                                .is_some_and(|(parent, _)| rel.starts_with(&format!("models/{parent}/")))
                            && rel.rsplit_once('.').is_some_and(|(_, ext)| {
                                MODEL_COMPANIONS.iter().any(|candidate| ext.eq_ignore_ascii_case(candidate))
                            }))
                });
                if !owned {
                    return Err(reject(format!("{rel}: private resource has no matching decoration in this pack")));
                }
            }
        }
    }
    Ok(found)
}
