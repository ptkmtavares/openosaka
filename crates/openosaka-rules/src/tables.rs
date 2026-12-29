//! The data stage's plain tables: items, accessories, registered actions, garments, sound cues, the shop's and the
//! ending's timing, the scene's asset catalogs and the world's lighting.
//!
//! These prototypes carry no function: the data stage reads them into owned values, and the domain modules of the
//! simulation and the scene turn them into the rows they use. Order is meaning here (the registry's construction order,
//! the wardrobe's order), so every list keeps the order of its declarations.

mod audio_events;
mod camera;
mod catalog;
mod counters;
mod faces;
mod items;
mod obstacles;
mod options;
mod overlay;
mod shop;
mod sound;
mod world;

pub use audio_events::{AudioEventDef, MarkerDef, MarkerScriptDef};
pub use camera::CameraShotDef;
pub use catalog::{
    BalloonStyle, CatalogDefs, ItemModelDef, ModelRoleDef, ModelSetDef, PairedName, PropDef, ShopCardDef, ShopCardFace,
    SpeechDef, SpeechFace,
};
pub use counters::{CounterDef, CounterReset};
pub use faces::FaceDef;
pub use items::{
    ACCESSORY_SETS, AccessoryDef, AccessoryLook, AccessorySet, ActionDef, ActionKindDef, AlternativeDef, BoundModel,
    CallbackName, GarmentDef, ItemClass, ItemDef, MAX_GARMENTS, PairDef, SET_BUCKET,
};
pub use obstacles::ObstacleDef;
pub use options::OptionDef;
pub use overlay::{
    ButtonDef, DialogDef, LightOwnerDef, MenuButtonDef, MenuDialogDef, MenuLayoutDef, MenuSettingDef, OverlayDefs,
    OverlayLightDef, StarDef,
};
pub use shop::{EndingTuning, ShopTuning};
pub use world::{FADES, FadeDef, PALETTES, PaletteDef, WorldDef};

use crate::event::EventSelector;
use crate::registry::{Family, family_of};
use crate::stage::{DataStage, Operation, Prototypes, SourceFile, Touch};
use crate::vm::{ScriptError, Vm};
use mlua::Table;
use openosaka_content::native_save;

/// The events the simulation raises a cue for.
const REQUIRED_CUES: [&str; 3] = ["shop_open", "shop_pay", "doorbell"];

/// Everything the plain prototypes declared.
#[derive(Debug, Default, Clone)]
pub struct TableDefs {
    /// The item receivers in key-byte order.
    pub items: Vec<ItemDef>,
    /// The accessories in constructor order.
    pub accessories: Vec<AccessoryDef>,
    /// The registered actions in construction order.
    pub actions: Vec<ActionDef>,
    /// The expression textures indexed by their stable animation selector.
    pub faces: Vec<FaceDef>,
    /// The durable counters of the mods, in declaration order.
    pub counters: Vec<CounterDef>,
    /// The circles the mods keep her walks around, in declaration order.
    pub obstacles: Vec<ObstacleDef>,
    /// The options the mods offer the player, in declaration order.
    pub options: Vec<OptionDef>,
    /// The camera framings of the mods, in declaration order.
    pub camera_shots: Vec<CameraShotDef>,
    /// Added presentation sounds and their triggers.
    pub audio_events: Vec<AudioEventDef>,
    /// Named points on character animation clips.
    pub animation_markers: Vec<MarkerDef>,
    /// Scripts bound to animation markers.
    pub marker_scripts: Vec<MarkerScriptDef>,
    /// The wardrobe in the original's registry order.
    pub garments: Vec<GarmentDef>,
    /// The body node variants.
    pub alternatives: Vec<AlternativeDef>,
    /// The body in force, which the last `body` prototype declared names: the actor's model is another body than the
    /// game's. `None` is the game's own.
    pub body: Option<String>,
    /// `(property base, cue key)` of the sound nodes, in handle-slot order.
    pub sound_cues: Vec<(String, String)>,
    /// The scene elements the sound walker visits, in walker order.
    pub sound_elements: Vec<String>,
    /// The cues the simulation raises, by event name.
    pub cues: Vec<(String, String)>,
    /// The scene's asset catalogs.
    pub catalog: CatalogDefs,
    /// The overlay scenes' constants and the menu's layout.
    pub overlay: OverlayDefs,
    /// The world clock's start.
    pub world: Option<WorldDef>,
    /// The lighting palettes, in blend order.
    pub palettes: Vec<PaletteDef>,
    /// The gate and material fades the hour drives, in world-pointer order.
    pub fades: Vec<FadeDef>,
    /// The TV shop.
    pub shop: Option<ShopTuning>,
    /// The ending scene.
    pub ending: Option<EndingTuning>,
}

