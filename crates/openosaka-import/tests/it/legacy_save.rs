use std::fs::File;

use openosaka_formats::native_save::parse_native_save;
use openosaka_formats::save::{ItemKey, parse_save};
use openosaka_import::ImportError;
use openosaka_import::legacy_save::{MAX_BYTES, read_bounded, to_native_image, to_native_image_with_dropped};

/// The original game's `tsu_han.dat` (read only).
fn fixture() -> Vec<u8> {
    std::fs::read(crate::common::pristine().join("tsu_han.dat")).expect("legacy save fixture")
}

/// Legacy bytes with one record per entry: `(unicode, key bytes, key units, status)`.
fn legacy(records: &[(bool, &[u8], u8, u32)]) -> Vec<u8> {
    let mut bytes = 0x10000u32.to_le_bytes().to_vec();
    for word in [0x44d6_fb8du32, 0x419a_c724, 0x4234_74b1, 0x4202_e474] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(&7940u32.to_le_bytes());
    bytes.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for &(unicode, key, units, status) in records {
        if unicode {
            bytes.extend_from_slice(&[0xff, 0xfe, 0xff]);
        }
        bytes.push(units);
        bytes.extend_from_slice(key);
        bytes.extend_from_slice(&status.to_le_bytes());
    }
    bytes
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

#[test]
fn legacy_save_rejects_oversize_and_utf16_keys() {
    let oversize = vec![0u8; MAX_BYTES as usize + 1];
    let error = to_native_image(&oversize).unwrap_err();
    assert!(matches!(&error, ImportError::Format(message) if message.contains("16 MiB")), "{error}");

    let utf16 = legacy(&[(false, b"houchou", 7, 1), (true, b"d\0o\0o\0r\0", 4, 1)]);
    // The low-level parser still preserves the raw encoding ...
    assert!(matches!(parse_save(&utf16).unwrap().items[1].key, ItemKey::Utf16Le(_)));
    // ... but the conversion refuses it.
    let error = to_native_image(&utf16).unwrap_err();
    assert!(matches!(&error, ImportError::Format(message) if message.contains("UTF-16")), "{error}");

    let ansi = legacy(&[(false, b"houchou", 7, 1), (false, b"nope", 4, 1)]);
    let (image, dropped) = to_native_image_with_dropped(&ansi).unwrap();
    parse_native_save(&image).unwrap();
    assert_eq!(dropped, 0, "`nope` is a printable preserved item");
    let junk = legacy(&[(false, b"bad\x01key", 7, 1), (false, b"tooHigh", 7, 3)]);
    assert_eq!(to_native_image_with_dropped(&junk).unwrap().1, 2);
}

#[test]
fn legacy_reads_are_bounded_before_parsing() {
    let dir = std::env::temp_dir().join(format!("openosaka-import-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at_limit = dir.join("at-limit");
    File::create(&at_limit).unwrap().set_len(MAX_BYTES).unwrap();
    assert_eq!(read_bounded(&at_limit).unwrap().len() as u64, MAX_BYTES);
    let over = dir.join("over");
    File::create(&over).unwrap().set_len(MAX_BYTES + 1).unwrap();
    let error = read_bounded(&over).unwrap_err();
    assert!(error.to_string().contains("legacy import bound"), "{error}");
    assert!(matches!(read_bounded(&dir.join("missing")), Err(ImportError::Io(_))));
    let _ = std::fs::remove_dir_all(dir);
}
