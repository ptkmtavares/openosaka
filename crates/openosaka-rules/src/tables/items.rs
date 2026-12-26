//! Items, accessories, registered actions, garments, body variants and the actor's body.

use super::TableDefs;
use crate::action_events::events_of;
use crate::layer::Layer;
use crate::read::{
    self, flag, only_fields, required_flag, required_number, required_text, required_whole, table, text, text_pair,
    whole,
};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;
use openosaka_content::native_save;

/// The role of an item as the actor sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemClass {
    /// A `004e5440` receiver: worn on a scene node.
    Accessory,
    /// A `004e54c8` receiver: a garment.
    Clothing,
    /// A `004e550c` receiver: a room item with its own model.
    RoomItem,
    /// The `004e5550` receiver that starts the ending.
    Ending,
}

/// One receiver of the actor's item registry.
#[derive(Debug, Clone)]
pub struct ItemDef {
    /// The registry key.
    pub name: String,
    /// The receiver class.
    pub class: ItemClass,
    /// The price: the minimum balance for an offer and the amount charged. An item the shop does not offer has none, 0.
    pub price: u32,
    /// Whether the shop offers it. One it does not offer is not counted in the completion percent nor needed for the
    /// ending: a script gives it with `a.give`.
    pub offered: bool,
    /// She owns it when a game starts.
    pub start: bool,
    /// The name the menus show, of any script; `None` shows the key, spelled out. The save keeps the key.
    pub label: Option<String>,
}

/// The longest `label` of an item, in characters: a tile of the menu cuts a longer one short.
const MAX_LABEL: usize = 64;

/// An accessory's look and `changeAcce` bucket.
#[derive(Debug, Clone)]
pub struct AccessoryDef {
    /// The registry key of the accessory item.
    pub name: String,
    /// What shows while it is worn.
    pub look: AccessoryLook,
    /// The `changeAcce` bucket: 0 caps, 1 ears, 2 glasses, 3 tails and belt, 4 sets.
    pub bucket: usize,
    /// The accessories with the same set are put on and taken off together by `a.wear` and `a.unwear`, and a
    /// `changeAcce` that draws one wears the others.
    pub set: Option<String>,
}

/// What an accessory shows on the actor while it is worn.
#[derive(Debug, Clone)]
pub enum AccessoryLook {
    /// A scene node of the OSAKA HGM, shown in place.
    Node(String),
    /// A rigid model of its own that follows a joint of the actor.
    Bound(BoundModel),
}

/// A model fixed to a joint of the actor.
#[derive(Debug, Clone)]
pub struct BoundModel {
    /// The content's model name.
    pub model: String,
    /// The node of the actor's model that carries it.
    pub joint: String,
    /// The model's translation, rotation (radians) and scale in the joint's frame.
    pub transform: [f32; 9],
}

/// A callback object of the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackName {
    /// `changeAcce`.
    ChangeAcce,
    /// `changeCloth`.
    ChangeCloth,
    /// `roomOut`.
    RoomOut,
    /// `eaten`.
    Eaten,
    /// `japanet`.
    Japanet,
    /// `ending`.
    Ending,
}

/// The constructor family of a registered action.
#[derive(Debug, Clone)]
pub enum ActionKindDef {
    /// A clip.
    Clip {
        /// Byte `+10`, constructor argument 3.
        zero_root: bool,
    },
    /// A walk.
    Walk {
        /// The `+8c` word, constructor argument 5.
        rate: f32,
    },
    /// A wrapper: the clip path, re-parenting a prop.
    Wrapper {
        /// Byte `+10`, which the original's wrapper constructor always sets.
        zero_root: bool,
        /// The `+7c` node the setter or the retire hook re-parents.
        parent: String,
        /// The `+80` node it re-parents under it.
        child: String,
        /// Constructor argument 7 (`+78 == 0`: setter, else retire hook).
        at_set: bool,
    },
    /// The `wait` timer.
    Wait,
    /// The `fadeColor` timer.
    Fade,
    /// A callback object.
    Callback(CallbackName),
}

