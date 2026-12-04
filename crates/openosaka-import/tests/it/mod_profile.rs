//! Dependency admission and portable loadout contracts.
use crate::support::mod_inputs::Img;
use crate::support::modpack::{mod_toml, stored, write_mod};
use openosaka_content::{ContentStore, Origin};
use openosaka_import::{ContentWriter, modpack};

#[test]
fn mod_profile_dependencies_and_atomic_application() {
    let scratch = openosaka_testkit::Scratch::new("mod-profile");
    let content = scratch.join("content");
    let mods = scratch.join("mods");
    ContentWriter::new(&content.join("base")).expect("writer").finish(Vec::new(), Vec::new()).expect("base");
    let foundation = scratch.join("foundation-source");
    let dependent = scratch.join("dependent-source");
    let base_manifest = b"api = 1\nid = 'foundation'\nname = 'Foundation'\nversion = '1'\n";
    let dependent_manifest = b"api = 2\nid = 'dependent'\nname = 'Dependent'\nversion = '2'\n[[requires]]\nid = 'foundation'\nversion = '1'\n";
    write_mod(&foundation, "foundation", &[("mod.toml", base_manifest)]);
    write_mod(&dependent, "dependent", &[("mod.toml", dependent_manifest)]);
    assert!(modpack::add(&content, &mods, &dependent).is_err());
    modpack::add(&content, &mods, &foundation).expect("foundation");
    modpack::add(&content, &mods, &dependent).expect("dependent");
    let profile = scratch.join("profile.toml");
    modpack::export_profile(&content, &mods, &profile).expect("export");
    modpack::set_enabled(&mods, "foundation", false).expect("disable");
    let store = ContentStore::open_with_mods(&content, &mods).expect("store");
    assert!(store.mods().is_empty());
    assert!(!store.warnings().is_empty());
    assert!(modpack::apply_profile(&content, &mods, &profile).expect("apply"));
    assert_eq!(ContentStore::open_with_mods(&content, &mods).expect("store").mods().len(), 2);
    modpack::move_mod(&mods, "dependent", modpack::RelativeOrder::Before("foundation")).expect("move");
    let store = ContentStore::open_with_mods(&content, &mods).expect("store");
    assert_eq!(store.mods().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["foundation"]);
    assert!(store.warnings().iter().any(|warning| warning.contains("dependent") && warning.contains("foundation")));
    modpack::apply_profile(&content, &mods, &profile).expect("restore order");
    std::fs::write(mods.join("foundation/README.txt"), b"stale").expect("change prerequisite");
    let store = ContentStore::open_with_mods(&content, &mods).expect("store");
    assert!(store.mods().is_empty());
    assert!(store.warnings().iter().any(|warning| warning.contains("dependent") && warning.contains("foundation")));
    std::fs::remove_file(mods.join("foundation/README.txt")).expect("restore prerequisite");
    let before = std::fs::read(mods.join("order.txt")).expect("order");
    std::fs::write(mods.join("foundation/mod.toml"), b"changed").expect("change source");
    assert!(modpack::apply_profile(&content, &mods, &profile).is_err());
    assert_eq!(std::fs::read(mods.join("order.txt")).expect("order"), before);
}

#[test]
fn mod_profile_manifest_requirements_are_strict() {
    use openosaka_content::mods::ModManifest;
    let header = "api = 2\nid = 'a'\nname = 'A'\nversion = '1'\n";
    for suffix in [
        "[[requires]]\nid = 'a'\n",
        "[[requires]]\nid = 'b'\nversion = ''\n",
        "[[requires]]\nid = 'b'\n[[requires]]\nid = 'b'\n",
        "[[requires]]\nid = 'b'\nunknown = 1\n",
    ] {
        assert!(ModManifest::parse(&format!("{header}{suffix}")).is_err(), "{suffix}");
    }
    let exact =
        ModManifest::parse(&format!("{header}[[requires]]\nid = 'b'\nversion = 'build=1'\n")).expect("exact label");
    assert_eq!(exact.requires[0].version.as_deref(), Some("build=1"));
    assert!(ModManifest::parse("api = 1\nid = 'a'\nname = 'A'\nversion = '1'\n[[requires]]\nid = 'b'\n").is_err());
}

#[test]
fn mod_profile_starter_sound_is_a_buildable_pack() {
    let scratch = openosaka_testkit::Scratch::new("sound-starter");
    let content = scratch.join("content");
    ContentWriter::new(&content.join("base")).expect("writer").finish(Vec::new(), Vec::new()).expect("base");
    let source = scratch.join("source");
    modpack::init_sound_event("sound", &source).expect("starter");
    modpack::add(&content, &scratch.join("mods"), &source).expect("build starter");
    let store = ContentStore::open_with_mods(&content, &scratch.join("mods")).expect("store");
    assert_eq!(store.sound_events().len(), 1);
}

