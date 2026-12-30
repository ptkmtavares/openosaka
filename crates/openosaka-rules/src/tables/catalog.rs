//! The scene's asset catalogs: model sets and roles, the model and element each item owns, and the shop's and the ending's textures.

use super::TableDefs;
use crate::read::{only_fields, required_strings, required_text, table, text, whole};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// The model sets a catalog declares.
const MODEL_SETS: [&str; 3] = ["selected", "garments", "autonomous"];

/// One model set: the models a scene loads, in load order.
#[derive(Debug, Clone)]
pub struct ModelSetDef {
    /// The set: `selected` (the reference replay's), `garments` (the autonomous appearance's) or `autonomous`.
    pub name: String,
    /// The content's model names.
    pub models: Vec<String>,
}

/// A `004e550c` item receiver's model and scene element.
#[derive(Debug, Clone)]
pub struct ItemModelDef {
    /// The receiver key.
    pub name: String,
    /// The content's model name.
    pub model: String,
    /// The instance root the model's root attaches under.
    pub element: String,
}

/// A mod's object that nobody owns, shown and hidden by scripts and clips, with the clips it plays by itself.
#[derive(Debug, Clone)]
pub struct PropDef {
    /// The prop's name, `<mod>:<slug>`.
    pub name: String,
    /// The content's model name.
    pub model: String,
    /// The instance root the model's root attaches under.
    pub element: String,
    /// The clip group it plays from the moment it shows.
    pub clip: Option<String>,
    /// The frame `clip` goes back to after its last; the last one holds when there is none.
    pub loop_from: Option<u32>,
    /// The clip group it plays before it is hidden.
    pub leave: Option<String>,
    /// The clip groups `a.play` can have it play.
    pub moves: Vec<String>,
}

impl PropDef {
    /// The longest clip whose frames `loop_from` can count.
    const LOOP_FROM_MAX: u32 = 1_000_000;

    /// Reads a `prop` prototype.
    pub(crate) fn read(prototype: &Table, name: &str, what: &str) -> Result<Self, ScriptError> {
        let clip = text(prototype, "clip", what)?;
        let loop_from = whole(prototype, "loop_from", Self::LOOP_FROM_MAX, what)?;
        if loop_from.is_some() && clip.is_none() {
            return Err(ScriptError::invalid(format!("{what}: `loop_from` is a frame of `clip`, which is missing")));
        }
        let moves = match table(prototype, "moves", what)? {
            Some(_) => required_strings(prototype, "moves", what)?,
            None => Vec::new(),
        };
        if let Some((_, twice)) = moves.iter().enumerate().find(|(at, group)| moves[..*at].contains(group)) {
            return Err(ScriptError::invalid(format!("{what}: `moves` names `{twice}` twice")));
        }
        Ok(Self {
            name: name.to_owned(),
            model: required_text(prototype, "model", what)?,
            element: required_text(prototype, "element", what)?,
            clip,
            loop_from,
            leave: text(prototype, "leave", what)?,
            moves,
        })
    }

    /// Its clip groups: `clip`, `leave` and then the `moves`. A place in this list names one of them to the simulation
    /// and to the scene.
    pub fn clips(&self) -> impl Iterator<Item = &str> {
        self.clip.iter().chain(&self.leave).chain(&self.moves).map(String::as_str)
    }

    /// The place of `leave` in [`Self::clips`].
    pub fn leave_place(&self) -> Option<usize> {
        self.leave.as_ref().map(|_| usize::from(self.clip.is_some()))
    }

    /// The place of the first of the `moves` in [`Self::clips`].
    pub fn first_move(&self) -> usize {
        usize::from(self.clip.is_some()) + usize::from(self.leave.is_some())
    }
}

/// The roles a scene finds a model by.
const MODEL_ROLES: [&str; 8] =
    ["actor", "room", "tv", "tv_animate", "money_dial", "ending_roll", "ending_smoke", "menu"];

/// A model a scene finds by role.
#[derive(Debug, Clone)]
pub struct ModelRoleDef {
    /// The role.
    pub name: String,
    /// The content's model name.
    pub model: String,
    /// The scene element the model's instance hangs under, when it has one.
    pub element: Option<String>,
}

/// Two names a catalog pairs: a key and what it maps to.
#[derive(Debug, Clone)]
pub struct PairedName {
    /// The key (a registry key, a model or a credits material).
    pub name: String,
    /// What it maps to (a texture, a sprite or a clip group).
    pub value: String,
}