impl TableDefs {
    /// The world clock's start; `check` refused the tables without it.
    #[expect(clippy::expect_used, reason = "`check` refused the tables without the world")]
    pub fn world(&self) -> WorldDef {
        self.world.expect("`check` found the world")
    }

    /// The TV shop; `check` refused the tables without it.
    #[expect(clippy::expect_used, reason = "`check` refused the tables without the shop")]
    pub fn shop(&self) -> &ShopTuning {
        self.shop.as_ref().expect("`check` found the shop")
    }

    /// The ending scene; `check` refused the tables without it.
    #[expect(clippy::expect_used, reason = "`check` refused the tables without the ending")]
    pub fn ending(&self) -> &EndingTuning {
        self.ending.as_ref().expect("`check` found the ending")
    }

    /// Whether `garment` was made for the body in force. One that does not fit is never drawn, the shop does not offer
    /// it and it does not count for completion or the ending.
    pub fn fits(&self, garment: &GarmentDef) -> bool {
        garment.body == self.body
    }

    /// The clothing whose garment does not fit the body in force is not offered, like an item declared so.
    fn withhold_unfitting(&mut self) {
        for item in self.items.iter_mut().filter(|item| item.class == ItemClass::Clothing) {
            if self.garments.iter().any(|garment| garment.name == item.name && garment.body != self.body) {
                item.offered = false;
                item.price = 0;
            }
        }
    }

    /// The cue of the event `event`, or an error naming it when the tables declare none.
    pub fn cue(&self, event: &str) -> Result<&str, ScriptError> {
        self.cues
            .iter()
            .find(|(name, _)| name == event)
            .map(|(_, key)| key.as_str())
            .ok_or_else(|| ScriptError::invalid(format!("the cue `{event}` is missing")))
    }

    /// Fails on what the simulation would otherwise meet as a panic: an accessory without a receiver or a receiver of the
    /// class without an accessory, a garment that selects a missing body variant and a wardrobe too large for its bit mask.
    pub(crate) fn check(&self) -> Result<(), ScriptError> {
        let invalid = |message: String| Err(ScriptError::invalid(message));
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
        if self.shop.is_none() {
            return invalid("the shop is missing".to_owned());
        }
        if self.ending.is_none() {
            return invalid("the ending is missing".to_owned());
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
        self.check_catalog()?;
        self.check_world()?;
        self.check_overlay()
    }
}

/// The items the simulation names, with the class each has. The actor's constructor owns `chair`, `door`, `tv`,
/// `clothDefault`, `clothPink` and `nenekoCap`, which the rules mark `start`; the room reads `kotatsu`, the dream `chiyoMimi` and the ending scene
/// `ending`, so the rules cannot do without them. Source: `0042f13e..00433e2a`, `00422390`.
const REQUIRED_ITEMS: [(&str, ItemClass); 9] = [
    ("chair", ItemClass::RoomItem),
    ("door", ItemClass::RoomItem),
    ("tv", ItemClass::RoomItem),
    ("kotatsu", ItemClass::RoomItem),
    ("clothDefault", ItemClass::Clothing),
    ("clothPink", ItemClass::Clothing),
    ("nenekoCap", ItemClass::Accessory),
    ("chiyoMimi", ItemClass::Accessory),
    ("ending", ItemClass::Ending),
];

impl TableDefs {
    /// Fails on a complete set of rules that lacks what the simulation names: an item it reads by name, or a wardrobe that
    /// does not match the clothing items. A partial set of files, which tests load, is not complete.
    pub(crate) fn check_complete(&self) -> Result<(), ScriptError> {
        faces::check_faces(&self.faces)?;
        let invalid = |message: String| Err(ScriptError::invalid(message));
        if self.items.len() > native_save::MAX_ITEMS {
            return invalid(format!(
                "{} items are declared, and the save holds at most {}",
                self.items.len(),
                native_save::MAX_ITEMS
            ));
        }
        if self.counters.len() > native_save::MAX_COUNTERS {
            return invalid(format!(
                "{} counters are declared, and the save holds at most {}",
                self.counters.len(),
                native_save::MAX_COUNTERS
            ));
        }
        for (name, class) in REQUIRED_ITEMS {
            match self.items.iter().find(|item| item.name == name) {
                None => return invalid(format!("the item `{name}` is missing, and the game reads it by name")),
                Some(item) if item.class != class => {
                    return invalid(format!("the item `{name}` is not of the class the game reads it as"));
                }
                Some(_) => {}
            }
        }
        if let Some(item) = self.items.iter().find(|item| item.class == ItemClass::Ending && item.name != "ending") {
            return invalid(format!(
                "the item `{}` is of the class ending, which only the item `ending` is",
                item.name
            ));
        }
        for obstacle in &self.obstacles {
            let Some(key) = &obstacle.item else { continue };
            if !self.items.iter().any(|item| item.name == *key && item.class == ItemClass::RoomItem) {
                return invalid(format!("the obstacle `{}` stands for `{key}`, which is no room item", obstacle.name));
            }
        }
        for item in self.items.iter().filter(|item| item.class == ItemClass::Clothing) {
            if !self.garments.iter().any(|garment| garment.name == item.name) {
                return invalid(format!("the clothing item `{}` has no garment", item.name));
            }
        }
        for garment in &self.garments {
            let class = self.items.iter().find(|item| item.name == garment.name).map(|item| item.class);
            if class != Some(ItemClass::Clothing) {
                return invalid(format!("the garment `{}` is not an item of the class clothing", garment.name));
            }
        }
        // The game falls back to `clothDefault`, which the required items hold.
        if let Some(fallback) =
            self.garments.iter().find(|garment| garment.name == "clothDefault" && !self.fits(garment))
        {
            return invalid(match (&self.body, &fallback.body) {
                (Some(body), _) => format!(
                    "the garment `clothDefault`, which the game falls back to, does not fit the body `{body}`: set \
                     `body = \"{body}\"` on it with `data:modify`"
                ),
                (None, made_for) => format!(
                    "the garment `clothDefault`, which the game falls back to, is made for the body `{}`, which no \
                     `body` prototype declares: declare it, or `unset` the garment's `body`",
                    made_for.as_deref().unwrap_or_default()
                ),
            });
        }
        for event in &self.audio_events {
            if let Some((kind, name)) = event.selector.as_ref().and_then(|on| self.unavailable_reference(on)) {
                return invalid(format!("audio_event `{}` names an unavailable {kind} `{name}`", event.name));
            }
        }
        for binding in &self.marker_scripts {
            if !self.animation_markers.iter().any(|marker| marker.name == binding.marker) {
                return invalid(format!(
                    "marker_script `{}` names an unavailable marker `{}`",
                    binding.name, binding.marker
                ));
            }
        }
        Ok(())
    }

