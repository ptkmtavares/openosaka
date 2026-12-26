//! What `mod build` warns about without refusing: a new resource that nothing names, a clip track on a node that no model
//! has or on a mesh, which has no transform (both load and then do nothing, which is how a misspelled name shows), a clip
//! that moves a model of the mod on its own track while it poses her, one that starts an object somewhere else without a
//! `visible` track, which the game glides there, a node a rig patch moves whose position a clip writes, an accessory hung
//! from `head`, a removed base item, which ties the saves made with the mod to it, and a sound that clips or stands out
//! (`levels`). What several files share is one warning that names them all.

use openosaka_content::anim::{ScalarTrack, decode_glb_anim};
use openosaka_content::model::{ModelAsset, NodeReference};
use openosaka_content::mods::RoomDecoration;
use openosaka_content::patch::PATCH_SUFFIXES;
use openosaka_content::{ClipGroup, ContentStore, TargetKind};
use openosaka_rules::stage::{Operation, Touch};
use openosaka_rules::tables::{AccessoryLook, ActionKindDef};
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
    /// The nodes of the mod's own models that are meshes without a transform; the actor model is left out.
    pub meshes: HashSet<String>,
    /// Where each transform of the mod's own models rests under its parent; the actor model is left out.
    pub rests: HashMap<String, [f32; 3]>,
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
    let clips = clips(layer, &outputs);
    let mut warnings = unused(layer, &outputs);
    warnings.extend(dead_tracks(layer, &clips));
    warnings.extend(carried_tracks(layer, &clips));
    warnings.extend(gliding_nodes(layer, &clips));
    warnings.extend(snapping_nodes(layer, &outputs));
    warnings.extend(accessories_on_the_head(layer));
    warnings.extend(removed_items(layer));
    warnings.extend(super::levels::warnings(layer, &outputs));
    warnings
}

/// The clips of the mod with their logical names. A decoration's clip is left out: it is checked against its own model.
fn clips<'a>(layer: &Layer<'_>, outputs: &[&'a str]) -> Vec<(&'a str, ClipGroup)> {
    let group = |logical: &'a str| logical.strip_prefix("anims/").filter(|group| !group.starts_with("openosaka-mod/"));
    outputs
        .iter()
        .filter_map(|&logical| {
            let bytes = std::fs::read(layer.staging.join(format!("{logical}.glb"))).ok()?;
            // `anim_glb` proved the clip decodes.
            Some((logical, decode_glb_anim(group(logical)?, &bytes).ok()?))
        })
        .collect()
}

/// The translation tracks of the node `target`, by axis. Components 0 to 2 are the translation.
fn translation<'c>(clip: &'c ClipGroup, target: &str) -> [Option<&'c ScalarTrack>; 3] {
    [0, 1, 2].map(|axis| {
        clip.tracks
            .iter()
            .find(|track| track.target_kind == TargetKind::Node && track.target == target && track.component == axis)
    })
}

/// `names`, each in backquotes, separated by commas.
fn quoted<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}

/// Nodes a rig patch moves whose position a clip of the earlier layers writes: the clip puts the node back where its key
/// says while it plays. A clip the mod replaces does not count. One warning per patch, with the first such clip of each
/// node.
fn snapping_nodes(layer: &Layer<'_>, outputs: &[&str]) -> Vec<String> {
    let mut pending: Vec<&(String, String)> = layer.models.moved.iter().collect();
    if pending.is_empty() {
        return Vec::new();
    }
    let mut clips = layer.store.list_prefix("anims/");
    clips.sort_unstable();
    let mut found: BTreeMap<&str, Vec<String>> = BTreeMap::new();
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
                found.entry(rig).or_default().push(format!("`{node}` (`{logical}`)"));
            }
            !writes
        });
    }
    found
        .into_iter()
        .map(|(rig, nodes)| {
            format!(
                "mod `{}`: `{rig}` moves nodes whose position clips animate: {}: a node snaps back to the clip's \
                 position while such a clip plays",
                layer.id,
                nodes.join(", ")
            )
        })
        .collect()
}

