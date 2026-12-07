//! The plain tables of the built-in rules: the item receivers, the accessories, the registered actions and the wardrobe,
//! declared in Luau (`rules/items.luau`, `rules/registry.luau`, `rules/clothing.luau`) and read once per process.
//!
//! The tables carry no function, so no VM is kept: the data stage runs once, and the rows are leaked into `'static`
//! values the rest of the simulation reads like the constants they replace. There is no Rust copy of them.

use crate::callbacks::CallbackKind;
use crate::clothing::{Alternative, Install, TexturePair};
use crate::items::ItemKind;
use crate::layer::Layer;
use crate::registry::{Binding, Entry, Kind};
use crate::script::{
    ActionKindDef, AlternativeDef, CallbackName, Cues, Declared, EndingTuning, ItemClass, PairDef, Scope, ScriptError,
    ShopTuning, TableDefs, Vm, finish_data_stage, install_data_stage,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

/// The files of the built-in tables, in the order the data stage runs them.
const FILES: [(&str, &str); 6] = [
    ("items.luau", include_str!("../rules/items.luau")),
    ("registry.luau", include_str!("../rules/registry.luau")),
    ("clothing.luau", include_str!("../rules/clothing.luau")),
    ("sound.luau", include_str!("../rules/sound.luau")),
    ("shop.luau", include_str!("../rules/shop.luau")),
    ("ending.luau", include_str!("../rules/ending.luau")),
];

/// One accessory: its key, its scene node and its `changeAcce` bucket.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Accessory {
    pub(crate) key: &'static str,
    pub(crate) node: &'static str,
    pub(crate) bucket: usize,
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
    pub(crate) shop: ShopTuning,
    pub(crate) ending: EndingTuning,
}

static TABLES: LazyLock<Tables> = LazyLock::new(builtin_tables);

/// The built-in tables.
pub(crate) fn tables() -> &'static Tables {
    &TABLES
}

#[expect(clippy::expect_used, reason = "the embedded files are checked by every run that reads them")]
fn builtin_tables() -> Tables {
    load(&FILES).expect("the built-in tables load")
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn pairs(pairs: Vec<PairDef>) -> &'static [TexturePair] {
    let pairs: Vec<TexturePair> = pairs
        .into_iter()
        .map(|pair| TexturePair { material: leak(pair.material), texture: leak(pair.texture) })
        .collect();
    Box::leak(pairs.into_boxed_slice())
}

