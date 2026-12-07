//! The data stage's plain tables: items, accessories, registered actions and garments.
//!
//! These prototypes carry no function: the data stage reads them into owned values, and the domain modules (`items`,
//! `registry`, `clothing`) turn them into the rows they use. Order is meaning here (the registry's construction order, the
//! wardrobe's order), so every list keeps the order of its declarations.

use super::ScriptError;
use super::read::{
    only_fields, required_flag, required_number, required_text, required_whole, table, tables, text, text_pair,
};
use crate::layer::Layer;
use mlua::Table;

/// The role of an item as the actor sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemClass {
    Accessory,
    Clothing,
    RoomItem,
    Ending,
}

/// One receiver of the actor's item registry: `(key, class, price)`.
#[derive(Debug, Clone)]
pub(crate) struct ItemDef {
    pub(crate) name: String,
    pub(crate) class: ItemClass,
    pub(crate) price: u32,
}

/// An accessory's scene node and `changeAcce` bucket.
#[derive(Debug, Clone)]
pub(crate) struct AccessoryDef {
    pub(crate) name: String,
    pub(crate) node: String,
    pub(crate) bucket: usize,
}

/// A callback object of the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallbackName {
    ChangeAcce,
    ChangeCloth,
    RoomOut,
    Eaten,
    Japanet,
    Ending,
}

/// The constructor family of a registered action.
#[derive(Debug, Clone)]
pub(crate) enum ActionKindDef {
    Clip { zero_root: bool },
    Walk { rate: f32 },
    Wrapper { parent: String, child: String, at_set: bool },
    Wait,
    Fade,
    Callback(CallbackName),
}

/// One registered action object, in construction order.
#[derive(Debug, Clone)]
pub(crate) struct ActionDef {
    pub(crate) name: String,
    pub(crate) group: String,
    pub(crate) kind: ActionKindDef,
    pub(crate) layer: Layer,
}

/// A material and the texture it shows.
#[derive(Debug, Clone)]
pub(crate) struct PairDef {
    pub(crate) material: String,
    pub(crate) texture: String,
}

/// One garment of the wardrobe, in the original's registry order.
#[derive(Debug, Clone)]
pub(crate) struct GarmentDef {
    pub(crate) name: String,
    /// Whether ordinary mode (no `HirahiraMode`) leaves it out.
    pub(crate) ordinary_excluded: bool,
    pub(crate) node: Option<String>,
    pub(crate) alternative: usize,
    pub(crate) pairs: Vec<PairDef>,
}

/// A body node variant a garment can select, and its textures.
#[derive(Debug, Clone)]
pub(crate) struct AlternativeDef {
    pub(crate) node: String,
    pub(crate) pairs: Vec<PairDef>,
}

/// Everything the plain prototypes declared.
#[derive(Debug, Default, Clone)]
pub(crate) struct TableDefs {
    pub(crate) items: Vec<ItemDef>,
    pub(crate) accessories: Vec<AccessoryDef>,
    pub(crate) actions: Vec<ActionDef>,
    pub(crate) garments: Vec<GarmentDef>,
    pub(crate) alternatives: Vec<AlternativeDef>,
}

/// Most `changeAcce` buckets an accessory can name: caps, ears, glasses, tails and belt, sets.
const MAX_BUCKET: u32 = 4;
/// Most garments the wardrobe holds: the selection keeps one bit per garment in a `u32`.
pub(crate) const MAX_GARMENTS: usize = 32;

fn declared_twice(what: &str) -> ScriptError {
    ScriptError::invalid(format!("{what} is declared twice"))
}

fn pairs_of(prototype: &Table, what: &str) -> Result<Vec<PairDef>, ScriptError> {
    let Some(list) = table(prototype, "pairs", what)? else { return Ok(Vec::new()) };
    tables(&list, what)?
        .iter()
        .map(|pair| text_pair(pair, what).map(|(material, texture)| PairDef { material, texture }))
        .collect()
}

