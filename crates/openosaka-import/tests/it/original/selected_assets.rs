use openosaka_import::original::{decode_tga, parse_hga, parse_hgm};

fn string(value: &str, output: &mut Vec<u8>) {
    output.extend_from_slice(value.as_bytes());
    output.push(0);
    while !output.len().is_multiple_of(4) {
        output.push(0);
    }
}
fn chunk(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = tag.to_le_bytes().to_vec();
    bytes.extend_from_slice(&(8u32 + payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}
#[test]
fn final_hgm_record_ends_at_eof_and_truncation_is_rejected() {
    let mut payload = Vec::new();
    string("root", &mut payload);
    payload.extend_from_slice(&4u32.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes());
    let mut transform = Vec::new();
    string("root", &mut transform);
    transform.extend_from_slice(&1u32.to_le_bytes());
    for value in [0f32, 0., 0., 0., 0., 0., 1., 1., 1.] {
        transform.extend_from_slice(&value.to_le_bytes());
    }
    let mut bytes = chunk(4, &transform);
    bytes.extend_from_slice(&chunk(10, &payload));
    let model = parse_hgm(&bytes).expect("exactly bounded scene descriptor");
    assert_eq!(model.consumed_bytes(), bytes.len());
    assert!(parse_hgm(&bytes[..bytes.len() - 1]).is_err());
    assert!(parse_hgm(&[0, 0, 0, 0, 7, 0, 0, 0]).is_err());
    assert!(parse_hgm(&[0, 0, 0, 0, 255, 255, 255, 255]).is_err());
}
#[test]
fn excessive_children_and_vertex_counts_are_rejected_before_allocation() {
    let mut node = Vec::new();
    string("root", &mut node);
    node.extend_from_slice(&4u32.to_le_bytes());
    node.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(parse_hgm(&chunk(10, &node)).is_err());
    let mut geometry = Vec::new();
    string("mesh", &mut geometry);
    geometry.extend_from_slice(&[0u8; 16]);
    geometry.extend_from_slice(&0u32.to_le_bytes());
    geometry.extend_from_slice(&0x803u32.to_le_bytes());
    geometry.extend_from_slice(&0u32.to_le_bytes());
    geometry.extend_from_slice(&u32::MAX.to_le_bytes());
    geometry.extend_from_slice(&0u32.to_le_bytes());
    assert!(parse_hgm(&chunk(0, &geometry)).is_err());
}
fn tga(kind: u8, descriptor: u8, pixels: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 18];
    bytes[2] = kind;
    bytes[12] = 1;
    bytes[14] = 2;
    bytes[16] = 24;
    bytes[17] = descriptor;
    bytes.extend_from_slice(pixels);
    bytes
}
#[test]
fn raw_tga_orientation_and_implicit_alpha_are_preserved() {
    let image = decode_tga(&tga(2, 0, &[255, 0, 0, 0, 0, 255])).unwrap();
    assert_eq!(image.width, 1);
    assert_eq!(image.height, 2);
    assert_eq!(image.rgba, vec![255, 0, 0, 255, 0, 0, 255, 255]);
    assert!(decode_tga(&tga(2, 0, &[255, 0, 0])).is_err());
}
#[test]
fn rle_tga_rejects_pixel_and_input_overruns() {
    assert!(decode_tga(&tga(10, 0x20, &[0x82, 0, 0, 255])).is_err());
    assert!(decode_tga(&tga(10, 0x20, &[0x81, 0, 0])).is_err());
    let image = decode_tga(&tga(10, 0x20, &[0x81, 0, 0, 255])).unwrap();
    assert_eq!(image.rgba, vec![255, 0, 0, 255, 255, 0, 0, 255]);
}
#[test]
fn hga_segment_count_and_control_references_are_bounded() {
    let mut payload = Vec::new();
    string("curve", &mut payload);
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(parse_hga(&chunk(8, &payload)).is_err());
    let mut control = Vec::new();
    for name in ["control", "absent_curve", "bone"] {
        string(name, &mut control);
    }
    control.extend_from_slice(&11u32.to_le_bytes());
    control.extend_from_slice(&1u32.to_le_bytes());
    assert!(parse_hga(&chunk(7, &control)).is_err());
}
