use crate::common::base_content;
use openosaka_content::{ContentError, ContentStore, TextureLevels};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let id = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("test-openosaka-content-{}-{name}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("base")).expect("create scratch base");
    dir
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn opens_imported_base_and_lists_all_categories() {
    let store = ContentStore::open(base_content()).expect("open imported base content");

    let models = store.list_prefix("models/");
    let anims = store.list_prefix("anims/");
    let textures = store.list_prefix("textures/");
    let sounds = store.list_prefix("sounds/");
    let ui = store.list_prefix("ui/");

    assert_eq!((models.len(), anims.len(), textures.len(), sounds.len(), ui.len()), (43, 185, 252, 25, 7));

    for list in [&models, &anims, &textures, &sounds, &ui] {
        let mut sorted = list.clone();
        sorted.sort_unstable();
        assert_eq!(*list, sorted, "list_prefix must be deterministic and sorted");
    }

    for cursor in ["ui/cursor_move", "ui/cursor_rotate", "ui/cursor_pay"] {
        assert_eq!(store.cursor_hotspot(cursor), Some([15, 15]), "cursor {cursor}");
    }
    assert_eq!(store.cursor_hotspot("ui/splash"), None);

    let glb = store.read_bytes("models/OSAKA", "glb").expect("read OSAKA glb");
    assert!(glb.starts_with(b"glTF"), "expected GLB magic");

    let bad_ext = store.read_bytes("models/OSAKA", "ktx2").expect_err("wrong extension must fail");
    assert!(matches!(bad_ext, ContentError::Contract(_)), "{bad_ext}");

    let missing = store.read_bytes("models/DOES_NOT_EXIST", "glb").expect_err("missing logical resource");
    assert!(matches!(missing, ContentError::Missing(_)), "{missing}");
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
    let _ = std::fs::remove_dir_all(&bad_ver);

    for (tag, logical, file) in [
        ("parent-file", "models/OSAKA", "../x.glb"),
        ("nested-parent-file", "models/OSAKA", "models/../../x.glb"),
        ("abs-file", "models/OSAKA", "/etc/passwd.glb"),
        ("backslash-file", "models/OSAKA", r"models\\OSAKA.glb"),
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A `TextureImage` knows its size and alpha without decoding; its level-0 decode is the chain's level 0 and keeps
/// nothing else, for every imported texture.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn texture_images_report_alpha_up_front_and_decode_level_zero_exactly() {
    let store = ContentStore::open(base_content()).expect("open imported base content");
    let (mut chains, mut with_alpha) = (0, 0);
    for name in store.list_prefix("textures/") {
        let (full, image) = (store.load_texture(name).expect(name), store.load_texture_image(name).expect(name));
        let one = image.decode(TextureLevels::Base).expect(name);
        assert_eq!((image.width, image.height), (full.width, full.height), "{name}");
        assert_eq!(one.mips.len(), 1, "{name}: Base keeps level 0 only");
        assert_eq!(one.base_rgba(), full.base_rgba(), "{name}: level 0 is the same image");
        assert_eq!(image.decode(TextureLevels::Chain).expect(name), full, "{name}: the chain decodes alike");
        let scanned = full.base_rgba().as_chunks::<4>().0.iter().any(|texel| texel[3] != u8::MAX);
        assert_eq!(image.alpha, scanned, "{name}: alpha without a full decode");
        chains += usize::from(full.mips.len() > 1);
        with_alpha += usize::from(scanned);
    }
    assert!(chains > 0 && with_alpha > 0, "the content has mip chains and alpha textures");
}
