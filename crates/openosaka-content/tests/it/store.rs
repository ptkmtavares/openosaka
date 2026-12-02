use openosaka_content::{ContentError, ContentStore};
use openosaka_testkit::Scratch;

/// A scratch directory whose `base` layer directory exists.
fn scratch(name: &str) -> Scratch {
    let dir = Scratch::new(name);
    std::fs::create_dir_all(dir.join("base")).expect("create scratch base");
    dir
}

#[test]
fn rejects_unknown_format_version_and_path_traversal() {
    let bad_ver = scratch("bad-version");
    std::fs::write(
        bad_ver.join("base/content.toml"),
        r#"
format = 2
importer = "0.1.0"
source = []
resources = []
cursors = []
"#,
    )
    .expect("write content.toml");
    let err = ContentStore::open(&bad_ver).err().expect("format = 2 must fail");
    assert!(matches!(err, ContentError::Contract(_)), "{err}");
    drop(bad_ver);

    for (tag, logical, file) in [
        ("parent-file", "models/OSAKA", "../x.glb"),
        ("nested-parent-file", "models/OSAKA", "models/../../x.glb"),
        ("abs-file", "models/OSAKA", "/etc/passwd.glb"),
        ("backslash-file", "models/OSAKA", r"models\\OSAKA.glb"),
        ("stream-file", "models/OSAKA", "models/OSAKA.glb:stream"),
        ("device-file", "models/CON", "models/CON.glb"),
        ("parent-logical", "../OSAKA", "models/OSAKA.glb"),
        ("mismatch-file", "models/OSAKA", "models/OTHER.glb"),
    ] {
        let dir = scratch(tag);
        let toml = format!(
            r#"
format = 1
importer = "0.1.0"
source = []
cursors = []

[[resources]]
logical = "{logical}"
file = "{file}"
blake3 = "0000000000000000000000000000000000000000000000000000000000000000"
"#
        );
        std::fs::write(dir.join("base/content.toml"), toml).expect("write content.toml");
        let err = ContentStore::open(&dir).err().unwrap_or_else(|| panic!("{tag} must fail"));
        assert!(matches!(err, ContentError::Contract(_)), "{tag}: {err}");
    }
}
