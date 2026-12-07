//! The data stage's plain tables: items, accessories, registered actions, garments, sound cues, and the shop's and the
//! ending's timing.
//!
//! These prototypes carry no function: the data stage reads them into owned values, and the domain modules (`items`,
//! `registry`, `clothing`) turn them into the rows they use. Order is meaning here (the registry's construction order, the
//! wardrobe's order), so every list keeps the order of its declarations.

use super::ScriptError;
use super::read::{
    flag, only_fields, required_flag, required_floats, required_number, required_text, required_whole, table, tables,
    text, text_pair,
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
    /// Whether the action takes Osaka out of the scene or brings her back.
    pub(crate) teleports: bool,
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

/// The cues the simulation raises by itself, by the event that raises them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Cues {
    pub(crate) shop_open: String,
    pub(crate) shop_pay: String,
    pub(crate) doorbell: String,
}

/// The TV shop's clips, timing and money dial.
#[derive(Debug, Clone)]
pub(crate) struct ShopTuning {
    pub(crate) countdown_rate: f32,
    pub(crate) close_after_ms: f32,
    pub(crate) spin_step: f32,
    pub(crate) dial_initial_rate: f32,
    pub(crate) dial_ease_rate: f32,
    pub(crate) dial_ease_limit: f32,
    pub(crate) dial_ease_base: f32,
    pub(crate) dial_ease_curve_rate: f32,
    pub(crate) dial_ease_angle: f32,
}

/// The ending scene's clip, timers, counters and smoke particles.
#[derive(Debug, Clone)]
pub(crate) struct EndingTuning {
    pub(crate) roll_speed: f32,
    pub(crate) camera_distance: f32,
    pub(crate) init_duration_ms: f32,
    pub(crate) camera_eye: [f32; 3],
    pub(crate) fade_out_mask_start_ms: f32,
    pub(crate) fade_out_mask_end_ms: f32,
    pub(crate) fade_out_end_ms: f32,
    pub(crate) fade_in_mask_start_ms: f32,
    pub(crate) fade_in_mask_end_ms: f32,
    pub(crate) freeze_from_roll_update: u32,
    pub(crate) exit_last_update: u32,
    pub(crate) emission_start: [f32; 3],
    pub(crate) emission_end: [f32; 3],
    pub(crate) hidden_size: f32,
}

/// Everything the plain prototypes declared.
#[derive(Debug, Default, Clone)]
pub(crate) struct TableDefs {
    pub(crate) items: Vec<ItemDef>,
    pub(crate) accessories: Vec<AccessoryDef>,
    pub(crate) actions: Vec<ActionDef>,
    pub(crate) garments: Vec<GarmentDef>,
    pub(crate) alternatives: Vec<AlternativeDef>,
    /// `(property base, cue key)` of the sound nodes, in handle-slot order.
    pub(crate) sound_cues: Vec<(String, String)>,
    /// The scene elements the sound walker visits, in walker order.
    pub(crate) sound_elements: Vec<String>,
    /// The cues the simulation raises, by event name.
    pub(crate) cues: Vec<(String, String)>,
    pub(crate) shop: Option<ShopTuning>,
    pub(crate) ending: Option<EndingTuning>,
}

/// Most `changeAcce` buckets an accessory can name: caps, ears, glasses, tails and belt, sets.
const MAX_BUCKET: u32 = 4;
/// The events the simulation raises a cue for.
const REQUIRED_CUES: [&str; 3] = ["shop_open", "shop_pay", "doorbell"];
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
        "clip" => (
            ActionKindDef::Clip { zero_root: required_flag(prototype, "zero_root", what)? },
            &["group", "zero_root", "teleports"],
        ),
        "walk" => {
            let rate = required_number(prototype, "rate", what)?;
            (ActionKindDef::Walk { rate: rate as f32 }, &["group", "rate", "teleports"])
        }
        "wrapper" => (
            ActionKindDef::Wrapper {
                parent: required_text(prototype, "parent", what)?,
                child: required_text(prototype, "child", what)?,
                at_set: required_flag(prototype, "at_set", what)?,
            },
            &["group", "parent", "child", "at_set", "teleports"],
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
    defs.actions.push(ActionDef { name: name.to_owned(), group, kind, layer, teleports });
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

pub(super) fn declare_sound_cue(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "cue"], what)?;
    let cue = required_text(prototype, "cue", what)?;
    if defs.sound_cues.iter().any(|(base, _)| base == name) {
        return Err(declared_twice(what));
    }
    defs.sound_cues.push((name.to_owned(), cue));
    Ok(())
}

