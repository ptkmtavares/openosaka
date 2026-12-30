//! The assets the rules name: scene nodes, wardrobe textures and clip groups.
//!
//! The scene reads these names while it builds a world and refuses one that is not there, with an error that names no mod.
//! A mod that sets one is therefore checked before the world is built: [`Ruleset::missing_assets`] lists the references
//! the mods' prototypes make that an [`Assets`] does not hold, each with the mod that wrote it. The game checks them when
//! it resolves the rules of a session and `mod build` checks them against what the mod brings.

use crate::event::EventSelector;
use crate::ruleset::Ruleset;
use crate::stage::{Operation, Touch};
use crate::tables::{AccessoryLook, ActionKindDef, ShopCardFace, SpeechFace};
use openosaka_content::contract::validate_shop_model;
use openosaka_content::mods::{validate_prop_model, validate_rigid_model};
use openosaka_content::{
    ClipGroup, ContentStore, MUSIC_MEMBER, Member, ModelAsset, NodeReference, SceneNode, TargetKind,
};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

/// What the content holds, as the scene looks it up.
pub trait Assets {
    /// Whether a scene node of this name exists in the models the scene loads.
    fn has_node(&self, name: &str) -> bool;
    /// Whether the content holds the image of this catalog name, such as `TV_ITEM57_BLUECLOTH`.
    fn has_catalog_texture(&self, name: &str) -> bool;
    /// Whether the content holds this model.
    fn has_model(&self, name: &str) -> bool;
    /// Whether a transform or a scene node of the model `model` has this name.
    fn model_has_node(&self, model: &str, name: &str) -> bool;
    /// The mod whose file or patch the model comes from, `None` for a model of the base content.
    fn model_mod(&self, model: &str) -> Option<&str>;
    /// Why the model `model` cannot be drawn as a rigid model of its own; `None` when it can, or is not held.
    fn rigid_model_problem(&self, model: &str) -> Option<String>;
    /// Why the model `model` cannot be a prop's; `None` when it can, or is not held.
    fn prop_model_problem(&self, model: &str) -> Option<String>;
    /// Why the TV shop cannot draw `model` as the model of an item; `None` when it can, or is not held.
    fn shop_model_problem(&self, model: &str) -> Option<String>;
    /// Each transform of the model `model` with the transform above it; empty when the content does not hold it.
    fn transform_parents(&self, model: &str) -> Vec<(String, Option<String>)>;
    /// Whether the content holds this clip group.
    fn has_clip_group(&self, group: &str) -> bool;
    /// Reads a clip for checks that need its duration or selector tracks.
    fn animation(&self, group: &str) -> Option<ClipGroup>;
    /// Reads a sound for checks that need its decoded duration.
    fn sound(&self, member: &str) -> Option<Member>;
    /// Whether the room holds the decoration `<mod>:<slug>`.
    fn has_decoration(&self, decor: &str) -> bool;
    /// Whether a decoration can pick the named private clip.
    fn has_decoration_clip(&self, decor: &str, clip: &str) -> bool;
    /// Whether the content holds the mod shader `<mod>--<slug>`.
    fn has_shader(&self, name: &str) -> bool;
    /// The spelling under which a resource resolves; registry entries must name it exactly.
    fn canonical_name(&self, logical: &str) -> Option<&str>;
    /// Whether the content holds the image of this wardrobe texture file, such as `osaka_armEtona.tga`.
    fn has_texture(&self, file: &str) -> bool {
        texture_logical_name(file).is_some_and(|name| self.has_catalog_texture(&name))
    }
}

/// A reference a mod's prototype makes to an asset the content does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingAsset {
    /// The mod that wrote the reference.
    pub owner: String,
    /// What is missing, with the prototype and field that names it.
    pub what: String,
}

/// The catalog name of the wardrobe texture file `file`: `foo.bar.tga` is `FOO_BAR`. `None` for a name that is not a `.tga`.
pub fn texture_logical_name(file: &str) -> Option<String> {
    let stem = file
        .len()
        .checked_sub(".tga".len())
        .filter(|&at| file.is_char_boundary(at) && file[at..].eq_ignore_ascii_case(".tga"))
        .map(|at| &file[..at])?;
    Some(stem.chars().map(|c| if c == '.' { '_' } else { c.to_ascii_uppercase() }).collect())
}

/// The name a node is looked up by: the scene drops the `::the` instance suffix.
pub fn node_lookup_name(name: &str) -> &str {
    name.strip_suffix("::the").unwrap_or(name)
}

/// The names the scene finds nodes of `model` by: its transforms and its scene nodes.
pub fn scene_node_names(model: &ModelAsset) -> impl Iterator<Item = &str> {
    model
        .transforms
        .iter()
        .map(|transform| transform.name.as_str())
        .chain(model.nodes.iter().map(|node| node.name.as_str()))
}

/// Each transform of `model` with the transform above it, as the actor's pose links them.
pub fn transform_parents(model: &ModelAsset) -> Vec<(String, Option<String>)> {
    fn transform(node: &SceneNode) -> Option<&String> {
        matches!(node.reference, NodeReference::Transform(_)).then_some(&node.name)
    }
    let mut parents = HashMap::new();
    for node in &model.nodes {
        let Some(name) = transform(node) else { continue };
        for child in node.children.iter().filter_map(|&child| model.nodes.get(child).and_then(transform)) {
            parents.entry(child).or_insert(name);
        }
    }
    model
        .transforms
        .iter()
        .map(|transform| (transform.name.clone(), parents.get(&transform.name).map(|&parent| parent.clone())))
        .collect()
}

/// The element of the actor's instance, which no model holds: a wrapper gives it a node to leave the node where it is.
const ACTOR_ELEMENT: &str = "osaka_mdl_root";

