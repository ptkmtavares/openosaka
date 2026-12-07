//! The scene's asset catalogs as the scene reads them, declared in Luau in `openosaka-rules` and read once per process:
//! the model sets, the model and scene element of each item, the shop's card and sprite textures, the item handle clips,
//! the ending's images, the clip groups the shop and the ending share with the simulation, and the gates and materials
//! the hour fades.

use openosaka_rules::tables::{LightOwnerDef, ModelRoleDef, OverlayLightDef, tables};
use std::sync::LazyLock;

/// The catalogs, with every name borrowed from the rules for the life of the process.
struct Catalog {
    selected: Vec<&'static str>,
    garments: Vec<&'static str>,
    autonomous: Vec<&'static str>,
    item_models: Vec<(&'static str, &'static str, &'static str)>,
    item_handles: Vec<(&'static str, &'static str)>,
    shop_cards: Vec<(&'static str, &'static str)>,
    clothing_sprites: Vec<(&'static str, &'static str)>,
    end_textures: Vec<&'static str>,
    end_materials: Vec<(&'static str, &'static str)>,
    fade_gates: Vec<&'static str>,
    fade_materials: Vec<[&'static str; 2]>,
    shop_models: Vec<&'static str>,
    ending_models: Vec<&'static str>,
    menu_models: Vec<&'static str>,
    actor: &'static str,
    room: (&'static str, &'static str),
    tv: &'static str,
    tv_animate: &'static str,
    money_dial: &'static str,
    roll: &'static str,
    smoke: &'static str,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(Catalog::of_rules);

fn pairs(list: &'static [openosaka_rules::tables::PairedName]) -> Vec<(&'static str, &'static str)> {
    list.iter().map(|pair| (pair.name.as_str(), pair.value.as_str())).collect()
}

impl Catalog {
    #[expect(clippy::expect_used, reason = "`TableDefs::check` refused the tables without the sets and the roles")]
    fn of_rules() -> Self {
        let defs = &tables().catalog;
        let set = |name: &str| -> Vec<&'static str> {
            defs.model_sets
                .iter()
                .find(|set| set.name == name)
                .expect("`TableDefs::check` found the model set")
                .models
                .iter()
                .map(String::as_str)
                .collect()
        };
        let role_def = |name: &str| -> &'static ModelRoleDef {
            defs.model_roles.iter().find(|role| role.name == name).expect("`TableDefs::check` found the model role")
        };
        let role = |name: &str| -> &'static str { role_def(name).model.as_str() };
        let room = role_def("room");
        Self {
            actor: role("actor"),
            room: (
                &room.model,
                room.element.as_deref().expect("`TableDefs::check` found the element of the room role"),
            ),
            tv: role("tv"),
            tv_animate: role("tv_animate"),
            money_dial: role("money_dial"),
            roll: role("ending_roll"),
            smoke: role("ending_smoke"),
            shop_models: vec![role("tv"), role("tv_animate"), role("money_dial")],
            ending_models: vec![role("ending_roll"), role("ending_smoke")],
            menu_models: vec![role("menu")],
            selected: set("selected"),
            garments: set("garments"),
            autonomous: set("autonomous"),
            item_models: defs
                .item_models
                .iter()
                .map(|item| (item.name.as_str(), item.model.as_str(), item.element.as_str()))
                .collect(),
            item_handles: pairs(&defs.item_handles),
            shop_cards: pairs(&defs.shop_cards),
            clothing_sprites: pairs(&defs.clothing_sprites),
            end_textures: defs.end_textures.iter().map(String::as_str).collect(),
            end_materials: pairs(&defs.end_materials),
            fade_gates: tables().fades.iter().map(|fade| fade.gate.as_str()).collect(),
            fade_materials: tables().fades.iter().map(|fade| fade.materials.each_ref().map(String::as_str)).collect(),
        }
    }
}

/// Models the reference (fixture replay) scene loads.
pub fn selected_models() -> &'static [&'static str] {
    &CATALOG.selected
}

/// HGM garment models installed for autonomous simulation appearance.
pub fn autonomous_garment_models() -> &'static [&'static str] {
    &CATALOG.garments
}

