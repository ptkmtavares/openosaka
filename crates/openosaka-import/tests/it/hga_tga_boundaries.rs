use openosaka_import::original::{ErrorKind, decode_tga, parse_hga};

fn string(value: &str, output: &mut Vec<u8>) {
    output.extend_from_slice(value.as_bytes());
    output.push(0);
    while !output.len().is_multiple_of(4) {
        output.push(0);
    }
}

fn record(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = tag.to_le_bytes().to_vec();
    bytes.extend_from_slice(&(8 + payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn curve(name: &str, mode: u32, segments: &[[f32; 3]]) -> Vec<u8> {
    let mut payload = Vec::new();
    string(name, &mut payload);
    payload.extend_from_slice(&mode.to_le_bytes());
    payload.extend_from_slice(&(segments.len() as u32).to_le_bytes());
    for segment in segments {
        for value in segment {
            payload.extend_from_slice(&value.to_le_bytes());
        }
    }
    record(8, &payload)
}

fn control(name: &str, curve: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    for value in [name, curve, "external_node"] {
        string(value, &mut payload);
    }
    payload.extend_from_slice(&11u32.to_le_bytes());
    payload.extend_from_slice(&2u32.to_le_bytes());
    record(7, &payload)
}

fn group(name: &str, controls: &[&str]) -> Vec<u8> {
    let mut payload = Vec::new();
    string(name, &mut payload);
    payload.extend_from_slice(&(controls.len() as u32).to_le_bytes());
    for name in controls {
        string(name, &mut payload);
    }
    record(9, &payload)
}

#[test]
fn hga_retains_forward_references_source_order_and_scalar_words() {
    let mut bytes = group("clip", &["second", "first"]);
    let control_offset = bytes.len();
    bytes.extend(control("second", "z_curve"));
    bytes.extend(control("first", "a_curve"));
    let curve_offset = bytes.len();
    bytes.extend(curve("z_curve", 0, &[[2.0, -3.0, -0.0], [1.0, 4.0, 5.0]]));
    bytes.extend(curve("a_curve", 0, &[]));
    let parsed = parse_hga(&bytes).unwrap();
    assert_eq!(parsed.consumed_bytes(), bytes.len());
    assert_eq!(parsed.groups[0].control_names, ["second", "first"]);
    assert_eq!(parsed.groups[0].offset, 0);
    assert_eq!(parsed.controls[0].offset, control_offset);
    assert_eq!(parsed.controls[0].target, "external_node");
    assert_eq!(parsed.controls[0].target_type, 11);
    assert_eq!(parsed.controls[0].component, 2);
    assert_eq!(parsed.curves[0].name, "z_curve");
    assert_eq!(parsed.curves[1].name, "a_curve");
    assert_eq!(parsed.curves[0].mode, 0);
    assert_eq!(parsed.curves[0].offset, curve_offset);
    assert_eq!(parsed.curves[0].segments[0].offset, curve_offset + 24);
    assert_eq!(parsed.curves[0].segments[0].duration, 2.0);
    assert_eq!(parsed.curves[0].segments[0].delta, -3.0);
    assert_eq!(parsed.curves[0].segments[0].base.to_bits(), (-0.0f32).to_bits());
    assert_eq!(parsed.curves[0].segments[1].base, 5.0);
    let source_start = bytes.as_ptr() as usize;
    let borrowed_name = parsed.curves[0].name.as_ptr() as usize;
    assert!((source_start..source_start + bytes.len()).contains(&borrowed_name));
}

#[test]
fn hga_rejects_missing_named_curves_and_controls() {
    let error = parse_hga(&control("control", "missing_curve")).unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidReference);
    assert_eq!(error.tag, Some(7));
    let error = parse_hga(&group("clip", &["missing_control"])).unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidReference);
    assert_eq!(error.tag, Some(9));
}

#[test]
fn hga_rejects_duplicate_names_within_each_kind_not_across_kinds() {
    for duplicate in [curve("same", 0, &[]), control("same", "same"), group("same", &[])] {
        let mut bytes = curve("same", 0, &[]);
        bytes.extend(control("same", "same"));
        bytes.extend(group("same", &["same"]));
        bytes.extend(duplicate);
        assert_eq!(parse_hga(&bytes).unwrap_err().kind, ErrorKind::InvalidReference);
    }
    let mut bytes = curve("same", 0, &[]);
    bytes.extend(control("same", "same"));
    bytes.extend(group("same", &["same"]));
    assert!(parse_hga(&bytes).is_ok());
}

#[test]
fn hga_rejects_unsupported_modes_nonfinite_scalars_and_excessive_counts() {
    assert_eq!(parse_hga(&curve("curve", 1, &[])).unwrap_err().kind, ErrorKind::Unsupported);
    for segment in [[f32::NAN, 0.0, 0.0], [1.0, f32::INFINITY, 0.0], [1.0, 0.0, f32::NEG_INFINITY]] {
        assert_eq!(parse_hga(&curve("curve", 0, &[segment])).unwrap_err().kind, ErrorKind::InvalidPayload);
    }
    let mut payload = Vec::new();
    string("curve", &mut payload);
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(parse_hga(&record(8, &payload)).unwrap_err().kind, ErrorKind::InvalidLength);
    let mut payload = Vec::new();
    string("clip", &mut payload);
    payload.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(parse_hga(&record(9, &payload)).unwrap_err().kind, ErrorKind::InvalidLength);
}

#[test]
fn hga_requires_bounded_aligned_strings_headers_and_exact_record_consumption() {
    let bytes = curve("curve", 0, &[[1.0, 2.0, 3.0]]);
    for length in 1..bytes.len() {
        assert!(parse_hga(&bytes[..length]).is_err(), "prefix {length}");
    }
    assert_eq!(parse_hga(&record(8, &[])).unwrap_err().kind, ErrorKind::Truncated);
    assert!(parse_hga(&record(9, b"abcd")).is_err());
    assert!(parse_hga(&record(9, b"a\0")).is_err());
    let mut trailing = bytes.clone();
    trailing.push(0);
    let length = trailing.len() as u32;
    trailing[4..8].copy_from_slice(&length.to_le_bytes());
    assert_eq!(parse_hga(&trailing).unwrap_err().kind, ErrorKind::InvalidLength);
    assert_eq!(parse_hga(&record(42, &[])).unwrap_err().kind, ErrorKind::Unsupported);
    assert_eq!(parse_hga(&[8, 0, 0, 0, 7, 0, 0, 0]).unwrap_err().kind, ErrorKind::InvalidLength);
}

fn tga(kind: u8, width: u16, height: u16, depth: u8, descriptor: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 18];
    bytes[2] = kind;
    bytes[12..14].copy_from_slice(&width.to_le_bytes());
    bytes[14..16].copy_from_slice(&height.to_le_bytes());
    bytes[16] = depth;
    bytes[17] = descriptor;
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn tga_normalizes_both_origin_flags_and_preserves_bgra_alpha() {
    // Canonical top-left pixels: red/0, green/17, blue/128, white/255.
    let expected = [255, 0, 0, 0, 0, 255, 0, 17, 0, 0, 255, 128, 255, 255, 255, 255];
    for (descriptor, source) in [
        (0x28, [0, 0, 255, 0, 0, 255, 0, 17, 255, 0, 0, 128, 255, 255, 255, 255]),
        (0x38, [0, 255, 0, 17, 0, 0, 255, 0, 255, 255, 255, 255, 255, 0, 0, 128]),
        (0x08, [255, 0, 0, 128, 255, 255, 255, 255, 0, 0, 255, 0, 0, 255, 0, 17]),
        (0x18, [255, 255, 255, 255, 255, 0, 0, 128, 0, 255, 0, 17, 0, 0, 255, 0]),
    ] {
        let image = decode_tga(&tga(2, 2, 2, 32, descriptor, &source)).unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.rgba, expected, "descriptor {descriptor:#x}");
    }
}

