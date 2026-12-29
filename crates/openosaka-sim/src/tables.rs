//! The plain tables of a ruleset as the simulation uses them: the item receivers, the accessories, the registered
//! actions, the wardrobe, the sound cues, the shop's and the ending's timing and the world's lighting, declared in Luau in
//! `openosaka-rules`.
//!
//! The tables carry no function, so no VM is kept: the rows borrow the ruleset's own strings, mapped to the types the rest
//! of the simulation reads. There is no Rust copy of them.

use crate::callbacks::CallbackKind;
use crate::clothing::{Alternative, Install, TexturePair};
use crate::items::ItemKind;
use crate::layer::{Layer, Layers};
use crate::registry::{Binding, Entry, Kind};
use openosaka_rules::Ruleset;
use openosaka_rules::stage::{Operation, Touch};
use openosaka_rules::tables::{
    AccessoryLook, ActionKindDef, CallbackName, EndingTuning, ItemClass, PairDef, ShopTuning, WorldDef,
};

/// One accessory: its key, its `changeAcce` bucket and its scene node; a mod's model on a joint has none.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Accessory<'r> {
    pub(crate) key: &'r str,
    pub(crate) node: Option<&'r str>,
    pub(crate) bucket: usize,
    pub(crate) set: Option<&'r str>,
}

/// The cues the simulation raises by itself, by the event that raises them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cues<'r> {
    pub(crate) shop_open: &'r str,
    pub(crate) shop_pay: &'r str,
    pub(crate) doorbell: &'r str,
}

/// The rows of a [`Ruleset`] as the simulation reads them: the item receivers, the accessories, the registered actions,
/// the wardrobe, the sound cues, the shop's and the ending's timing and the world's lighting. The rows borrow the ruleset,
/// so two sessions of one process may hold the tables of different rules. A simulation keeps a reference to the tables
/// it was built from; nothing here is cached per process.
#[derive(Debug)]
pub struct Tables<'r> {
    ruleset: &'r Ruleset,
    /// `(key, class, price)` in key-byte order.
    pub(crate) receivers: Vec<(&'r str, ItemKind, u32)>,
    /// The keys of the receivers the shop does not offer, which only mods declare.
    unoffered: Vec<&'r str>,
    /// The keys of the receivers she owns when a game starts.
    start: Vec<&'r str>,
    /// The accessories in constructor order.
    pub(crate) accessories: Vec<Accessory<'r>>,
    /// `(key, scene node)` of the accessories, in the same order.
    pub(crate) nodes: Vec<(&'r str, &'r str)>,
    /// The registry in construction order, original layer.
    pub(crate) entries: Vec<Entry<'r>>,
    /// The registry entries of the OpenOsaka layer, appended after `entries` when it is played.
    pub(crate) hidden_entries: Vec<Entry<'r>>,
    /// The wrapper bindings, one per wrapper action.
    pub(crate) wrappers: Vec<Binding<'r>>,
    /// The wardrobe in the original's registry order; the flag marks clothing excluded in ordinary mode.
    pub(crate) wardrobe: Vec<(&'r str, bool)>,
    /// The bit of each garment of the wardrobe that fits the body in force.
    pub(crate) fitting: u32,
    /// Whether a `body` is in force: the actor's model is not the game's body.
    pub(crate) declared_body: bool,
    /// The body node variants; on a declared body their textures are not set.
    pub(crate) alternatives: Vec<Alternative<'r>>,
    /// The install inputs of every garment.
    pub(crate) installs: Vec<Install<'r>>,
    /// The nodes of the game's garments that no garment names any more, which a declared body keeps hidden.
    pub(crate) unnamed_nodes: Vec<&'r str>,
    /// The actions that take Osaka out of the scene or bring her back.
    pub(crate) teleporting: Vec<&'r str>,
    /// The walk actions the mods add.
    mod_walks: Vec<&'r str>,
    /// `(property base, cue key)` of the sound nodes, in handle-slot order.
    pub(crate) sound_cues: Vec<(&'r str, &'r str)>,
    /// The scene elements the sound walker visits, in walker order.
    pub(crate) sound_elements: Vec<&'r str>,
    /// The cues the simulation raises by itself.
    pub(crate) cues: Cues<'r>,
    /// The lighting palettes, in blend order.
    pub(crate) palettes: Vec<[[f32; 4]; 4]>,
    /// The world clock at construction.
    pub(crate) world: WorldDef,
    pub(crate) shop: &'r ShopTuning,
    pub(crate) ending: &'r EndingTuning,
}

fn pairs<'r>(pairs: &'r [PairDef]) -> Vec<TexturePair<'r>> {
    pairs.iter().map(|pair| TexturePair { material: &pair.material, texture: &pair.texture }).collect()
}

