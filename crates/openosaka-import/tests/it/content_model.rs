use crate::common::base_content;
use openosaka_content::model::{NodeReference, PrimitiveMode, ShaderKind, decode_glb_model};
use openosaka_content::vertex_layout;
use openosaka_content::{ContentError, ContentStore};
use openosaka_core::math::{bind_matrix, local_matrix, multiply};
use openosaka_import::original::hgm::{GeometryData, Hgm, NodeReference as HgmNodeRef, parse_hgm_with_texture_imports};
use openosaka_import::source::SourcePacks;
use openosaka_import::source::catalog::PACKS;
use openosaka_testkit::original;
use serde_json::json;
use std::sync::LazyLock;

static SOURCE: LazyLock<SourcePacks> = LazyLock::new(|| {
    let files: Vec<&str> = PACKS.iter().filter(|p| p.file.starts_with("model/model")).map(|p| p.file).collect();
    SourcePacks::load(&original(), &files).expect("load model packs")
});

fn parse_source_hgm(name: &str) -> Hgm<'static> {
    let osaka_bytes = SOURCE.model("OSAKA").expect("OSAKA").2;
    let osaka = parse_hgm_with_texture_imports(osaka_bytes, &[]).expect("parse OSAKA");
    let imports: Vec<&str> = osaka.textures.iter().map(|t| t.name).collect();
    let bytes = SOURCE.model(name).expect("model").2;
    parse_hgm_with_texture_imports(bytes, &imports).expect("parse model")
}

