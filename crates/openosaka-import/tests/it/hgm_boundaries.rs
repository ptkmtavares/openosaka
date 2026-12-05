use openosaka_import::original::hgm::{GeometryData, NodeReference, parse_hgm_with_texture_imports};
use openosaka_import::original::{ErrorKind, FormatError, parse_hgm};

fn word(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}
fn name(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(value.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}
fn chunk(tag: u32, payload: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    word(&mut out, tag);
    word(&mut out, payload.len() as u32 + 8);
    out.extend(payload);
    out
}
fn transform(value: &str, bone: bool) -> Vec<u8> {
    let mut out = Vec::new();
    name(&mut out, value);
    word(&mut out, 91);
    for scalar in 1..=9 {
        word(&mut out, (scalar as f32).to_bits());
    }
    if bone {
        for scalar in 10..=21 {
            word(&mut out, (scalar as f32).to_bits());
        }
    }
    chunk(if bone { 11 } else { 4 }, out)
}
fn geometry(index: u16) -> Vec<u8> {
    let mut out = Vec::new();
    name(&mut out, "geo");
    for scalar in [1.0f32, 2.0, 3.0, 4.0] {
        word(&mut out, scalar.to_bits());
    }
    word(&mut out, 123);
    word(&mut out, 1);
    word(&mut out, 0);
    word(&mut out, 1);
    out.extend_from_slice(&[0; 12]);
    word(&mut out, 1);
    word(&mut out, 1);
    word(&mut out, 1);
    out.extend_from_slice(&index.to_le_bytes());
    chunk(0, out)
}
fn material(value: &str, kind: u32, resource: &str, bones: &[&str], descriptor: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    name(&mut out, value);
    word(&mut out, kind);
    name(&mut out, resource);
    for scalar in [0.25f32, 0.5, 0.75, 1.0] {
        word(&mut out, scalar.to_bits());
    }
    if kind > 0 {
        for scalar in [2.0f32, 3.0, 4.0, 5.0] {
            word(&mut out, scalar.to_bits());
        }
    }
    if matches!(kind, 2 | 3 | 4 | 6 | 7) {
        word(&mut out, bones.len() as u32);
        for bone in bones {
            name(&mut out, bone);
        }
    }
    if matches!(kind, 6 | 7) {
        word(&mut out, descriptor.len() as u32);
        out.extend_from_slice(descriptor);
    }
    chunk(1, out)
}
fn mesh(mat: &str, geo: &str) -> Vec<u8> {
    let mut out = Vec::new();
    name(&mut out, "mesh");
    word(&mut out, 1);
    name(&mut out, mat);
    name(&mut out, geo);
    chunk(2, out)
}
fn scene(root: &str, child: &str, attr: u32) -> Vec<u8> {
    let mut out = Vec::new();
    name(&mut out, root);
    word(&mut out, 4);
    word(&mut out, 1);
    name(&mut out, child);
    word(&mut out, attr);
    word(&mut out, 0);
    chunk(10, out)
}
fn complete() -> Vec<u8> {
    let mut out = geometry(0);
    out.extend(material("mat", 5, "tex", &[], &[]));
    out.extend(mesh("mat", "geo"));
    let mut tex = Vec::new();
    name(&mut tex, "tex");
    name(&mut tex, "source.tga");
    for value in 1..=6 {
        word(&mut tex, value);
    }
    out.extend(chunk(3, tex));
    out.extend(transform("root", false));
    out.extend(scene("root", "mesh", 2));
    out
}

#[test]
fn complete_records_retain_source_scalars_and_resolve_links() {
    let bytes = complete();
    let hgm = parse_hgm(&bytes).unwrap();
    assert_eq!(hgm.consumed_bytes(), bytes.len());
    let geo = &hgm.geometries[0];
    assert_eq!(
        (geo.offset, geo.prefix, geo.unknown, geo.mask, geo.skip, geo.stride),
        (0, [1.0, 2.0, 3.0, 4.0], 123, 1, 0, Some(12))
    );
    match &geo.data {
        GeometryData::Vertices { vertex_count, vertex_bytes, streams } => {
            assert_eq!(*vertex_count, 1);
            assert_eq!(*vertex_bytes, &[0; 12]);
            assert_eq!(streams[0].marker, 1);
            assert_eq!(streams[0].index_bytes, &[0, 0]);
            assert_eq!(streams[0].indices().collect::<Vec<_>>(), [0]);
            assert_eq!(vertex_bytes.as_ptr(), bytes[44..].as_ptr());
        }
        other => panic!("unexpected geometry {other:?}"),
    }
    assert_eq!(hgm.materials[0].extra, Some([2.0, 3.0, 4.0, 5.0]));
    assert_eq!(hgm.materials[0].rgba, [0.25, 0.5, 0.75, 1.0]);
    assert_eq!(hgm.materials[0].texture_index, Some(0));
    assert_eq!(hgm.meshes[0].submeshes[0].material_index, 0);
    assert_eq!(hgm.meshes[0].submeshes[0].geometry_index, 0);
    assert_eq!(hgm.textures[0].fields, [1, 2, 3, 4, 5, 6]);
    assert_eq!(hgm.transforms[0].attribute, 91);
    assert_eq!(hgm.transforms[0].scalars, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    assert_eq!(hgm.roots, [0]);
    assert_eq!(hgm.nodes[0].children, [1]);
    assert_eq!(hgm.nodes[1].parent, Some(0));
    assert_eq!(hgm.nodes[1].reference, NodeReference::Mesh(0));
}

#[test]
fn imported_material_textures_are_deferred_to_the_scene_loader() {
    let bytes = material("mat", 1, "actorTexture", &[], &[]);
    assert_eq!(parse_hgm(&bytes).unwrap_err().field, "material resource reference");
    let hgm = parse_hgm_with_texture_imports(&bytes, &["actorTexture"]).unwrap();
    assert_eq!(hgm.materials[0].resource, "actorTexture");
    assert_eq!(hgm.materials[0].texture_index, None);
}

#[test]
fn one_byte_truncation_has_deterministic_chunk_context() {
    let bytes = complete();
    let error = parse_hgm(&bytes[..bytes.len() - 1]).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Truncated);
    assert_eq!(error.tag, Some(10));
    assert_eq!(error, parse_hgm(&bytes[..bytes.len() - 1]).unwrap_err());
}

#[test]
fn index_equal_to_vertex_count_is_rejected_at_source_index() {
    assert_eq!(
        parse_hgm(&geometry(1)).unwrap_err(),
        FormatError { offset: 68, tag: Some(0), kind: ErrorKind::InvalidReference, field: "geometry index" }
    );
}

#[test]
fn descriptor_must_be_word_aligned_and_fit_its_chunk() {
    for kind in [6, 7] {
        let bytes = material("mat", kind, "__NOTEX__", &[], &[1, 2, 3]);
        let error = parse_hgm(&bytes).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidLength);
        assert_eq!(error.field, "dynamic descriptor byte count");
        let mut bytes = material("mat", kind, "__NOTEX__", &[], &[1, 2, 3, 4]);
        let offset = bytes.len() - 8;
        bytes[offset..offset + 4].copy_from_slice(&0xfffffffcu32.to_le_bytes());
        assert_eq!(parse_hgm(&bytes).unwrap_err().kind, ErrorKind::InvalidLength);
    }
}

