//! What `mod build` warns about without refusing: a new resource that nothing names, a clip track on a node that no model
//! has (both load and then do nothing, which is how a misspelled name shows), a removed base item, which ties the
//! saves made with the mod to it, and a sound that clips or stands out (`levels`).

use openosaka_content::mods::RoomDecoration;
use openosaka_content::{ContentStore, TargetKind, anim::decode_glb_anim};
use openosaka_rules::stage::Operation;
use openosaka_rules::{Ruleset, node_lookup_name, scene_node_names};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// What the models of a layer hold, as [`super::build`] assembled them.
#[derive(Debug, Default)]
pub(super) struct ProvidedModels {
    /// The node names of each model the mod provides or patches, by lowercase model name.
    pub nodes: HashMap<String, HashSet<String>>,
    /// The lowercase logical names of the textures their materials use.
    pub textures: HashSet<String>,
    /// Why the TV shop could not draw a model as an item's, by lowercase model name.
    pub shop_problems: HashMap<String, String>,
}

/// One built layer with what it was built on.
pub(super) struct Layer<'a> {
    pub id: &'a str,
    /// The content of the layers before this one.
    pub store: &'a ContentStore,
    /// The rules with this mod's files.
    pub ruleset: &'a Ruleset,
    pub staging: &'a Path,
    pub outputs: &'a [(String, &'static str)],
    pub models: &'a ProvidedModels,
    pub decorations: &'a BTreeMap<String, RoomDecoration>,
}

/// The warnings of a layer, in the order of its resources.
pub(super) fn warnings(layer: &Layer<'_>) -> Vec<String> {
    let mut outputs: Vec<&str> = layer.outputs.iter().map(|(logical, _)| logical.as_str()).collect();
    outputs.sort_unstable();
    let mut warnings = unused(layer, &outputs);
    warnings.extend(dead_tracks(layer, &outputs));
    warnings.extend(removed_items(layer));
    warnings.extend(super::levels::warnings(layer, &outputs));
    warnings
}

/// Items of the base content the mod removes. A save made while the mod is on has no record of such an item, and the game
/// refuses a save that lacks one of its own items.
fn removed_items(layer: &Layer<'_>) -> impl Iterator<Item = String> {
    let kept = &layer.ruleset.tables().items;
    let mut removed: Vec<&str> = layer
        .ruleset
        .touches()
        .iter()
        .filter(|touch| touch.owner == layer.id && touch.operation == Operation::Remove && touch.kind == "item")
        .map(|touch| touch.name.as_str())
        .filter(|name| Ruleset::builtin().tables().items.iter().any(|item| item.name == *name))
        .filter(|name| !kept.iter().any(|item| item.name == *name))
        .collect();
    removed.sort_unstable();
    removed.dedup();
    removed.into_iter().map(|name| {
        format!(
            "mod `{}`: removes the base item `{name}`: a save made while this mod is on has no record of it, and the game \
             refuses that save without the mod",
            layer.id
        )
    })
}

/// New resources that no material, rule, decoration or catalog names. A file with the name of a resource the earlier
/// layers hold replaces it, and a mesh or material patch changes a model, so neither counts.
fn unused(layer: &Layer<'_>, outputs: &[&str]) -> Vec<String> {
    let mut named = layer.ruleset.named_resources();
    for decor in layer.decorations.values() {
        named.push(format!("models/{}", decor.model));
        for variant in decor.animation.iter().flat_map(|cycle| &cycle.variants) {
            named.push(format!("anims/{}", variant.clip));
        }
    }
    let used: HashSet<String> =
        named.iter().map(|name| name.to_ascii_lowercase()).chain(layer.models.textures.iter().cloned()).collect();
    let mut warnings = Vec::new();
    for &logical in outputs {
        let Some((directory, name)) = logical.split_once('/') else { continue };
        let why = match directory {
            "textures" => "no model material and no rule names this new texture",
            "sounds" => "no `audio_event` or `ambience` plays this new sound",
            "anims" => "no action or rule names this new clip",
            "models" if !is_patch(name) => "no `item_model`, model set or decoration names this new model",
            "ui" => "the game reads no image of this name",
            _ => continue,
        };
        // The resources of a decoration are private to it, and `write_layer` already refuses one no decoration owns.
        if name.starts_with("openosaka-mod/")
            || layer.store.canonical_name(logical).is_some()
            || used.contains(&logical.to_ascii_lowercase())
        {
            continue;
        }
        let why = match name.strip_prefix("sticker_").filter(|_| directory == "ui") {
            Some(item) => format!("no item is named `{item}`, so the menu never shows it"),
            None => why.to_owned(),
        };
        let prefix = format!("{directory}/");
        let candidates = layer
            .store
            .list_prefix(&prefix)
            .into_iter()
            .filter(|candidate| !is_patch(candidate))
            .chain(named.iter().map(String::as_str).filter(|candidate| candidate.starts_with(&prefix)));
        warnings.push(format!("mod `{}`: `{logical}`: {why}{}", layer.id, suggestion(logical, candidates)));
    }
    warnings
}