/// The shape of the balloon the game draws around the written words of a speech.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BalloonStyle {
    /// A rounded box with a tail: words said.
    #[default]
    Say,
    /// A cloud with small circles under it: a thought.
    Think,
}

/// What a speech shows over the actor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechFace {
    /// An image, by its catalog name, which holds the words and the balloon.
    Image(String),
    /// Written words, which the renderer composes into a balloon.
    Lines {
        /// The lines, top to bottom.
        lines: Vec<String>,
        /// The balloon around them.
        style: BalloonStyle,
    },
}

/// A mod's speech.
#[derive(Debug, Clone)]
pub struct SpeechDef {
    /// The speech's name, `<mod>:<slug>`.
    pub name: String,
    /// What it shows.
    pub face: SpeechFace,
}

/// What the shop's name plate shows for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShopCardFace {
    /// An image, by its catalog name.
    Image(String),
    /// Lines of text, which the renderer composes with the item's price.
    Lines(Vec<String>),
}

/// The card of an item on the shop's name plate.
#[derive(Debug, Clone)]
pub struct ShopCardDef {
    /// The registry key.
    pub name: String,
    /// What the plate shows.
    pub face: ShopCardFace,
}

/// The most lines a card's name has, as on the original's cards.
const MAX_CARD_LINES: usize = 2;
/// The most characters a line of a card holds.
const MAX_CARD_LINE_CHARS: usize = 32;
/// The most lines a speech holds.
const MAX_SPEECH_LINES: usize = 3;
/// The most characters a line of a speech holds.
const MAX_SPEECH_LINE_CHARS: usize = 40;

/// What the scene's asset catalogs declared.
#[derive(Debug, Default, Clone)]
pub struct CatalogDefs {
    /// The three model sets.
    pub model_sets: Vec<ModelSetDef>,
    /// The models the scene finds by role.
    pub model_roles: Vec<ModelRoleDef>,
    /// The item receivers' models and elements.
    pub item_models: Vec<ItemModelDef>,
    /// The mods' props, in declaration order.
    pub props: Vec<PropDef>,
    /// The mods' speeches, in declaration order.
    pub speeches: Vec<SpeechDef>,
    /// `(name, shader)` of the mods' screen effects, in declaration order.
    pub screen_effects: Vec<PairedName>,
    /// Item models whose handle pose is held at its first frame, with the clip group.
    pub item_handles: Vec<PairedName>,
    /// The cards on the shop's name plate.
    pub shop_cards: Vec<ShopCardDef>,
    /// Clothing receiver key to its `clothR_*` sprite.
    pub clothing_sprites: Vec<PairedName>,
    /// The end images, in load order.
    pub end_textures: Vec<String>,
    /// Credits material to the end image it is bound to.
    pub end_materials: Vec<PairedName>,
}

fn declared_twice(what: &str) -> ScriptError {
    ScriptError::invalid(format!("{what} is declared twice"))
}

fn paired(
    kind: &str,
    list: &mut Vec<PairedName>,
    prototype: &Table,
    name: &str,
    what: &str,
    field: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted(kind), what)?;
    let value = required_text(prototype, field, what)?;
    if list.iter().any(|pair| pair.name == name) {
        return Err(declared_twice(what));
    }
    list.push(PairedName { name: name.to_owned(), value });
    Ok(())
}

pub(super) fn declare_model_set(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "models"], what)?;
    if !MODEL_SETS.contains(&name) {
        return Err(ScriptError::invalid(format!("{what}: the sets are {}", MODEL_SETS.join(", "))));
    }
    let models = required_strings(prototype, "models", what)?;
    if models.is_empty() || models.iter().any(String::is_empty) {
        return Err(ScriptError::invalid(format!("{what}: a model set lists model names")));
    }
    if defs.catalog.model_sets.iter().any(|set| set.name == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.model_sets.push(ModelSetDef { name: name.to_owned(), models });
    Ok(())
}

pub(super) fn declare_model_role(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "model", "element"], what)?;
    if !MODEL_ROLES.contains(&name) {
        return Err(ScriptError::invalid(format!("{what}: the roles are {}", MODEL_ROLES.join(", "))));
    }
    let model = required_text(prototype, "model", what)?;
    let element = text(prototype, "element", what)?;
    if element.is_some() && name != "room" {
        return Err(ScriptError::invalid(format!("{what}: only the room role names an element")));
    }
    if model.is_empty() || element.as_deref() == Some("") {
        return Err(ScriptError::invalid(format!("{what}: a role names a model")));
    }
    if defs.catalog.model_roles.iter().any(|role| role.name == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.model_roles.push(ModelRoleDef { name: name.to_owned(), model, element });
    Ok(())
}