/// One registered action object, in construction order.
#[derive(Debug, Clone)]
pub struct ActionDef {
    /// The action object name.
    pub name: String,
    /// The owning animation group; empty for the kinds that have none.
    pub group: String,
    /// The constructor family.
    pub kind: ActionKindDef,
    /// The layer that registers it.
    pub layer: Layer,
    /// Whether the action takes Osaka out of the scene or brings her back.
    pub teleports: bool,
    /// The frames of its clip its `events` happen at, each once, in order; what they do is in the rules.
    pub event_frames: Vec<u32>,
}

/// A material and the texture it shows.
#[derive(Debug, Clone)]
pub struct PairDef {
    /// The material name.
    pub material: String,
    /// The texture file it shows.
    pub texture: String,
}

/// One garment of the wardrobe, in the original's registry order.
#[derive(Debug, Clone)]
pub struct GarmentDef {
    /// The registry key of the garment.
    pub name: String,
    /// Whether ordinary mode (no `HirahiraMode`) leaves it out.
    pub ordinary_excluded: bool,
    /// The scene node it shows, if it has one.
    pub node: Option<String>,
    /// The body variant it selects, an index into the alternatives.
    pub alternative: usize,
    /// The material textures it sets.
    pub pairs: Vec<PairDef>,
    /// The `body` it was made for; `None` is the game's own. It fits while that body is in force
    /// ([`TableDefs::fits`]).
    pub body: Option<String>,
}

/// A body node variant a garment can select, and its textures.
#[derive(Debug, Clone)]
pub struct AlternativeDef {
    /// The scene node of the variant.
    pub node: String,
    /// The material textures it sets.
    pub pairs: Vec<PairDef>,
}

/// A set of accessories `changeAcce` draws for and wears together. Source: `0044cb50`.
#[derive(Debug, Clone, Copy)]
pub struct AccessorySet {
    /// The accessory the set is drawn for.
    pub head: &'static str,
    /// The accessories worn with it, which must all be active.
    pub partners: &'static [&'static str],
    /// The buckets the set leaves out of the following draws.
    pub disabled_buckets: &'static [usize],
}

/// The sets, which the accessories of [`SET_BUCKET`] belong to. Source: `0044cb50`.
pub const ACCESSORY_SETS: [AccessorySet; 2] = [
    AccessorySet { head: "haibane", partners: &["haibaneRing"], disabled_buckets: &[0] },
    AccessorySet {
        head: "etonaOsage",
        partners: &["etonaWing", "etonaKubiwa", "etonaBraceletR", "etonaBraceletL"],
        disabled_buckets: &[0, 1, 3],
    },
];

/// The `changeAcce` bucket of the sets, and the last one: 0 to 3 hold the accessories drawn one by one.
pub const SET_BUCKET: usize = 4;
/// Most garments the wardrobe holds: the selection keeps one bit per garment in a `u32`.
pub const MAX_GARMENTS: usize = 32;

fn declared_twice(what: &str) -> ScriptError {
    ScriptError::invalid(format!("{what} is declared twice"))
}

fn pairs_of(prototype: &Table, what: &str) -> Result<Vec<PairDef>, ScriptError> {
    let Some(list) = table(prototype, "pairs", what)? else { return Ok(Vec::new()) };
    read::tables(&list, what)?
        .iter()
        .map(|pair| text_pair(pair, what).map(|(material, texture)| PairDef { material, texture }))
        .collect()
}