fn f32_at(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn rest_globals_hgm(hgm: &Hgm<'_>) -> Vec<[f32; 16]> {
    let mut globals = vec![[0.0f32; 16]; hgm.transforms.len()];
    for node in &hgm.nodes {
        let HgmNodeRef::Transform(t) = node.reference else {
            continue;
        };
        let local = local_matrix(&hgm.transforms[t].scalars);
        globals[t] = match node.parent.map(|p| hgm.nodes[p].reference) {
            Some(HgmNodeRef::Transform(p)) => multiply(&local, &globals[p]),
            _ => local,
        };
    }
    globals
}

fn rest_globals_asset(model: &openosaka_content::model::ModelAsset) -> Vec<[f32; 16]> {
    let mut globals = vec![[0.0f32; 16]; model.transforms.len()];
    for node in &model.nodes {
        let NodeReference::Transform(t) = node.reference else {
            continue;
        };
        let local = local_matrix(&model.transforms[t].scalars);
        globals[t] = match node.parent.map(|p| model.nodes[p].reference) {
            Some(NodeReference::Transform(p)) => multiply(&local, &globals[p]),
            _ => local,
        };
    }
    globals
}

fn decode_descriptor_groups(descriptor: &[u8]) -> Vec<Vec<u32>> {
    let mut groups = vec![Vec::new()];
    for word in descriptor.as_chunks::<4>().0 {
        let val = u32::from_le_bytes(*word);
        if val == u32::MAX {
            groups.push(Vec::new());
        } else {
            groups.last_mut().unwrap().push(val);
        }
    }
    assert!(groups.pop().unwrap().is_empty());
    groups
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn all_41_models_round_trip_hierarchy_transforms_materials_and_skin_bytes() {
    let store = ContentStore::open(base_content()).expect("open base content");
    let listed = store.list_prefix("models/");
    assert_eq!(listed.len(), 43, "corpus has 43 HGM models");

    let osaka_hgm = parse_source_hgm("OSAKA");
    let osaka_hgm_globals = rest_globals_hgm(&osaka_hgm);
    let osaka_asset = store.load_model("OSAKA").expect("load OSAKA");
    let osaka_asset_globals = rest_globals_asset(&osaka_asset);

    let mut total_skinned_vertices = 0usize;
    let mut total_cloth_models = 0usize;

    for logical in listed {
        let name = logical.strip_prefix("models/").unwrap();
        let hgm = parse_source_hgm(name);
        let asset = store.load_model(name).unwrap_or_else(|e| panic!("{name}: {e}"));

        assert_eq!(asset.name, name);
        assert_eq!(asset.roots, hgm.roots, "{name}: roots");
        assert_eq!(asset.nodes.len(), hgm.nodes.len(), "{name}: node count");
        assert_eq!(asset.transforms.len(), hgm.transforms.len(), "{name}: transform count");

        for (i, (got, want)) in asset.nodes.iter().zip(&hgm.nodes).enumerate() {
            assert_eq!(got.name, want.name, "{name} node {i}: name");
            assert_eq!(got.parent, want.parent, "{name} node {i}: parent");
            assert_eq!(got.children, want.children, "{name} node {i}: children");
            match (got.reference, want.reference) {
                (NodeReference::Transform(a), HgmNodeRef::Transform(b)) => {
                    assert_eq!(a, b, "{name} node {i}: transform ref");
                }
                (NodeReference::Mesh(a), HgmNodeRef::Mesh(b)) => {
                    assert_eq!(a, b, "{name} node {i}: mesh ref");
                }
                other => panic!("{name} node {i}: reference mismatch {other:?}"),
            }
        }

        for (i, (got, want)) in asset.transforms.iter().zip(&hgm.transforms).enumerate() {
            assert_eq!(got.name, want.name, "{name} transform {i}: name");
            assert_eq!(got.attribute, want.attribute, "{name} transform {i}: attribute");
            assert_eq!(
                got.scalars.map(f32::to_bits),
                want.scalars.map(f32::to_bits),
                "{name} transform {i}: scalars bits"
            );
            assert_eq!(
                got.bind_tail.map(|t| t.map(f32::to_bits)),
                want.bind_tail.map(|t| t.map(f32::to_bits)),
                "{name} transform {i}: bind_tail bits"
            );
        }

        assert_eq!(asset.materials.len(), hgm.materials.len(), "{name}: material count");
        for (i, (got, want)) in asset.materials.iter().zip(&hgm.materials).enumerate() {
            assert_eq!(got.name, want.name, "{name} material {i}: name");
            assert_eq!(got.source_type, want.material_type, "{name} material {i}: source_type");
            assert_eq!(got.rgba.map(f32::to_bits), want.rgba.map(f32::to_bits), "{name} material {i}: rgba bits");
            assert_eq!(
                got.extra.map(|e| e.map(f32::to_bits)),
                want.extra.map(|e| e.map(f32::to_bits)),
                "{name} material {i}: extra bits"
            );
            assert_eq!(
                got.texture_name.is_none(),
                want.resource == "__NOTEX__",
                "{name} material {i}: texture presence"
            );
            assert_eq!(got.source_resource, want.resource, "{name} material {i}: source resource");
            if !want.bone_names.is_empty() {
                assert_eq!(got.bone_names, want.bone_names, "{name} material {i}: palette order");
            }
            match (&got.cloth, want.dynamic_descriptor) {
                (Some(cloth), Some(desc)) => {
                    total_cloth_models += 1;
                    assert_eq!(cloth.kind, want.material_type);
                    assert_eq!(cloth.dynamics_bone, "DynamicsBone");
                    assert_eq!(cloth.groups, decode_descriptor_groups(desc), "{name} material {i}: cloth groups");
                    assert_eq!(got.shader, ShaderKind::Dynamic);
                }
                (None, None) => {}
                other => panic!("{name} material {i}: cloth mismatch {other:?}"),
            }
        }
        assert_eq!(asset.textures.len(), hgm.textures.len(), "{name}: texture record count");
        for (got, want) in asset.textures.iter().zip(&hgm.textures) {
            assert_eq!((got.name.as_str(), got.filename.as_str(), got.fields), (want.name, want.filename, want.fields));
            assert!(got.logical.is_some(), "{name}/{}: logical texture", want.name);
        }

        let hgm_globals = rest_globals_hgm(&hgm);
        let asset_globals = rest_globals_asset(&asset);

        assert_eq!(asset.meshes.len(), hgm.meshes.len(), "{name}: mesh count");
        for (m_idx, (got_mesh, want_mesh)) in asset.meshes.iter().zip(&hgm.meshes).enumerate() {
            assert_eq!(got_mesh.name, want_mesh.name, "{name} mesh {m_idx}: name");
            assert_eq!(got_mesh.submeshes.len(), want_mesh.submeshes.len(), "{name} mesh {m_idx}: submesh count");
            for (s_idx, (got_sub, want_sub)) in got_mesh.submeshes.iter().zip(&want_mesh.submeshes).enumerate() {
                assert_eq!(got_sub.material_index, want_sub.material_index);
                let got_geom = &asset.geometries[got_sub.geometry_index];
                let want_geom = &hgm.geometries[want_sub.geometry_index];
                let GeometryData::Vertices { vertex_count, vertex_bytes: want_vbytes, streams } = &want_geom.data
                else {
                    panic!("{name}: skipped geometry");
                };
                let [want_stream] = streams.as_slice() else {
                    panic!("{name}: expected single index stream");
                };

                assert_eq!(got_geom.name, want_geom.name, "{name} mesh {m_idx}: source geometry name");
                assert_eq!(got_sub.geometry_index, want_sub.geometry_index);
                assert_eq!(got_geom.mode, PrimitiveMode::TriangleStrip);
                assert_eq!(got_geom.vertex_count, *vertex_count);
                assert_eq!(got_geom.index_bytes, want_stream.index_bytes);
                assert_eq!(got_geom.mask, want_geom.mask);
                assert_eq!(got_geom.stride as usize, want_geom.stride.unwrap());

                let layout = vertex_layout(got_geom.mask, got_geom.stride as usize).unwrap();
                let got_mat = &asset.materials[got_sub.material_index];
                let want_mat = &hgm.materials[want_sub.material_index];

                if let Some((weights_at, lanes)) = layout.weights {
                    let selectors_at = layout.selectors.unwrap();
                    assert!(
                        got_mat.bone_names.len() <= 28,
                        "{name}/{}: palette has {} > 28 joints",
                        got_mat.name,
                        got_mat.bone_names.len()
                    );

                    // Build palettes for both HGM and ModelAsset (resolving external bones from OSAKA).
                    let hgm_palette: Vec<[f32; 16]> = want_mat
                        .bone_names
                        .iter()
                        .map(|&bname| {
                            if let Some((t_idx, t)) = hgm
                                .transforms
                                .iter()
                                .enumerate()
                                .find(|(_, t)| t.name == bname && t.bind_tail.is_some())
                            {
                                multiply(&bind_matrix(&t.bind_tail.unwrap()), &hgm_globals[t_idx])
                            } else {
                                let (t_idx, t) = osaka_hgm
                                    .transforms
                                    .iter()
                                    .enumerate()
                                    .find(|(_, t)| t.name == bname && t.bind_tail.is_some())
                                    .unwrap();
                                multiply(&bind_matrix(&t.bind_tail.unwrap()), &osaka_hgm_globals[t_idx])
                            }
                        })
                        .collect();

                    let asset_palette: Vec<[f32; 16]> = got_mat
                        .bone_names
                        .iter()
                        .map(|bname| {
                            if let Some((t_idx, t)) = asset
                                .transforms
                                .iter()
                                .enumerate()
                                .find(|(_, t)| t.name == *bname && t.bind_tail.is_some())
                            {
                                multiply(&bind_matrix(&t.bind_tail.unwrap()), &asset_globals[t_idx])
                            } else {
                                let (t_idx, t) = osaka_asset
                                    .transforms
                                    .iter()
                                    .enumerate()
                                    .find(|(_, t)| t.name == *bname && t.bind_tail.is_some())
                                    .unwrap();
                                multiply(&bind_matrix(&t.bind_tail.unwrap()), &osaka_asset_globals[t_idx])
                            }
                        })
                        .collect();

                    for (v_idx, (got_v, want_v)) in got_geom
                        .vertex_bytes
                        .chunks_exact(layout.stride)
                        .zip(want_vbytes.chunks_exact(layout.stride))
                        .enumerate()
                    {
                        // Position, normal, UV, and weights match bit-for-bit.
                        assert_eq!(
                            &got_v[layout.position..layout.position + 12],
                            &want_v[layout.position..layout.position + 12],
                            "{name} mesh {m_idx} sub {s_idx} v {v_idx}: position"
                        );
                        assert_eq!(
                            &got_v[layout.normal..layout.normal + 12],
                            &want_v[layout.normal..layout.normal + 12],
                            "{name} mesh {m_idx} sub {s_idx} v {v_idx}: normal"
                        );
                        assert_eq!(
                            &got_v[layout.uv..layout.uv + 8],
                            &want_v[layout.uv..layout.uv + 8],
                            "{name} mesh {m_idx} sub {s_idx} v {v_idx}: uv"
                        );
                        let w_bytes = 4 * usize::from(lanes);
                        assert_eq!(
                            &got_v[weights_at..weights_at + w_bytes],
                            &want_v[weights_at..weights_at + w_bytes],
                            "{name} mesh {m_idx} sub {s_idx} v {v_idx}: weights"
                        );

                        let p = [
                            f32_at(got_v, layout.position),
                            f32_at(got_v, layout.position + 4),
                            f32_at(got_v, layout.position + 8),
                        ];
                        let row = |m: &[f32; 16], r: usize| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
                        let mut got_pos = [0.0f32; 3];
                        let mut want_pos = [0.0f32; 3];

                        for lane in 0..usize::from(lanes) {
                            let w = f32_at(got_v, weights_at + 4 * lane);
                            let got_sel = f32_at(got_v, selectors_at + 4 * lane) as u32;
                            let want_sel = f32_at(want_v, selectors_at + 4 * lane) as u32;
                            let got_slot = (got_sel / 3) as usize;
                            let want_slot = (want_sel / 3) as usize;
                            if w != 0.0 {
                                assert_eq!(
                                    got_mat.bone_names[got_slot], want_mat.bone_names[want_slot],
                                    "{name} v {v_idx} lane {lane}: bone name"
                                );
                                for r in 0..3 {
                                    got_pos[r] += row(&asset_palette[got_slot], r) * w;
                                    want_pos[r] += row(&hgm_palette[want_slot], r) * w;
                                }
                            } else {
                                assert_eq!(got_sel, want_sel, "{name} v {v_idx} lane {lane}: zero weight selector");
                            }
                        }
                        // With the source palette order, the whole skinned vertex (unused selector lanes included)
                        // is the source bytes.
                        assert_eq!(got_v, want_v, "{name} mesh {m_idx} sub {s_idx} v {v_idx}: skinned vertex bytes");
                        for r in 0..3 {
                            let err = (got_pos[r] - want_pos[r]).abs();
                            assert!(
                                err <= 1e-5,
                                "{name} v {v_idx} axis {r}: got {} vs want {} (err {err})",
                                got_pos[r],
                                want_pos[r]
                            );
                        }
                        total_skinned_vertices += 1;
                    }
                } else {
                    // Static and Room vertex buffers are bit-for-bit identical.
                    assert_eq!(
                        got_geom.vertex_bytes, *want_vbytes,
                        "{name} mesh {m_idx} sub {s_idx}: static/room vertex bytes"
                    );
                }
            }
        }
    }
    assert!(total_skinned_vertices > 0);
    assert_eq!(total_cloth_models, 6);
}

#[test]
fn rejects_primitive_with_more_than_28_joints() {
    // Build a synthetic GLB with 29 joints in skins[0].joints and 8 vertices referencing all 29 joints with weight > 0.
    let joint_count = 29usize;
    let vertex_count = 8usize;
    let mut bin = Vec::<u8>::new();
    let push_aligned = |bin: &mut Vec<u8>, data: &[u8]| -> (usize, usize) {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(data);
        (offset, data.len())
    };

    let pos_bytes: Vec<u8> = (0..vertex_count * 3).flat_map(|i| (i as f32).to_le_bytes()).collect();
    let norm_bytes: Vec<u8> = (0..vertex_count).flat_map(|_| [0.0f32, 1.0, 0.0]).flat_map(f32::to_le_bytes).collect();
    let uv_bytes: Vec<u8> = (0..vertex_count * 2).flat_map(|_| 0.0f32.to_le_bytes()).collect();
    let idx_bytes: Vec<u8> = (0..vertex_count as u16).flat_map(u16::to_le_bytes).collect();

    // 8 vertices * 4 lanes = 32 lanes, covering joints 0..29 with weight 0.25.
    let mut joints_bytes = Vec::new();
    let mut weights_bytes = Vec::new();
    for v in 0..vertex_count {
        for lane in 0..4 {
            let j = ((v * 4 + lane) % joint_count) as u16;
            joints_bytes.extend_from_slice(&j.to_le_bytes());
            weights_bytes.extend_from_slice(&0.25f32.to_le_bytes());
        }
    }

    let mut ibm_bytes = Vec::new();
    let ident: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    for _ in 0..joint_count {
        for f in ident {
            ibm_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }

    let (pos_off, pos_len) = push_aligned(&mut bin, &pos_bytes);
    let (norm_off, norm_len) = push_aligned(&mut bin, &norm_bytes);
    let (uv_off, uv_len) = push_aligned(&mut bin, &uv_bytes);
    let (idx_off, idx_len) = push_aligned(&mut bin, &idx_bytes);
    let (j_off, j_len) = push_aligned(&mut bin, &joints_bytes);
    let (w_off, w_len) = push_aligned(&mut bin, &weights_bytes);
    let (ibm_off, ibm_len) = push_aligned(&mut bin, &ibm_bytes);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let mut nodes: Vec<serde_json::Value> = (0..joint_count)
        .map(|i| {
            json!({
                "name": format!("bone_{i}"),
                "extras": { "openosaka": { "attribute": 1, "visible": true, "rest": [0.0,0.0,0.0, 0.0,0.0,0.0, 1.0,1.0,1.0] } }
            })
        })
        .collect();
    nodes.push(json!({
        "name": "testShape",
        "mesh": 0,
        "skin": 0,
        "extras": { "openosaka": { "attribute": 2, "visible": true } }
    }));
    nodes[0]["children"] = json!([joint_count]);

    let root = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "name": "TOO_MANY_JOINTS", "nodes": (0..joint_count).collect::<Vec<_>>() }],
        "nodes": nodes,
        "skins": [{
            "name": "TOO_MANY_JOINTS",
            "joints": (0..joint_count).collect::<Vec<_>>(),
            "inverseBindMatrices": 6
        }],
        "materials": [{
            "name": "skinMat",
            "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] },
            "extras": { "openosaka": { "shader": "skinned", "source_type": 4, "transparency": 0.0 } }
        }],
        "meshes": [{
            "name": "testShape",
            "primitives": [{
                "mode": 5,
                "indices": 3,
                "material": 0,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "JOINTS_0": 4, "WEIGHTS_0": 5 },
                "extras": { "openosaka": { "influences": 4 } }
            }]
        }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": pos_off, "byteLength": pos_len },
            { "buffer": 0, "byteOffset": norm_off, "byteLength": norm_len },
            { "buffer": 0, "byteOffset": uv_off, "byteLength": uv_len },
            { "buffer": 0, "byteOffset": idx_off, "byteLength": idx_len },
            { "buffer": 0, "byteOffset": j_off, "byteLength": j_len },
            { "buffer": 0, "byteOffset": w_off, "byteLength": w_len },
            { "buffer": 0, "byteOffset": ibm_off, "byteLength": ibm_len }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": vertex_count, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": vertex_count, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": vertex_count, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": vertex_count, "type": "SCALAR" },
            { "bufferView": 4, "componentType": 5123, "count": vertex_count, "type": "VEC4" },
            { "bufferView": 5, "componentType": 5126, "count": vertex_count, "type": "VEC4" },
            { "bufferView": 6, "componentType": 5126, "count": joint_count, "type": "MAT4" }
        ]
    });

    let mut json_bytes = serde_json::to_vec(&root).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);

    let err =
        decode_glb_model("TOO_MANY_JOINTS", &glb).expect_err("29 joints in one primitive must fail with Contract");
    assert!(
        matches!(&err, ContentError::Contract(msg) if msg.contains("TOO_MANY_JOINTS") && msg.contains("28")),
        "unexpected error: {err:?}"
    );
}