pub(super) fn declare_sound_element(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name"], what)?;
    if !name.ends_with("_root") {
        return Err(ScriptError::invalid(format!("{what}: an element is named `<item>_root`")));
    }
    if defs.sound_elements.iter().any(|element| element == name) {
        return Err(declared_twice(what));
    }
    defs.sound_elements.push(name.to_owned());
    Ok(())
}

pub(super) fn declare_cue(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "key"], what)?;
    if !REQUIRED_CUES.contains(&name) {
        return Err(ScriptError::invalid(format!("{what}: the simulation raises no cue for `{name}`")));
    }
    let key = required_text(prototype, "key", what)?;
    if defs.cues.iter().any(|(event, _)| event == name) {
        return Err(declared_twice(what));
    }
    defs.cues.push((name.to_owned(), key));
    Ok(())
}

/// A number field as binary32: finite in `f64` and still finite after the cast.
fn single(prototype: &Table, field: &str, what: &str) -> Result<f32, ScriptError> {
    let value = required_number(prototype, field, what)? as f32;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ScriptError::invalid(format!("{what}: `{field}` does not fit binary32")))
    }
}

/// A `single` that must be above zero.
fn positive(prototype: &Table, field: &str, what: &str) -> Result<f32, ScriptError> {
    let value = single(prototype, field, what)?;
    if value > 0.0 { Ok(value) } else { Err(ScriptError::invalid(format!("{what}: `{field}` must be above zero"))) }
}

/// A list of `N` numbers as binary32, each finite.
fn singles<const N: usize>(prototype: &Table, field: &str, what: &str) -> Result<[f32; N], ScriptError> {
    let list = required_floats::<N>(prototype, field, what)?;
    if list.iter().all(|value| value.is_finite()) {
        Ok(list)
    } else {
        Err(ScriptError::invalid(format!("{what}: `{field}` does not fit binary32")))
    }
}

pub(super) fn declare_shop(defs: &mut TableDefs, prototype: &Table, what: &str) -> Result<(), ScriptError> {
    only_fields(
        prototype,
        &[
            "type",
            "name",
            "countdown_rate",
            "close_after_ms",
            "spin_step",
            "dial_initial_rate",
            "dial_ease_rate",
            "dial_ease_limit",
            "dial_ease_base",
            "dial_ease_curve_rate",
            "dial_ease_angle",
        ],
        what,
    )?;
    let shop = ShopTuning {
        // A countdown that does not move the balance never ends the payment, and the offer never closes.
        countdown_rate: positive(prototype, "countdown_rate", what)?,
        close_after_ms: single(prototype, "close_after_ms", what)?,
        spin_step: single(prototype, "spin_step", what)?,
        dial_initial_rate: single(prototype, "dial_initial_rate", what)?,
        dial_ease_rate: positive(prototype, "dial_ease_rate", what)?,
        dial_ease_limit: single(prototype, "dial_ease_limit", what)?,
        dial_ease_base: single(prototype, "dial_ease_base", what)?,
        dial_ease_curve_rate: single(prototype, "dial_ease_curve_rate", what)?,
        dial_ease_angle: single(prototype, "dial_ease_angle", what)?,
    };
    if shop.close_after_ms < 0.0 {
        return Err(ScriptError::invalid(format!("{what}: `close_after_ms` is negative")));
    }
    if defs.shop.replace(shop).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}

