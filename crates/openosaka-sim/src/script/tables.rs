//! The data stage's plain tables: items, accessories, registered actions and garments.
//!
//! These prototypes carry no function: the data stage reads them into owned values, and the domain modules (`items`,
//! `registry`, `clothing`) turn them into the rows they use. Order is meaning here (the registry's construction order, the
//! wardrobe's order), so every list keeps the order of its declarations.

use super::ScriptError;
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

fn get<T: mlua::FromLua>(prototype: &Table, field: &str, what: &str) -> Result<T, ScriptError> {
    prototype.get(field).map_err(|e| ScriptError::invalid(format!("{what}: `{field}`: {e}")))
}

fn required<T: mlua::FromLua>(prototype: &Table, field: &str, what: &str) -> Result<T, ScriptError> {
    let value: Option<T> = get(prototype, field, what)?;
    value.ok_or_else(|| ScriptError::invalid(format!("{what}: `{field}` is missing")))
}

fn pairs_of(prototype: &Table, what: &str) -> Result<Vec<PairDef>, ScriptError> {
    let list: Option<Table> = get(prototype, "pairs", what)?;
    let Some(list) = list else { return Ok(Vec::new()) };
    let mut pairs = Vec::new();
    for pair in list.sequence_values::<Table>() {
        let pair = pair.map_err(|e| ScriptError::lua(what, e))?;
        pairs.push(PairDef {
            material: pair.get(1).map_err(|e| ScriptError::lua(what, e))?,
            texture: pair.get(2).map_err(|e| ScriptError::lua(what, e))?,
        });
    }
    Ok(pairs)
}

pub(super) fn declare_item(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    let class: String = required(prototype, "class", what)?;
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
    let price: u32 = required(prototype, "price", what)?;
    if defs.items.iter().any(|item| item.name == name) {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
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
    let node: String = required(prototype, "node", what)?;
    let bucket: usize = required(prototype, "bucket", what)?;
    if defs.accessories.iter().any(|accessory| accessory.name == name) {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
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
    let kind: String = required(prototype, "kind", what)?;
    let group: Option<String> = get(prototype, "group", what)?;
    let kind = match kind.as_str() {
        "clip" => ActionKindDef::Clip { zero_root: required(prototype, "zero_root", what)? },
        "walk" => ActionKindDef::Walk { rate: required::<f64>(prototype, "rate", what)? as f32 },
        "wrapper" => ActionKindDef::Wrapper {
            parent: required(prototype, "parent", what)?,
            child: required(prototype, "child", what)?,
            at_set: required(prototype, "at_set", what)?,
        },
        "wait" => ActionKindDef::Wait,
        "fade" => ActionKindDef::Fade,
        "callback" => {
            let callback: String = required(prototype, "callback", what)?;
            ActionKindDef::Callback(match callback.as_str() {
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
            })
        }
        _ => {
            return Err(ScriptError::invalid(format!(
                "{what}: the kind `{kind}` is not clip, walk, wrapper, wait, fade or callback"
            )));
        }
    };
    let needs_group =
        matches!(kind, ActionKindDef::Clip { .. } | ActionKindDef::Walk { .. } | ActionKindDef::Wrapper { .. });
    let group = match (group, needs_group) {
        (Some(group), true) if !group.is_empty() => group,
        (None, false) => String::new(),
        (None, true) => return Err(ScriptError::invalid(format!("{what}: `group` is missing"))),
        (Some(_), _) => {
            return Err(ScriptError::invalid(format!("{what}: `group` belongs to clips, walks and wrappers")));
        }
    };
    let layer: Option<String> = get(prototype, "layer", what)?;
    let layer = match layer {
        None => Layer::Original,
        Some(layer) => Layer::from_name(&layer)
            .ok_or_else(|| ScriptError::invalid(format!("{what}: the layer `{layer}` is not original or openosaka")))?,
    };
    if defs.actions.iter().any(|action| action.name == name) {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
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
    let ordinary_excluded: bool = required(prototype, "ordinary_excluded", what)?;
    let node: Option<String> = get(prototype, "node", what)?;
    let alternative: usize = required(prototype, "alternative", what)?;
    let pairs = pairs_of(prototype, what)?;
    if defs.garments.iter().any(|garment| garment.name == name) {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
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
    let pairs = pairs_of(prototype, what)?;
    if defs.alternatives.iter().any(|alternative| alternative.node == name) {
        return Err(ScriptError::invalid(format!("{what} is declared twice")));
    }
    defs.alternatives.push(AlternativeDef { node: name.to_owned(), pairs });
    Ok(())
}