    /// The kind and name of the action or item `selector` names that these tables do not have. An item event needs an
    /// item of a class the event can happen to.
    pub(crate) fn unavailable_reference<'s>(&self, selector: &'s EventSelector) -> Option<(&'static str, &'s str)> {
        let item_of = |item: &str, admits: fn(ItemClass) -> bool| {
            self.items.iter().any(|entry| entry.name == item && admits(entry.class))
        };
        let (known, kind, name) = match selector {
            EventSelector::ActionStart { action } => {
                (self.actions.iter().any(|entry| entry.name == *action), "action", action)
            }
            EventSelector::ShopOffer { item } | EventSelector::ShopPurchase { item } => {
                (item_of(item, |_| true), "item", item)
            }
            EventSelector::ItemWorn { item } => {
                (item_of(item, |class| matches!(class, ItemClass::Accessory | ItemClass::Clothing)), "item", item)
            }
            EventSelector::ItemShown { item } => (item_of(item, |class| class == ItemClass::RoomItem), "item", item),
            EventSelector::DecorCycle { .. } | EventSelector::Poke { .. } => return None,
        };
        (!known).then_some((kind, name))
    }
}

/// The faces `prototypes` declare, with the slots they are shown by.
pub(crate) fn faces_of(prototypes: &Prototypes) -> Result<Vec<FaceDef>, ScriptError> {
    let mut defs = TableDefs::default();
    for prototype in prototypes.iter().filter(|prototype| prototype.kind == "face") {
        let what = format!("face `{}`", prototype.name);
        faces::declare_face(&mut defs, &prototype.table, &prototype.name, &what)?;
    }
    faces::assign_slots(&mut defs.faces)?;
    Ok(defs.faces)
}