pub(super) fn declare_item_model(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("item_model"), what)?;
    let model = required_text(prototype, "model", what)?;
    let element = required_text(prototype, "element", what)?;
    if model.is_empty() || element.is_empty() {
        return Err(ScriptError::invalid(format!("{what}: an item names a model and an element")));
    }
    if defs.catalog.item_models.iter().any(|item| item.name == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.item_models.push(ItemModelDef { name: name.to_owned(), model, element });
    Ok(())
}

pub(super) fn declare_prop(defs: &mut TableDefs, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("prop"), what)?;
    let prop = PropDef::read(prototype, name, what)?;
    if prop.model.is_empty() || prop.element.is_empty() {
        return Err(ScriptError::invalid(format!("{what}: a prop names a model and an element")));
    }
    if defs.catalog.props.iter().any(|prop| prop.name == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.props.push(prop);
    Ok(())
}

pub(super) fn declare_item_handle(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    paired("item_handle", &mut defs.catalog.item_handles, prototype, name, what, "group")
}

pub(super) fn declare_shop_card(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("shop_card"), what)?;
    let lines = match table(prototype, "lines", what)? {
        Some(_) => Some(card_lines(prototype, what)?),
        None => None,
    };
    let face = match (text(prototype, "texture", what)?, lines) {
        (Some(texture), None) => ShopCardFace::Image(texture),
        (None, Some(lines)) => ShopCardFace::Lines(lines),
        _ => return Err(ScriptError::invalid(format!("{what}: a shop card has `texture` or `lines`, one of them"))),
    };
    if defs.catalog.shop_cards.iter().any(|card| card.name == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.shop_cards.push(ShopCardDef { name: name.to_owned(), face });
    Ok(())
}

/// The `lines` of a shop card.
fn card_lines(prototype: &Table, what: &str) -> Result<Vec<String>, ScriptError> {
    let lines = required_strings(prototype, "lines", what)?;
    if !lines_fit(&lines, MAX_CARD_LINES, MAX_CARD_LINE_CHARS) {
        return Err(ScriptError::invalid(format!(
            "{what}: `lines` is 1 or {MAX_CARD_LINES} lines of 1 to {MAX_CARD_LINE_CHARS} characters, without control \
             characters"
        )));
    }
    Ok(lines)
}

/// Whether `lines` are 1 to `count` lines of 1 to `chars` characters, without control characters.
fn lines_fit(lines: &[String], count: usize, chars: usize) -> bool {
    let fits = |line: &String| (1..=chars).contains(&line.chars().count()) && !line.chars().any(char::is_control);
    (1..=count).contains(&lines.len()) && lines.iter().all(fits)
}

/// The `lines` of a speech: within their limits, and every character one the game's font draws.
fn speech_lines(prototype: &Table, what: &str) -> Result<Vec<String>, ScriptError> {
    let lines = required_strings(prototype, "lines", what)?;
    if !lines_fit(&lines, MAX_SPEECH_LINES, MAX_SPEECH_LINE_CHARS) {
        return Err(ScriptError::invalid(format!(
            "{what}: `lines` is 1 to {MAX_SPEECH_LINES} lines of 1 to {MAX_SPEECH_LINE_CHARS} characters, without \
             control characters"
        )));
    }
    if let Some(missing) = lines.iter().find_map(|line| openosaka_content::font::missing_glyph(line)) {
        return Err(ScriptError::invalid(format!(
            "{what}: the game's font has no `{missing}` (U+{:04X}): write it another way, or draw the balloon as a \
             `texture`",
            u32::from(missing)
        )));
    }
    Ok(lines)
}