pub(super) fn declare_item(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "class", "price"], what)?;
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
    let price = required_whole(prototype, "price", u32::MAX, what)?;
    if defs.items.iter().any(|item| item.name == name) {
        return Err(declared_twice(what));
    }
    defs.items.push(ItemDef { name: name.to_owned(), class, price });
    Ok(())
}

pub(super) fn declare_accessory(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "node", "bucket"], what)?;
    let node = required_text(prototype, "node", what)?;
    let bucket = required_whole(prototype, "bucket", MAX_BUCKET, what)? as usize;
    if defs.accessories.iter().any(|accessory| accessory.name == name) {
        return Err(declared_twice(what));
    }
    defs.accessories.push(AccessoryDef { name: name.to_owned(), node, bucket });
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
        "clip" => {
            (ActionKindDef::Clip { zero_root: required_flag(prototype, "zero_root", what)? }, &["group", "zero_root"])
        }
        "walk" => {
            let rate = required_number(prototype, "rate", what)?;
            (ActionKindDef::Walk { rate: rate as f32 }, &["group", "rate"])
        }
        "wrapper" => (
            ActionKindDef::Wrapper {
                parent: required_text(prototype, "parent", what)?,
                child: required_text(prototype, "child", what)?,
                at_set: required_flag(prototype, "at_set", what)?,
            },
            &["group", "parent", "child", "at_set"],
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
    defs.actions.push(ActionDef { name: name.to_owned(), group, kind, layer });
    Ok(())
}

pub(super) fn declare_garment(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "ordinary_excluded", "node", "alternative", "pairs"], what)?;
    let ordinary_excluded = required_flag(prototype, "ordinary_excluded", what)?;
    let node = text(prototype, "node", what)?;
    let alternative = required_whole(prototype, "alternative", u32::MAX, what)? as usize;
    let pairs = pairs_of(prototype, what)?;
    if defs.garments.iter().any(|garment| garment.name == name) {
        return Err(declared_twice(what));
    }
    defs.garments.push(GarmentDef { name: name.to_owned(), ordinary_excluded, node, alternative, pairs });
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

impl TableDefs {
    /// Fails on what the simulation would otherwise meet as a panic or a silent change of order: receivers out of key-byte
    /// order (the item map's order, which the candidate scan follows), an accessory without a receiver or a receiver of the
    /// class without an accessory, a garment that selects a missing body variant and a wardrobe too large for its bit mask.
    pub(crate) fn check(&self) -> Result<(), ScriptError> {
        let invalid = |message: String| Err(ScriptError::invalid(message));
        if let Some(pair) = self.items.windows(2).find(|pair| pair[0].name.as_bytes() >= pair[1].name.as_bytes()) {
            return invalid(format!("the items are not in key-byte order at `{}`, `{}`", pair[0].name, pair[1].name));
        }
        for accessory in &self.accessories {
            let class = self.items.iter().find(|item| item.name == accessory.name).map(|item| item.class);
            if class != Some(ItemClass::Accessory) {
                return invalid(format!("the accessory `{}` is not an item of the class accessory", accessory.name));
            }
        }
        for item in self.items.iter().filter(|item| item.class == ItemClass::Accessory) {
            if !self.accessories.iter().any(|accessory| accessory.name == item.name) {
                return invalid(format!("the accessory item `{}` has no accessory prototype", item.name));
            }
        }
        if self.garments.len() > MAX_GARMENTS {
            return invalid(format!("{} garments, at most {MAX_GARMENTS} fit the wardrobe", self.garments.len()));
        }
        for garment in &self.garments {
            if garment.alternative >= self.alternatives.len() {
                return invalid(format!(
                    "the garment `{}` selects the body variant {} of {}",
                    garment.name,
                    garment.alternative,
                    self.alternatives.len()
                ));
            }
        }
        Ok(())
    }
}
