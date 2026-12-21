//! Mods with rule files: the build checks them, the store reads them, and the session's rules are the
//! built-in ones with the mods' calls applied, without original game content.
use crate::support::modpack::error;
use openosaka_content::ContentStore;
use openosaka_import::modpack::{self, ModState};
use openosaka_rules::Ruleset;
use openosaka_rules::stage::Operation;
use std::fs;
use std::path::{Path, PathBuf};

/// An empty base layer and the `mods` directory beside it.
fn tree(name: &str) -> (openosaka_testkit::Scratch, PathBuf) {
    let root = openosaka_testkit::Scratch::new(name);
    openosaka_import::ContentWriter::new(&root.join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
    let mods = root.join("mods");
    fs::create_dir_all(&mods).unwrap();
    (root, mods)
}

/// A mod source folder under `from` with its manifest and rule files `(file name, text)`.
fn rules_mod(from: &Path, id: &str, api: u32, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = from.join(id);
    fs::create_dir_all(dir.join("rules")).unwrap();
    fs::write(dir.join("mod.toml"), format!("api = {api}\nid = \"{id}\"\nname = \"Mod {id}\"\nversion = \"1.0.0\"\n"))
        .unwrap();
    for (name, bytes) in files {
        fs::write(dir.join("rules").join(name), bytes).unwrap();
    }
    dir
}

const GATE: &str =
    r#"data:extend { { type = "gate", name = "tuner:gate", chance = 0.4, layer = "original", source = "A draw." } }"#;
/// A rule two mods can both declare, so that the second to load breaks: an item's name is not the mod's own.
const ITEM: &str = r#"data:extend { { type = "item", name = "sharedCoupon", class = "room", price = 1 } }"#;

fn gate(ruleset: &Ruleset, name: &str) -> Option<f64> {
    ruleset.rules().unwrap().gate(name)
}

#[test]
fn a_built_mod_changes_the_rules_of_the_session() {
    let (root, mods) = tree("rules-mod-session");
    let source = rules_mod(
        &root.join("sources"),
        "tuner",
        5,
        &[
            ("20-tune.luau", br#"data:modify { type = "gate", name = "tuner:gate", chance = 0.9 }"#),
            ("10-add.luau", GATE.as_bytes()),
        ],
    );
    let added = modpack::add(&root, &mods, &source).unwrap();
    assert_eq!(added.build.resources, ["rules/tuner/10-add", "rules/tuner/20-tune"]);

    let opened = ContentStore::open_with_mods(&root, &mods).unwrap();
    assert!(opened.warnings().is_empty(), "{:?}", opened.warnings());
    let resolution = openosaka_rules::resolve(&opened).unwrap();
    assert!(resolution.skipped().is_empty());
    assert_eq!(gate(resolution.ruleset(), "tuner:gate"), Some(f64::from(0.9f32)));
    assert_eq!(gate(Ruleset::builtin(), "tuner:gate"), None);

    let listed = modpack::list(&root, &mods).unwrap();
    assert_eq!(listed.mods[0].state, ModState::Ok);
    let changes: Vec<_> =
        listed.mods[0].rule_changes.iter().map(|t| (t.operation, t.kind.as_str(), t.name.as_str())).collect();
    assert_eq!(changes, [(Operation::Add, "gate", "tuner:gate"), (Operation::Modify, "gate", "tuner:gate")]);
    let files: Vec<_> = listed.mods[0].rule_changes.iter().map(|t| t.file.as_str()).collect();
    assert_eq!(files, ["tuner/10-add.luau", "tuner/20-tune.luau"]);
    assert!(listed.conflicts.is_empty(), "a mod that changes its own prototype is no conflict");
}

#[test]
fn two_mods_that_change_the_same_prototype_are_listed_as_a_conflict() {
    let (root, mods) = tree("rules-mod-conflict");
    let change = |chance: &str| format!(r#"data:modify {{ type = "gate", name = "dance_monkey", chance = {chance} }}"#);
    for (id, chance) in [("calm", "0.1"), ("wild", "0.9")] {
        let source = rules_mod(&root.join("sources"), id, 5, &[("gate.luau", change(chance).as_bytes())]);
        modpack::add(&root, &mods, &source).unwrap();
    }
    let opened = ContentStore::open_with_mods(&root, &mods).unwrap();
    let resolution = openosaka_rules::resolve(&opened).unwrap();
    assert_eq!(gate(resolution.ruleset(), "dance_monkey"), Some(f64::from(0.9f32)), "the last mod wins");

    let listed = modpack::list(&root, &mods).unwrap();
    assert_eq!(listed.conflicts.len(), 1, "{:?}", listed.conflicts);
    assert_eq!(listed.conflicts[0].resource, "rules: gate `dance_monkey`");
    assert_eq!(listed.conflicts[0].mods, ["calm", "wild"]);
}

#[test]
fn the_build_refuses_rules_that_cannot_run_and_names_the_file() {
    let (root, mods) = tree("rules-mod-refused");
    for (case, api, name, bytes, wanted) in [
        ("an API 2 mod", 2, "a.luau", GATE.as_bytes(), "expected 5"),
        ("a name with capitals", 5, "Shout.luau", GATE.as_bytes(), "expected rules/<name>.luau"),
        ("not UTF-8", 5, "a.luau", &[0xff, 0xfe][..], "not UTF-8"),
        ("a syntax error", 5, "a.luau", b"data:extend {".as_slice(), "a.luau"),
        (
            "a type not open to mods",
            5,
            "a.luau",
            br#"data:modify { type = "model_role", name = "tv", model = "T" }"#.as_slice(),
            "is not open to mods",
        ),
        (
            "a prototype that is not there",
            5,
            "a.luau",
            br#"data:modify { type = "gate", name = "nobody", chance = 1 }"#.as_slice(),
            "no gate `nobody` is declared",
        ),
    ] {
        fs::remove_dir_all(root.join("sources/bad")).ok();
        let source = rules_mod(&root.join("sources"), "bad", api, &[(name, bytes)]);
        let message = error(modpack::add(&root, &mods, &source));
        assert!(message.contains(wanted), "{case}: {message}");
    }
    assert!(!mods.join(".built/bad").exists(), "a refused mod leaves no layer");
}

#[test]
fn a_mod_whose_rules_stop_loading_is_left_out_and_the_others_keep_playing() {
    let (root, mods) = tree("rules-mod-skip");
    // Both mods declare the same item. Each builds on its own: the second is built while the first is not in the order,
    // which a later reordering can undo.
    let second = rules_mod(&root.join("sources"), "second", 5, &[("item.luau", ITEM.as_bytes())]);
    modpack::add(&root, &mods, &second).unwrap();
    modpack::set_enabled(&mods, "second", false).unwrap();
    let first = rules_mod(&root.join("sources"), "first", 5, &[("item.luau", ITEM.as_bytes())]);
    modpack::add(&root, &mods, &first).unwrap();
    modpack::set_enabled(&mods, "second", true).unwrap();

    let opened = ContentStore::open_with_mods(&root, &mods).unwrap();
    assert_eq!(opened.mods().len(), 2, "the store applies both layers: each one is valid on its own");
    let resolution = openosaka_rules::resolve(&opened).unwrap();
    assert_eq!(resolution.skipped(), ["second"]);
    let content = resolution.content(&opened);
    assert_eq!(content.mods().iter().map(|info| info.id.as_str()).collect::<Vec<_>>(), ["first"]);
    let warning = content.warnings().iter().find(|warning| warning.starts_with("mod `second` ignored")).unwrap();
    assert!(warning.contains("its rules do not load") && warning.contains("declared twice"), "{warning}");
    assert!(resolution.ruleset().tables().items.iter().any(|item| item.name == "sharedCoupon"));
    let asset = rules_mod(&root.join("sources"), "asset", 5, &[]);
    fs::create_dir_all(asset.join("sounds")).unwrap();
    fs::write(asset.join("sounds/HELI2.wav"), crate::support::mod_inputs::wav(1, 48_000, &[0; 480])).unwrap();
    modpack::add(&root, &mods, &asset).expect("an unrelated asset pack builds despite the broken earlier chain");
    assert_ne!(opened.rules_fingerprint(), content.rules_fingerprint());
}