pub(super) fn declare_speech(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("speech"), what)?;
    let style = match text(prototype, "style", what)?.as_deref() {
        None => None,
        Some("say") => Some(BalloonStyle::Say),
        Some("think") => Some(BalloonStyle::Think),
        Some(other) => {
            return Err(ScriptError::invalid(format!("{what}: `style` is \"say\" or \"think\", not \"{other}\"")));
        }
    };
    let lines = match table(prototype, "lines", what)? {
        Some(_) => Some(speech_lines(prototype, what)?),
        None => None,
    };
    let face = match (text(prototype, "texture", what)?, lines) {
        (Some(_), None) if style.is_some() => {
            return Err(ScriptError::invalid(format!(
                "{what}: `style` shapes the balloon of `lines`; a `texture` draws its own"
            )));
        }
        (Some(texture), None) => SpeechFace::Image(texture),
        (None, Some(lines)) => SpeechFace::Lines { lines, style: style.unwrap_or_default() },
        _ => return Err(ScriptError::invalid(format!("{what}: a speech has `texture` or `lines`, one of them"))),
    };
    if defs.catalog.speeches.iter().any(|speech| speech.name == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.speeches.push(SpeechDef { name: name.to_owned(), face });
    Ok(())
}

pub(super) fn declare_screen_effect(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    paired("screen_effect", &mut defs.catalog.screen_effects, prototype, name, what, "shader")
}

pub(super) fn declare_clothing_sprite(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    paired("clothing_sprite", &mut defs.catalog.clothing_sprites, prototype, name, what, "sprite")
}

pub(super) fn declare_end_texture(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("end_texture"), what)?;
    if defs.catalog.end_textures.iter().any(|texture| texture == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.end_textures.push(name.to_owned());
    Ok(())
}

pub(super) fn declare_end_material(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    paired("end_material", &mut defs.catalog.end_materials, prototype, name, what, "texture")
}

impl TableDefs {
    /// Drops what the catalogs hold for the items a mod removed: its model, its card and its sprite, and the handle clips
    /// of a model no item owns any more. The catalogs name items by key, so a removed item takes its entries with it.
    pub(super) fn forget_removed_items(&mut self, removed: &[&str]) {
        let catalog = &mut self.catalog;
        let gone: Vec<String> = catalog
            .item_models
            .iter()
            .filter(|item| removed.contains(&item.name.as_str()))
            .map(|item| item.model.clone())
            .collect();
        catalog.item_models.retain(|item| !removed.contains(&item.name.as_str()));
        catalog.shop_cards.retain(|card| !removed.contains(&card.name.as_str()));
        catalog.clothing_sprites.retain(|sprite| !removed.contains(&sprite.name.as_str()));
        let models = &catalog.item_models;
        catalog
            .item_handles
            .retain(|handle| !gone.contains(&handle.name) || models.iter().any(|item| item.model == handle.name));
    }

    /// Adds the model of every item and prop to the autonomous set, after the models the set lists: a scene loads what
    /// its items and props show, so neither needs an entry in the set.
    pub(super) fn load_room_models(&mut self) {
        let catalog = &mut self.catalog;
        let Some(set) = catalog.model_sets.iter_mut().find(|set| set.name == "autonomous") else { return };
        let items = catalog.item_models.iter().map(|item| &item.model);
        for added in items.chain(catalog.props.iter().map(|prop| &prop.model)) {
            if !set.models.iter().any(|model| model.eq_ignore_ascii_case(added)) {
                set.models.push(added.clone());
            }
        }
    }