pub(super) fn declare_ending(defs: &mut TableDefs, prototype: &Table, what: &str) -> Result<(), ScriptError> {
    only_fields(
        prototype,
        &[
            "type",
            "name",
            "roll_speed",
            "camera_distance",
            "init_duration_ms",
            "camera_eye",
            "fade_out_mask_start_ms",
            "fade_out_mask_end_ms",
            "fade_out_end_ms",
            "fade_in_mask_start_ms",
            "fade_in_mask_end_ms",
            "freeze_from_roll_update",
            "exit_last_update",
            "emission_start",
            "emission_end",
            "hidden_size",
        ],
        what,
    )?;
    let count = |field: &str| required_whole(prototype, field, u32::MAX, what);
    let ending = EndingTuning {
        // A roll that does not advance never ends the credits.
        roll_speed: positive(prototype, "roll_speed", what)?,
        camera_distance: single(prototype, "camera_distance", what)?,
        init_duration_ms: single(prototype, "init_duration_ms", what)?,
        camera_eye: singles(prototype, "camera_eye", what)?,
        fade_out_mask_start_ms: single(prototype, "fade_out_mask_start_ms", what)?,
        fade_out_mask_end_ms: single(prototype, "fade_out_mask_end_ms", what)?,
        fade_out_end_ms: single(prototype, "fade_out_end_ms", what)?,
        fade_in_mask_start_ms: single(prototype, "fade_in_mask_start_ms", what)?,
        fade_in_mask_end_ms: single(prototype, "fade_in_mask_end_ms", what)?,
        freeze_from_roll_update: count("freeze_from_roll_update")?,
        exit_last_update: count("exit_last_update")?,
        emission_start: singles(prototype, "emission_start", what)?,
        emission_end: singles(prototype, "emission_end", what)?,
        hidden_size: single(prototype, "hidden_size", what)?,
    };
    // A fade ramps from its start to its end: equal bounds would divide by zero.
    if ending.fade_out_mask_start_ms >= ending.fade_out_mask_end_ms {
        return Err(ScriptError::invalid(format!("{what}: the fade-out mask must end after it starts")));
    }
    if ending.fade_in_mask_start_ms >= ending.fade_in_mask_end_ms {
        return Err(ScriptError::invalid(format!("{what}: the fade-in mask must end after it starts")));
    }
    if defs.ending.replace(ending).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}

impl TableDefs {
    /// The cue of the event `event`, or an error naming it when the tables declare none.
    pub(crate) fn cue(&self, event: &str) -> Result<&str, ScriptError> {
        self.cues
            .iter()
            .find(|(name, _)| name == event)
            .map(|(_, key)| key.as_str())
            .ok_or_else(|| ScriptError::invalid(format!("the cue `{event}` is missing")))
    }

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
        if self.sound_cues.is_empty() || self.sound_elements.is_empty() {
            return invalid("the sound cues and the sound elements cannot be empty".to_owned());
        }
        for event in REQUIRED_CUES {
            self.cue(event)?;
        }
        // A cue key the content does not know is dropped by the audio without a word.
        let keys =
            self.sound_cues.iter().map(|(_, key)| key.as_str()).chain(self.cues.iter().map(|(_, key)| key.as_str()));
        for key in keys {
            if openosaka_content::cue_member(key).is_none() {
                return invalid(format!("the cue key `{key}` is not one the content has a sound for"));
            }
        }
        for (at, (base, key)) in self.sound_cues.iter().enumerate() {
            if self.sound_cues[..at].iter().any(|(_, earlier)| earlier == key) {
                return invalid(format!("the sound node `{base}` repeats the cue key `{key}`"));
            }
        }
        if !self.sound_elements.iter().any(|element| element == "osaka_mdl_root") {
            return invalid("the sound elements do not include `osaka_mdl_root`, the actor's".to_owned());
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