fn load(files: &[(&str, &str)]) -> Result<Tables, ScriptError> {
    let vm = Vm::new()?;
    let declared = Rc::new(RefCell::new(Declared::new(Scope::Tables)));
    install_data_stage(&vm, &declared)?;
    for (name, source) in files {
        vm.run_file(name, source)?;
    }
    finish_data_stage(&vm, &declared)?;
    let defs = declared.borrow_mut().take().tables;
    defs.check()?;
    let cues = Cues {
        shop_open: defs.cue("shop_open")?.to_owned(),
        shop_pay: defs.cue("shop_pay")?.to_owned(),
        doorbell: defs.cue("doorbell")?.to_owned(),
    };
    let TableDefs {
        items, accessories, actions, garments, alternatives, sound_cues, sound_elements, shop, ending, ..
    } = defs;
    let (Some(shop), Some(ending)) = (shop, ending) else {
        return Err(ScriptError::invalid("the shop or the ending is missing".to_owned()));
    };
    let sound_cues = sound_cues.into_iter().map(|(base, cue)| (leak(base), leak(cue))).collect();
    let sound_elements = sound_elements.into_iter().map(leak).collect();
    let teleporting =
        actions.iter().filter(|action| action.teleports).map(|action| leak(action.name.clone())).collect();
    let receivers = items
        .into_iter()
        .map(|item| {
            let class = match item.class {
                ItemClass::Accessory => ItemKind::Accessory,
                ItemClass::Clothing => ItemKind::Clothing,
                ItemClass::RoomItem => ItemKind::RoomItem,
                ItemClass::Ending => ItemKind::Ending,
            };
            (leak(item.name), class, item.price)
        })
        .collect();
    let accessories = accessories
        .into_iter()
        .map(|accessory| Accessory { key: leak(accessory.name), node: leak(accessory.node), bucket: accessory.bucket })
        .collect::<Vec<Accessory>>();
    let nodes = accessories.iter().map(|accessory| (accessory.key, accessory.node)).collect();
    let mut entries = Vec::new();
    let mut hidden_entries = Vec::new();
    let mut wrappers = Vec::new();
    for action in actions {
        let name = leak(action.name);
        let kind = match action.kind {
            ActionKindDef::Clip { zero_root } => Kind::Clip { zero_root },
            ActionKindDef::Walk { rate } => Kind::Walk { rate },
            ActionKindDef::Wrapper { parent, child, at_set } => {
                wrappers.push(Binding { action: name, parent: leak(parent), child: leak(child), at_set });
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
        let entry = Entry { action: name, group: leak(action.group), kind };
        match action.layer {
            Layer::Original => entries.push(entry),
            Layer::OpenOsaka => hidden_entries.push(entry),
        }
    }
    let wardrobe = garments.iter().map(|garment| (leak(garment.name.clone()), garment.ordinary_excluded)).collect();
    let installs = garments
        .into_iter()
        .map(|garment| Install {
            key: leak(garment.name),
            node: garment.node.map(leak),
            selected_alternative: garment.alternative,
            pairs: pairs(garment.pairs),
        })
        .collect();
    let alternatives = alternatives
        .into_iter()
        .map(|AlternativeDef { node, pairs: list }| Alternative { node: leak(node), pairs: pairs(list) })
        .collect();
    Ok(Tables {
        receivers,
        accessories,
        nodes,
        entries,
        hidden_entries,
        wrappers,
        wardrobe,
        alternatives,
        installs,
        teleporting,
        sound_cues,
        sound_elements,
        cues,
        shop,
        ending,
    })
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
        // The receivers are in key-byte order, as the item map is.
        assert!(tables.receivers.windows(2).all(|pair| pair[0].0.as_bytes() < pair[1].0.as_bytes()));
    }

    #[test]
    fn a_prototype_the_data_stage_cannot_read_is_an_error_that_names_it() {
        for (source, named) in [
            ("data:extend { { type = \"item\", name = \"x\", class = \"toy\", price = 1 } }", "toy"),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"clip\", group = \"g\" } }", "zero_root"),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"wait\", group = \"g\" } }", "group"),
            ("data:extend { { type = \"toy\", name = \"x\" } }", "toy"),
            (
                "data:extend { { type = \"gate\", name = \"x\", chance = 0.5, layer = \"original\", source = \"x\" } }",
                "belongs to the rules",
            ),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = 1, prise = 2 } }", "`prise`"),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = -1 } }", "whole number"),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = 1.5 } }", "whole number"),
            ("data:extend { { type = \"item\", name = \"x\", class = \"room\", price = \"1\" } }", "not a number"),
            (
                "data:extend { { type = \"item\", name = \"b\", class = \"room\", price = 1 }, { type = \"item\", name = \"a\", class = \"room\", price = 1 } }",
                "key-byte order",
            ),
            ("data:extend { { type = \"accessory\", name = \"x\", node = \"n\", bucket = 5 } }", "bucket"),
            (
                "data:extend { { type = \"accessory\", name = \"x\", node = \"n\", bucket = 1 } }",
                "not an item of the class accessory",
            ),
            (
                "data:extend { { type = \"item\", name = \"x\", class = \"accessory\", price = 1 } }",
                "no accessory prototype",
            ),
            (
                "data:extend { { type = \"garment\", name = \"x\", ordinary_excluded = false, alternative = 0 } }",
                "body variant",
            ),
            (
                "data:extend { { type = \"garment\", name = \"x\", ordinary_excluded = 0, alternative = 0 } }",
                "not a boolean",
            ),
            ("data:extend { { type = \"alternative\", name = \"n\", pairs = { { \"m\" } } } }", "two strings"),
            (
                "data:extend { { type = \"action\", name = \"x\", kind = \"wrapper\", group = \"g\", child = \"c\", at_set = true } }",
                "parent",
            ),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"wait\", rate = 1 } }", "`rate`"),
            ("data:extend { { type = \"action\", name = \"x\", kind = \"wait\", layr = \"openosaka\" } }", "`layr`"),
            (
                "data:extend { { type = \"item\", name = \"x\", class = \"room\", price = 1 }, { type = \"item\", name = \"x\", class = \"room\", price = 1 } }",
                "twice",
            ),
        ] {
            // The sound, shop and ending files stand in for the tables a complete set always has.
            let files = [FILES[3], FILES[4], FILES[5], ("bad.luau", source)];
            let error = load(&files).expect_err("the file is refused").to_string();
            assert!(error.contains(named), "{error}");
        }
    }

    #[test]
    fn tables_the_simulation_reads_cannot_be_left_out() {
        let sound = FILES[3];
        let shop = FILES[4];
        let ending = FILES[5];
        for (files, named) in [
            (vec![shop, ending], "sound cues"),
            (vec![sound, ending], "the shop is missing"),
            (vec![sound, shop], "the ending is missing"),
        ] {
            let error = load(&files).expect_err("the set is incomplete").to_string();
            assert!(error.contains(named), "{error}");
        }
        let without_pay = sound.1.replace("shop_pay", "shop_paid");
        let error = load(&[("sound.luau", &without_pay), shop, ending]).expect_err("a cue is missing").to_string();
        assert!(error.contains("shop_pay"), "{error}");
        let backwards = ending.1.replace("fade_in_mask_end_ms = 4000", "fade_in_mask_end_ms = 1000");
        let error =
            load(&[sound, shop, ("ending.luau", &backwards)]).expect_err("a fade ends before it starts").to_string();
        assert!(error.contains("must end after it starts"), "{error}");
        let typo = shop.1.replace("spin_step", "spin_stp");
        let error = load(&[sound, ("shop.luau", &typo), ending]).expect_err("a field is misspelled").to_string();
        assert!(error.contains("spin_stp"), "{error}");
    }
}
