//! The scene's asset catalogs as the scene reads them, declared in Luau in `openosaka-rules` and derived once per
//! session: the model sets, the model and scene element of each item, the shop's card and sprite textures, the item
//! handle clips, the ending's images, the clip groups the shop and the ending share with the simulation, and the gates
//! and materials the hour fades.

use crate::overlay::menu::Layout;
use openosaka_rules::Ruleset;
use openosaka_rules::tables::{
    AccessoryLook, LightOwnerDef, ModelRoleDef, OverlayLightDef, PairedName, ShopCardFace, SpeechFace, TableDefs,
};

/// A mod's accessory with a model of its own, which the scene hangs from a joint of the actor.
#[derive(Debug, Clone, Copy)]
pub struct BoundAccessory<'r> {
    /// The accessory's registry key.
    pub key: &'r str,
    /// The content's model name.
    pub model: &'r str,
    /// The node of the actor's model that carries it.
    pub joint: &'r str,
    /// The model's translation, rotation and scale in the joint's frame.
    pub transform: [f32; 9],
}

/// The catalogs of one ruleset, with every name borrowed from it.
#[derive(Debug)]
pub struct Catalog<'r> {
    defs: &'r TableDefs,
    selected: Vec<&'r str>,
    garments: Vec<&'r str>,
    autonomous: Vec<&'r str>,
    item_models: Vec<(&'r str, &'r str, &'r str)>,
    bound_accessories: Vec<BoundAccessory<'r>>,
    props: Vec<(&'r str, &'r str)>,
    prop_clips: Vec<Vec<&'r str>>,
    speeches: Vec<(&'r str, &'r SpeechFace)>,
    screen_shaders: Vec<&'r str>,
    item_handles: Vec<(&'r str, &'r str)>,
    shop_cards: Vec<(&'r str, &'r ShopCardFace)>,
    clothing_sprites: Vec<(&'r str, &'r str)>,
    end_textures: Vec<&'r str>,
    end_materials: Vec<(&'r str, &'r str)>,
    fade_gates: Vec<&'r str>,
    fade_materials: Vec<[&'r str; 2]>,
    shop_models: Vec<&'r str>,
    ending_models: Vec<&'r str>,
    menu_models: Vec<&'r str>,
    actor: &'r str,
    room: (&'r str, &'r str),
    tv: &'r str,
    tv_animate: &'r str,
    money_dial: &'r str,
    roll: &'r str,
    smoke: &'r str,
    menu: Layout<'r>,
}

fn pairs(list: &[PairedName]) -> Vec<(&str, &str)> {
    list.iter().map(|pair| (pair.name.as_str(), pair.value.as_str())).collect()
}

impl<'r> Catalog<'r> {
    /// The catalogs the rules of `ruleset` declare.
    #[expect(clippy::expect_used, reason = "`TableDefs::check` refused the tables without the sets and the roles")]
    pub fn of(ruleset: &'r Ruleset) -> Self {
        let tables = ruleset.tables();
        let defs = &tables.catalog;
        let set = |name: &str| -> Vec<&'r str> {
            defs.model_sets
                .iter()
                .find(|set| set.name == name)
                .expect("`TableDefs::check` found the model set")
                .models
                .iter()
                .map(String::as_str)
                .collect()
        };
        let role_def = |name: &str| -> &'r ModelRoleDef {
            defs.model_roles.iter().find(|role| role.name == name).expect("`TableDefs::check` found the model role")
        };
        let role = |name: &str| -> &'r str { role_def(name).model.as_str() };
        let room = role_def("room");
        Self {
            defs: tables,
            menu: Layout::of(tables),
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
            bound_accessories: tables
                .accessories
                .iter()
                .filter_map(|accessory| match &accessory.look {
                    AccessoryLook::Node(_) => None,
                    AccessoryLook::Bound(look) => Some(BoundAccessory {
                        key: &accessory.name,
                        model: &look.model,
                        joint: &look.joint,
                        transform: look.transform,
                    }),
                })
                .collect(),
            props: defs.props.iter().map(|prop| (prop.model.as_str(), prop.element.as_str())).collect(),
            prop_clips: defs.props.iter().map(|prop| prop.clips().collect()).collect(),
            speeches: defs.speeches.iter().map(|speech| (speech.name.as_str(), &speech.face)).collect(),
            screen_shaders: defs.screen_effects.iter().map(|effect| effect.value.as_str()).collect(),
            item_handles: pairs(&defs.item_handles),
            shop_cards: defs.shop_cards.iter().map(|card| (card.name.as_str(), &card.face)).collect(),
            clothing_sprites: pairs(&defs.clothing_sprites),
            end_textures: defs.end_textures.iter().map(String::as_str).collect(),
            end_materials: pairs(&defs.end_materials),
            fade_gates: tables.fades.iter().map(|fade| fade.gate.as_str()).collect(),
            fade_materials: tables.fades.iter().map(|fade| fade.materials.each_ref().map(String::as_str)).collect(),
        }
    }

    pub(crate) fn faces(&self) -> &[openosaka_rules::tables::FaceDef] {
        &self.defs.faces
    }

    /// The settings menu's measurements and node tables.
    pub(crate) fn menu_layout(&self) -> &Layout<'r> {
        &self.menu
    }

    /// Models the reference (fixture replay) scene loads.
    pub fn selected_models(&self) -> &[&'r str] {
        &self.selected
    }

    /// HGM garment models installed for autonomous simulation appearance.
    pub fn autonomous_garment_models(&self) -> &[&'r str] {
        &self.garments
    }

    /// Source models used by the autonomous scene: every `004e550c` item model is among them, all loaded at startup by
    /// the original (`0042cd60`).
    pub fn autonomous_models(&self) -> &[&'r str] {
        &self.autonomous
    }

    /// Item receivers (`004e550c`) as `(receiver key, model, element instance root)`.
    pub fn item_models(&self) -> &[(&'r str, &'r str, &'r str)] {
        &self.item_models
    }

    /// The accessories that show a model of their own on a joint of the actor, in declaration order.
    pub fn bound_accessories(&self) -> &[BoundAccessory<'r>] {
        &self.bound_accessories
    }

    /// The mods' props as `(model, element instance root)`, in declaration order.
    pub fn props(&self) -> &[(&'r str, &'r str)] {
        &self.props
    }

    /// The clip groups each prop of [`Self::props`] plays by itself: its `clip`, its `leave` and its `moves`.
    pub fn prop_clips(&self) -> &[Vec<&'r str>] {
        &self.prop_clips
    }

    /// The shaders the mods' screen effects run.
    pub fn screen_shaders(&self) -> &[&'r str] {
        &self.screen_shaders
    }

    /// The mods' speeches as `(name, what it shows)`, in declaration order.
    pub(crate) fn speeches(&self) -> &[(&'r str, &'r SpeechFace)] {
        &self.speeches
    }

    /// `(model, clip group)` of the items whose handle pose is held at its first frame.
    pub fn item_handle_groups(&self) -> &[(&'r str, &'r str)] {
        &self.item_handles
    }

    /// Registry key to the card on the shop's name plate.
    pub(crate) fn shop_cards(&self) -> &[(&'r str, &'r ShopCardFace)] {
        &self.shop_cards
    }

    /// Clothing receivers and the `clothR_*` sprite their constructor passes.
    pub fn clothing_sprites(&self) -> &[(&'r str, &'r str)] {
        &self.clothing_sprites
    }

    /// The ending's images, in load order.
    pub(crate) fn end_textures(&self) -> &[&'r str] {
        &self.end_textures
    }

    /// The end image bound to a credits material by name; materials not listed keep their HGM resource.
    pub(crate) fn end_texture(&self, material: &str) -> Option<&'r str> {
        self.end_materials.iter().find(|(name, _)| *name == material).map(|&(_, texture)| texture)
    }

    /// The clip group of the shop's normal offer pose.
    pub(crate) fn tv_group(&self) -> &'r str {
        &self.defs.shop().normal_clip
    }

    /// The clip group of the shop's open frame.
    pub(crate) fn ending_group(&self) -> &'r str {
        &self.defs.shop().ending_clip
    }

    /// The clip group of the sale board.
    pub(crate) fn animate_group(&self) -> &'r str {
        &self.defs.shop().animate_clip
    }

    /// The clip group of the end-roll credits.
    pub(crate) fn roll_group(&self) -> &'r str {
        &self.defs.ending().roll_group
    }

    /// Gate owners `+20..+34` of the world tick, in pointer order: the six gates the hour fades.
    pub(crate) fn time_of_day_gate_owners(&self) -> &[&'r str] {
        &self.fade_gates
    }

    /// The material pair each of [`Self::time_of_day_gate_owners`] colours, in the same order.
    pub(crate) fn time_of_day_material_owners(&self) -> &[[&'r str; 2]] {
        &self.fade_materials
    }

    /// The actor's model.
    pub fn actor_model(&self) -> &'r str {
        self.actor
    }

    /// The room's model and the scene element its instance hangs under (`0045af90` -> `0042c780(.., "room", "roomRoot",
    /// ..)`): created before the actor and the receivers.
    pub(crate) fn room_instance(&self) -> (&'r str, &'r str) {
        self.room
    }

    /// The TV shop's model.
    pub(crate) fn tv_model(&self) -> &'r str {
        self.tv
    }

    /// The model that carries the sale board's UV channels.
    pub(crate) fn tv_animate_model(&self) -> &'r str {
        self.tv_animate
    }

    /// The money dial's model.
    pub(crate) fn money_dial_model(&self) -> &'r str {
        self.money_dial
    }

    /// The end-roll credits' model.
    pub(crate) fn roll_model(&self) -> &'r str {
        self.roll
    }

    /// The model of one smoke puff.
    pub(crate) fn smoke_model(&self) -> &'r str {
        self.smoke
    }

    /// Models the TV shop attaches to the autonomous scene.
    pub fn shop_models(&self) -> &[&'r str] {
        &self.shop_models
    }

    /// Models of the ending scene.
    pub fn ending_models(&self) -> &[&'r str] {
        &self.ending_models
    }

    /// Models the settings menu needs.
    pub fn menu_models(&self) -> &[&'r str] {
        &self.menu_models
    }

    /// The room's light-point transform and its root scalars.
    pub(crate) fn light_owner(&self) -> &'r LightOwnerDef {
        self.defs.light_owner()
    }

    /// The constants every overlay draw carries.
    pub(crate) fn overlay_constants(&self) -> OverlayLightDef {
        self.defs.overlay_light()
    }
}