/// Node tracks of the mod's clips that no model has a node for. A track the replaced clip drives too is not reported.
fn dead_tracks(layer: &Layer<'_>, outputs: &[&str]) -> Vec<String> {
    let mut known: Option<HashSet<String>> = None;
    let mut warnings = Vec::new();
    for &logical in outputs {
        // A decoration's clip is checked against its own model, which refuses such a track.
        let Some(group) = logical.strip_prefix("anims/").filter(|group| !group.starts_with("openosaka-mod/")) else {
            continue;
        };
        let file = layer.staging.join(format!("{logical}.glb"));
        // `anim_glb` proved the clip decodes.
        let Some(clip) = std::fs::read(file).ok().and_then(|bytes| decode_glb_anim(group, &bytes).ok()) else {
            continue;
        };
        let replaced = layer.store.load_anim(group).ok();
        let mut targets: Vec<&str> = clip
            .tracks
            .iter()
            .filter(|track| track.target_kind == TargetKind::Node)
            .map(|track| track.target.as_str())
            .filter(|target| !replaced.iter().flat_map(|clip| &clip.tracks).any(|track| track.target == *target))
            .collect();
        targets.sort_unstable();
        targets.dedup();
        if targets.is_empty() {
            continue;
        }
        let nodes = known.get_or_insert_with(|| all_nodes(layer));
        for target in targets {
            if !nodes.contains(node_lookup_name(target)) {
                let candidates = nodes.iter().map(String::as_str);
                warnings.push(format!(
                    "mod `{}`: `{logical}` moves `{target}`, a node no model has, so that track does nothing{}",
                    layer.id,
                    suggestion(target, candidates)
                ));
            }
        }
    }
    warnings
}

/// The node names of every model: those of the mod, then those of the layers before it. A model that does not load is
/// left to the checks that need it.
fn all_nodes(layer: &Layer<'_>) -> HashSet<String> {
    let mut nodes: HashSet<String> =
        layer.models.nodes.values().flatten().map(|name| node_lookup_name(name).to_owned()).collect();
    nodes.extend(layer.ruleset.tables().catalog.props.iter().map(|prop| node_lookup_name(&prop.element).to_owned()));
    for name in layer.store.list_prefix("models/").into_iter().filter_map(|logical| logical.strip_prefix("models/")) {
        if is_patch(name) || layer.models.nodes.contains_key(&name.to_ascii_lowercase()) {
            continue;
        }
        if let Ok(model) = layer.store.load_model(name) {
            nodes.extend(scene_node_names(&model).map(|name| node_lookup_name(name).to_owned()));
        }
    }
    nodes
}

fn is_patch(logical: &str) -> bool {
    let lower = logical.to_ascii_lowercase();
    lower.ends_with(".meshes") || lower.ends_with(".materials")
}

/// ` (did you mean `x`?)` for the candidate closest to `name`, when it is close enough to be a slip of the pen.
pub(super) fn suggestion<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> String {
    let file = name.rsplit('/').next().unwrap_or(name).len();
    let limit = (file / 3).clamp(1, 3);
    candidates
        .filter(|candidate| *candidate != name)
        .map(|candidate| (distance(name, candidate), candidate))
        .filter(|&(distance, _)| distance <= limit)
        .min()
        .map_or_else(String::new, |(_, candidate)| format!(" (did you mean `{candidate}`?)"))
}

/// The edit distance between two names, ignoring ASCII case.
fn distance(a: &str, b: &str) -> usize {
    let b = b.as_bytes();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let replaced = diagonal + usize::from(!x.eq_ignore_ascii_case(y));
            diagonal = row[j + 1];
            row[j + 1] = replaced.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_near_name_is_suggested() {
        let names = ["anims/osakaWalk04", "anims/osakaStand01"];
        assert_eq!(suggestion("anims/osakaWalk4", names.into_iter()), " (did you mean `anims/osakaWalk04`?)");
        assert_eq!(suggestion("anims/probe", names.into_iter()), "");
    }
}
