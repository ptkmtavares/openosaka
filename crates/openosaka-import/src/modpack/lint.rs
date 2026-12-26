//! What `mod build` warns about without refusing: a new resource that nothing names, a clip track on a node that no model
//! has (both load and then do nothing, which is how a misspelled name shows), a clip that moves a model of the mod on its
//! own track while it poses her, a node a rig patch moves whose position a clip writes, a removed base item, which ties
//! the saves made with the mod to it, and a sound that clips or stands out (`levels`).

use openosaka_content::anim::{ScalarTrack, decode_glb_anim};
use openosaka_content::model::{ModelAsset, NodeReference};
use openosaka_content::mods::RoomDecoration;
use openosaka_content::patch::PATCH_SUFFIXES;
use openosaka_content::{ContentStore, TargetKind};
use openosaka_rules::stage::Operation;
use openosaka_rules::{Ruleset, node_lookup_name, scene_node_names};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

/// What the models of a layer hold, as [`super::build`] assembled them.
#[derive(Debug, Default)]
pub(super) struct ProvidedModels {
    /// The node names of each model the mod provides or patches, by lowercase model name.
    pub nodes: HashMap<String, HashSet<String>>,
    /// Where the parent of each transform of the mod's own models rests (`parent_places`); the actor model is left out.
    pub places: HashMap<String, [f32; 3]>,
    /// `(rig patch, node)` for every node whose rest position a rig patch of the mod changes.
    pub moved: Vec<(String, String)>,
    /// The lowercase logical names of the textures their materials use.
    pub textures: HashSet<String>,
    /// `shaders/<name>` of the effects their materials name.
    pub effects: HashSet<String>,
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
    warnings.extend(carried_tracks(layer, &outputs));
    warnings.extend(snapping_nodes(layer, &outputs));
    warnings.extend(removed_items(layer));
    warnings.extend(super::levels::warnings(layer, &outputs));
    warnings
}