#[test]
fn tga_decodes_mixed_rle_packets_across_rows_and_implicit_alpha() {
    let bytes = tga(10, 2, 2, 24, 0x20, &[0x82, 0, 0, 255, 0x00, 255, 0, 0]);
    assert_eq!(decode_tga(&bytes).unwrap().rgba, [255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 255, 255]);
    let bytes = tga(10, 2, 1, 32, 0x38, &[0x01, 255, 0, 0, 7, 0, 0, 255, 0]);
    assert_eq!(decode_tga(&bytes).unwrap().rgba, [255, 0, 0, 0, 0, 0, 255, 7]);
}

#[test]
fn tga_rejects_raw_rle_pixel_and_packet_input_overruns() {
    assert_eq!(decode_tga(&tga(2, 1, 1, 24, 0, &[0, 0])).unwrap_err().kind, ErrorKind::Truncated);
    assert_eq!(decode_tga(&tga(10, 1, 1, 24, 0, &[0x81, 0, 0, 255])).unwrap_err().kind, ErrorKind::InvalidLength);
    assert_eq!(
        decode_tga(&tga(10, 1, 1, 24, 0, &[0x01, 0, 0, 255, 0, 0, 255])).unwrap_err().kind,
        ErrorKind::InvalidLength
    );
    assert_eq!(decode_tga(&tga(10, 1, 1, 24, 0, &[0x80, 0, 0])).unwrap_err().kind, ErrorKind::Truncated);
    assert_eq!(decode_tga(&tga(10, 2, 1, 24, 0, &[0x01, 0, 0, 255])).unwrap_err().kind, ErrorKind::Truncated);
    assert_eq!(decode_tga(&tga(10, 1, 1, 24, 0, &[])).unwrap_err().kind, ErrorKind::Truncated);
    assert!(decode_tga(&tga(2, u16::MAX, u16::MAX, 32, 8, &[])).is_err());
    assert!(decode_tga(&tga(10, u16::MAX, u16::MAX, 32, 8, &[])).is_err());
}

