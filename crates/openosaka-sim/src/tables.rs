//! The plain tables of the built-in rules as the simulation uses them: the item receivers, the accessories, the registered
//! actions, the wardrobe, the sound cues, the shop's and the ending's timing and the world's lighting, declared in Luau in `openosaka-rules` and
//! read once per process.
//!
//! The tables carry no function, so no VM is kept: the rows are the data stage's own `'static` strings, mapped to the types
//! the rest of the simulation reads. There is no Rust copy of them.

use crate::callbacks::CallbackKind;
use crate::clothing::{Alternative, Install, TexturePair};
use crate::items::ItemKind;
use crate::layer::Layer;
use crate::registry::{Binding, Entry, Kind};
use openosaka_rules::tables::{
    ActionKindDef, CallbackName, EndingTuning, ItemClass, PairDef, ShopTuning, TableDefs, WorldDef,
    tables as rule_tables,
};
use std::sync::LazyLock;

/// One accessory: its key, its scene node and its `changeAcce` bucket.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Accessory {
    pub(crate) key: &'static str,
    pub(crate) node: &'static str,
    pub(crate) bucket: usize,
}

/// The cues the simulation raises by itself, by the event that raises them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cues {
    pub(crate) shop_open: &'static str,
    pub(crate) shop_pay: &'static str,
    pub(crate) doorbell: &'static str,
}

/// The built-in tables.
#[derive(Debug)]
pub(crate) struct Tables {
    /// `(key, class, price)` in key-byte order.
    pub(crate) receivers: Vec<(&'static str, ItemKind, u32)>,
    /// The accessories in constructor order.
    pub(crate) accessories: Vec<Accessory>,
    /// `(key, scene node)` of the accessories, in the same order.
    pub(crate) nodes: Vec<(&'static str, &'static str)>,
    /// The registry in construction order, original layer.
    pub(crate) entries: Vec<Entry>,
    /// The registry entries of the OpenOsaka layer, appended after `entries` when it is played.
    pub(crate) hidden_entries: Vec<Entry>,
    /// The wrapper bindings, one per wrapper action.
    pub(crate) wrappers: Vec<Binding>,
    /// The wardrobe in the original's registry order; the flag marks clothing excluded in ordinary mode.
    pub(crate) wardrobe: Vec<(&'static str, bool)>,
    /// The body node variants.
    pub(crate) alternatives: Vec<Alternative>,
    /// The install inputs of every garment.
    pub(crate) installs: Vec<Install>,
    /// The actions that take Osaka out of the scene or bring her back.
    pub(crate) teleporting: Vec<&'static str>,
    /// `(property base, cue key)` of the sound nodes, in handle-slot order.
    pub(crate) sound_cues: Vec<(&'static str, &'static str)>,
    /// The scene elements the sound walker visits, in walker order.
    pub(crate) sound_elements: Vec<&'static str>,
    /// The cues the simulation raises by itself.
    pub(crate) cues: Cues,
    /// The lighting palettes, in blend order.
    pub(crate) palettes: Vec<[[f32; 4]; 4]>,
    /// The world clock at construction.
    pub(crate) world: WorldDef,
    pub(crate) shop: &'static ShopTuning,
    pub(crate) ending: &'static EndingTuning,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| Tables::of(rule_tables()));

/// The built-in tables.
pub(crate) fn tables() -> &'static Tables {
    &TABLES
}

fn pairs(pairs: &'static [PairDef]) -> &'static [TexturePair] {
    let pairs: Vec<TexturePair> =
        pairs.iter().map(|pair| TexturePair { material: &pair.material, texture: &pair.texture }).collect();
    Box::leak(pairs.into_boxed_slice())
}

impl Tables {
    #[expect(clippy::expect_used, reason = "`TableDefs::check` refused the tables without the cues")]
    fn of(defs: &'static TableDefs) -> Self {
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
        let accessories: Vec<Accessory> = defs
            .accessories
            .iter()
            .map(|accessory| Accessory { key: &accessory.name, node: &accessory.node, bucket: accessory.bucket })
            .collect();
        let nodes = accessories.iter().map(|accessory| (accessory.key, accessory.node)).collect();
        let mut entries = Vec::new();
        let mut hidden_entries = Vec::new();
        let mut wrappers = Vec::new();
        for action in &defs.actions {
            let name = action.name.as_str();
            let kind = match &action.kind {
                ActionKindDef::Clip { zero_root } => Kind::Clip { zero_root: *zero_root },
                ActionKindDef::Walk { rate } => Kind::Walk { rate: *rate },
                ActionKindDef::Wrapper { parent, child, at_set } => {
                    wrappers.push(Binding { action: name, parent, child, at_set: *at_set });
                    Kind::Wrapper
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
        Self {
            receivers,
            accessories,
            nodes,
            entries,
            hidden_entries,
            wrappers,
            wardrobe: defs.garments.iter().map(|garment| (garment.name.as_str(), garment.ordinary_excluded)).collect(),
            alternatives: defs
                .alternatives
                .iter()
                .map(|alternative| Alternative { node: &alternative.node, pairs: pairs(&alternative.pairs) })
                .collect(),
            installs: defs
                .garments
                .iter()
                .map(|garment| Install {
                    key: &garment.name,
                    node: garment.node.as_deref(),
                    selected_alternative: garment.alternative,
                    pairs: pairs(&garment.pairs),
                })
                .collect(),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes the original's registries have; a declaration lost from a file shows here before it shows in a save.
    #[test]
    fn the_built_in_tables_hold_what_the_original_registers() {
        let tables = tables();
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