    /// Fails on a catalog that names what the rest of the tables does not have: a model set missing, an item model for a
    /// receiver that is no room item, a model or an element two items share or that the scene uses for something else, a
    /// card for a key that is no receiver, a sprite for a receiver that is no garment, a handle for a model no item owns,
    /// and a credits material bound to an end image that is not loaded.
    pub(super) fn check_catalog(&self) -> Result<(), ScriptError> {
        use super::ItemClass;
        let invalid = |message: String| Err(ScriptError::invalid(message));
        let catalog = &self.catalog;
        for set in MODEL_SETS {
            if !catalog.model_sets.iter().any(|declared| declared.name == set) {
                return invalid(format!("the model set `{set}` is missing"));
            }
        }
        let set_of = |name: &str| catalog.model_sets.iter().find(|set| set.name == name).map(|set| &set.models);
        for name in ["selected", "garments"] {
            let (Some(models), Some(autonomous)) = (set_of(name), set_of("autonomous")) else { continue };
            if let Some(model) = models.iter().find(|model| !autonomous.contains(model)) {
                return invalid(format!("the model `{model}` of the `{name}` set is not in the autonomous set"));
            }
        }
        for role in MODEL_ROLES {
            if !catalog.model_roles.iter().any(|declared| declared.name == role) {
                return invalid(format!("the model role `{role}` is missing"));
            }
        }
        if !catalog.model_roles.iter().any(|role| role.name == "room" && role.element.is_some()) {
            return invalid("the model role `room` names the element its instance hangs under".to_owned());
        }
        let class_of = |key: &str| self.items.iter().find(|item| item.name == key).map(|item| item.class);
        let garments = set_of("garments");
        let light = self.overlay.light_owner.as_ref().map(|owner| owner.transform.as_str());
        for (at, item) in catalog.item_models.iter().enumerate() {
            if class_of(&item.name) != Some(ItemClass::RoomItem) {
                return invalid(format!("the item model `{}` is not for a room item receiver", item.name));
            }
            let same = |other: &str| other.eq_ignore_ascii_case(&item.model);
            if catalog.model_roles.iter().any(|role| same(&role.model))
                || garments.is_some_and(|models| models.iter().any(|model| same(model)))
            {
                return invalid(format!(
                    "the model `{}` of `{}` is one the scene uses for something else",
                    item.model, item.name
                ));
            }
            let before = &catalog.item_models[..at];
            if let Some(earlier) = before.iter().find(|earlier| same(&earlier.model)) {
                return invalid(format!(
                    "the items `{}` and `{}` share the model `{}`",
                    earlier.name, item.name, item.model
                ));
            }
            if let Some(earlier) = before.iter().find(|earlier| earlier.element == item.element) {
                return invalid(format!(
                    "the items `{}` and `{}` share the element `{}`",
                    earlier.name, item.name, item.element
                ));
            }
            let taken_by_role = catalog.model_roles.iter().any(|role| role.element.as_deref() == Some(&item.element));
            if taken_by_role || light == Some(item.element.as_str()) {
                return invalid(format!("the element `{}` of `{}` is taken by the scene", item.element, item.name));
            }
        }
        let mut bound: Vec<(&str, &str)> = Vec::new();
        for accessory in &self.accessories {
            let super::AccessoryLook::Bound(look) = &accessory.look else { continue };
            let same = |other: &str| other.eq_ignore_ascii_case(&look.model);
            if catalog.model_roles.iter().any(|role| same(&role.model))
                || catalog.model_sets.iter().flat_map(|set| &set.models).any(|model| same(model))
            {
                return invalid(format!(
                    "the model `{}` of the accessory `{}` is one the scene uses for something else",
                    look.model, accessory.name
                ));
            }
            if let Some((earlier, _)) = bound.iter().find(|(_, model)| same(model)) {
                return invalid(format!(
                    "the accessories `{earlier}` and `{}` share the model `{}`",
                    accessory.name, look.model
                ));
            }
            bound.push((&accessory.name, &look.model));
        }
        for (at, prop) in catalog.props.iter().enumerate() {
            let same = |other: &str| other.eq_ignore_ascii_case(&prop.model);
            let before = &catalog.props[..at];
            if catalog.model_roles.iter().any(|role| same(&role.model))
                || garments.is_some_and(|models| models.iter().any(|model| same(model)))
                || catalog.item_models.iter().any(|item| same(&item.model))
                || bound.iter().any(|(_, model)| same(model))
                || before.iter().any(|earlier| same(&earlier.model))
            {
                return invalid(format!(
                    "the model `{}` of the prop `{}` is one the scene uses for something else",
                    prop.model, prop.name
                ));
            }
            let taken = catalog.model_roles.iter().any(|role| role.element.as_deref() == Some(&prop.element))
                || light == Some(prop.element.as_str())
                || catalog.item_models.iter().any(|item| item.element == prop.element)
                || before.iter().any(|earlier| earlier.element == prop.element);
            if taken {
                return invalid(format!("the element `{}` of the prop `{}` is taken", prop.element, prop.name));
            }
        }
        for card in &catalog.shop_cards {
            if class_of(&card.name).is_none() {
                return invalid(format!("the shop card `{}` is not for a receiver", card.name));
            }
        }
        for sprite in &catalog.clothing_sprites {
            if class_of(&sprite.name) != Some(ItemClass::Clothing) {
                return invalid(format!("the clothing sprite `{}` is not for a clothing receiver", sprite.name));
            }
        }
        for handle in &catalog.item_handles {
            if !catalog.item_models.iter().any(|item| item.model == handle.name) {
                return invalid(format!("the item handle `{}` is not the model of an item", handle.name));
            }
        }
        for material in &catalog.end_materials {
            if !catalog.end_textures.contains(&material.value) {
                return invalid(format!(
                    "the material `{}` is bound to `{}`, not an end image",
                    material.name, material.value
                ));
            }
        }
        Ok(())
    }
}
