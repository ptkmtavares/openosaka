use openosaka_content::native_save::{
    FaultKind, MAX_FILE_SIZE, NativeSaveError, encode_native_save, parse_native_save,
};
use openosaka_content::save::{ItemKey, ProgressView, SavedCounter, SavedItem};
use openosaka_testkit::crc32_reference as crc;

const WORDS: [u32; 4] = [0x3f80_0000, 0x8000_0000, 0x0000_0000, 0xc0a0_0000]; // 1.0, -0.0, +0.0, -5.0

fn item(key: &[u8], status: u32) -> SavedItem<'_> {
    SavedItem { key: ItemKey::Ansi(key), status }
}

fn view<'a>(items: &'a [SavedItem<'a>]) -> ProgressView<'a> {
    ProgressView { camera_words: WORDS, balance: 7940, items, counters: &[] }
}

/// Envelope with a correct CRC around an arbitrary payload, for forging structural faults.
fn envelope(schema: u32, payload: &[u8]) -> Vec<u8> {
    let mut body = schema.to_le_bytes().to_vec();
    body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    body.extend_from_slice(payload);
    let mut out = b"OPENOSV\0".to_vec();
    out.extend_from_slice(&body[..8]);
    out.extend_from_slice(&crc(&body).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn payload(words: [u32; 4], count: u32, records: &[u8]) -> Vec<u8> {
    let mut p: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    p.extend_from_slice(&7940u32.to_le_bytes());
    p.extend_from_slice(&count.to_le_bytes());
    p.extend_from_slice(records);
    p
}

fn record(key: &[u8], status: u32) -> Vec<u8> {
    let mut r = vec![key.len() as u8];
    r.extend_from_slice(key);
    r.extend_from_slice(&status.to_le_bytes());
    r
}

fn kind(error: NativeSaveError) -> FaultKind {
    match error {
        NativeSaveError::Invalid { kind, .. } | NativeSaveError::Rejected { kind, .. } => kind,
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn errors_report_the_actual_field_or_rejected_input() {
    let camera = envelope(1, &payload([0, 0, f32::NAN.to_bits(), 0], 0, &[]));
    assert!(matches!(parse_native_save(&camera), Err(NativeSaveError::Invalid { offset: 28, .. })));
    let status = envelope(1, &payload([0; 4], 1, &record(b"chair", 3)));
    assert!(matches!(parse_native_save(&status), Err(NativeSaveError::Invalid { offset: 50, .. })));
    let items = [item(b"chair", 3)];
    assert!(matches!(encode_native_save(&view(&items)), Err(NativeSaveError::Rejected { .. })));
}

#[test]
fn crc_known_check_value() {
    assert_eq!(crc(b"123456789"), 0xcbf4_3926);
}

#[test]
fn fixed_bytes_and_roundtrip_in_canonical_order() {
    let items = [item(b"chair", 2), item(b"bed", 0), item(b"greenCap", 1)];
    let bytes = encode_native_save(&view(&items)).unwrap();
    let body_crc = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    assert_eq!(&bytes[..8], b"OPENOSV\0");
    assert_eq!(&bytes[8..16], [1, 0, 0, 0, bytes.len() as u8 - 20, 0, 0, 0]);
    assert_eq!(body_crc, crc(&[&bytes[8..16], &bytes[20..]].concat()));
    let mut records = record(b"bed", 0);
    records.extend(record(b"chair", 2));
    records.extend(record(b"greenCap", 1));
    assert_eq!(&bytes[20..], payload(WORDS, 3, &records));

    let parsed = parse_native_save(&bytes).unwrap();
    assert_eq!(parsed.camera_words, WORDS);
    assert_eq!(parsed.balance, 7940);
    assert_eq!(parsed.items, [item(b"bed", 0), item(b"chair", 2), item(b"greenCap", 1)]);
    // Borrowed keys point into the input buffer.
    let ItemKey::Ansi(key) = parsed.items[0].key else { panic!() };
    assert!(bytes.as_ptr_range().contains(&key.as_ptr()));
    assert_eq!(encode_native_save(&parsed.progress()).unwrap(), bytes);
}

#[test]
fn counters_make_a_save_schema_2_and_a_save_without_them_stays_schema_1() {
    let items = [item(b"bed", 1)];
    let plain = encode_native_save(&view(&items)).unwrap();
    assert_eq!(plain[8..12], 1u32.to_le_bytes());

    let counters = [
        SavedCounter { name: "tea:cups", value: 3, day: 20_261_222 },
        SavedCounter { name: "nap:taken", value: 1, day: 0 },
    ];
    let bytes = encode_native_save(&ProgressView { counters: &counters, ..view(&items) }).unwrap();
    assert_eq!(bytes[8..12], 2u32.to_le_bytes());
    let parsed = parse_native_save(&bytes).unwrap();
    assert_eq!(parsed.counters, [counters[1], counters[0]], "records are in name order");
    assert_eq!(parsed.items, items);
    for end in 0..bytes.len() {
        assert!(parse_native_save(&bytes[..end]).is_err(), "prefix {end}");
    }

    let zero = [SavedCounter { name: "tea:cups", value: 0, day: 0 }];
    assert!(encode_native_save(&ProgressView { counters: &zero, ..view(&items) }).is_err());
    let twice = [counters[0], counters[0]];
    assert!(encode_native_save(&ProgressView { counters: &twice, ..view(&items) }).is_err());
}

#[test]
fn every_single_byte_corruption_is_rejected() {
    let items = [item(b"chair", 2), item(b"bed", 1)];
    let bytes = encode_native_save(&view(&items)).unwrap();
    for index in 0..bytes.len() {
        for flip in [0x01u8, 0x80] {
            let mut bad = bytes.clone();
            bad[index] ^= flip;
            assert!(parse_native_save(&bad).is_err(), "byte {index} flip {flip:#x} accepted");
        }
    }
}

#[test]
fn truncation_and_trailing_bytes_are_rejected() {
    let bytes = encode_native_save(&view(&[item(b"bed", 1)])).unwrap();
    for end in 0..bytes.len() {
        assert!(parse_native_save(&bytes[..end]).is_err(), "prefix {end}");
    }
    let mut extra = bytes.clone();
    extra.push(0);
    assert_eq!(kind(parse_native_save(&extra).unwrap_err()), FaultKind::InvalidLength);
}

#[test]
fn forged_counts_and_lengths_are_bounded() {
    let two = [record(b"a", 0), record(b"b", 0)].concat();
    assert_eq!(kind(parse_native_save(&envelope(1, &payload(WORDS, 3, &two))).unwrap_err()), FaultKind::InvalidLength);
    assert_eq!(
        kind(parse_native_save(&envelope(1, &payload(WORDS, u32::MAX, &two))).unwrap_err()),
        FaultKind::InvalidLength
    );
    assert_eq!(kind(parse_native_save(&envelope(1, &payload(WORDS, 1, &two))).unwrap_err()), FaultKind::InvalidLength);
    // 256 well-formed records exceed the structural bound.
    let many: Vec<u8> = (0..256u16).flat_map(|i| record(&[b'A' + (i / 26) as u8, b'a' + (i % 26) as u8], 0)).collect();
    assert_eq!(
        kind(parse_native_save(&envelope(1, &payload(WORDS, 256, &many))).unwrap_err()),
        FaultKind::InvalidLength
    );
    // Declared payload length beyond the file, and past the size cap.
    let mut forged = envelope(1, &payload(WORDS, 0, &[]));
    forged[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(kind(parse_native_save(&forged).unwrap_err()), FaultKind::InvalidLength);
    let mut oversized = envelope(1, &payload(WORDS, 0, &[]));
    oversized.resize(MAX_FILE_SIZE + 1, 0);
    assert_eq!(kind(parse_native_save(&oversized).unwrap_err()), FaultKind::InvalidLength);
    // Key length claiming more bytes than remain.
    let short = [vec![200u8], b"abc".to_vec()].concat();
    assert!(parse_native_save(&envelope(1, &payload(WORDS, 1, &short))).is_err());
}

#[test]
fn maximum_file_roundtrips_and_one_more_record_is_rejected() {
    let keys: Vec<Vec<u8>> = (0..255u8)
        .map(|i| {
            let mut k = vec![b'a' + i % 26; 255];
            k[0] = b'A' + i / 26;
            k[1] = b'a' + i % 26;
            k
        })
        .collect();
    let items: Vec<SavedItem> = keys.iter().map(|k| item(k, 2)).collect();
    let counters: Vec<SavedCounter> = keys
        .iter()
        .map(|key| SavedCounter { name: std::str::from_utf8(key).unwrap(), value: u32::MAX, day: u32::MAX })
        .collect();
    let bytes = encode_native_save(&ProgressView { counters: &counters, ..view(&items) }).unwrap();
    assert_eq!(bytes.len(), MAX_FILE_SIZE);
    let parsed = parse_native_save(&bytes).unwrap();
    assert_eq!((parsed.items.len(), parsed.counters.len()), (255, 255));
    let mut extra = items;
    extra.push(item(b"x", 0));
    assert_eq!(kind(encode_native_save(&view(&extra)).unwrap_err()), FaultKind::InvalidLength);
}

#[test]
fn key_and_status_rules_on_decode_and_encode() {
    for (key, status) in [(&b""[..], 0u32), (&[0xc3, 0xa9][..], 0), (b"bed", 3), (b"bed", u32::MAX)] {
        let p = payload(WORDS, 1, &record(key, status));
        assert!(parse_native_save(&envelope(1, &p)).is_err(), "decode {key:?} {status}");
        assert!(encode_native_save(&view(&[item(key, status)])).is_err(), "encode {key:?} {status}");
    }
    let long = vec![b'a'; 256];
    assert!(encode_native_save(&view(&[item(&long, 0)])).is_err());
    let dup = [record(b"bed", 0), record(b"bed", 2)].concat();
    assert!(parse_native_save(&envelope(1, &payload(WORDS, 2, &dup))).is_err());
    assert!(encode_native_save(&view(&[item(b"bed", 0), item(b"bed", 1)])).is_err());
    assert!(encode_native_save(&view(&[SavedItem { key: ItemKey::Utf16Le(b"b\0"), status: 0 }])).is_err());
}

#[test]
fn non_finite_camera_words_are_rejected() {
    for bad in [0x7f80_0000u32, 0xff80_0000, 0x7fc0_0000, 0xffff_ffff] {
        for slot in 0..4 {
            let mut words = WORDS;
            words[slot] = bad;
            assert!(parse_native_save(&envelope(1, &payload(words, 0, &[]))).is_err());
            let progress = ProgressView { camera_words: words, balance: 0, items: &[], counters: &[] };
            assert!(encode_native_save(&progress).is_err());
        }
    }
    // Subnormals are finite and kept bit-exact.
    let words = [1, 0x8000_0001, 0x007f_ffff, 0];
    let bytes =
        encode_native_save(&ProgressView { camera_words: words, balance: 0, items: &[], counters: &[] }).unwrap();
    assert_eq!(parse_native_save(&bytes).unwrap().camera_words, words);
}

#[test]
fn unsupported_schema_is_distinct_from_corruption() {
    for schema in [0, 3, u32::MAX] {
        assert_eq!(
            parse_native_save(&envelope(schema, b"future layout")).unwrap_err(),
            NativeSaveError::UnsupportedVersion(schema),
        );
    }
    let mut bad_magic = envelope(1, &payload(WORDS, 0, &[]));
    bad_magic[0] ^= 1;
    assert!(matches!(parse_native_save(&bad_magic), Err(NativeSaveError::Invalid { .. })));
}

#[test]
fn ansi_keys_match_names_up_to_their_first_nul() {
    let key = ItemKey::Ansi(b"bed\0junk");
    assert!(key.matches_ansi_cstr(b"bed"));
    assert!(!key.matches_ansi_cstr(b"bed\0junk"));
    assert!(!key.matches_ansi_cstr(b"be"));
    assert!(ItemKey::Ansi(b"").matches_ansi_cstr(b""));
    assert!(ItemKey::Ansi(b"\0bed").matches_ansi_cstr(b""));
    assert!(!ItemKey::Utf16Le(b"b\0e\0d\0").matches_ansi_cstr(b"bed"));
    assert!(!ItemKey::Utf16Le(b"").matches_ansi_cstr(b""));
}

#[test]
fn future_schema_is_recognised_from_the_twelve_byte_prefix() {
    let header = [b"OPENOSV\0".as_slice(), &3u32.to_le_bytes()].concat();
    assert_eq!(header.len(), 12);
    assert_eq!(parse_native_save(&header).unwrap_err(), NativeSaveError::UnsupportedVersion(3));
    let mut oversized = header.clone();
    oversized.resize(MAX_FILE_SIZE + 1000, 0xa5);
    assert_eq!(parse_native_save(&oversized).unwrap_err(), NativeSaveError::UnsupportedVersion(3));
    // Current schema still gets the size/length checks; short or oversized magic-only files are corruption.
    let current = [b"OPENOSV\0".as_slice(), &1u32.to_le_bytes()].concat();
    assert!(matches!(parse_native_save(&current), Err(NativeSaveError::Invalid { .. })));
    let mut big = current;
    big.resize(MAX_FILE_SIZE + 1, 0);
    assert_eq!(kind(parse_native_save(&big).unwrap_err()), FaultKind::InvalidLength);
    assert!(matches!(parse_native_save(&header[..11]), Err(NativeSaveError::Invalid { .. })));
}

#[test]
fn control_bytes_in_keys_are_rejected() {
    for key in [&b"bed\0"[..], b"\0", b"be\nd", b"bed\x7f", b"\x1fbed"] {
        assert!(parse_native_save(&envelope(1, &payload(WORDS, 1, &record(key, 0)))).is_err(), "{key:?}");
        assert!(encode_native_save(&view(&[item(key, 0)])).is_err(), "{key:?}");
    }
}