/// Declares one prototype of the tables.
fn declare(defs: &mut TableDefs, kind: &str, prototype: &Table, name: &str, what: &str) -> Result<(), ScriptError> {
    match kind {
        "item" => items::declare_item(defs, prototype, name, what),
        "accessory" => items::declare_accessory(defs, prototype, name, what),
        "counter" => counters::declare_counter(defs, prototype, name, what),
        "obstacle" => obstacles::declare_obstacle(defs, prototype, name, what),
        "option" => options::declare_option(defs, prototype, name, what),
        "camera_shot" => camera::declare_camera_shot(defs, prototype, name, what),
        "action" => items::declare_action(defs, prototype, name, what),
        "face" => faces::declare_face(defs, prototype, name, what),
        "audio_event" => audio_events::declare_audio_event(defs, prototype, name, what),
        "animation_marker" => audio_events::declare_marker(defs, prototype, name, what),
        "marker_script" => audio_events::declare_marker_script(defs, prototype, name, what),
        "garment" => items::declare_garment(defs, prototype, name, what),
        "alternative" => items::declare_alternative(defs, prototype, name, what),
        "body" => items::declare_body(defs, prototype, name, what),
        "sound_cue" => sound::declare_sound_cue(defs, prototype, name, what),
        "sound_element" => sound::declare_sound_element(defs, prototype, name, what),
        "cue" => sound::declare_cue(defs, prototype, name, what),
        "shop" => shop::declare_shop(defs, prototype, what),
        "ending" => shop::declare_ending(defs, prototype, what),
        "model_set" => catalog::declare_model_set(defs, prototype, name, what),
        "item_model" => catalog::declare_item_model(defs, prototype, name, what),
        "prop" => catalog::declare_prop(defs, prototype, name, what),
        "speech" => catalog::declare_speech(defs, prototype, name, what),
        "screen_effect" => catalog::declare_screen_effect(defs, prototype, name, what),
        "item_handle" => catalog::declare_item_handle(defs, prototype, name, what),
        "shop_card" => catalog::declare_shop_card(defs, prototype, name, what),
        "clothing_sprite" => catalog::declare_clothing_sprite(defs, prototype, name, what),
        "end_texture" => catalog::declare_end_texture(defs, prototype, name, what),
        "end_material" => catalog::declare_end_material(defs, prototype, name, what),
        "world" => world::declare_world(defs, prototype, what),
        "palette" => world::declare_palette(defs, prototype, name, what),
        "time_fade" => world::declare_time_fade(defs, prototype, name, what),
        "model_role" => catalog::declare_model_role(defs, prototype, name, what),
        "overlay_light" => overlay::declare_overlay_light(defs, prototype, what),
        "light_owner" => overlay::declare_light_owner(defs, prototype, name, what),
        "menu_layout" => overlay::declare_menu_layout(defs, prototype, what),
        "menu_star" => overlay::declare_menu_star(defs, prototype, name, what),
        "menu_button" => overlay::declare_menu_button(defs, prototype, name, what),
        "menu_dialog" => overlay::declare_menu_dialog(defs, prototype, name, what),
        _ => Err(ScriptError::invalid(format!("{what}: the type `{kind}` is not read by the tables"))),
    }
}

/// [`load_files`] for the game's own files, which have no owner.
#[cfg(test)]
pub(crate) fn load(files: &[(&str, &str)]) -> Result<TableDefs, ScriptError> {
    let files: Vec<SourceFile<'_>> = files.iter().map(|&(name, source)| SourceFile::builtin(name, source)).collect();
    load_files(&files).map(|(defs, _)| defs)
}

