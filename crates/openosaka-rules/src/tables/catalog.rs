//! The scene's asset catalogs: model sets, the model and element each item owns, and the shop's and the ending's textures.

use super::TableDefs;
use crate::read::{only_fields, required_strings, required_text};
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

/// Two names a catalog pairs: a key and what it maps to.
#[derive(Debug, Clone)]
pub struct PairedName {
    /// The key (a registry key, a model or a credits material).
    pub name: String,
    /// What it maps to (a texture, a sprite or a clip group).
    pub value: String,
}

/// What the scene's asset catalogs declared.
#[derive(Debug, Default, Clone)]
pub struct CatalogDefs {
    /// The three model sets.
    pub model_sets: Vec<ModelSetDef>,
    /// The item receivers' models and elements.
    pub item_models: Vec<ItemModelDef>,
    /// Item models whose handle pose is held at its first frame, with the clip group.
    pub item_handles: Vec<PairedName>,
    /// Registry key to the card texture on the shop's name plate.
    pub shop_cards: Vec<PairedName>,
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
    list: &mut Vec<PairedName>,
    prototype: &Table,
    name: &str,
    what: &str,
    field: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", field], what)?;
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

pub(super) fn declare_item_model(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "model", "element"], what)?;
    let model = required_text(prototype, "model", what)?;
    let element = required_text(prototype, "element", what)?;
    if defs.catalog.item_models.iter().any(|item| item.name == name) {
        return Err(declared_twice(what));
    }
    defs.catalog.item_models.push(ItemModelDef { name: name.to_owned(), model, element });
    Ok(())
}

pub(super) fn declare_item_handle(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    paired(&mut defs.catalog.item_handles, prototype, name, what, "group")
}

pub(super) fn declare_shop_card(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    paired(&mut defs.catalog.shop_cards, prototype, name, what, "texture")
}

pub(super) fn declare_clothing_sprite(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    paired(&mut defs.catalog.clothing_sprites, prototype, name, what, "sprite")
}

pub(super) fn declare_end_texture(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name"], what)?;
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
    paired(&mut defs.catalog.end_materials, prototype, name, what, "texture")
}

impl TableDefs {
    /// Fails on a catalog that names what the rest of the tables does not have: a model set missing, an item model for a
    /// receiver that is no room item, a card for a key that is no receiver, a sprite for a receiver that is no garment, a
    /// handle for a model no item owns, a model of an item the autonomous set does not load, and a credits material bound
    /// to an end image that is not loaded.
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
        let class_of = |key: &str| self.items.iter().find(|item| item.name == key).map(|item| item.class);
        let autonomous = catalog.model_sets.iter().find(|set| set.name == "autonomous").map(|set| &set.models);
        for item in &catalog.item_models {
            if class_of(&item.name) != Some(ItemClass::RoomItem) {
                return invalid(format!("the item model `{}` is not for a room item receiver", item.name));
            }
            if !autonomous.is_some_and(|models| models.contains(&item.model)) {
                return invalid(format!("the model `{}` of `{}` is not in the autonomous set", item.model, item.name));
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