pub(super) fn declare_item(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("item"), what)?;
    let class = required_text(prototype, "class", what)?;
    let class = match class.as_str() {
        "accessory" => ItemClass::Accessory,
        "clothing" => ItemClass::Clothing,
        "room" => ItemClass::RoomItem,
        "ending" => ItemClass::Ending,
        _ => {
            return Err(ScriptError::invalid(format!(
                "{what}: the class `{class}` is not accessory, clothing, room or ending"
            )));
        }
    };
    let offered = flag(prototype, "offered", what)?.unwrap_or(true);
    if !offered && class == ItemClass::Ending {
        return Err(ScriptError::invalid(format!("{what}: `offered` is not for the ending")));
    }
    let start = flag(prototype, "start", what)?.unwrap_or(false);
    if start && class == ItemClass::Ending {
        return Err(ScriptError::invalid(format!("{what}: `start` is not for the ending")));
    }
    // A mod that takes an item out of the shop through `data.raw` leaves its price in place, which nothing then reads.
    let price = if offered {
        required_whole(prototype, "price", u32::MAX, what)?
    } else {
        whole(prototype, "price", u32::MAX, what)?;
        0
    };
    if !native_save::is_item_key(name.as_bytes()) {
        return Err(ScriptError::invalid(format!(
            "{what}: the name of an item is 1 to {} printable ASCII characters, as the save stores it",
            native_save::MAX_KEY
        )));
    }
    let label = text(prototype, "label", what)?;
    if label.as_deref().is_some_and(|label| {
        label.trim().is_empty() || label.chars().count() > MAX_LABEL || label.chars().any(char::is_control)
    }) {
        return Err(ScriptError::invalid(format!(
            "{what}: `label` is 1 to {MAX_LABEL} characters on one line, not all spaces"
        )));
    }
    if defs.items.iter().any(|item| item.name == name) {
        return Err(declared_twice(what));
    }
    defs.items.push(ItemDef { name: name.to_owned(), class, price, offered, start, label });
    Ok(())
}

/// The look of the accessory `prototype` declares: its `node`, or a `model` on a `joint`.
fn look_of(prototype: &Table, what: &str) -> Result<AccessoryLook, ScriptError> {
    const PLACEMENT: [&str; 3] = ["position", "rotation", "scale"];
    let node = text(prototype, "node", what)?;
    let model = text(prototype, "model", what)?;
    let joint = text(prototype, "joint", what)?;
    let mut transform = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let mut placed = None;
    for (field, part) in PLACEMENT.iter().zip(transform.as_chunks_mut::<3>().0) {
        if let Some(list) = read::table(prototype, field, what)? {
            part.copy_from_slice(&read::float_list::<3>(&list, field, what)?);
            if !part.iter().all(|value| value.is_finite()) {
                return Err(ScriptError::invalid(format!("{what}: `{field}` is not finite")));
            }
            placed = Some(*field);
        }
    }
    match (node, model, joint) {
        (Some(node), None, None) => match placed {
            None => Ok(AccessoryLook::Node(node)),
            Some(field) => Err(ScriptError::invalid(format!(
                "{what}: `{field}` places a `model`; a `node` stays where the actor's model has it"
            ))),
        },
        (None, Some(model), Some(joint)) => {
            if model.is_empty() || joint.is_empty() {
                return Err(ScriptError::invalid(format!("{what}: `model` and `joint` name something")));
            }
            if transform[6..].iter().any(|scale| *scale <= 0.0) {
                return Err(ScriptError::invalid(format!("{what}: `scale` must be above zero")));
            }
            Ok(AccessoryLook::Bound(BoundModel { model, joint, transform }))
        }
        _ => Err(ScriptError::invalid(format!(
            "{what}: give either `node`, or `model` with the `joint` that carries it"
        ))),
    }
}

pub(super) fn declare_accessory(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("accessory"), what)?;
    let look = look_of(prototype, what)?;
    let bucket = required_whole(prototype, "bucket", SET_BUCKET as u32, what)? as usize;
    // `changeAcce` wears the accessories of this bucket as parts of a set only.
    if bucket == SET_BUCKET && !ACCESSORY_SETS.iter().any(|set| set.head == name || set.partners.contains(&name)) {
        return Err(ScriptError::invalid(format!(
            "{what}: `bucket` {SET_BUCKET} holds the sets the game wears and no set has `{name}`, so it would never be \
             worn; use a bucket from 0 to 3"
        )));
    }
    if defs.accessories.iter().any(|accessory| accessory.name == name) {
        return Err(declared_twice(what));
    }
    let set = read::text(prototype, "set", what)?;
    if set.as_deref() == Some("") {
        return Err(ScriptError::invalid(format!("{what}: `set` names something")));
    }
    defs.accessories.push(AccessoryDef { name: name.to_owned(), look, bucket, set });
    Ok(())
}

