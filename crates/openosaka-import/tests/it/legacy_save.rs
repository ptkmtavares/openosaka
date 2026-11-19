use crate::support::legacy_save::legacy;
use openosaka_content::native_save::parse_native_save;
use openosaka_content::save::ItemKey;
use openosaka_import::ImportError;
use openosaka_import::legacy_save::{MAX_BYTES, read_bounded, to_native_image, to_native_image_with_dropped};
use openosaka_import::original::save::parse_save;
use openosaka_testkit::Scratch;
use std::fs::File;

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
    let dir = Scratch::new("legacy-bounded");
    let at_limit = dir.join("at-limit");
    File::create(&at_limit).unwrap().set_len(MAX_BYTES).unwrap();
    assert_eq!(read_bounded(&at_limit).unwrap().len() as u64, MAX_BYTES);
    let over = dir.join("over");
    File::create(&over).unwrap().set_len(MAX_BYTES + 1).unwrap();
    let error = read_bounded(&over).unwrap_err();
    assert!(error.to_string().contains("legacy import bound"), "{error}");
    assert!(matches!(read_bounded(&dir.join("missing")), Err(ImportError::Io(_))));
}