impl<'r> Tables<'r> {
    /// The tables of `ruleset`.
    #[expect(clippy::expect_used, reason = "`TableDefs::check` refused the tables without the cues")]
    pub fn of(ruleset: &'r Ruleset) -> Self {
        let defs = ruleset.tables();
        let cue = |event: &str| defs.cue(event).expect("`TableDefs::check` found the cue");
        let cues = Cues { shop_open: cue("shop_open"), shop_pay: cue("shop_pay"), doorbell: cue("doorbell") };
        let (shop, ending) = (defs.shop(), defs.ending());
        let receivers = defs
            .items
            .iter()
            .map(|item| {
                let class = match item.class {
                    ItemClass::Accessory => ItemKind::Accessory,
                    ItemClass::Clothing => ItemKind::Clothing,
                    ItemClass::RoomItem => ItemKind::RoomItem,
                    ItemClass::Ending => ItemKind::Ending,
                };
                (item.name.as_str(), class, item.price)
            })
            .collect();
        let accessories: Vec<Accessory<'r>> = defs
            .accessories
            .iter()
            .map(|accessory| {
                let node = match &accessory.look {
                    AccessoryLook::Node(node) => Some(node.as_str()),
                    AccessoryLook::Bound(_) => None,
                };
                Accessory { key: &accessory.name, node, bucket: accessory.bucket, set: accessory.set.as_deref() }
            })
            .collect();
        let nodes =
            accessories.iter().filter_map(|accessory| accessory.node.map(|node| (accessory.key, node))).collect();
        let mut entries = Vec::new();
        let mut hidden_entries = Vec::new();
        let mut wrappers = Vec::new();
        let mut mod_walks = Vec::new();
        for action in &defs.actions {
            let name = action.name.as_str();
            let kind = match &action.kind {
                ActionKindDef::Clip { zero_root } => Kind::Clip { zero_root: *zero_root },
                ActionKindDef::Walk { rate } => {
                    // Only a mod's action has a namespace.
                    if name.contains(':') {
                        mod_walks.push(name);
                    }
                    Kind::Walk { rate: *rate }
                }
                ActionKindDef::Wrapper { zero_root, parent, child, at_set } => {
                    wrappers.push(Binding { action: name, parent, child, at_set: *at_set });
                    Kind::Wrapper { zero_root: *zero_root }
                }
                ActionKindDef::Wait => Kind::Wait,
                ActionKindDef::Fade => Kind::Fade,
                ActionKindDef::Callback(callback) => Kind::Callback(match callback {
                    CallbackName::ChangeAcce => CallbackKind::ChangeAcce,
                    CallbackName::ChangeCloth => CallbackKind::ChangeCloth,
                    CallbackName::RoomOut => CallbackKind::RoomOut,
                    CallbackName::Eaten => CallbackKind::Eaten,
                    CallbackName::Japanet => CallbackKind::Japanet,
                    CallbackName::Ending => CallbackKind::Ending,
                }),
            };
            let entry = Entry { action: name, group: &action.group, kind };
            match action.layer {
                Layer::Original => entries.push(entry),
                Layer::OpenOsaka => hidden_entries.push(entry),
            }
        }
        // Which garments fit is settled here, once: the body in force is part of the rules.
        let declared_body = defs.body.is_some();
        let fitting = defs
            .garments
            .iter()
            .enumerate()
            .filter(|(_, garment)| defs.fits(garment))
            .fold(0, |mask, (index, _)| mask | 1 << index);
        // A node no garment names is drawn at all times. A body mod that gives a garment of the game a node of its own
        // leaves the game's one unnamed, so on a declared body the game's nodes stay gated.
        let unnamed_nodes = if declared_body {
            let stock = &Ruleset::builtin().tables().garments;
            stock
                .iter()
                .filter_map(|garment| garment.node.as_deref())
                .filter(|&node| !defs.garments.iter().any(|garment| garment.node.as_deref() == Some(node)))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            ruleset,
            receivers,
            unoffered: defs.items.iter().filter(|item| !item.offered).map(|item| item.name.as_str()).collect(),
            start: defs.items.iter().filter(|item| item.start).map(|item| item.name.as_str()).collect(),
            accessories,
            nodes,
            entries,
            hidden_entries,
            wrappers,
            mod_walks,
            wardrobe: defs.garments.iter().map(|garment| (garment.name.as_str(), garment.ordinary_excluded)).collect(),
            fitting,
            declared_body,
            alternatives: defs
                .alternatives
                .iter()
                .map(|alternative| Alternative {
                    node: &alternative.node,
                    pairs: if declared_body { Vec::new() } else { pairs(&alternative.pairs) },
                })
                .collect(),
            installs: defs
                .garments
                .iter()
                .map(|garment| {
                    let fits = defs.fits(garment);
                    Install {
                        key: &garment.name,
                        fits,
                        node: garment.node.as_deref(),
                        // The other variants are the game's own body in other clothes.
                        selected_alternative: if declared_body { 0 } else { garment.alternative },
                        // What is never installed is never loaded.
                        pairs: if fits { pairs(&garment.pairs) } else { Vec::new() },
                    }
                })
                .collect(),
            unnamed_nodes,
            teleporting: defs
                .actions
                .iter()
                .filter(|action| action.teleports)
                .map(|action| action.name.as_str())
                .collect(),
            sound_cues: defs.sound_cues.iter().map(|(base, cue)| (base.as_str(), cue.as_str())).collect(),
            sound_elements: defs.sound_elements.iter().map(String::as_str).collect(),
            cues,
            palettes: defs.palettes.iter().map(|palette| palette.vectors).collect(),
            world: defs.world(),
            shop,
            ending,
        }
    }