#[test]
fn dynamic_descriptors_are_borrowed_and_external_palette_names_are_explicit() {
    let bytes = material("mat", 7, "__NOTEX__", &["external"], &[255; 4]);
    let hgm = parse_hgm(&bytes).unwrap();
    let mat = &hgm.materials[0];
    assert_eq!(mat.bone_names, ["external"]);
    assert_eq!(mat.bone_indices, [None]);
    assert_eq!(mat.dynamic_descriptor.unwrap(), &[255; 4]);
    assert_eq!(mat.dynamic_descriptor.unwrap().as_ptr(), bytes[bytes.len() - 4..].as_ptr());
}

#[test]
fn all_known_material_shapes_are_parsed_without_opaque_fallback() {
    for kind in 0..=7 {
        let bytes = material("mat", kind, "__NOTEX__", &[], &[255; 4]);
        let hgm = parse_hgm(&bytes).unwrap();
        assert_eq!(hgm.materials[0].material_type, kind);
        assert_eq!(hgm.materials[0].extra.is_some(), kind > 0);
    }
    assert_eq!(parse_hgm(&material("mat", 8, "__NOTEX__", &[], &[])).unwrap_err().kind, ErrorKind::Unsupported);
}

#[test]
fn unknown_tag_and_unknown_scene_attribute_are_rejected() {
    assert_eq!(parse_hgm(&chunk(9, Vec::new())).unwrap_err().kind, ErrorKind::Unsupported);
    let mut bytes = transform("root", false);
    bytes.extend(scene("root", "child", 99));
    assert_eq!(parse_hgm(&bytes).unwrap_err().kind, ErrorKind::Unsupported);
}

#[test]
fn duplicate_names_are_rejected_in_each_record_namespace() {
    let mut texture = Vec::new();
    name(&mut texture, "tex");
    name(&mut texture, "file.tga");
    texture.extend_from_slice(&[0; 24]);
    let mut node = Vec::new();
    name(&mut node, "root");
    word(&mut node, 4);
    word(&mut node, 0);
    for record in [
        geometry(0),
        material("mat", 5, "__NOTEX__", &[], &[]),
        mesh("missing", "missing"),
        chunk(3, texture),
        transform("root", false),
        transform("root", true),
        chunk(10, node),
    ] {
        let mut bytes = record.clone();
        bytes.extend(record);
        let error = parse_hgm(&bytes).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidReference);
        assert_eq!(error.field, "duplicate name");
    }
}