/// Runs `files` in order in a fresh VM and answers the plain tables they declared, checked, and what the mods' files
/// did to the store. The prototypes of the rules that carry functions stay in the store and are left to
/// [`declared`](crate::declared).
pub(crate) fn load_files(files: &[SourceFile<'_>]) -> Result<(TableDefs, Vec<Touch>), ScriptError> {
    let vm = Vm::new()?;
    let stage = DataStage::install(&vm)?;
    let prototypes = stage.run(&vm, files)?;
    vm.freeze();
    let mut defs = TableDefs::default();
    for prototype in prototypes.iter().filter(|p| family_of(&p.kind) == Some(Family::Tables)) {
        let what = format!("{} `{}`", prototype.kind, prototype.name);
        declare(&mut defs, &prototype.kind, &prototype.table, &prototype.name, &what)
            .map_err(|e| e.located(&prototypes.whereabouts(prototype)))?;
    }
    faces::assign_slots(&mut defs.faces)?;
    let removed: Vec<&str> = prototypes
        .touches()
        .iter()
        .filter(|touch| touch.operation == Operation::Remove && touch.kind == "item")
        .map(|touch| touch.name.as_str())
        .filter(|name| !defs.items.iter().any(|item| item.name == *name))
        .collect();
    defs.forget_removed_items(&removed);
    defs.load_room_models();
    defs.withhold_unfitting();
    // The item map is ordered by key bytes, which the candidate scan follows: a declaration's place does not matter.
    defs.items.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    defs.check()?;
    Ok((defs, prototypes.touches().to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ruleset::{BUILTIN_FILES, FUNCTION_FILES};

    /// The files of the plain tables among the built-in ones.
    fn table_files() -> &'static [(&'static str, &'static str)] {
        &BUILTIN_FILES[FUNCTION_FILES..]
    }

    #[test]
    fn a_prototype_the_data_stage_cannot_read_is_an_error_that_names_it() {
        for (source, named) in [
            ("data:extend { { type = \"item\", name = \"x\", class = \"toy\", price = 1 } }", "toy"),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"clip\", group = \"g\" } }", "zero_root"),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"wait\", group = \"g\" } }", "group"),
            ("data:extend { { type = \"toy\", name = \"x\" } }", "toy"),
            ("data:extend { { type = \"world\", name = \"w\", start_seconds = 0, start_ratio = 1 } }", "twice"),
            (
                "data:extend { { type = \"world\", name = \"w\", start_seconds = 90000, start_ratio = 1 } }",
                "second of the day",
            ),
            ("data:extend { { type = \"world\", name = \"w\", start_seconds = 0, start_ratio = -1 } }", "not a rate"),
            (
                "data:extend { { type = \"palette\", name = \"p\", vectors = { { 2, 0, 0, 0 }, { 0, 0, 0, 0 }, { 0, 0, 0, 0 }, { 0, 0, 0, 0 } } } }",
                "0..=1",
            ),
            (
                "data:extend { { type = \"palette\", name = \"p\", vectors = { { 0, 0, 0, 0 } } } }",
                "needs 4 vectors, found 1",
            ),
            (
                "data:extend { { type = \"palette\", name = \"p\", vectors = { { 0, 0, 0, 0 }, { 0, 0, 0, 0 }, { 0, 0, 0, 0 }, { 0, 0, 0, 0 } } } }",
                "palettes, the lighting blends",
            ),
            ("data:extend { { type = \"time_fade\", name = \"g\", materials = { \"a\" } } }", "exactly two"),
            ("data:extend { { type = \"time_fade\", name = \"g\", materials = { \"a\", \"b\" } } }", "time fades"),
            ("data:extend { { type = \"model_role\", name = \"pilot\", model = \"M\" } }", "the roles are"),
            ("data:extend { { type = \"model_role\", name = \"actor\", model = \"M\" } }", "twice"),
            (
                "data:remove { type = \"model_role\", name = \"menu\" } data:extend { { type = \"model_role\", name = \"menu\", model = \"M\", element = \"e\" } }",
                "only the room role",
            ),
            (
                "data:remove { type = \"model_role\", name = \"menu\" } data:extend { { type = \"model_role\", name = \"menu\", model = \"\" } }",
                "names a model",
            ),
            (
                "data:extend { { type = \"overlay_light\", name = \"o\", ambient = { 0, 0, 0, 0 }, diffuse = { 0, 0, 0, 0 }, direction = { 0, 0, 1 }, balloon_anchor = { 0, 0, 0 } } }",
                "twice",
            ),
            (
                "data:extend { { type = \"overlay_light\", name = \"o\", ambient = { 0, 0, 0 }, diffuse = { 0, 0, 0, 0 }, direction = { 0, 0, 1 }, balloon_anchor = { 0, 0, 0 } } }",
                "exactly 4 numbers",
            ),
            (
                "data:extend { { type = \"light_owner\", name = \"l\", root_scalars = { 0, 0, 0, 0, 0, 0, 1, 1, 1 } } }",
                "is named",
            ),
            (
                "data:modify { type = \"light_owner\", name = \"renderPntLightTransRoom\", root_scalars = { 0, 0, 0, 0, 0, 0, 0, 1, 1 } }",
                "above zero",
            ),
            (
                "data:extend { { type = \"item_model\", name = \"clothDefault\", model = \"M\", element = \"e\" } }",
                "not for a room item receiver",
            ),
            (
                "data:extend { { type = \"menu_star\", name = \"s\", setting = \"volume\", value = 1, centre = { 0, 0 } } }",
                "is not one of resolution",
            ),
            (
                "data:extend { { type = \"menu_star\", name = \"s\", setting = \"fix\", value = true, centre = { 0, 0 } } }",
                "twice",
            ),
            (
                "data:extend { { type = \"menu_star\", name = \"s\", setting = \"resolution\", value = 3, centre = { 0, 0 } } }",
                "whole number",
            ),
            (
                "data:extend { { type = \"menu_star\", name = \"s\", setting = \"fix\", value = 1, centre = { 0, 0 } } }",
                "not a boolean",
            ),
            (
                "data:extend { { type = \"menu_button\", name = \"help\", normal = \"a\", over = \"b\", centre = { 0, 0 } } }",
                "buttons are initialize",
            ),
            (
                "data:extend { { type = \"menu_button\", name = \"quit\", normal = \"a\", over = \"b\", centre = { 0, 0 } } }",
                "twice",
            ),
            (
                "data:extend { { type = \"menu_dialog\", name = \"help\", frame = \"f\", centre = { 0, 0 }, cancel = { \"a\", \"b\" }, ok = { \"c\", \"d\" } } }",
                "dialogs are quit",
            ),
            (
                "data:remove { type = \"menu_dialog\", name = \"quit\" } data:extend { { type = \"menu_dialog\", name = \"quit\", frame = \"f\", centre = { 0, 0 }, cancel = { \"a\" }, ok = { \"c\", \"d\" } } }",
                "off and over",
            ),
            (
                "data:extend { { type = \"action\", name = \"x\", kind = \"clip\", group = \"g\", zero_root = false, teleports = 1 } }",
                "not a boolean",
            ),
            ("data:extend { { type = \"sound_cue\", name = \"lightSaberSound\", cue = \"lightSaber\" } }", "twice"),
            ("data:extend { { type = \"sound_element\", name = \"room_root\" } }", "twice"),
            ("data:extend { { type = \"sound_element\", name = \"room\" } }", "<item>_root"),
            ("data:extend { { type = \"cue\", name = \"weather\", key = \"chime\" } }", "raises no cue"),
            (
                "data:extend { { type = \"gat\", name = \"x\", chance = 0.5, layer = \"original\", source = \"x\" } }",
                "is not one of gate",
            ),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = 1, prise = 2 } }", "`prise`"),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = -1 } }", "whole number"),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = 1.5 } }", "whole number"),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = \"1\" } }", "not a number"),
            ("data:extend { { type = \"accessory\", name = \"x\", node = \"n\", bucket = 5 } }", "bucket"),
            (
                "data:extend { { type = \"accessory\", name = \"x\", node = \"n\", bucket = 1 } }",
                "not an item of the class accessory",
            ),
            (
                "data:extend { { type = \"accessory\", name = \"x\", node = \"n\", model = \"M\", joint = \"head\", bucket = 1 } }",
                "either `node`, or `model`",
            ),
            (
                "data:extend { { type = \"accessory\", name = \"x\", model = \"M\", bucket = 1 } }",
                "either `node`, or `model`",
            ),
            (
                "data:extend { { type = \"accessory\", name = \"x\", node = \"n\", position = { 0, 1, 0 }, bucket = 1 } }",
                "`position` places a `model`",
            ),
            (
                "data:extend { { type = \"accessory\", name = \"x\", model = \"M\", joint = \"head\", scale = { 1, 0, 1 }, bucket = 1 } }",
                "`scale`",
            ),
            (
                "data:extend { { type = \"item\", name = \"x\", class = \"accessory\", price = 1 }, \
                 { type = \"accessory\", name = \"x\", model = \"OSAKA\", joint = \"head\", bucket = 1 } }",
                "scene uses for something else",
            ),
            (
                "data:extend { { type = \"item\", name = \"x\", class = \"accessory\", price = 1 } }",
                "no accessory prototype",
            ),
            (
                "data:extend { { type = \"garment\", name = \"x\", ordinary_excluded = false, alternative = 5 } }",
                "body variant",
            ),
            (
                "data:extend { { type = \"garment\", name = \"x\", ordinary_excluded = 0, alternative = 0 } }",
                "not a boolean",
            ),
            ("data:extend { { type = \"alternative\", name = \"n\", pairs = { { \"m\" } } } }", "two strings"),
            (
                "data:extend { { type = \"action\", name = \"x\", kind = \"wrapper\", group = \"g\", zero_root = false, child = \"c\", at_set = true } }",
                "parent",
            ),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"wait\", rate = 1 } }", "`rate`"),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"wait\", layr = \"openosaka\" } }", "`layr`"),
            (
                "data:extend { { type = \"item\", name = \"x\", class = \"room\", price = 1 }, { type = \"item\", name = \"x\", class = \"room\", price = 1 } }",
                "twice",
            ),
        ] {
            // The built-in files stand in for the tables a complete set always has.
            let mut files = table_files().to_vec();
            files.push(("bad.luau", source));
            let error = load(&files).expect_err("the file is refused").to_string();
            assert!(error.contains(named), "{error}");
        }
    }

    #[test]
    fn tables_the_simulation_reads_cannot_be_left_out() {
        let sound = table_files()[3];
        let shop = table_files()[4];
        let ending = table_files()[5];
        for (files, named) in [
            (vec![shop, ending], "sound cues"),
            (vec![sound, ending], "the shop is missing"),
            (vec![sound, shop], "the ending is missing"),
        ] {
            let error = load(&files).expect_err("the set is incomplete").to_string();
            assert!(error.contains(named), "{error}");
        }
        let without_pay = sound.1.replace("  { type = \"cue\", name = \"shop_pay\", key = \"tvRegi\" },\n", "");
        assert_ne!(without_pay, sound.1);
        let error = load(&[("sound.luau", &without_pay), shop, ending]).expect_err("a cue is missing").to_string();
        assert!(error.contains("shop_pay"), "{error}");
        let backwards = ending.1.replace("fade_in_mask_end_ms = 4000", "fade_in_mask_end_ms = 1000");
        let error =
            load(&[sound, shop, ("ending.luau", &backwards)]).expect_err("a fade ends before it starts").to_string();
        assert!(error.contains("must end after it starts"), "{error}");
        for (field, from, to, named) in [
            ("countdown_rate", "countdown_rate = 14.2497", "countdown_rate = 0", "above zero"),
            ("dial_ease_rate", "dial_ease_rate = 0.030002998", "dial_ease_rate = -1", "above zero"),
            ("close_after_ms", "close_after_ms = 2000", "close_after_ms = -1", "negative"),
            ("spin_step", "spin_step = 0.01", "spin_step = 1e39", "binary32"),
            ("spin_step", "spin_step = 0.01", "spin_step = \"0.01\"", "not a number"),
        ] {
            let edited = shop.1.replace(from, to);
            assert_ne!(edited, shop.1, "{field}");
            let error = load(&[sound, ("shop.luau", &edited), ending]).expect_err("the value is refused").to_string();
            assert!(error.contains(named), "{field}: {error}");
        }
        for (from, to, named) in [
            ("fade_out_mask_end_ms = 10000", "fade_out_mask_end_ms = 3000", "fade-out mask"),
            ("roll_speed = 1.116", "roll_speed = 0", "above zero"),
            ("camera_eye = { 0, 100, -100 }", "camera_eye = { 0, 100 }", "exactly 3"),
            ("camera_eye = { 0, 100, -100 }", "camera_eye = { 0, 100, \"x\" }", "not a number"),
            ("freeze_from_roll_update = 4", "freeze_from_roll_update = 4.5", "whole number"),
        ] {
            let edited = ending.1.replace(from, to);
            assert_ne!(edited, ending.1, "{from}");
            let error = load(&[sound, shop, ("ending.luau", &edited)]).expect_err("the value is refused").to_string();
            assert!(error.contains(named), "{from}: {error}");
        }
        for (from, to, named) in [
            ("key = \"tvRegi\"", "key = \"tvNope\"", "tvNope"),
            ("cue = \"otama\"", "cue = \"lightSaber\"", "repeats the cue key"),
            ("  { type = \"sound_element\", name = \"osaka_mdl_root\" },\n", "", "osaka_mdl_root"),
            ("cue = \"furo3\"", "cue = \"\"", "not one the content"),
        ] {
            let edited = sound.1.replace(from, to);
            assert_ne!(edited, sound.1, "{from}");
            let error = load(&[("sound.luau", &edited), shop, ending]).expect_err("the cue is refused").to_string();
            assert!(error.contains(named), "{from}: {error}");
        }
        let typo = shop.1.replace("spin_step", "spin_stp");
        let error = load(&[sound, ("shop.luau", &typo), ending]).expect_err("a field is misspelled").to_string();
        assert!(error.contains("spin_stp"), "{error}");
    }

    #[test]
    fn a_world_that_the_tick_cannot_light_is_refused() {
        let world = table_files()[7];
        let dawn = "  { type = \"palette\", name = \"dawn\", vectors = { { 0.8, 0.8, 0.95, 1.0 }, { 0.5, 0.5, 0.8, 1.0 }, { 0.35, 0.35, 0.35, 1.0 }, { 0.65, 0.65, 0.7, 1.0 } } },\n";
        let sky = "  { type = \"time_fade\", name = \"skyCilinderDay\", materials = { \"skyCilinderDay_m0\", \"skyCilinderDay_m1\" } },\n";
        let start = "  { type = \"world\", name = \"world\", start_seconds = 64800, start_ratio = 120 },\n";
        let shared =
            sky.replace("skyCilinderDay_m1", "skyCilinderEvening_m0").replace("skyCilinderDay\"", "skyCilinderDay2\"");
        for (from, to, named) in [
            (start, "", "the world is missing"),
            (dawn, "", "4 palettes"),
            (sky, "", "5 time fades"),
            (sky, shared.as_str(), "more than one slot"),
        ] {
            let edited = world.1.replace(from, to);
            assert_ne!(edited, world.1, "{named}");
            let mut files = table_files()[..7].to_vec();
            files.push(("world.luau", &edited));
            let error = load(&files).expect_err("the world is refused").to_string();
            assert!(error.contains(named), "{named}: {error}");
        }
    }

    #[test]
    fn overlays_and_roles_the_scene_reads_cannot_be_left_out() {
        let catalog = table_files()[6];
        let overlay = table_files()[8];
        let with = |catalog: &str, overlay: &str| {
            let mut files = table_files()[..6].to_vec();
            files.extend([("catalog.luau", catalog), table_files()[7], ("overlay.luau", overlay)]);
            load(&files).expect_err("the set is refused").to_string()
        };
        let role = "  { type = \"model_role\", name = \"actor\", model = \"OSAKA\" },\n";
        let error = with(&catalog.1.replace(role, ""), overlay.1);
        assert!(error.contains("model role `actor` is missing"), "{error}");
        let error = with(&catalog.1.replace(", element = \"room_root\"", ""), overlay.1);
        assert!(error.contains("element its instance hangs under"), "{error}");
        let star = "  { type = \"menu_star\", name = \"star15\", setting = \"sound\", value = true, centre = { 160.29214, 37.951805 } },\n";
        let button = "  { type = \"menu_button\", name = \"decide\", normal = \"ok0\", over = \"ok1\", centre = { 124, 136 } },\n";
        for (from, named) in [
            (star, "15 menu stars"),
            (button, "2 menu buttons"),
            ("  { type = \"light_owner\"", "the light owner is missing"),
        ] {
            let edited = if from.starts_with("  { type = \"light_owner\"") {
                let start = overlay.1.find(from).expect("the owner line");
                let end = start + overlay.1[start..].find('\n').expect("a line end") + 1;
                format!("{}{}", &overlay.1[..start], &overlay.1[end..])
            } else {
                overlay.1.replace(from, "")
            };
            assert_ne!(edited, overlay.1, "{named}");
            let error = with(catalog.1, &edited);
            assert!(error.contains(named), "{named}: {error}");
        }
    }

    #[test]
    fn a_catalog_that_names_what_the_tables_lack_is_refused() {
        let catalog = table_files()[6];
        let load_with = |edited: &str| {
            let mut files = table_files()[..6].to_vec();
            files.push(("catalog.luau", edited));
            load(&files).expect_err("the catalog is refused").to_string()
        };
        let error = load_with(&catalog.1.replace("name = \"garments\"", "name = \"coats\""));
        assert!(error.contains("the sets are"), "{error}");
        let error = load_with(&catalog.1.replace(
            "{ type = \"model_set\", name = \"selected\", models = { \"ROOM\",",
            "{ type = \"model_set\", name = \"selected\", models = { \"NOWHERE\", \"ROOM\",",
        ));
        assert!(error.contains("`NOWHERE` of the `selected` set is not in the autonomous set"), "{error}");
        let error = load_with(
            &catalog.1.replace("type = \"item_model\", name = \"door\"", "type = \"item_model\", name = \"greenCap\""),
        );
        assert!(error.contains("not for a room item"), "{error}");
        let error = load_with(
            &catalog.1.replace("type = \"shop_card\", name = \"greenCap\"", "type = \"shop_card\", name = \"nothing\""),
        );
        assert!(error.contains("not for a receiver"), "{error}");
        let error =
            load_with(&catalog.1.replace(
                "type = \"clothing_sprite\", name = \"jazi\"",
                "type = \"clothing_sprite\", name = \"greenCap\"",
            ));
        assert!(error.contains("not for a clothing receiver"), "{error}");
        let error = load_with(&catalog.1.replace("name = \"LIGHTSABER\", group", "name = \"NOTHING\", group"));
        assert!(error.contains("not the model of an item"), "{error}");
        let error = load_with(&catalog.1.replace("texture = \"END_GRADATION\"", "texture = \"END_NOTHING\""));
        assert!(error.contains("not an end image"), "{error}");
        let error = load_with(&catalog.1.replace(
            "{ type = \"end_texture\", name = \"END_STAFF2\" },",
            "{ type = \"end_texture\", name = \"END_STAFF1\" },",
        ));
        assert!(error.contains("twice"), "{error}");
    }
}