/// Items of the base content the mod removes. A save made while the mod is on has no record of such an item, and the game
/// refuses a save that lacks one of its own items.
fn removed_items(layer: &Layer<'_>) -> Option<String> {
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
    (!removed.is_empty()).then(|| {
        format!(
            "mod `{}`: removes {} of the base content: a save made while this mod is on has no record of what is \
             removed, and the game refuses that save without the mod",
            layer.id,
            quoted(removed)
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
    // The files without a near name, by what is wrong with them.
    let mut alike: Vec<([&str; 2], Vec<&str>)> = Vec::new();
    for &logical in outputs {
        let Some((directory, name)) = logical.split_once('/') else { continue };
        // For one file, and for several.
        let why = match directory {
            "textures" => [
                "no model material and no rule names this new texture",
                "no model material and no rule names these new textures",
            ],
            "sounds" => [
                "no `audio_event` or `ambience` plays this new sound",
                "no `audio_event` or `ambience` plays these new sounds",
            ],
            "anims" => ["no action or rule names this new clip", "no action or rule names these new clips"],
            "models" if !is_patch(name) => [
                "no `item_model`, model set or decoration names this new model",
                "no `item_model`, model set or decoration names these new models",
            ],
            "ui" => ["the game reads no image of this name", "the game reads no images of these names"],
            "shaders" => [
                "no model material and no `screen_effect` rule names this shader",
                "no model material and no `screen_effect` rule names these shaders",
            ],
            _ => continue,
        };
        // The resources of a decoration are private to it, and `write_layer` already refuses one no decoration owns.
        if name.starts_with("openosaka-mod/")
            || layer.store.canonical_name(logical).is_some()
            || used.contains(&logical.to_ascii_lowercase())
        {
            continue;
        }
        let prefix = format!("{directory}/");
        let candidates = layer
            .store
            .list_prefix(&prefix)
            .into_iter()
            .filter(|candidate| !is_patch(candidate))
            .chain(named.iter().map(String::as_str).filter(|candidate| candidate.starts_with(&prefix)));
        let near = suggestion(logical, candidates);
        if let Some(item) = name.strip_prefix("sticker_").filter(|_| directory == "ui") {
            warnings.push(format!(
                "mod `{}`: `{logical}`: no item is named `{item}`, so the menu never shows it{near}",
                layer.id
            ));
        } else if !near.is_empty() {
            warnings.push(format!("mod `{}`: `{logical}`: {}{near}", layer.id, why[0]));
        } else if let Some((_, files)) = alike.iter_mut().find(|(known, _)| *known == why) {
            files.push(logical);
        } else {
            alike.push((why, vec![logical]));
        }
    }
    warnings.extend(alike.into_iter().map(|([one, several], files)| {
        let why = if files.len() == 1 { one } else { several };
        format!("mod `{}`: {}: {why}", layer.id, quoted(files))
    }));
    warnings
}

/// Nodes the mod's clips drive that no model has, or that are a mesh without a transform. A track the replaced clip drives
/// too is not reported.
fn dead_tracks(layer: &Layer<'_>, clips: &[(&str, ClipGroup)]) -> Vec<String> {
    let mut driven: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (logical, clip) in clips {
        let replaced = logical.strip_prefix("anims/").and_then(|group| layer.store.load_anim(group).ok());
        let targets: BTreeSet<&str> = clip
            .tracks
            .iter()
            .filter(|track| track.target_kind == TargetKind::Node)
            .map(|track| track.target.as_str())
            .filter(|target| !replaced.iter().flat_map(|clip| &clip.tracks).any(|track| track.target == *target))
            .collect();
        for target in targets {
            driven.entry(target).or_default().push(logical);
        }
    }
    if driven.is_empty() {
        return Vec::new();
    }
    let (nodes, moving) = all_nodes(layer);
    let mut warnings = Vec::new();
    for (target, clips) in driven {
        let name = node_lookup_name(target);
        let (moves, does) =
            if clips.len() == 1 { ("moves", "that track does nothing") } else { ("move", "those tracks do nothing") };
        let why = if !nodes.contains(name) {
            format!("a node no model has, so {does}{}", suggestion(target, nodes.iter().map(String::as_str)))
        } else if layer.models.meshes.contains(name) && !moving.contains(name) {
            format!("a mesh with no transform of its own, so {does}: put it under an empty node and animate that one")
        } else {
            continue;
        };
        warnings.push(format!("mod `{}`: {} {moves} `{target}`, {why}", layer.id, quoted(clips)));
    }
    warnings
}

/// How far from her root her hands get, on the floor plan and above the floor, in room units: the reach of her arms
/// from a crouch to over her head.
const REACH: f32 = 75.0;
const REACH_HEIGHT: f32 = 150.0;

impl ProvidedModels {
    /// Takes in the nodes of a model of the mod that is not the actor.
    pub(super) fn add_object(&mut self, model: &ModelAsset) {
        self.places.extend(parent_places(model));
        for node in &model.nodes {
            let name = node_lookup_name(&node.name).to_owned();
            match node.reference {
                NodeReference::Transform(index) => {
                    if let Some(transform) = model.transforms.get(index) {
                        let [x, y, z, ..] = transform.scalars;
                        self.rests.insert(name, [x, y, z]);
                    }
                }
                _ => drop(self.meshes.insert(name)),
            }
        }
        self.meshes.retain(|name| !self.rests.contains_key(name));
    }

    /// Leaves out what [`Self::add_object`] noted of the model `name`.
    pub(super) fn forget_object(&mut self, name: &str) {
        for node in self.nodes.get(&name.to_ascii_lowercase()).into_iter().flatten() {
            let node = node_lookup_name(node);
            self.places.remove(node);
            self.rests.remove(node);
        }
    }
}

/// Where the parent of each transform of `model` rests, in room units, by the transform's name. Rotations and scales
/// above it are left out: item models have none over the parts they move.
fn parent_places(model: &ModelAsset) -> impl Iterator<Item = (String, [f32; 3])> + '_ {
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
fn carried_tracks(layer: &Layer<'_>, clips: &[(&str, ClipGroup)]) -> Option<String> {
    if layer.models.places.is_empty() {
        return None;
    }
    let actor = layer.store.load_model("OSAKA").ok()?;
    let actor: HashSet<&str> = scene_node_names(&actor).map(node_lookup_name).collect();
    let (mut carriers, mut carried) = (Vec::new(), BTreeSet::new());
    for (logical, clip) in clips {
        let root = translation(clip, "osakaRoot");
        if root.iter().all(Option::is_none) {
            continue;
        }
        let within_reach = |target: &str| {
            let Some(place) = layer.models.places.get(node_lookup_name(target)) else { return false };
            let tracks = translation(clip, target);
            let mut frames = tracks.iter().flatten().flat_map(|track| {
                track.segments.iter().scan(0.0, |start, segment| {
                    let frame = *start;
                    *start += segment.duration;
                    Some(frame)
                })
            });
            frames.any(|frame| {
                let at = |tracks: [Option<&ScalarTrack>; 3]| tracks.map(|track| track.map_or(0.0, |t| value(t, frame)));
                let (thing, her) = (at(tracks), at(root));
                let height = place[1] + thing[1];
                (place[0] + thing[0] - her[0]).hypot(place[2] + thing[2] - her[2]) <= REACH
                    && (0.0..=REACH_HEIGHT).contains(&height)
            })
        };
        let moved: BTreeSet<&str> = clip
            .tracks
            .iter()
            .filter(|track| track.target_kind == TargetKind::Node && track.component < 3)
            .filter(|track| !actor.contains(node_lookup_name(&track.target)))
            // One held for the whole clip places a thing; one that changes carries it.
            .filter(|track| changes(track))
            .map(|track| track.target.as_str())
            .filter(|&target| within_reach(target))
            .collect();
        if !moved.is_empty() {
            carriers.push(*logical);
            carried.extend(moved);
        }
    }
    let verbs = if carriers.len() == 1 { ["poses", "moves"] } else { ["pose", "move"] };
    (!carriers.is_empty()).then(|| {
        format!(
            "mod `{}`: {} {} her and {} {} within her reach on a track of its own; an object in her hand drifts from her \
             fingers that way, so hang it from a hand node with a `wrapper` action (ignore this for a thing she does not \
             hold)",
            layer.id,
            quoted(carriers),
            verbs[0],
            verbs[1],
            quoted(carried),
        )
    })
}

/// The component of a node track that shows or hides the node.
const VISIBLE: u32 = 13;

/// How far an object may start from where it was before the glide there shows, in room units.
const GLIDE: f32 = 40.0;

/// Objects of the mod that a clip starts more than [`GLIDE`] from where they rest and from where the clips before it can
/// leave them, without a `visible` track. The game blends an object from where it was to where the next clip has it,
/// which is right for one that moves on and shows one that appears somewhere sliding across the room; an object whose
/// visibility the clip writes is put there at once. A node a `wrapper` hangs from another is put there at once too.
fn gliding_nodes(layer: &Layer<'_>, clips: &[(&str, ClipGroup)]) -> Option<String> {
    let hung = |node: &str| {
        layer.ruleset.tables().actions.iter().any(
            |action| matches!(&action.kind, ActionKindDef::Wrapper { child, .. } if node_lookup_name(child) == node),
        )
    };
    let mut found = Vec::new();
    let mut nodes: Vec<(&String, &[f32; 3])> = layer.models.rests.iter().collect();
    nodes.sort_unstable_by_key(|(name, _)| *name);
    for (node, rest) in nodes {
        let moving: Vec<_> = clips
            .iter()
            .map(|(logical, clip)| (*logical, clip, translation(clip, node)))
            .filter(|(.., tracks)| tracks.iter().any(Option::is_some))
            .collect();
        if moving.is_empty() || hung(node) {
            continue;
        }
        let at = |tracks: &[Option<&ScalarTrack>; 3], frame: f32| {
            std::array::from_fn::<f32, 3, _>(|axis| tracks[axis].map_or(rest[axis], |track| value(track, frame)))
        };
        let far =
            |a: &[f32; 3], b: &[f32; 3]| a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt() > GLIDE;
        // The spots the object can be at, starting from its rest: a clip that starts at one leaves it at its end.
        let mut left = vec![*rest];
        let mut gliding: Vec<_> = moving.iter().collect();
        loop {
            let found = gliding.iter().position(|(_, clip, tracks)| {
                let shown = clip.tracks.iter().any(|track| {
                    track.target_kind == TargetKind::Node && track.target == **node && track.component == VISIBLE
                });
                let start = at(tracks, 0.0);
                shown || left.iter().any(|spot| !far(spot, &start))
            });
            let Some(found) = found else { break };
            left.push(at(&gliding.remove(found).2, f32::INFINITY));
        }
        let gliding: Vec<&str> = gliding.iter().map(|(logical, ..)| *logical).collect();
        if !gliding.is_empty() {
            found.push(format!("`{node}` in {}", quoted(gliding)));
        }
    }
    (!found.is_empty()).then(|| {
        format!(
            "mod `{}`: a clip starts an object far from where it rests and from where another clip leaves it: {}; the \
             game slides it there in sight, so give the node a `visible` track to have it appear in place",
            layer.id,
            found.join(", ")
        )
    })
}

/// Accessories of the mod hung from `head`: it is not where a character with a head of another size wears a hat.
fn accessories_on_the_head(layer: &Layer<'_>) -> Option<String> {
    let mine = |name: &str| {
        let touched = |touch: &&Touch| touch.kind == "accessory" && touch.name == name;
        layer.ruleset.touches().iter().rfind(touched).is_some_and(|touch| touch.owner == layer.id)
    };
    let names: Vec<&str> = layer
        .ruleset
        .tables()
        .accessories
        .iter()
        .filter(|accessory| matches!(&accessory.look, AccessoryLook::Bound(bound) if bound.joint == "head"))
        .map(|accessory| accessory.name.as_str())
        .filter(|name| mine(name))
        .collect();
    (!names.is_empty()).then(|| {
        format!(
            "mod `{}`: {} from the joint `head`; `headAcce` rests on the same spot and is what a character with a head of \
             another size moves, so hang what goes on the head from it",
            layer.id,
            if names.len() == 1 {
                format!("the accessory {} hangs", quoted(names))
            } else {
                format!("the accessories {} hang", quoted(names))
            }
        )
    })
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

/// The nodes of every model, the mod's and those of the layers before it, with the elements of the props, and those among
/// them that some model of the earlier layers holds as a transform, which a clip can move.
fn all_nodes(layer: &Layer<'_>) -> (HashSet<String>, HashSet<String>) {
    let mut nodes: HashSet<String> =
        layer.models.nodes.values().flatten().map(|name| node_lookup_name(name).to_owned()).collect();
    nodes.extend(layer.ruleset.tables().catalog.props.iter().map(|prop| node_lookup_name(&prop.element).to_owned()));
    let mut moving = HashSet::new();
    for name in layer.store.list_prefix("models/").into_iter().filter_map(|logical| logical.strip_prefix("models/")) {
        // The mod's own are in `nodes`, but her model may only be patched, and keeps the joints it had.
        let own = layer.models.nodes.contains_key(&name.to_ascii_lowercase());
        if is_patch(name) || (own && !name.eq_ignore_ascii_case("OSAKA")) {
            continue;
        }
        if let Ok(model) = layer.store.load_model(name) {
            if !own {
                nodes.extend(scene_node_names(&model).map(|name| node_lookup_name(name).to_owned()));
            }
            let transforms = model.nodes.iter().filter(|node| matches!(node.reference, NodeReference::Transform(_)));
            moving.extend(transforms.map(|node| node_lookup_name(&node.name).to_owned()));
        }
    }
    (nodes, moving)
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