/// Nodes a rig patch moves whose position a clip of the earlier layers writes: the clip puts the node back where its key
/// says while it plays. A clip the mod replaces does not count. One warning per node, naming the first such clip.
fn snapping_nodes(layer: &Layer<'_>, outputs: &[&str]) -> Vec<String> {
    let mut pending: Vec<&(String, String)> = layer.models.moved.iter().collect();
    if pending.is_empty() {
        return Vec::new();
    }
    let mut clips = layer.store.list_prefix("anims/");
    clips.sort_unstable();
    let mut warnings = Vec::new();
    for logical in clips {
        if pending.is_empty() {
            break;
        }
        if outputs.iter().any(|output| output.eq_ignore_ascii_case(logical)) {
            continue;
        }
        let Some(clip) = logical.strip_prefix("anims/").and_then(|group| layer.store.load_anim(group).ok()) else {
            continue;
        };
        pending.retain(|(rig, node)| {
            // Components 0 to 2 are the translation.
            let writes = clip.tracks.iter().any(|track| {
                track.target_kind == TargetKind::Node
                    && track.component < 3
                    && node_lookup_name(&track.target) == node_lookup_name(node)
            });
            if writes {
                warnings.push(format!(
                    "mod `{}`: `{rig}` moves `{node}`, whose position `{logical}` animates: the node snaps back to the \
                     clip's position while such a clip plays",
                    layer.id
                ));
            }
            !writes
        });
    }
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
    let used: HashSet<String> = named
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .chain(layer.models.textures.iter().cloned())
        .chain(layer.models.effects.iter().cloned())
        .collect();
    let mut warnings = Vec::new();
    for &logical in outputs {
        let Some((directory, name)) = logical.split_once('/') else { continue };
        let why = match directory {
            "textures" => "no model material and no rule names this new texture",
            "sounds" => "no `audio_event` or `ambience` plays this new sound",
            "anims" => "no action or rule names this new clip",
            "models" if !is_patch(name) => "no `item_model`, model set or decoration names this new model",
            "ui" => "the game reads no image of this name",
            "shaders" => "no model material and no `screen_effect` rule names this shader",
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

/// How far from her root her hands get, on the floor plan and above the floor, in room units: the reach of her arms
/// from a crouch to over her head.
const REACH: f32 = 75.0;
const REACH_HEIGHT: f32 = 150.0;

/// Where the parent of each transform of `model` rests, in room units, by the transform's name. Rotations and scales
/// above it are left out: item models have none over the parts they move.
pub(super) fn parent_places(model: &ModelAsset) -> impl Iterator<Item = (String, [f32; 3])> + '_ {
    model.nodes.iter().filter(|node| matches!(node.reference, NodeReference::Transform(_))).map(|node| {
        let mut place = [0.0f32; 3];
        let mut above = node.parent;
        while let Some(parent) = above.and_then(|index| model.nodes.get(index)) {
            if let NodeReference::Transform(index) = parent.reference
                && let Some(transform) = model.transforms.get(index)
            {
                for (sum, value) in place.iter_mut().zip(transform.scalars) {
                    *sum += value;
                }
            }
            above = parent.parent;
        }
        (node_lookup_name(&node.name).to_owned(), place)
    })
}

/// Clips of the mod that pose her and also carry a node of one of the mod's own models within her reach. The track places
/// the node in the room, so an object she holds leaves her fingers as soon as the pose, the model or her spot differ
/// from what the track was made for; a `wrapper` action hangs the node from her hand instead. A clip that does not
/// place her in the room is left alone: her spot is not known.
fn carried_tracks(layer: &Layer<'_>, outputs: &[&str]) -> Vec<String> {
    let mut warnings = Vec::new();
    if layer.models.places.is_empty() {
        return warnings;
    }
    let Ok(actor) = layer.store.load_model("OSAKA") else { return warnings };
    let actor: HashSet<&str> = scene_node_names(&actor).map(node_lookup_name).collect();
    for &logical in outputs {
        let Some(group) = logical.strip_prefix("anims/").filter(|group| !group.starts_with("openosaka-mod/")) else {
            continue;
        };
        let file = layer.staging.join(format!("{logical}.glb"));
        let Some(clip) = std::fs::read(file).ok().and_then(|bytes| decode_glb_anim(group, &bytes).ok()) else {
            continue;
        };
        let nodes = || clip.tracks.iter().filter(|track| track.target_kind == TargetKind::Node);
        // Components 0 to 2 are the translation.
        let translation = |target: &str| -> [Option<&ScalarTrack>; 3] {
            [0, 1, 2].map(|axis| nodes().find(|track| track.target == target && track.component == axis))
        };
        let root = translation("osakaRoot");
        if root.iter().all(Option::is_none) {
            continue;
        }
        let moved: BTreeSet<&str> = nodes()
            .filter(|track| track.component < 3 && !actor.contains(node_lookup_name(&track.target)))
            // One held for the whole clip places a thing; one that changes carries it.
            .filter(|track| changes(track))
            .map(|track| track.target.as_str())
            .filter(|&target| {
                let Some(place) = layer.models.places.get(node_lookup_name(target)) else { return false };
                let tracks = translation(target);
                let mut frames = tracks.iter().flatten().flat_map(|track| {
                    track.segments.iter().scan(0.0, |start, segment| {
                        let frame = *start;
                        *start += segment.duration;
                        Some(frame)
                    })
                });
                frames.any(|frame| {
                    let at =
                        |tracks: [Option<&ScalarTrack>; 3]| tracks.map(|track| track.map_or(0.0, |t| value(t, frame)));
                    let (thing, her) = (at(tracks), at(root));
                    let height = place[1] + thing[1];
                    (place[0] + thing[0] - her[0]).hypot(place[2] + thing[2] - her[2]) <= REACH
                        && (0.0..=REACH_HEIGHT).contains(&height)
                })
            })
            .collect();
        if !moved.is_empty() {
            let moved: Vec<String> = moved.iter().map(|name| format!("`{name}`")).collect();
            warnings.push(format!(
                "mod `{}`: `{logical}` poses her and moves {} within her reach on a track of its own; an object in her \
                 hand drifts from her fingers that way, so hang it from a hand node with a `wrapper` action (ignore \
                 this for a thing she does not hold)",
                layer.id,
                moved.join(", ")
            ));
        }
    }
    warnings
}

/// Whether the value of `track` differs anywhere in the clip.
fn changes(track: &ScalarTrack) -> bool {
    let start = track.segments.first().map_or(0.0, |segment| segment.base);
    track.segments.iter().any(|segment| segment.delta != 0.0 || segment.base != start)
}

/// The value of `track` at `frame`.
fn value(track: &ScalarTrack, frame: f32) -> f32 {
    let mut start = 0.0;
    let mut last = 0.0;
    for segment in &track.segments {
        if frame < start + segment.duration {
            return segment.base + segment.delta * ((frame - start) / segment.duration);
        }
        start += segment.duration;
        last = segment.base + segment.delta;
    }
    last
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
    PATCH_SUFFIXES.iter().any(|suffix| lower.ends_with(suffix))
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
