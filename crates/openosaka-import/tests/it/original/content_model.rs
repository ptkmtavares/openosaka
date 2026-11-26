//! Imported models against the original game.
use crate::support::base_content;
use openosaka_content::ContentStore;
use openosaka_content::model::{NodeReference, PrimitiveMode, ShaderKind};
use openosaka_content::vertex_layout;
use openosaka_core::math::{bind_matrix, local_matrix, multiply};
use openosaka_import::original::hgm::{GeometryData, Hgm, NodeReference as HgmNodeRef, parse_hgm_with_texture_imports};
use openosaka_import::source::SourcePacks;
use openosaka_import::source::catalog::PACKS;
use openosaka_testkit::original;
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
    openosaka_core::bytes::ByteReader::new(&bytes[offset..]).f32_le().unwrap()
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
    let store = ContentStore::open(&base_content()).expect("open base content");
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