#[test]
fn tga_rejects_complete_rle_above_selected_corpus_pixel_budget() {
    // Complete row-aligned input, not a truncation: 2 MiB of decoded RGBA.
    let mut payload = Vec::with_capacity(4096 * 4);
    for _ in 0..4096 {
        payload.extend_from_slice(&[0xff, 0, 0, 255]);
    }
    let error = decode_tga(&tga(10, 512, 1024, 24, 0x20, &payload)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidLength);
    assert_eq!(error.offset, 12);
}

#[test]
fn tga_consumes_bounded_image_id_and_only_exact_zero_offset_footer() {
    let mut bytes = tga(2, 1, 1, 24, 0x20, &[9, 8, 7, 1, 2, 3]);
    bytes[0] = 3;
    assert_eq!(decode_tga(&bytes).unwrap().rgba, [3, 2, 1, 255]);
    let mut footer = vec![0; 8];
    footer.extend_from_slice(b"TRUEVISION-XFILE.\0");
    bytes.extend_from_slice(&footer);
    assert_eq!(decode_tga(&bytes).unwrap().rgba, [3, 2, 1, 255]);
    for length in 1..26 {
        let mut truncated = bytes[..24].to_vec();
        truncated.extend_from_slice(&footer[..length]);
        assert_eq!(decode_tga(&truncated).unwrap_err().kind, ErrorKind::Truncated);
    }
    let mut offsets = bytes.clone();
    offsets[24] = 1;
    assert!(decode_tga(&offsets).is_err());
    let mut invalid_signature = bytes.clone();
    invalid_signature[32] = b'X';
    assert_eq!(decode_tga(&invalid_signature).unwrap_err().kind, ErrorKind::InvalidPayload);
    bytes.push(0);
    assert_eq!(decode_tga(&bytes).unwrap_err().kind, ErrorKind::InvalidLength);
    let mut missing_id = tga(2, 1, 1, 24, 0x20, &[]);
    missing_id[0] = 255;
    assert_eq!(decode_tga(&missing_id).unwrap_err().kind, ErrorKind::Truncated);
}

#[test]
fn tga_rejects_unsupported_header_contracts() {
    let bytes = tga(2, 1, 1, 24, 0x20, &[0, 0, 0]);
    for length in 0..18 {
        assert_eq!(decode_tga(&bytes[..length]).unwrap_err().kind, ErrorKind::Truncated);
    }
    for (offset, value) in [(1, 1), (2, 1), (5, 1), (8, 1), (10, 1), (16, 16), (17, 0x60), (17, 0x21)] {
        let mut unsupported = bytes.clone();
        unsupported[offset] = value;
        assert!(decode_tga(&unsupported).is_err(), "header byte {offset} = {value}");
    }
    assert_eq!(decode_tga(&tga(2, 0, 1, 24, 0, &[])).unwrap_err().kind, ErrorKind::InvalidLength);
}
