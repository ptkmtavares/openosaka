//! The original game's save against the native save format.
use openosaka_content::native_save::parse_native_save;
use openosaka_content::save::ItemKey;
use openosaka_import::legacy_save::{to_native_image, to_native_image_with_dropped};
use openosaka_import::original::save::parse_save;
use openosaka_testkit::original;

/// The original game's `tsu_han.dat` (read only).
fn fixture() -> Vec<u8> {
    std::fs::read(original().join("tsu_han.dat")).expect("legacy save fixture")
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn legacy_save_roundtrip_matches_native_fixture() {
    let dat = fixture();
    let image = to_native_image(&dat).unwrap();
    assert_eq!(&image[..8], b"OPENOSV\0");
    assert_eq!(u32::from_le_bytes(image[8..12].try_into().unwrap()), 1, "schema v1");
    let native = parse_native_save(&image).unwrap();
    let legacy = parse_save(&dat).unwrap();
    let (old, new) = (legacy.progress(), native.progress());
    assert_eq!((new.camera_words, new.balance), (old.camera_words, old.balance));
    // Every legacy record keeps its key and status; the converter only adds the receivers the file lacks.
    let name = |key: &ItemKey<'_>| match key {
        ItemKey::Ansi(bytes) => String::from_utf8_lossy(bytes.split(|&b| b == 0).next().unwrap()).into_owned(),
        ItemKey::Utf16Le(_) => unreachable!("the fixture has ANSI keys only"),
    };
    let mut expected: Vec<(String, u32)> = old.items.iter().map(|item| (name(&item.key), item.status)).collect();
    expected.sort();
    let mut actual: Vec<(String, u32)> = new.items.iter().map(|item| (name(&item.key), item.status)).collect();
    actual.sort();
    for entry in &expected {
        assert!(actual.contains(entry), "legacy record {entry:?} lost or changed");
    }
    assert!(actual.len() >= expected.len());
    // Deterministic, and the dropped count of the qualified save is zero.
    assert_eq!(to_native_image(&dat).unwrap(), image);
    assert_eq!(to_native_image_with_dropped(&dat).unwrap().1, 0);
}
