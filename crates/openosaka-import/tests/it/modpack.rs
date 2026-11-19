//! The mod manifest and the layer writer, on data built in code. `mod add`, `mod build` and `mod list` against the
//! imported base content are in `original/modpack.rs`.
use crate::support::modpack::mod_toml;
use openosaka_content::ContentStore;
use openosaka_import::modpack::ModManifest;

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
        check_refused(&format!("id {bad:?}"), &mod_toml(bad), &["ID", "invalid"]);
    }
    let with_behavior = format!("{}\n[behavior]\nscript = \"x.lua\"\n", mod_toml("x"));
    let cases: [(&str, &str, &[&str]); 7] = [
        ("api 2", "api = 2\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n", &["api = 2", "api = 1"]),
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
}