/// One reference of a prototype: the field that holds it and the asset it names.
enum Reference<'a> {
    Node(&'a str),
    /// A wardrobe texture file, such as `osaka_armEtona.tga`.
    Texture(&'a str),
    /// An image by its catalog name, such as `TV_ITEM57_BLUECLOTH`.
    CatalogTexture(&'a str),
    Model(&'a str),
    ClipGroup(&'a str),
    Shader(&'a str),
}

/// Longest supplementary event sound, in seconds. Source: `docs/modding/Sounds.md`.
const EVENT_SOUND_SECONDS: u64 = 10;

fn face_ranges(clip: &ClipGroup) -> impl Iterator<Item = (u32, u32)> + '_ {
    clip.tracks
        .iter()
        .filter(|track| {
            track.target_kind == TargetKind::Texture && track.target == "osaka_face" && track.component == 14
        })
        .flat_map(|track| &track.segments)
        .map(|segment| {
            let end = segment.base + segment.delta;
            (segment.base.min(end) as u32, segment.base.max(end) as u32)
        })
}

/// Whether `sound` is the exact name of a sound effect the content holds, and not the ending music.
fn effect_named(assets: &dyn Assets, sound: &str) -> bool {
    let logical = format!("sounds/{sound}");
    !sound.eq_ignore_ascii_case(MUSIC_MEMBER) && assets.canonical_name(&logical) == Some(logical.as_str())
}

/// A frame of a clip at which the rules do something: an `animation_marker`, or an event of an `action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedFrame<'a> {
    /// The type of the prototype.
    pub kind: &'static str,
    /// Its name.
    pub name: &'a str,
    /// The clip group.
    pub clip: &'a str,
    /// The frame.
    pub frame: u32,
}

impl TimedFrame<'_> {
    /// What is wrong when [`Self::fits`] is false.
    pub fn problem(&self) -> String {
        let Self { kind, name, clip, frame } = self;
        format!(
            "{kind} `{name}` must name clip `{clip}` exactly, and its frame {frame} must be below the clip's period"
        )
    }

    /// Whether `assets` holds the clip under this exact name, with the frame below its period.
    pub fn fits(&self, assets: &dyn Assets) -> bool {
        let logical = format!("anims/{}", self.clip);
        assets.canonical_name(&logical) == Some(logical.as_str())
            && assets.animation(self.clip).and_then(|clip| clip.controller_period()).is_some_and(|period| {
                // A clip played once ends on its last whole frame before the period. A marker of a clip that
                // repeats is still reached in the fraction after it, and has always been accepted there.
                let end = if self.kind == "action" { period.trunc() } else { period };
                f64::from(self.frame) < f64::from(end)
            })
    }
}

impl Ruleset {
    /// The references that the prototypes the mods declared or changed make to assets `assets` does not hold, in the
    /// order of the mods' calls. Each names the mod that last set the field, or, for a garment, its `body`. The built-in
    /// prototypes are not checked: the game ships with the assets they name. A garment that does not fit the body in
    /// force is not checked either.
    pub fn missing_assets(&self, assets: &dyn Assets) -> Vec<MissingAsset> {
        let touches = self.touches();
        let mut missing = Vec::new();
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for touch in touches.iter().filter(|touch| touch.operation != Operation::Remove) {
            let target = (touch.kind.as_str(), touch.name.as_str());
            if seen.contains(&target) {
                continue;
            }
            seen.push(target);
            for (field, reference) in self.references_of(target.0, target.1) {
                let found = match reference {
                    Reference::Node(name) => assets.has_node(node_lookup_name(name)),
                    Reference::Texture(file) => assets.has_texture(file),
                    Reference::CatalogTexture(name) => assets.has_catalog_texture(name),
                    Reference::Model(name) => assets.has_model(name),
                    Reference::ClipGroup(group) => assets.has_clip_group(group),
                    Reference::Shader(name) => assets.has_shader(name),
                };
                if found {
                    continue;
                }
                let (what, value) = match reference {
                    Reference::Node(value) => ("scene node", value),
                    Reference::Texture(value) | Reference::CatalogTexture(value) => ("texture", value),
                    Reference::Model(value) => ("model", value),
                    Reference::ClipGroup(value) => ("clip group", value),
                    Reference::Shader(value) => ("shader", value),
                };
                let owner = touches
                    .iter()
                    .rev()
                    .find(|touch| {
                        (touch.kind.as_str(), touch.name.as_str()) == target
                            && match touch.operation {
                                Operation::Add => true,
                                // Saying that a garment fits a body answers for what it then shows on it.
                                Operation::Modify => touch
                                    .fields
                                    .iter()
                                    .any(|set| set == field || (target.0 == "garment" && set == "body")),
                                Operation::Remove => false,
                            }
                    })
                    .map(|touch| touch.owner.clone());
                if let Some(owner) = owner {
                    missing.push(MissingAsset {
                        owner,
                        what: format!(
                            "{} `{}` names the {what} `{value}`, which the content does not hold: field `{field}`",
                            target.0, target.1
                        ),
                    });
                }
            }
        }
        self.check_registry_assets(assets, &mut missing);
        missing
    }

    /// Checks relationships that need more than asset existence, keeping the owning mod on each rejection.
    fn check_registry_assets(&self, assets: &dyn Assets, missing: &mut Vec<MissingAsset>) {
        let tables = self.tables();
        let touches = self.touches();
        let edited =
            |kind: &str, name: &str| touches.iter().rev().find(|touch| touch.kind == kind && touch.name == name);
        for timed in self.timed_frames() {
            let Some(change) = edited(timed.kind, timed.name) else { continue };
            if !timed.fits(assets) {
                missing.push(MissingAsset { owner: change.owner.clone(), what: timed.problem() });
            }
        }
        for event in &tables.audio_events {
            let Some(change) = edited("audio_event", &event.name) else { continue };
            let reject = |missing: &mut Vec<MissingAsset>, owner: &str, what: String| {
                missing.push(MissingAsset {
                    owner: owner.to_owned(),
                    what: format!("audio_event `{}`: {what}", event.name),
                });
            };
            let valid_sound = effect_named(assets, &event.sound)
                && assets.sound(&event.sound).is_some_and(|sound| {
                    (sound.samples.len() as u64)
                        <= u64::from(sound.channels) * u64::from(sound.sample_rate) * EVENT_SOUND_SECONDS
                });
            if !valid_sound {
                reject(
                    missing,
                    &change.owner,
                    format!("sound `{}` must name an effect exactly and last at most ten seconds", event.sound),
                );
            }
            match &event.selector {
                Some(EventSelector::DecorCycle { decor, clip }) if !assets.has_decoration_clip(decor, clip) => {
                    reject(missing, &change.owner, format!("unknown decoration clip `{decor}/{clip}`"));
                }
                _ => {}
            }
        }
        for (name, sound) in &self.loop_sounds {
            let Some(change) = edited("ambience", name) else { continue };
            if !effect_named(assets, sound) {
                missing.push(MissingAsset {
                    owner: change.owner.clone(),
                    what: format!("ambience `{name}`: sound `{sound}` must name an effect exactly"),
                });
            }
        }
        for (name, selector) in &self.reaction_events {
            if let EventSelector::DecorCycle { decor, clip } = selector
                && let Some(change) = edited("reaction", name)
                && !assets.has_decoration_clip(decor, clip)
            {
                missing.push(MissingAsset {
                    owner: change.owner.clone(),
                    what: format!("reaction `{name}`: unknown decoration clip `{decor}/{clip}`"),
                });
            }
        }
        // The last call about a condition is the one in force; a removed one needs no decoration.
        for (index, touch) in touches.iter().enumerate() {
            let replaced =
                touches[index + 1..].iter().any(|later| later.kind == touch.kind && later.name == touch.name);
            if touch.kind == "decor_visibility"
                && !replaced
                && touch.operation != Operation::Remove
                && !assets.has_decoration(&touch.name)
            {
                missing.push(MissingAsset {
                    owner: touch.owner.clone(),
                    what: format!(
                        "decor_visibility `{}` names no decoration: its name is `<mod>:<slug>` of a `decor/<slug>.toml`",
                        touch.name
                    ),
                });
            }
        }
        // The element is added to the model's instance under its name, so a node of that name keeps the world from
        // building.
        for item in &tables.catalog.item_models {
            let declarer = edited("item_model", &item.name).map(|change| change.owner.as_str());
            let Some(owner) = declarer.or_else(|| assets.model_mod(&item.model)) else { continue };
            if assets.model_has_node(&item.model, &item.element) {
                missing.push(MissingAsset {
                    owner: owner.to_owned(),
                    what: format!(
                        "item_model `{}`: the element `{}` is the name of a node of model `{}`; give the element a name \
                         that no node of the model has",
                        item.name, item.element, item.model
                    ),
                });
            }
        }
        // The shop draws the model of an item it offers; one it cannot draw would end the game at the offer.
        for item in &tables.catalog.item_models {
            if !tables.items.iter().any(|sold| sold.name == item.name && sold.offered) {
                continue;
            }
            let Some(owner) = assets.model_mod(&item.model) else { continue };
            if let Some(why) = assets.shop_model_problem(&item.model) {
                missing
                    .push(MissingAsset { owner: owner.to_owned(), what: format!("item_model `{}`: {why}", item.name) });
            }
        }
        // A bound accessory hangs from a node of the actor's model and is drawn as it is, without skin or physics.
        let actor = tables.catalog.model_roles.iter().find(|role| role.name == "actor");
        for accessory in &tables.accessories {
            let AccessoryLook::Bound(look) = &accessory.look else { continue };
            let declarer = edited("accessory", &accessory.name).map(|change| change.owner.as_str());
            let Some(owner) = declarer.or_else(|| assets.model_mod(&look.model)) else { continue };
            let mut reject = |what: String| {
                missing.push(MissingAsset {
                    owner: owner.to_owned(),
                    what: format!("accessory `{}`: {what}", accessory.name),
                });
            };
            if let Some(actor) = actor
                && !assets.model_has_node(&actor.model, &look.joint)
            {
                reject(format!("the joint `{}` is no node of the model `{}`", look.joint, actor.model));
            }
            if let Some(why) = assets.rigid_model_problem(&look.model) {
                reject(why);
            }
        }
        self.check_props(assets, missing);
        self.check_wrappers(assets, missing);
        let removed_faces: Vec<_> = touches
            .iter()
            .filter_map(|touch| touch.removed_face_slot.map(|slot| (touch, slot)))
            .filter(|(_, slot)| !tables.faces.iter().any(|face| face.fixed && face.slot == *slot))
            .collect();
        let mut checked_removals = HashSet::new();
        for action in &tables.actions {
            if action.group.is_empty() {
                continue;
            }
            let changed = edited("action", &action.name);
            // A mod states the slots of the faces its clips select: of its own actions, and of a game's action it
            // points at another clip.
            let selects = changed.filter(|_| action.name.contains(':')).or_else(|| {
                touches.iter().rev().find(|touch| {
                    touch.kind == "action" && touch.name == action.name && touch.fields.iter().any(|f| f == "group")
                })
            });
            let check_removals = !removed_faces.is_empty() && checked_removals.insert(action.group.as_str());
            let clip = assets.animation(&action.group);
            if let Some(change) = changed {
                let logical = format!("anims/{}", action.group);
                let exact = assets.canonical_name(&logical) == Some(logical.as_str());
                if !exact || clip.as_ref().and_then(|clip| clip.controller_period()).is_none() {
                    missing.push(MissingAsset {
                        owner: change.owner.clone(),
                        what: format!(
                            "action `{}` must name clip `{}` exactly, with one valid period",
                            action.name, action.group
                        ),
                    });
                }
            }
            if (changed.is_some() || check_removals)
                && let Some(clip) = clip
            {
                for (first, last) in face_ranges(&clip).filter(|&(_, last)| last >= 13) {
                    if check_removals {
                        for (touch, slot) in &removed_faces {
                            if (first..=last).contains(slot) {
                                missing.push(MissingAsset {
                                    owner: touch.owner.clone(),
                                    what: format!(
                                        "cannot remove face `{}`: action `{}` still uses slot {slot}",
                                        touch.name, action.name
                                    ),
                                });
                            }
                        }
                    }
                    if let Some(change) = selects
                        && let Some(slot) = (first.max(13)..=last.min(256))
                            .find(|slot| !tables.faces.iter().any(|face| face.fixed && face.slot == *slot))
                    {
                        missing.push(MissingAsset {
                            owner: change.owner.clone(),
                            what: format!(
                                "action `{}` selects face slot {slot}, which no face states as its `slot`",
                                action.name
                            ),
                        });
                    }
                }
            }
        }
    }

    /// A prop's model is drawn as it is, and clips, wrappers and its element are found by name among every model the
    /// scene loads: a node of the model or an element that another model also has would reach the wrong one.
    fn check_props(&self, assets: &dyn Assets, missing: &mut Vec<MissingAsset>) {
        let catalog = &self.tables().catalog;
        if catalog.props.is_empty() {
            return;
        }
        let others: Vec<(&str, Vec<String>)> = catalog
            .model_sets
            .iter()
            .filter(|set| set.name == "autonomous")
            .flat_map(|set| &set.models)
            .map(|model| {
                let names = assets.transform_parents(model).into_iter().map(|(name, _)| name).collect();
                (model.as_str(), names)
            })
            .collect();
        for prop in &catalog.props {
            let declared = |touch: &&Touch| touch.kind == "prop" && touch.name == prop.name;
            let declarer = self.touches().iter().rev().find(declared).map(|change| change.owner.as_str());
            let Some(owner) = declarer.or_else(|| assets.model_mod(&prop.model)) else { continue };
            let mut reject = |what: String| {
                missing.push(MissingAsset { owner: owner.to_owned(), what: format!("prop `{}`: {what}", prop.name) });
            };
            if let Some(why) = assets.prop_model_problem(&prop.model) {
                reject(why);
            }
            if prop.element == ACTOR_ELEMENT || assets.has_node(&prop.element) {
                reject(format!(
                    "the element `{}` is the name of a node; give the element a name that no node of a model has",
                    prop.element
                ));
            }
            let nodes = assets.transform_parents(&prop.model);
            for clip in prop.clips().filter_map(|group| assets.animation(group)) {
                let own = |target: &str| nodes.iter().any(|(node, _)| node == target);
                if let Some(track) = clip.tracks.iter().find(|track| !own(&track.target)) {
                    reject(format!(
                        "the clip `{}` moves `{}`, which is no node of the model `{}`: a prop plays clips of its own nodes",
                        clip.name, track.target, prop.model
                    ));
                }
                if let Some(from) = prop.loop_from
                    && prop.clip.as_ref() == Some(&clip.name)
                    && from as f32 >= clip.period
                {
                    reject(format!("`loop_from` is {from}, and its clip has {} frames", clip.period));
                }
            }
            for (node, _) in nodes {
                let shared = others
                    .iter()
                    .find(|(model, names)| !model.eq_ignore_ascii_case(&prop.model) && names.contains(&node));
                if let Some((model, _)) = shared {
                    reject(format!(
                        "model `{}` has the node `{node}`, which model `{model}` has too: give the prop's nodes names \
                         of their own",
                        prop.model
                    ));
                    break;
                }
            }
        }
    }

    /// A mod's wrapper moves a node of a room object, as the game's take a prop in her hand and put it back: the pose
    /// holds the transforms of the actor's model and of the models of the room objects, and moving a node under one of
    /// its own would stop the world.
    fn check_wrappers(&self, assets: &dyn Assets, missing: &mut Vec<MissingAsset>) {
        let tables = self.tables();
        let wrappers: Vec<(&str, &str, &str)> = tables
            .actions
            .iter()
            .filter_map(|action| match &action.kind {
                ActionKindDef::Wrapper { parent, child, .. } => Some((&*action.name, &**parent, &**child)),
                _ => None,
            })
            .collect();
        // The game's own wrappers cannot be changed: a mod's are the ones named after it.
        if !wrappers.iter().any(|(name, _, _)| name.contains(':')) {
            return;
        }
        let actor = tables.catalog.model_roles.iter().find(|role| role.name == "actor");
        let actor = actor.map_or_else(Vec::new, |role| assets.transform_parents(&role.model));
        let props: Vec<(String, Option<String>)> =
            self.prop_models().flat_map(|model| assets.transform_parents(model)).collect();
        let is_actor = |node: &str| actor.iter().any(|(name, _)| name == node);
        let is_prop = |node: &str| !is_actor(node) && props.iter().any(|(name, _)| name == node);
        // Everything that can be above a node: the trees of the models and what the wrappers move.
        let mut above: HashMap<&str, Vec<&str>> = HashMap::new();
        for (node, parent) in actor.iter().chain(&props) {
            if let Some(parent) = parent {
                above.entry(node).or_default().push(parent);
            }
        }
        for &(_, parent, child) in &wrappers {
            above.entry(child).or_default().push(parent);
        }
        for &(name, parent, child) in &wrappers {
            let touched = |touch: &&Touch| touch.kind == "action" && touch.name == name;
            let Some(change) = self.touches().iter().rev().find(touched).filter(|_| name.contains(':')) else {
                continue;
            };
            let mut reject = |what: String| {
                missing.push(MissingAsset { owner: change.owner.clone(), what: format!("action `{name}`: {what}") });
            };
            if !is_prop(child) {
                reject(format!("`child` is `{child}`, which is no node of a model of a room object"));
            } else if parent != ACTOR_ELEMENT && !is_actor(parent) && !is_prop(parent) {
                reject(format!("`parent` is `{parent}`, which is no node of the actor or of a room object"));
            } else {
                let mut seen = HashSet::new();
                let mut next = vec![parent];
                while let Some(node) = next.pop() {
                    if node == child {
                        reject(format!("`parent` `{parent}` can be under `child` `{child}`, which cannot move there"));
                        break;
                    }
                    if seen.insert(node) {
                        next.extend(above.get(node).into_iter().flatten());
                    }
                }
            }
        }
    }

    /// The models whose transforms the actor's pose holds besides her own: every model the scene loads that is not the
    /// actor, a garment or the model of a role other than the room.
    fn prop_models(&self) -> impl Iterator<Item = &str> {
        let catalog = &self.tables().catalog;
        let set =
            |name: &str| catalog.model_sets.iter().find(|set| set.name == name).map_or(&[][..], |set| &set.models);
        set("autonomous").iter().map(String::as_str).filter(move |&model| {
            !set("garments").iter().any(|garment| garment == model)
                && !catalog.model_roles.iter().any(|role| role.name != "room" && role.model == model)
        })
    }

    /// Every frame of a clip the rules do something at.
    pub fn timed_frames(&self) -> impl Iterator<Item = TimedFrame<'_>> {
        let tables = self.tables();
        let markers = tables.animation_markers.iter().map(|marker| TimedFrame {
            kind: "animation_marker",
            name: &marker.name,
            clip: &marker.clip,
            frame: marker.frame,
        });
        let events = tables.actions.iter().flat_map(|action| {
            action.event_frames.iter().map(|&frame| TimedFrame {
                kind: "action",
                name: &action.name,
                clip: &action.group,
                frame,
            })
        });
        markers.chain(events)
    }

    pub(crate) fn marker_replacement_owner(&self, store: &ContentStore, missing: &MissingAsset) -> Option<String> {
        for timed in self.timed_frames() {
            if missing.what != timed.problem() {
                continue;
            }
            let logical = format!("anims/{}", timed.clip);
            let openosaka_content::Origin::Mod(replacement) = store.origin(&logical)? else { return None };
            let owner_at = store.mods().iter().position(|info| info.id == missing.owner)?;
            let mut provider = replacement.to_owned();
            let mut reduced = None;
            loop {
                let provider_at = store.mods().iter().position(|info| info.id == provider)?;
                if provider_at <= owner_at {
                    return None;
                }
                let current = reduced.as_ref().unwrap_or(store);
                let earlier = current.without_mods(&[(&provider, "checking the replaced clip")]).ok()?;
                if timed.fits(&ContentAssets::new(&earlier, self)) {
                    return Some(replacement.to_owned());
                }
                let openosaka_content::Origin::Mod(next) = earlier.origin(&logical)? else { return None };
                provider = next.to_owned();
                reduced = Some(earlier);
            }
        }
        None
    }

    /// The asset references of the prototype `kind` `name` as the tables hold it, with the field of each.
    fn references_of(&self, kind: &str, name: &str) -> Vec<(&'static str, Reference<'_>)> {
        let tables = self.tables();
        let mut references = Vec::new();
        match kind {
            "action" => {
                if let Some(action) =
                    tables.actions.iter().find(|action| action.name == name && !action.group.is_empty())
                {
                    references.push(("group", Reference::ClipGroup(&action.group)));
                }
            }
            "face" => {
                if let Some(face) = tables.faces.iter().find(|face| face.name == name) {
                    references.push(("texture", Reference::CatalogTexture(&face.texture)));
                }
            }
            "accessory" => {
                if let Some(accessory) = tables.accessories.iter().find(|accessory| accessory.name == name) {
                    match &accessory.look {
                        AccessoryLook::Node(node) => references.push(("node", Reference::Node(node))),
                        AccessoryLook::Bound(look) => references.push(("model", Reference::Model(&look.model))),
                    }
                }
            }
            // A garment that does not fit is never installed, so it may name what the actor in force does not have.
            "garment" => {
                if let Some(garment) =
                    tables.garments.iter().find(|garment| garment.name == name && tables.fits(garment))
                {
                    if let Some(node) = &garment.node {
                        references.push(("node", Reference::Node(node)));
                    }
                    references.extend(garment.pairs.iter().map(|pair| ("pairs", Reference::Texture(&pair.texture))));
                }
            }
            "shop" => {
                if let Some(shop) = &tables.shop {
                    references.push(("normal_clip", Reference::ClipGroup(&shop.normal_clip)));
                    references.push(("ending_clip", Reference::ClipGroup(&shop.ending_clip)));
                    references.push(("animate_clip", Reference::ClipGroup(&shop.animate_clip)));
                }
            }
            "ending" => {
                if let Some(ending) = &tables.ending {
                    references.push(("roll_group", Reference::ClipGroup(&ending.roll_group)));
                }
            }
            "item_model" => {
                if let Some(item) = tables.catalog.item_models.iter().find(|item| item.name == name) {
                    references.push(("model", Reference::Model(&item.model)));
                }
            }
            "speech" => {
                if let Some(speech) = tables.catalog.speeches.iter().find(|speech| speech.name == name)
                    && let SpeechFace::Image(texture) = &speech.face
                {
                    references.push(("texture", Reference::CatalogTexture(texture)));
                }
            }
            "screen_effect" => {
                if let Some(effect) = tables.catalog.screen_effects.iter().find(|effect| effect.name == name) {
                    references.push(("shader", Reference::Shader(&effect.value)));
                }
            }
            "prop" => {
                if let Some(prop) = tables.catalog.props.iter().find(|prop| prop.name == name) {
                    references.push(("model", Reference::Model(&prop.model)));
                    references.extend(prop.clips().map(|group| ("clip", Reference::ClipGroup(group))));
                }
            }
            "item_handle" => {
                if let Some(handle) = tables.catalog.item_handles.iter().find(|handle| handle.name == name) {
                    references.push(("group", Reference::ClipGroup(&handle.value)));
                }
            }
            "shop_card" => {
                if let Some(card) = tables.catalog.shop_cards.iter().find(|card| card.name == name)
                    && let ShopCardFace::Image(texture) = &card.face
                {
                    references.push(("texture", Reference::CatalogTexture(texture)));
                }
            }
            "reaction" => {
                if let Some((_, EventSelector::Poke { node: Some(node) })) =
                    self.reaction_events.iter().find(|(reaction, _)| reaction == name)
                {
                    references.push(("node", Reference::Node(node)));
                }
            }
            "audio_event" => {
                if let Some(event) = tables.audio_events.iter().find(|event| event.name == name)
                    && let Some(EventSelector::Poke { node: Some(node) }) = &event.selector
                {
                    references.push(("node", Reference::Node(node)));
                }
            }
            "clothing_sprite" => {
                if let Some(sprite) = tables.catalog.clothing_sprites.iter().find(|sprite| sprite.name == name) {
                    references.push(("sprite", Reference::CatalogTexture(&sprite.value)));
                }
            }
            "end_texture" => {
                if let Some(texture) = tables.catalog.end_textures.iter().find(|texture| texture.as_str() == name) {
                    references.push(("name", Reference::CatalogTexture(texture)));
                }
            }
            _ => {}
        }
        references
    }

    /// The content resources the prototypes name, as logical names (`textures/OSAKA_FACE_1`, `anims/osakaWalk04`): every
    /// texture, model, clip group and sound some rule shows or plays, and the sticker of each item. `mod build` warns
    /// about a mod's new resource that is not among them.
    pub fn named_resources(&self) -> Vec<String> {
        let tables = self.tables();
        let catalog = &tables.catalog;
        let mut names = Vec::new();
        let mut push = |directory: &str, name: &str| names.push(format!("{directory}/{name}"));
        for action in tables.actions.iter().filter(|action| !action.group.is_empty()) {
            push("anims", &action.group);
        }
        if let Some(shop) = &tables.shop {
            for clip in [&shop.normal_clip, &shop.ending_clip, &shop.animate_clip] {
                push("anims", clip);
            }
        }
        if let Some(ending) = &tables.ending {
            push("anims", &ending.roll_group);
        }
        for handle in &catalog.item_handles {
            push("anims", &handle.value);
        }
        for marker in &tables.animation_markers {
            push("anims", &marker.clip);
        }
        for face in &tables.faces {
            push("textures", &face.texture);
        }
        for pair in tables.garments.iter().flat_map(|garment| &garment.pairs) {
            if let Some(name) = texture_logical_name(&pair.texture) {
                push("textures", &name);
            }
        }
        for card in &catalog.shop_cards {
            if let ShopCardFace::Image(texture) = &card.face {
                push("textures", texture);
            }
        }
        for pair in &catalog.clothing_sprites {
            push("textures", &pair.value);
        }
        for speech in &catalog.speeches {
            if let SpeechFace::Image(texture) = &speech.face {
                push("textures", texture);
            }
        }
        for texture in &catalog.end_textures {
            push("textures", texture);
        }
        for effect in &catalog.screen_effects {
            push("shaders", &effect.value);
        }
        for model in catalog.model_sets.iter().flat_map(|set| &set.models) {
            push("models", model);
        }
        for model in catalog.model_roles.iter().map(|role| &role.model) {
            push("models", model);
        }
        for item in &catalog.item_models {
            push("models", &item.model);
        }
        for accessory in &tables.accessories {
            if let AccessoryLook::Bound(look) = &accessory.look {
                push("models", &look.model);
            }
        }
        for prop in &catalog.props {
            push("models", &prop.model);
            for clip in prop.clips() {
                push("anims", clip);
            }
        }
        let loops = self.loop_sounds.iter().map(|(_, sound)| sound);
        for sound in tables.audio_events.iter().map(|event| &event.sound).chain(loops) {
            push("sounds", sound);
        }
        for item in &tables.items {
            push("ui", &format!("sticker_{}", item.name));
        }
        names
    }

    /// The models the scene loads for the actor and the room, which hold the scene nodes a rule may name.
    pub fn scene_models(&self) -> Vec<String> {
        self.tables()
            .catalog
            .model_sets
            .iter()
            .find(|set| set.name == "autonomous")
            .map(|set| set.models.clone())
            .unwrap_or_default()
    }
}

/// [`Assets`] over a content store: the nodes of the models the scene loads are read on the first question about one.
pub struct ContentAssets<'a> {
    store: &'a ContentStore,
    models: Vec<String>,
    nodes: OnceCell<HashSet<String>>,
}

