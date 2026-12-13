//! Manifest parsing and dependency declarations.
use openosaka_content::mods::ModManifest;

fn mod_toml(id: &str) -> String {
    format!("api = 1\nid = \"{id}\"\nname = \"Mod {id}\"\nversion = \"1.0.0\"\n")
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
        ("api 5", "api = 5\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n", &["api = 5", "expected 1 through 4"]),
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
    for api in [2, 3] {
        assert!(
            ModManifest::parse(&format!("api = {api}\nid = \"x\"\nname = \"X\"\nversion = \"1\"\n")).is_ok(),
            "{api}"
        );
    }
}

#[test]
fn mod_profile_manifest_requirements_are_strict() {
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