    /// The rules these tables were derived from; a world loads its own VM from them.
    pub fn ruleset(&self) -> &'r Ruleset {
        self.ruleset
    }

    /// Whether a mod's rule file added the item `key`: a save written before the mod was installed has no record of it.
    pub fn is_mod_item(&self, key: &str) -> bool {
        self.ruleset
            .touches()
            .iter()
            .any(|touch| touch.operation == Operation::Add && touch.kind == "item" && touch.name == key)
    }

    /// The scripts the mods add, in the order their rule files declare them.
    pub fn mod_scripts(&self) -> impl Iterator<Item = &'r str> {
        let added = |touch: &&Touch| touch.operation == Operation::Add && touch.kind == "script";
        self.ruleset.touches().iter().filter(added).map(|touch| touch.name.as_str())
    }

    /// The name the menus show for the item `key`, when the rules give it one.
    pub fn label(&self, key: &str) -> Option<&'r str> {
        self.ruleset.tables().items.iter().find(|item| item.name == key).and_then(|item| item.label.as_deref())
    }

    /// Whether the shop offers the item `key`: a mod's item with `offered = false` is only given.
    pub fn is_offered(&self, key: &str) -> bool {
        !self.unoffered.contains(&key)
    }

    /// Whether the body in force can wear the item `key`: anything but a garment made for another body.
    pub fn fits(&self, key: &str) -> bool {
        self.installs.iter().all(|install| install.fits || install.key != key)
    }

    /// Whether she owns the item `key` when a game starts (`start` in its declaration). Source: the actor constructor,
    /// `0042f13e..00433e2a`, which gives `door`, `chair`, `tv`, `clothDefault`, `clothPink` and `nenekoCap`.
    pub fn is_start(&self, key: &str) -> bool {
        self.start.contains(&key)
    }

    /// Whether the item `key` of `price` is one she collects: it is bought for something and is not hers from the start.
    /// The completion percent and the menu's shelf count these.
    pub fn is_collectible(&self, key: &str, price: u32) -> bool {
        price > 0 && !self.is_start(key)
    }

    /// The receivers as `(key, class, price)` in key-byte order (`rules/items.luau`). The price is the minimum balance for
    /// an offer and the amount charged. Source: receiver `+04`, materialized by `00422f10` for the candidate picker.
    pub fn receivers(&self) -> &[(&'r str, ItemKind, u32)] {
        &self.receivers
    }

    /// The `(key, scene node)` of the accessories shown by a node, in constructor order: the node in the OSAKA HGM
    /// (constructor `00421420` type-4 lookup) whose gate `+124` wearing sets to 1.0. A mod's accessory with a model of
    /// its own is not among them; the scene shows it from whether it is worn.
    pub fn accessory_nodes(&self) -> &[(&'r str, &'r str)] {
        &self.nodes
    }

    /// The scene node of the accessory `key` in the OSAKA HGM (constructor `00421420` type-4 lookup), or `None` for a key
    /// that no node shows. Wearing sets the node gate `+124` to 1.0.
    pub fn accessory_node(&self, key: &str) -> Option<&'r str> {
        self.accessories.iter().find(|accessory| accessory.key == key).and_then(|accessory| accessory.node)
    }

    /// Bucket index of an accessory key (the `changeAcce` bucket: 0 caps, 1 ears, 2 glasses, 3 tails/belt, 4 sets), or
    /// `None` for an unknown key. Read from the push sequences before each `call 00421420` in the actor constructor.
    pub fn accessory_bucket(&self, key: &str) -> Option<usize> {
        self.accessories.iter().find(|accessory| accessory.key == key).map(|accessory| accessory.bucket)
    }

    /// The set of the accessory `key`: `None` when it belongs to none, or is no accessory.
    pub(crate) fn accessory_set(&self, key: &str) -> Option<&'r str> {
        self.accessories.iter().find(|accessory| accessory.key == key).and_then(|accessory| accessory.set)
    }

    /// The registry in construction order (`rules/registry.luau`): `wait` (`0043ae94`), `fadeColor` (`0043aee3`),
    /// `changeAcce`..`ending` (`0043af2a..0043b08f`), then `stand` (`0043b0f9`).
    pub fn base_entries(&self) -> &[Entry<'r>] {
        &self.entries
    }

    /// Clips the pack stores and the original never registers, appended after [`Self::base_entries`] when the OpenOsaka
    /// layer is played: the crawl at the kotatsu. Source: `OSAKAKOTATSU10` in the asset catalogue.
    pub fn hidden_entries(&self) -> &[Entry<'r>] {
        &self.hidden_entries
    }

    /// The registry entries of the layers played: the original's, then the OpenOsaka layer's hidden clips.
    pub fn entries(&self, layers: Layers) -> impl Iterator<Item = &Entry<'r>> {
        let hidden: &[Entry<'r>] = if layers.includes(Layer::OpenOsaka) { &self.hidden_entries } else { &[] };
        self.entries.iter().chain(hidden)
    }

    /// Actor wrapper bindings, one per wrapper action (`rules/registry.luau`).
    pub fn wrappers(&self) -> &[Binding<'r>] {
        &self.wrappers
    }

    /// Whether the action named `action` really teleports Osaka (the `teleports` flag of its prototype in
    /// `rules/registry.luau`); a name outside the registry does not.
    pub fn teleports(&self, action: &str) -> bool {
        self.teleporting.contains(&action)
    }

    /// The walk actions the mods add, which go around the furniture like the game's `walk`.
    pub fn mod_walks(&self) -> &[&'r str] {
        &self.mod_walks
    }

    /// `(property base, cue key)` in handle-slot order (`439e6d..43adf2`, slots `+0x164..+0x1a8`), declared in
    /// `rules/sound.luau`.
    pub fn cue_nodes(&self) -> &[(&'r str, &'r str)] {
        &self.sound_cues
    }

    /// Every texture filename an install can set, the alternatives' first; repeated names are retained.
    pub fn texture_files(&self) -> impl Iterator<Item = &'r str> + '_ {
        self.alternatives
            .iter()
            .flat_map(|alternative| alternative.pairs.iter())
            .chain(self.installs.iter().flat_map(|install| install.pairs.iter()))
            .map(|pair| pair.texture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes the original's registries have; a declaration lost from a file shows here before it shows in a save.
    #[test]
    fn the_built_in_tables_hold_what_the_original_registers() {
        let tables = Tables::of(Ruleset::builtin());
        assert_eq!(tables.receivers.len(), 85, "item receivers (`004e550c` and the other classes)");
        assert_eq!(tables.accessories.len(), 39, "accessory receivers (`00421420`)");
        assert_eq!(tables.entries.len(), 184, "action objects the actor constructor registers");
        assert_eq!(tables.hidden_entries.len(), 1, "the crawl at the kotatsu");
        assert_eq!(tables.wrappers.len(), 26, "wrapper bindings");
        assert_eq!(tables.wardrobe.len(), 22);
        assert_eq!(tables.installs.len(), 22);
        assert_eq!(tables.alternatives.len(), 2);
        assert_eq!(tables.sound_cues.len(), 18, "sound handles of `FUN_0042d8c0`");
        assert_eq!(tables.sound_elements.len(), 25, "children of `renderRootMain`");
        assert_eq!(tables.teleporting.len(), 5, "doors and teleporter clips");
        assert_eq!(tables.palettes.len(), 5, "palettes of `00453e70`");
        // The receivers are in key-byte order, as the item map is.
        assert!(tables.receivers.windows(2).all(|pair| pair[0].0.as_bytes() < pair[1].0.as_bytes()));
    }
}
