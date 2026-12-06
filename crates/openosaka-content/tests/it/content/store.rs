//! The imported base content as a store: its categories, cursors, errors and textures.

use crate::support::base_content;
use openosaka_content::{ContentError, ContentStore, TextureLevels};

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn opens_imported_base_and_lists_all_categories() {
    let store = ContentStore::open(base_content()).expect("open imported base content");

    let lists = ["models/", "anims/", "textures/", "sounds/", "ui/"].map(|prefix| (prefix, store.list_prefix(prefix)));
    for (prefix, list) in &lists {
        assert!(!list.is_empty(), "the imported content has {prefix} resources");
        let mut sorted = list.clone();
        sorted.sort_unstable();
        assert_eq!(*list, sorted, "{prefix}: list_prefix must be deterministic and sorted");
    }

    for cursor in ["ui/cursor_move", "ui/cursor_rotate", "ui/cursor_pay"] {
        assert_eq!(store.cursor_hotspot(cursor), Some((15, 15)), "cursor {cursor}");
    }
    assert_eq!(store.cursor_hotspot("ui/splash"), None);

    let glb = store.read_bytes("models/OSAKA", "glb").expect("read OSAKA glb");
    assert!(glb.starts_with(b"glTF"), "expected GLB magic");

    let bad_ext = store.read_bytes("models/OSAKA", "ktx2").expect_err("wrong extension must fail");
    assert!(matches!(bad_ext, ContentError::Contract(_)), "{bad_ext}");

    let missing = store.read_bytes("models/DOES_NOT_EXIST", "glb").expect_err("missing logical resource");
    assert!(matches!(missing, ContentError::Missing(_)), "{missing}");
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
        assert_eq!(image.held_len(), 0, "{name}: the store leaves the container on disk");
        assert!(image.encoded_len() > 0, "{name}");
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

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn rejects_osaka_model_missing_required_contract_node() {
    let store = ContentStore::open(base_content()).unwrap();
    let osaka = store.load_model("OSAKA").unwrap();
    openosaka_content::contract::validate_osaka_model(&osaka).unwrap();
    for required in ["osakaRoot", "DynamicsBone", "hairBackRBe"] {
        let mut broken = osaka.clone();
        for node in broken.nodes.iter_mut().filter(|node| node.name == required) {
            node.name = format!("{required}Renamed");
        }
        let error = openosaka_content::contract::validate_osaka_model(&broken).unwrap_err().to_string();
        assert!(error.contains(required), "{required}: {error}");
        assert!(error.contains("OSAKA"), "{required}: {error}");
    }
}