#[test]
fn missing_mesh_material_geometry_resource_and_scene_targets_are_rejected() {
    let cases = [mesh("missing", "missing"), material("mat", 1, "missing", &[], &[]), scene("missing", "mesh", 2)];
    for bytes in cases {
        assert_eq!(parse_hgm(&bytes).unwrap_err().kind, ErrorKind::InvalidReference);
    }
    let mut bytes = material("mat", 0, "__NOTEX__", &[], &[]);
    bytes.extend(mesh("mat", "missing"));
    assert_eq!(parse_hgm(&bytes).unwrap_err().field, "mesh geometry reference");
    let mut bytes = geometry(0);
    bytes.extend(mesh("missing", "geo"));
    assert_eq!(parse_hgm(&bytes).unwrap_err().field, "mesh material reference");
}

#[test]
fn unused_materials_and_scene_bones_outside_palettes_remain_valid() {
    let mut bytes = complete();
    bytes.extend(material("lambert1", 1, "__NOTEX__", &[], &[]));
    bytes.extend(transform("bone", true));
    let mut node = Vec::new();
    name(&mut node, "bone");
    word(&mut node, 11);
    word(&mut node, 0);
    bytes.extend(chunk(10, node));
    let hgm = parse_hgm(&bytes).unwrap();
    assert_eq!(hgm.materials.len(), 2);
    assert_eq!(
        hgm.transforms[1].bind_tail,
        Some([10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 19.0, 20.0, 21.0])
    );
}

#[test]
fn skipped_geometry_retains_payload_and_cannot_supply_selected_vertices() {
    let mut payload = Vec::new();
    name(&mut payload, "geo");
    payload.extend_from_slice(&[0; 20]);
    word(&mut payload, 1);
    word(&mut payload, 7);
    payload.extend_from_slice(&[9, 8, 7]);
    let bytes = chunk(0, payload);
    let hgm = parse_hgm(&bytes).unwrap();
    assert!(matches!(hgm.geometries[0].data, GeometryData::Skipped(&[9, 8, 7])));
    assert_eq!(hgm.geometries[0].selected_vertices().unwrap_err().kind, ErrorKind::Unsupported);
}

#[test]
fn unbounded_counts_short_headers_and_unterminated_names_are_rejected() {
    assert_eq!(parse_hgm(&[0; 7]).unwrap_err().kind, ErrorKind::Truncated);
    assert_eq!(parse_hgm(&[0, 0, 0, 0, 7, 0, 0, 0]).unwrap_err().kind, ErrorKind::InvalidLength);
    assert_eq!(parse_hgm(&chunk(4, vec![b'x'; 4])).unwrap_err().kind, ErrorKind::Truncated);
    let mut payload = Vec::new();
    name(&mut payload, "root");
    word(&mut payload, 4);
    word(&mut payload, u32::MAX);
    assert_eq!(parse_hgm(&chunk(10, payload)).unwrap_err().kind, ErrorKind::InvalidLength);
}

#[test]
fn scene_depth_is_bounded_before_stack_growth() {
    let mut payload = Vec::new();
    for depth in 0..=257 {
        name(&mut payload, &format!("n{depth}"));
        word(&mut payload, 4);
        word(&mut payload, u32::from(depth != 257));
    }
    let error = parse_hgm(&chunk(10, payload)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidLength);
    assert_eq!(error.field, "scene depth");
}

#[test]
fn duplicate_palette_entries_and_shared_transform_bone_names_are_rejected() {
    let bytes = material("mat", 3, "__NOTEX__", &["bone", "bone"], &[]);
    assert_eq!(parse_hgm(&bytes).unwrap_err().field, "duplicate bone name");
    let mut bytes = transform("bone", false);
    bytes.extend(transform("bone", true));
    assert_eq!(parse_hgm(&bytes).unwrap_err().field, "duplicate name");
}

#[test]
fn local_bones_resolve_without_reordering_material_palette() {
    let mut bytes = material("mat", 4, "__NOTEX__", &["second", "first"], &[]);
    bytes.extend(transform("first", true));
    bytes.extend(transform("second", true));
    let hgm = parse_hgm(&bytes).unwrap();
    assert_eq!(hgm.materials[0].bone_indices, [Some(1), Some(0)]);
}

#[test]
fn short_bind_tail_and_extra_record_bytes_are_not_ignored() {
    let mut bytes = transform("bone", true);
    bytes.pop();
    let size = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    let error = parse_hgm(&bytes).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Truncated);
    assert_eq!(error.field, "bone bind tail");
    let mut bytes = transform("root", false);
    bytes.push(0);
    let size = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    assert_eq!(parse_hgm(&bytes).unwrap_err().field, "unconsumed payload");
}
