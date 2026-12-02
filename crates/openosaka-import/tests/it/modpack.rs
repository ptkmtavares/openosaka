//! The mod manifest and the layer writer, on data built in code. `mod add`, `mod build` and `mod list` against the
//! imported base content are in `original/modpack.rs`.
use crate::support::modpack::mod_toml;
use openosaka_content::ContentStore;
use openosaka_content::mods::ModManifest;

#[test]
fn the_content_writer_accepts_patch_logical_names() {
    // `models/<M>.meshes` and `models/<M>.materials` have a dot in the logical name; the layer format and the
    // store carry them without any special case.
    let dir = openosaka_testkit::Scratch::new("modpack-writer");
    let mut writer = openosaka_import::ContentWriter::new(&dir.join("base")).expect("writer");
    writer.put("models/OSAKA.meshes", "glb", b"glb bytes").expect("dotted logical name");
    writer.put("models/OSAKA.materials", "toml", b"toml bytes").expect("dotted logical name");
    writer.finish(Vec::new(), Vec::new()).expect("finish");
    let store = ContentStore::open_with_mods(&dir, &dir.join("none")).expect("open");
    assert_eq!(store.read_bytes("models/OSAKA.meshes", "glb").expect("read"), b"glb bytes");
    assert_eq!(store.read_bytes("models/osaka.materials", "toml").expect("read"), b"toml bytes");
    assert_eq!(store.list_prefix("models/OSAKA."), ["models/OSAKA.materials", "models/OSAKA.meshes"]);
}

/// A `mod.toml` the manifest reader refuses, and what its message must name.
fn check_refused(case: &str, text: &str, names: &[&str]) {
    let message = ModManifest::parse(text).expect_err(case).to_string();
    for name in names {
        assert!(message.contains(name), "{case}: {name:?} is not named in {message}");
    }
}

#[test]
fn a_manifest_with_a_bad_id_api_or_behavior_section_is_refused() {
    for bad in ["Bad", "-x", "_x", "", "a b", "a/b", "../x", &"a".repeat(65), "a\u{e7}ucar"] {
        check_refused(&format!("id {bad:?}"), &mod_toml(bad), &["invalid id"]);
    }
    let with_behavior = format!("{}\n[behavior]\nscript = \"x.lua\"\n", mod_toml("x"));
    let cases: [(&str, &str, &[&str]); 7] = [
        ("api 3", "api = 3\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n", &["api = 3", "expected 1 or 2"]),
        ("no api", "id = \"x\"\nname = \"X\"\nversion = \"1\"\n", &["api"]),
        ("string api", "api = \"1\"\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n", &["api"]),
        ("behavior", &with_behavior, &["[behavior]"]),
        ("unknown key", "api = 1\nid = \"x\"\nname = \"X\"\nversion = \"1\"\nextra = 1\n", &[]),
        ("empty name", "api = 1\nid = \"x\"\nname = \"\"\nversion = \"1\"\n", &[]),
        ("not toml", "not toml [", &[]),
    ];
    for (case, text, names) in cases {
        check_refused(case, text, names);
    }
}

#[test]
fn a_manifest_accepts_the_ids_the_store_can_name() {
    for good in ["a", "0", "blue-dress", "x_1", &"a".repeat(64)] {
        assert_eq!(ModManifest::parse(&mod_toml(good)).expect("good id").id, good);
    }
    assert!(ModManifest::parse("api = 2\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n").is_ok());
}

#[test]
fn mod_sound_event_build_checks_selectors_and_sound_duration() {
    use crate::support::mod_inputs::wav;
    use crate::support::modpack::write_mod;
    let cases = [
        ("valid", "event = 'action-start'\naction = 'stand'\nsound = 'tap'\n", 480, true),
        ("unknown action", "event = 'action-start'\naction = 'Stand'\nsound = 'tap'\n", 480, false),
        ("wrong class", "event = 'item-shown'\nitem = 'greenCap'\nsound = 'tap'\n", 480, false),
        ("extra selector", "event = 'shop-offer'\nitem = 'greenCap'\naction = 'stand'\nsound = 'tap'\n", 480, false),
        ("zero marker", "event = 'action-frame'\naction = 'stand'\nframe = 0\nsound = 'tap'\n", 480, false),
        ("too long", "event = 'action-start'\naction = 'stand'\nsound = 'tap'\n", 481_000, false),
    ];
    for (name, declaration, frames, valid) in cases {
        let scratch = openosaka_testkit::Scratch::new("sound-event-build");
        let content = scratch.join("content");
        openosaka_import::ContentWriter::new(&content.join("base"))
            .expect("writer")
            .finish(Vec::new(), Vec::new())
            .expect("base");
        let source = scratch.join("source");
        let manifest = b"api = 2\nid = 'test'\nname = 'Test'\nversion = '1'\n";
        let sound = wav(1, 48_000, &vec![0; frames]);
        write_mod(
            &source,
            "test",
            &[
                ("mod.toml", manifest),
                ("sound-events/start.toml", declaration.as_bytes()),
                ("sounds/openosaka-mod/test/tap.wav", &sound),
            ],
        );
        let result = openosaka_import::modpack::add(&content, &scratch.join("mods"), &source);
        assert_eq!(result.is_ok(), valid, "{name}: {result:?}");
        if valid {
            let store = ContentStore::open_with_mods(&content, &scratch.join("mods")).expect("store");
            assert_eq!(store.sound_events().len(), 1);
        }
    }
}