impl<'a> ContentAssets<'a> {
    /// The assets of `store` as the scene of `ruleset` sees them.
    pub fn new(store: &'a ContentStore, ruleset: &Ruleset) -> Self {
        Self { store, models: ruleset.scene_models(), nodes: OnceCell::new() }
    }
}

impl Assets for ContentAssets<'_> {
    fn has_node(&self, name: &str) -> bool {
        self.nodes
            .get_or_init(|| {
                let mut names = HashSet::new();
                for model in self.models.iter().filter_map(|model| self.store.load_model(model).ok()) {
                    names.extend(scene_node_names(&model).map(str::to_owned));
                }
                names
            })
            .contains(name)
    }

    fn has_catalog_texture(&self, name: &str) -> bool {
        self.store.origin(&format!("textures/{name}")).is_some()
    }

    fn has_model(&self, name: &str) -> bool {
        self.store.model_origin(&format!("models/{name}")).is_some()
    }

    fn model_has_node(&self, model: &str, name: &str) -> bool {
        self.store.load_model(model).is_ok_and(|model| scene_node_names(&model).any(|node| node == name))
    }

    fn model_mod(&self, model: &str) -> Option<&str> {
        match self.store.model_origin(&format!("models/{model}"))? {
            openosaka_content::Origin::Mod(id) => Some(id),
            openosaka_content::Origin::Base => None,
        }
    }

    fn rigid_model_problem(&self, model: &str) -> Option<String> {
        let model = self.store.load_model(model).ok()?;
        validate_rigid_model(&model).err().map(|error| error.to_string())
    }

    fn prop_model_problem(&self, model: &str) -> Option<String> {
        let model = self.store.load_model(model).ok()?;
        validate_prop_model(&model).err().map(|error| error.to_string())
    }

    fn shop_model_problem(&self, model: &str) -> Option<String> {
        let model = self.store.load_model(model).ok()?;
        validate_shop_model(&model).err().map(|error| error.to_string())
    }

    fn transform_parents(&self, model: &str) -> Vec<(String, Option<String>)> {
        self.store.load_model(model).map(|model| transform_parents(&model)).unwrap_or_default()
    }

    fn has_clip_group(&self, group: &str) -> bool {
        self.store.origin(&format!("anims/{group}")).is_some()
    }

    fn animation(&self, group: &str) -> Option<ClipGroup> {
        self.store.load_anim(group).ok()
    }

    fn sound(&self, member: &str) -> Option<Member> {
        self.store.load_sound(member).ok()
    }

    fn has_decoration(&self, decor: &str) -> bool {
        self.store.room_decorations().iter().any(|entry| entry.id == decor)
    }

    fn has_decoration_clip(&self, decor: &str, clip: &str) -> bool {
        self.store.room_decorations().iter().any(|entry| {
            entry.id == decor
                && entry.animation.as_ref().is_some_and(|cycle| {
                    cycle.variants.iter().any(|variant| variant.clip.rsplit('/').next() == Some(clip))
                })
        })
    }

    fn has_shader(&self, name: &str) -> bool {
        self.store.mod_shaders().iter().any(|shader| shader.name == name)
    }

    fn canonical_name(&self, logical: &str) -> Option<&str> {
        self.store.canonical_name(logical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::anim::{CurveSegment, ScalarTrack};
    use openosaka_content::{ModRules, RuleFile};

    /// A world whose only assets are the ones listed.
    struct Listed {
        nodes: &'static [&'static str],
        textures: &'static [&'static str],
        models: &'static [&'static str],
        groups: &'static [&'static str],
    }

    impl Assets for Listed {
        fn has_node(&self, name: &str) -> bool {
            self.nodes.contains(&name)
        }
        fn has_catalog_texture(&self, name: &str) -> bool {
            self.textures.contains(&name)
        }
        fn has_model(&self, name: &str) -> bool {
            self.models.contains(&name)
        }
        fn model_has_node(&self, _model: &str, name: &str) -> bool {
            self.nodes.contains(&name)
        }
        /// The model `BROKEN` is one the mod `toys` brings and the shop cannot draw.
        fn model_mod(&self, model: &str) -> Option<&str> {
            (model == "BROKEN").then_some("toys")
        }
        fn rigid_model_problem(&self, _model: &str) -> Option<String> {
            None
        }
        fn prop_model_problem(&self, _model: &str) -> Option<String> {
            None
        }
        fn shop_model_problem(&self, model: &str) -> Option<String> {
            (model == "BROKEN").then(|| "no shader for it".to_owned())
        }
        /// A hand of the actor, and the carton of the milk under its resting node.
        fn transform_parents(&self, model: &str) -> Vec<(String, Option<String>)> {
            let node = |name: &str, parent: Option<&str>| (name.to_owned(), parent.map(str::to_owned));
            match model {
                "OSAKA" => vec![node("osakaHandlingR", None)],
                "MILK" => vec![node("milkInit", None), node("milkHandling", Some("milkInit"))],
                "TWIN" => vec![node("milkHandling", None)],
                "LAMP" => vec![node("lamp", None)],
                _ => Vec::new(),
            }
        }
        fn has_clip_group(&self, group: &str) -> bool {
            self.groups.contains(&group)
        }
        /// `faceClip` shows the face of slot 13, and `lampClip` and `handClip` move a node for 60 frames; no other clip
        /// is read.
        fn animation(&self, group: &str) -> Option<ClipGroup> {
            let moved = match group {
                "lampClip" => Some("lamp"),
                "handClip" => Some("osakaHandlingR"),
                _ => None,
            };
            if let Some(target) = moved {
                return Some(ClipGroup {
                    name: group.to_owned(),
                    period: 60.0,
                    tracks: vec![ScalarTrack {
                        target: target.to_owned(),
                        target_kind: TargetKind::Node,
                        target_type: 0,
                        component: 0,
                        curve_name: String::new(),
                        segments: vec![CurveSegment { duration: 60.0, delta: 0.0, base: 1.0 }],
                    }],
                });
            }
            (group == "faceClip").then(|| ClipGroup {
                name: group.to_owned(),
                period: 1.0,
                tracks: vec![ScalarTrack {
                    target: "osaka_face".to_owned(),
                    target_kind: TargetKind::Texture,
                    target_type: 0,
                    component: 14,
                    curve_name: String::new(),
                    segments: vec![CurveSegment { duration: 1.0, delta: 0.0, base: 13.0 }],
                }],
            })
        }

        fn sound(&self, _member: &str) -> Option<Member> {
            None
        }

        fn has_decoration(&self, _decor: &str) -> bool {
            false
        }

        fn has_decoration_clip(&self, _decor: &str, _clip: &str) -> bool {
            false
        }

        fn has_shader(&self, _name: &str) -> bool {
            false
        }

        fn canonical_name(&self, logical: &str) -> Option<&str> {
            self.groups
                .iter()
                .chain(self.textures)
                .chain(self.models)
                .copied()
                .find(|name| logical.rsplit('/').next() == Some(*name))
        }
    }

    fn mod_with(id: &str, source: &str) -> ModRules {
        ModRules {
            id: id.to_owned(),
            files: vec![RuleFile { name: format!("{id}/rules.luau"), source: source.to_owned() }],
            ..ModRules::default()
        }
    }

    #[test]
    fn a_texture_file_has_a_catalog_name() {
        assert_eq!(texture_logical_name("osaka_armEtona.tga").as_deref(), Some("OSAKA_ARMETONA"));
        assert_eq!(texture_logical_name("a.b.TGA").as_deref(), Some("A_B"));
        assert_eq!(texture_logical_name("a.png"), None);
        assert_eq!(node_lookup_name("miniSkirt::the"), "miniSkirt");
    }

    #[test]
    fn only_what_a_mod_wrote_is_checked_and_the_mod_that_wrote_it_is_named() {
        let empty = Listed { nodes: &[], textures: &[], models: &[], groups: &[] };
        assert!(Ruleset::builtin().missing_assets(&empty).is_empty(), "the built-in rules are not checked");
        let first = mod_with(
            "first",
            r#"data:extend {
                { type = "item", name = "hat", class = "accessory", price = 1 },
                { type = "accessory", name = "hat", node = "hatNode", bucket = 0 },
            }"#,
        );
        let second = mod_with(
            "second",
            r#"data:modify { type = "accessory", name = "hat", node = "otherNode" }
               data:modify { type = "shop", name = "shop", animate_clip = "noSuchClip" }"#,
        );
        let ruleset = Ruleset::with_mods(&[first, second]).expect("the rules load");
        let assets =
            Listed { nodes: &["hatNode"], textures: &[], models: &[], groups: &["tsu_hanTV", "tsu_hanTVEnding"] };
        let missing = ruleset.missing_assets(&assets);
        let owners: Vec<(&str, bool)> =
            missing.iter().map(|m| (m.owner.as_str(), m.what.contains("otherNode"))).collect();
        assert_eq!(owners, [("second", true), ("second", false)], "{missing:?}");
        assert!(missing[1].what.contains("noSuchClip") && missing[1].what.contains("`animate_clip`"), "{missing:?}");
        let kept = Listed {
            nodes: &["otherNode"],
            textures: &[],
            models: &[],
            groups: &["tsu_hanTV", "tsu_hanTVEnding", "noSuchClip"],
        };
        assert!(ruleset.missing_assets(&kept).is_empty());
    }

    /// The model of a gift is never offered, so only an item the shop sells needs one it can draw.
    #[test]
    fn an_item_of_the_shop_needs_a_model_the_shop_can_draw() {
        let toys = |offered: &str| {
            let source = format!(
                r#"data:extend {{
                    {{ type = "item", name = "toy", class = "room", {offered} }},
                    {{ type = "item_model", name = "toy", model = "BROKEN", element = "toy_root" }},
                }}"#
            );
            let ruleset = Ruleset::with_mods(&[mod_with("toys", &source)]).expect("the rules load");
            ruleset.missing_assets(&Listed { nodes: &[], textures: &[], models: &["BROKEN"], groups: &[] })
        };
        let sold = toys("price = 1");
        assert!(sold.len() == 1 && sold[0].owner == "toys", "{sold:?}");
        assert!(sold[0].what.contains("item_model `toy`: no shader for it"), "{sold:?}");
        assert_eq!(toys("offered = false"), []);
    }

    #[test]
    fn a_bound_accessory_needs_its_model_and_a_joint_of_the_actor() {
        let ruleset = Ruleset::with_mods(&[mod_with(
            "hats",
            r#"data:extend {
                { type = "item", name = "dango", class = "accessory", price = 1 },
                { type = "accessory", name = "dango", model = "DANGO", joint = "noSuchJoint", bucket = 0 },
            }"#,
        )])
        .expect("the rules load");
        let assets = Listed { nodes: &[], textures: &[], models: &[], groups: &[] };
        let missing = ruleset.missing_assets(&assets);
        assert!(missing.iter().all(|m| m.owner == "hats"), "{missing:?}");
        for named in ["names the model `DANGO`", "`noSuchJoint` is no node"] {
            assert!(missing.iter().any(|m| m.what.contains(named)), "{named}: {missing:?}");
        }
        let held = Listed { nodes: &["noSuchJoint"], textures: &[], models: &["DANGO"], groups: &[] };
        assert!(ruleset.missing_assets(&held).is_empty());
    }

    #[test]
    fn a_condition_needs_its_decoration_unless_a_later_call_removes_it() {
        let condition =
            r#"data:extend { { type = "decor_visibility", name = "night:moon", when = function(f) return true end } }"#;
        let assets = Listed { nodes: &[], textures: &[], models: &[], groups: &[] };
        let ruleset = Ruleset::with_mods(&[mod_with("night", condition)]).expect("the rules load");
        let missing = ruleset.missing_assets(&assets);
        assert!(missing.len() == 1 && missing[0].owner == "night", "{missing:?}");

        let removal = r#"data:remove { type = "decor_visibility", name = "night:moon" }"#;
        let ruleset =
            Ruleset::with_mods(&[mod_with("night", condition), mod_with("day", removal)]).expect("the rules load");
        assert!(ruleset.missing_assets(&assets).is_empty());
    }

    /// The clips a prop plays by itself move its own nodes, and it goes back to a frame they have.
    #[test]
    fn the_clips_of_a_prop_move_the_prop() {
        let missing = |clips: &str| {
            let source = format!(
                r#"data:extend {{ {{ type = "prop", name = "fair:lamp", model = "LAMP", element = "lamp_root", {clips} }} }}"#
            );
            let ruleset = Ruleset::with_mods(&[mod_with("fair", &source)]).expect("the rules load");
            let assets = Listed {
                nodes: &["osakaHandlingR"],
                textures: &[],
                models: &["LAMP"],
                groups: &["lampClip", "handClip"],
            };
            ruleset.missing_assets(&assets).into_iter().map(|missing| missing.what).collect::<Vec<_>>()
        };
        assert_eq!(missing(r#"clip = "lampClip", loop_from = 59, moves = { "lampClip" }"#), Vec::<String>::new());
        for (clips, named) in [
            (r#"clip = "lampClip", loop_from = 60"#, "`loop_from` is 60"),
            (r#"leave = "handClip""#, "moves `osakaHandlingR`"),
            (r#"moves = { "nowhere" }"#, "nowhere"),
        ] {
            let found = missing(clips);
            assert!(found.len() == 1 && found[0].contains(named), "{clips}: {found:?}");
        }
    }

    /// Clips and wrappers find a prop's nodes and its element by name among every model of the scene.
    #[test]
    fn a_prop_shares_no_node_name_with_another_model() {
        let ruleset = Ruleset::with_mods(&[mod_with(
            "tako",
            r#"data:extend { { type = "prop", name = "tako:pick", model = "TWIN", element = "osakaHandlingR" } }"#,
        )])
        .expect("the rules load");
        let assets = Listed { nodes: &["osakaHandlingR"], textures: &[], models: &["TWIN"], groups: &[] };
        let missing = ruleset.missing_assets(&assets);
        for named in ["which model `MILK` has too", "the element `osakaHandlingR` is the name of a node"] {
            assert!(missing.iter().any(|m| m.owner == "tako" && m.what.contains(named)), "{named}: {missing:?}");
        }
    }

    /// A wrapper moves a node of a room object under one that is not below it, or the pose could not be linked.
    #[test]
    fn a_wrapper_of_a_mod_moves_a_room_object_without_a_loop() {
        for (parent, child, refused) in [
            ("osakaHandlingR", "milkHandling", None),
            ("milkInit", "milkHandling", None),
            ("osaka_mdl_root", "milkHandling", None),
            ("osakaHandlingR", "osakaHandlingR", Some("`child`")),
            ("osakaHandlingR", "nowhere", Some("`child`")),
            ("nowhere", "milkHandling", Some("`parent`")),
            ("milkHandling", "milkInit", Some("can be under")),
        ] {
            let source = format!(
                r#"data:extend {{ {{ type = "action", name = "grip:take", kind = "wrapper", group = "grab",
                    zero_root = false, parent = "{parent}", child = "{child}", at_set = true }} }}"#
            );
            let ruleset = Ruleset::with_mods(&[mod_with("grip", &source)]).expect("the rules load");
            let assets = Listed { nodes: &[], textures: &[], models: &[], groups: &["grab"] };
            let wrapper: Vec<_> = ruleset
                .missing_assets(&assets)
                .into_iter()
                .filter(|missing| !missing.what.contains("one valid period"))
                .collect();
            match refused {
                None => assert!(wrapper.is_empty(), "{parent} {child}: {wrapper:?}"),
                Some(named) => assert!(
                    wrapper.len() == 1 && wrapper[0].owner == "grip" && wrapper[0].what.contains(named),
                    "{parent} {child}: {wrapper:?}"
                ),
            }
        }
    }

    #[test]
    fn a_game_action_pointed_at_a_clip_states_the_faces_the_clip_selects() {
        let ruleset = Ruleset::with_mods(&[mod_with(
            "mimic",
            r#"data:modify { type = "action", name = "stand", group = "faceClip" }"#,
        )])
        .expect("the rules load");
        let assets = Listed { nodes: &[], textures: &[], models: &[], groups: &["faceClip"] };
        let missing = ruleset.missing_assets(&assets);
        assert!(
            missing.iter().any(|m| m.owner == "mimic" && m.what.contains("`stand` selects face slot 13")),
            "{missing:?}"
        );
    }

    #[test]
    fn a_garment_texture_must_be_a_tga_the_content_holds() {
        let ruleset = Ruleset::with_mods(&[mod_with(
            "dresser",
            r#"data:modify { type = "garment", name = "swim", pairs = { { "osaka2003E_m1", "mine.tga" }, { "osaka2003E_m4", "mine.png" } } }"#,
        )])
        .expect("the rules load");
        let assets = Listed { nodes: &[], textures: &["MINE"], models: &[], groups: &[] };
        let missing = ruleset.missing_assets(&assets);
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert!(missing[0].what.contains("mine.png"), "{missing:?}");
    }

    #[test]
    fn a_model_a_card_an_end_image_and_a_handle_clip_must_be_in_the_content() {
        let ruleset = Ruleset::with_mods(&[mod_with(
            "toys",
            r#"data:extend {
                { type = "item", name = "toy", class = "room", price = 1 },
                { type = "item_model", name = "toy", model = "TOYMODEL", element = "toy_root" },
                { type = "item_handle", name = "TOYMODEL", group = "toyHandle" },
                { type = "shop_card", name = "toy", texture = "TV_ITEM_TOY" },
                { type = "end_texture", name = "END_TOY" },
            }"#,
        )])
        .expect("the rules load");
        let bare = Listed { nodes: &[], textures: &[], models: &[], groups: &[] };
        let missing = ruleset.missing_assets(&bare);
        let named = |what: &str| missing.iter().any(|m| m.owner == "toys" && m.what.contains(what));
        assert!(named("model `TOYMODEL`") && named("clip group `toyHandle`"), "{missing:?}");
        assert!(named("texture `TV_ITEM_TOY`") && named("texture `END_TOY`"), "{missing:?}");
        assert_eq!(missing.len(), 4, "{missing:?}");
        let full =
            Listed { nodes: &[], textures: &["TV_ITEM_TOY", "END_TOY"], models: &["TOYMODEL"], groups: &["toyHandle"] };
        assert!(ruleset.missing_assets(&full).is_empty());
        let taken = Listed { nodes: &["toy_root"], ..full };
        let missing = ruleset.missing_assets(&taken);
        assert!(missing.len() == 1 && missing[0].what.contains("element `toy_root`"), "{missing:?}");
    }

    #[test]
    fn a_clicked_node_must_be_in_the_scene_and_the_mod_that_names_it_answers_for_it() {
        let ruleset = Ruleset::with_mods(&[mod_with(
            "touch",
            r#"data:extend {
                { type = "reaction", name = "touch:tv", trigger = "poke", node = "tvRoot::the", script = "stand" },
                { type = "reaction", name = "touch:lamp", trigger = "poke", node = "noLamp", script = "stand" },
                { type = "audio_event", name = "touch:tap", trigger = "poke", node = "noChair", sound = "tap" },
            }"#,
        )])
        .expect("the rules load");
        let assets = Listed { nodes: &["tvRoot"], textures: &[], models: &[], groups: &[] };
        let nodes: Vec<MissingAsset> =
            ruleset.missing_assets(&assets).into_iter().filter(|missing| missing.what.contains("scene node")).collect();
        assert!(nodes.iter().all(|missing| missing.owner == "touch"), "{nodes:?}");
        let named = |node: &str| nodes.iter().any(|missing| missing.what.contains(node));
        assert!(named("noLamp") && named("noChair") && !named("tvRoot"), "{nodes:?}");
        assert_eq!(ruleset.poke_nodes(), ["tvRoot", "noLamp", "noChair"]);
    }

    #[test]
    fn a_garment_that_does_not_fit_may_name_what_the_content_lacks() {
        let bare = Listed { nodes: &[], textures: &[], models: &[], groups: &[] };
        let body = r#"data:extend { { type = "body", name = "mannequin" } }"#;
        let takes =
            r#"data:modify { type = "garment", name = "clothDefault", body = "mannequin", unset = { "node" } }"#;
        let doll = mod_with("doll", &format!("{body} {takes}"));
        let dress = mod_with(
            "dress",
            r#"data:extend {
                { type = "item", name = "redDress", class = "clothing", price = 1 },
                { type = "garment", name = "redDress", ordinary_excluded = false, alternative = 0, node = "redSkirt",
                  pairs = { { "osaka2003E_m4", "red.tga" } } },
            }"#,
        );
        let ruleset = Ruleset::with_mods(&[doll, dress.clone()]).expect("the rules load");
        assert!(ruleset.missing_assets(&bare).is_empty());
        // Without the body the dress fits, so what it names must be there.
        let missing = Ruleset::with_mods(&[dress]).expect("the rules load").missing_assets(&bare);
        assert_eq!(missing.len(), 2, "{missing:?}");
        // Saying that a garment of the game fits answers for the node it keeps.
        let keeps = mod_with(
            "doll",
            &format!(r#"{body} data:modify {{ type = "garment", name = "clothDefault", body = "mannequin" }}"#),
        );
        let missing = Ruleset::with_mods(&[keeps]).expect("the rules load").missing_assets(&bare);
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert!(missing[0].owner == "doll" && missing[0].what.contains("`osaka_clothStandard`"), "{missing:?}");
    }
}