/// Source models used by the autonomous scene: every `004e550c` item model is among them, all loaded at startup by the
/// original (`0042cd60`).
pub fn autonomous_models() -> &'static [&'static str] {
    &CATALOG.autonomous
}

/// Item receivers (`004e550c`) as `(receiver key, model, element instance root)`.
pub fn item_models() -> &'static [(&'static str, &'static str, &'static str)] {
    &CATALOG.item_models
}

/// `(model, clip group)` of the items whose handle pose is held at its first frame.
pub fn item_handle_groups() -> &'static [(&'static str, &'static str)] {
    &CATALOG.item_handles
}

/// Registry key to the `TV_ITEM` card texture the constructor pairs with it.
pub(crate) fn shop_cards() -> &'static [(&'static str, &'static str)] {
    &CATALOG.shop_cards
}

/// Clothing receivers and the `clothR_*` sprite their constructor passes.
pub fn clothing_sprites() -> &'static [(&'static str, &'static str)] {
    &CATALOG.clothing_sprites
}

/// The ending's images, in load order.
pub(crate) fn end_textures() -> &'static [&'static str] {
    &CATALOG.end_textures
}

/// The end image bound to a credits material by name; materials not listed keep their HGM resource.
pub(crate) fn end_texture(material: &str) -> Option<&'static str> {
    CATALOG.end_materials.iter().find(|(name, _)| *name == material).map(|&(_, texture)| texture)
}

/// The clip group of the shop's normal offer pose.
pub(crate) fn tv_group() -> &'static str {
    &tables().shop().normal_clip
}

/// The clip group of the shop's open frame.
pub(crate) fn ending_group() -> &'static str {
    &tables().shop().ending_clip
}

/// The clip group of the sale board.
pub(crate) fn animate_group() -> &'static str {
    &tables().shop().animate_clip
}

/// The clip group of the end-roll credits.
pub(crate) fn roll_group() -> &'static str {
    &tables().ending().roll_group
}

/// Gate owners `+20..+34` of the world tick, in pointer order: the six gates the hour fades.
pub(crate) fn time_of_day_gate_owners() -> &'static [&'static str] {
    &CATALOG.fade_gates
}

/// The material pair each of [`time_of_day_gate_owners`] colours, in the same order.
pub(crate) fn time_of_day_material_owners() -> &'static [[&'static str; 2]] {
    &CATALOG.fade_materials
}

/// The actor's model.
pub fn actor_model() -> &'static str {
    CATALOG.actor
}

/// The room's model and the scene element its instance hangs under (`0045af90` -> `0042c780(.., "room", "roomRoot", ..)`):
/// created before the actor and the receivers.
pub(crate) fn room_instance() -> (&'static str, &'static str) {
    CATALOG.room
}

/// The TV shop's model.
pub(crate) fn tv_model() -> &'static str {
    CATALOG.tv
}

/// The model that carries the sale board's UV channels.
pub(crate) fn tv_animate_model() -> &'static str {
    CATALOG.tv_animate
}

/// The money dial's model.
pub(crate) fn money_dial_model() -> &'static str {
    CATALOG.money_dial
}

/// The end-roll credits' model.
pub(crate) fn roll_model() -> &'static str {
    CATALOG.roll
}

/// The model of one smoke puff.
pub(crate) fn smoke_model() -> &'static str {
    CATALOG.smoke
}

/// Models the TV shop attaches to the autonomous scene.
pub fn shop_models() -> &'static [&'static str] {
    &CATALOG.shop_models
}

/// Models of the ending scene.
pub fn ending_models() -> &'static [&'static str] {
    &CATALOG.ending_models
}

/// Models the settings menu needs.
pub fn menu_models() -> &'static [&'static str] {
    &CATALOG.menu_models
}

/// The room's light-point transform and its root scalars.
pub(crate) fn light_owner() -> &'static LightOwnerDef {
    tables().light_owner()
}

/// The constants every overlay draw carries.
pub(crate) fn overlay_constants() -> OverlayLightDef {
    tables().overlay_light()
}