#[test]
fn mod_profile_moves_between_folder_and_zip_without_changing_priority() {
    let root = openosaka_testkit::Scratch::new("profile-portable");
    let content = root.join("content");
    ContentWriter::new(&content.join("base")).expect("writer").finish(Vec::new(), Vec::new()).expect("base");
    let first_mods = root.join("first-mods");
    let second_mods = root.join("second-mods");
    let first = root.join("first-source");
    let second = root.join("second-source");
    let omitted = root.join("omitted-source");
    let first_manifest = mod_toml("a");
    let second_manifest = "api = 2\nid = 'b'\nname = 'B'\nversion = '1'\n[[requires]]\nid = 'a'\nversion = '1.0.0'\n";
    let red = Img::from_fn(4, 4, png::ColorType::Rgba, |_, _| [255, 0, 0, 255]).png();
    let blue = Img::from_fn(4, 4, png::ColorType::Rgba, |_, _| [0, 0, 255, 255]).png();
    let green = Img::from_fn(4, 4, png::ColorType::Rgba, |_, _| [0, 255, 0, 255]).png();
    write_mod(&first, "a", &[("mod.toml", first_manifest.as_bytes()), ("textures/shared.png", &red)]);
    write_mod(
        &second,
        "b",
        &[
            ("mod.toml", second_manifest.as_bytes()),
            ("textures/shared.png", &blue),
            ("README.txt", b"same in either format"),
        ],
    );
    write_mod(&omitted, "c", &[("textures/shared.png", &green)]);
    modpack::add(&content, &first_mods, &first).expect("first folder");
    modpack::add(&content, &first_mods, &second).expect("second folder");
    let exported = root.join("export.toml");
    modpack::export_profile(&content, &first_mods, &exported).expect("export");
    let original = ContentStore::open_with_mods(&content, &first_mods).expect("first store");
    assert_eq!(original.origin("textures/shared"), Some(Origin::Mod("b")));
    let expected = original.read_bytes("textures/shared", "ktx2").expect("first texture");

    let zip = root.join("second.zip");
    stored(
        &zip,
        &[
            ("mod.toml", second_manifest.as_bytes()),
            ("textures/shared.png", &blue),
            ("README.txt", b"same in either format"),
        ],
    );
    modpack::add(&content, &second_mods, &first).expect("first source");
    modpack::add(&content, &second_mods, &zip).expect("zip source");
    modpack::add(&content, &second_mods, &omitted).expect("extra source");
    let order = second_mods.join("order.txt");
    std::fs::write(&order, "\u{feff}# keep this\r\nb\r\ninvalid id\r\na\r\nc\r\n").expect("order");
    let before = std::fs::read(&order).expect("original order");
    let profile_text = std::fs::read_to_string(&exported).expect("profile");
    let valid: toml::Value = toml::from_str(&profile_text).expect("profile TOML");
    for case in ["digest", "version", "ordering"] {
        let mut bad = valid.clone();
        let entries = bad.get_mut("mods").expect("mods").as_array_mut().expect("array");
        match case {
            "digest" => {
                entries[0]["source_blake3"] = toml::Value::String("0".repeat(64));
            }
            "version" => {
                entries[0]["version"] = toml::Value::String("different".into());
            }
            "ordering" => entries.swap(0, 1),
            _ => unreachable!(),
        }
        let path = root.join(format!("{case}.toml"));
        std::fs::write(&path, toml::to_string(&bad).expect("serialize")).expect("bad profile");
        assert!(modpack::apply_profile(&content, &second_mods, &path).is_err(), "{case}");
        assert_eq!(std::fs::read(&order).expect("order"), before, "{case}");
    }
    assert!(modpack::apply_profile(&content, &second_mods, &exported).expect("apply portable profile"));
    let applied = ContentStore::open_with_mods(&content, &second_mods).expect("second store");
    assert_eq!(applied.mods().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(applied.origin("textures/shared"), Some(Origin::Mod("b")));
    assert_eq!(applied.read_bytes("textures/shared", "ktx2").expect("second texture"), expected);
    let listing = modpack::list(&content, &second_mods).expect("list");
    assert_eq!(listing.mods.iter().find(|m| m.id == "c").expect("omitted").state, modpack::ModState::Disabled);
    let saved_order = std::fs::read_to_string(&order).expect("applied order");
    assert!(saved_order.starts_with("\u{feff}# keep this\r\n"));
    assert!(saved_order.contains("invalid id\r\n"));

    let empty = root.join("empty.toml");
    std::fs::write(&empty, "format = 1\nmods = []\n").expect("empty profile");
    assert!(modpack::apply_profile(&content, &second_mods, &empty).expect("apply empty"));
    assert!(ContentStore::open_with_mods(&content, &second_mods).expect("empty store").mods().is_empty());
    assert!(std::fs::read_to_string(&order).expect("empty order").contains("invalid id\r\n"));
}