pub(super) fn declare_action(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    let kind = required_text(prototype, "kind", what)?;
    let (kind, fields): (_, &[&str]) = match kind.as_str() {
        "clip" => (
            ActionKindDef::Clip { zero_root: required_flag(prototype, "zero_root", what)? },
            &["group", "zero_root", "teleports", "events"],
        ),
        "walk" => {
            let rate = required_number(prototype, "rate", what)? as f32;
            // A walk that does not move never arrives.
            if !(rate > 0.0 && rate.is_finite()) {
                return Err(ScriptError::invalid(format!("{what}: `rate` is {rate}, and a walk moves at more than 0")));
            }
            (ActionKindDef::Walk { rate }, &["group", "rate", "teleports"])
        }
        "wrapper" => (
            ActionKindDef::Wrapper {
                zero_root: required_flag(prototype, "zero_root", what)?,
                parent: required_text(prototype, "parent", what)?,
                child: required_text(prototype, "child", what)?,
                at_set: required_flag(prototype, "at_set", what)?,
            },
            &["group", "zero_root", "parent", "child", "at_set", "teleports", "events"],
        ),
        "wait" => (ActionKindDef::Wait, &[]),
        "fade" => (ActionKindDef::Fade, &[]),
        "callback" => {
            let callback = required_text(prototype, "callback", what)?;
            let callback = match callback.as_str() {
                "change_acce" => CallbackName::ChangeAcce,
                "change_cloth" => CallbackName::ChangeCloth,
                "room_out" => CallbackName::RoomOut,
                "eaten" => CallbackName::Eaten,
                "japanet" => CallbackName::Japanet,
                "ending" => CallbackName::Ending,
                _ => {
                    return Err(ScriptError::invalid(format!(
                        "{what}: the callback `{callback}` is not one the actor has"
                    )));
                }
            };
            (ActionKindDef::Callback(callback), &["callback"])
        }
        _ => {
            return Err(ScriptError::invalid(format!(
                "{what}: the kind `{kind}` is not clip, walk, wrapper, wait, fade or callback"
            )));
        }
    };
    let mut allowed = vec!["type", "name", "kind", "layer"];
    allowed.extend_from_slice(fields);
    only_fields(prototype, &allowed, what)?;
    let group = if fields.contains(&"group") {
        let group = required_text(prototype, "group", what)?;
        if group.is_empty() {
            return Err(ScriptError::invalid(format!("{what}: `group` is empty")));
        }
        group
    } else {
        String::new()
    };
    let layer = match text(prototype, "layer", what)? {
        None => Layer::Original,
        Some(layer) => Layer::from_name(&layer)
            .ok_or_else(|| ScriptError::invalid(format!("{what}: the layer `{layer}` is not original or openosaka")))?,
    };
    if defs.actions.iter().any(|action| action.name == name) {
        return Err(declared_twice(what));
    }
    let teleports = flag(prototype, "teleports", what)?.unwrap_or(false);
    let mut event_frames: Vec<u32> = events_of(prototype, what)?.into_iter().map(|(frame, _)| frame).collect();
    event_frames.sort_unstable();
    event_frames.dedup();
    defs.actions.push(ActionDef { name: name.to_owned(), group, kind, layer, teleports, event_frames });
    Ok(())
}

pub(super) fn declare_garment(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("garment"), what)?;
    let ordinary_excluded = required_flag(prototype, "ordinary_excluded", what)?;
    let node = text(prototype, "node", what)?;
    let alternative = required_whole(prototype, "alternative", u32::MAX, what)? as usize;
    let pairs = pairs_of(prototype, what)?;
    let body = text(prototype, "body", what)?;
    if body.as_deref() == Some("") {
        return Err(ScriptError::invalid(format!("{what}: `body` names something")));
    }
    if defs.garments.iter().any(|garment| garment.name == name) {
        return Err(declared_twice(what));
    }
    defs.garments.push(GarmentDef { name: name.to_owned(), ordinary_excluded, node, alternative, pairs, body });
    Ok(())
}

/// A body is in force from its declaration on: the last one declared wins.
pub(super) fn declare_body(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("body"), what)?;
    defs.body = Some(name.to_owned());
    Ok(())
}

pub(super) fn declare_alternative(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "pairs"], what)?;
    let pairs = pairs_of(prototype, what)?;
    if defs.alternatives.iter().any(|alternative| alternative.node == name) {
        return Err(declared_twice(what));
    }
    defs.alternatives.push(AlternativeDef { node: name.to_owned(), pairs });
    Ok(())
}
