use openosaka_content::save::ItemKey;
use openosaka_import::original::{ErrorKind, save::parse_item_states};

#[test]
fn item_states_preserve_key_encoding_status_and_record_order() {
    let mut bytes = 4u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&[1, b'a']);
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&[0xff, 1, 0, b'b']);
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&[0xff, 0xff, 0xff, 1, 0, 0, 0, b'c']);
    bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    bytes.extend_from_slice(&[0xff, 0xfe, 0xff, 1, 0x42, 0x30]);
    bytes.extend_from_slice(&0u32.to_le_bytes());
    let parsed = parse_item_states(&bytes).unwrap();
    assert_eq!(parsed.iter().map(|item| item.status).collect::<Vec<_>>(), [1, 2, u32::MAX, 0]);
    assert_eq!(parsed[0].key, ItemKey::Ansi(b"a"));
    assert_eq!(parsed[1].key, ItemKey::Ansi(b"b"));
    assert_eq!(parsed[2].key, ItemKey::Ansi(b"c"));
    assert_eq!(parsed[3].key, ItemKey::Utf16Le(&[0x42, 0x30]));
    if let ItemKey::Ansi(key) = parsed[0].key {
        assert_eq!(key.as_ptr(), bytes[5..].as_ptr());
    }
}

#[test]
fn item_states_bound_counts_keys_statuses_and_complete_payload() {
    let valid = [1, 0, 0, 0, 1, b'a', 1, 0, 0, 0];
    for end in 0..valid.len() {
        assert!(parse_item_states(&valid[..end]).is_err(), "truncation at {end}");
    }
    let mut trailing = valid.to_vec();
    trailing.push(0);
    assert_eq!(parse_item_states(&trailing).unwrap_err().kind, ErrorKind::InvalidLength);
    assert_eq!(parse_item_states(&u32::MAX.to_le_bytes()).unwrap_err().kind, ErrorKind::InvalidLength);
    let oversized_key = [1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0];
    assert_eq!(parse_item_states(&oversized_key).unwrap_err().kind, ErrorKind::Truncated);
    let oversized_unicode = [1, 0, 0, 0, 0xff, 0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    assert!(parse_item_states(&oversized_unicode).is_err());
    assert_eq!(parse_item_states(&[0, 0, 0, 0]).unwrap(), []);
}

#[test]
fn extended_all_ones_length_is_original_unicode_sentinel_alias() {
    let bytes = [1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1, 0x42, 0x30, 1, 0, 0, 0];
    let parsed = parse_item_states(&bytes).unwrap();
    assert_eq!(parsed[0].key, ItemKey::Utf16Le(&[0x42, 0x30]));
    assert_eq!(parsed[0].status, 1);
}

#[test]
fn full_save_preserves_opaque_prefix_words_and_original_header_boundary() {
    use openosaka_import::original::save::parse_save;
    let mut bytes = 0x10000u32.to_le_bytes().to_vec();
    let outer = [0x7fc0_0123u32, 0x8000_0000, 0x7f80_0000, 0x1234_5678];
    for word in outer {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(&7940u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    let parsed = parse_save(&bytes).unwrap();
    assert_eq!(parsed.preamble, 0x10000);
    assert_eq!(parsed.outer_state_words, outer);
    assert_eq!(parsed.actor_scalar_word, 7940);
    assert_eq!(parsed.items, []);
    for end in 0..bytes.len() {
        assert!(parse_save(&bytes[..end]).is_err());
    }
    bytes[..4].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(parse_save(&bytes).unwrap().preamble, 0);
    bytes[..4].copy_from_slice(&0x10001u32.to_le_bytes());
    assert_eq!(parse_save(&bytes).unwrap_err().kind, ErrorKind::Unsupported);
}

#[test]
fn legacy_progress_view_carries_the_camera_words_balance_and_items() {
    let words = [0x3f80_0000u32, 0x8000_0000, 0x0000_0000, 0xc0a0_0000]; // 1.0, -0.0, +0.0, -5.0
    let mut legacy = 0x10000u32.to_le_bytes().to_vec();
    for word in words {
        legacy.extend_from_slice(&word.to_le_bytes());
    }
    legacy.extend_from_slice(&7940u32.to_le_bytes());
    legacy.extend_from_slice(&1u32.to_le_bytes());
    legacy.extend_from_slice(&[8, b'b', b'e', b'd', 0, b'j', b'u', b'n', b'k']);
    legacy.extend_from_slice(&1u32.to_le_bytes());
    let save = openosaka_import::original::save::parse_save(&legacy).unwrap();
    let progress = save.progress();
    assert_eq!((progress.camera_words, progress.balance, progress.items.len()), (words, 7940, 1));
    assert_eq!(progress.items[0].key, ItemKey::Ansi(b"bed\0junk"));
    assert!(progress.items[0].key.matches_ansi_cstr(b"bed"));
}
