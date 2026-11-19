//! Pins the code constants and asset derivations that replaced fixture-measured `SceneSetup` fields to
//! the qualified `queue-v34`/`queue-v35` captures.

use super::*;
use crate::scene::queue::source_material_owner;
use crate::scene::reference::inputs::parse_float_array;
use crate::scene::reference::state::parse_camera_rows;
use crate::scene::setup::{source_camera_config, source_camera_initial};

const PROFILES: [&str; 2] = ["queue-v34", "queue-v35"];
/// Uninitialised `+0x40` of the skinned material clones (Wine debug-heap fill); not a derivable value.
const HEAP_FILL: u32 = 0xBAAD_F00D;

fn fixture(profile: &str) -> ReferenceInputs {
    let dir = openosaka_testkit::runtime().join("source-fixtures").join(profile);
    ReferenceInputs::load(&dir).unwrap()
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn queue_policy_literals_match_every_fixture_row() {
    for profile in PROFILES {
        let inputs = fixture(profile);
        assert_eq!(inputs.queue.len(), 46, "{profile}");
        for row in &inputs.queue {
            assert_eq!(row.context_slot, QUEUE_CONTEXT_SLOT, "{profile} {}", row.source_mesh);
            assert_eq!(row.bucket_count, QUEUE_BUCKET_COUNT, "{profile} {}", row.source_mesh);
            assert_eq!(row.far.to_bits(), QUEUE_FAR.to_bits(), "{profile} {}", row.source_mesh);
        }
    }
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn clear_and_root_scale_constants_match_the_fixtures() {
    for profile in PROFILES {
        let inputs = fixture(profile);
        let clear = &inputs.clear_config;
        assert_eq!(
            (clear.flags, clear.color_argb, clear.depth.to_bits()),
            (3, CLEAR_ARGB, CLEAR_DEPTH.to_bits()),
            "{profile}"
        );
        let scales: Vec<_> = inputs
            .calls
            .iter()
            .filter(|call| {
                call.kind == "get" && call.fields.len() == 7 && call.fields[2] == "osakaRoot" && call.fields[5] != "-"
            })
            .map(|call| parse_float_array::<3>(&call.fields[5], "osakaRoot scale").unwrap())
            .collect();
        assert!(!scales.is_empty(), "{profile}");
        for scale in scales {
            assert_eq!(bits(&scale), bits(&OSAKA_ROOT_SCALE), "{profile}");
        }
    }
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn camera_constants_match_the_fixture_rows() {
    for profile in PROFILES {
        let inputs = fixture(profile);
        let (config, initial, ..) = parse_camera_rows(&inputs.camera_rows).unwrap();
        assert_eq!(format!("{config:?}"), format!("{:?}", source_camera_config()), "{profile}");
        assert_eq!(format!("{initial:?}"), format!("{:?}", source_camera_initial()), "{profile}");
    }
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn every_uv_owner_is_the_texture_constructor_default() {
    for profile in PROFILES {
        let inputs = fixture(profile);
        assert_eq!(inputs.uv.len(), 100, "{profile}");
        for uv in &inputs.uv {
            assert_eq!(bits(&uv.values), bits(&captured_texture_uv(&uv.resource)), "{profile} {}", uv.resource);
        }
    }
}

/// The loader `0045f080` forces `extra.w = 1.0`; every fixture extra tuple carries it.
#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn fixture_material_extra_has_unit_w() {
    for profile in PROFILES {
        for row in &fixture(profile).materials {
            if let Some(extra) = row.extra {
                assert_eq!(extra[3].to_bits(), 1.0_f32.to_bits(), "{profile} {}", row.source_material);
            }
        }
    }
}

/// With no measured owner, the HGM-derived material owner reproduces the fixture values.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn hgm_material_owner_reproduces_the_fixture_snapshots() {
    let assets = SceneAssets::resolve(&crate::scene::tests::store(), SELECTED_MODELS).unwrap();
    for profile in PROFILES {
        let inputs = fixture(profile);
        let mut compared = 0;
        for row in &inputs.materials {
            let mut found = false;
            for (asset_index, asset) in assets.assets.iter().enumerate() {
                let model = &asset.model;
                for mesh in &model.meshes {
                    for submesh in &mesh.submeshes {
                        let material = &model.materials[submesh.material_index];
                        let geometry = &model.geometries[submesh.geometry_index];
                        if !source_name_matches(&row.source_material, &material.name)
                            || !source_name_matches(&row.source_geometry, &geometry.name)
                        {
                            continue;
                        }
                        found = true;
                        let owner = source_material_owner(
                            material,
                            geometry,
                            assets.material_texture_has_alpha(asset_index, submesh.material_index).unwrap(),
                        );
                        let context = format!("{profile} {}/{}", row.source_material, row.source_geometry);
                        assert_eq!(bits(&owner.rgb), bits(&row.rgb), "{context} rgb");
                        assert_eq!(owner.extra.map(|e| bits(&e)), row.extra.map(|e| bits(&e)), "{context} extra");
                        assert_eq!(owner.flags, row.flags, "{context} flags");
                        if row.transparency.to_bits() != HEAP_FILL {
                            assert_eq!(
                                owner.transparency.to_bits(),
                                row.transparency.to_bits(),
                                "{context} transparency"
                            );
                        }
                        compared += 1;
                    }
                }
            }
            assert!(
                found,
                "{profile}: fixture material {}/{} not in the HGM set",
                row.source_material, row.source_geometry
            );
        }
        assert!(compared >= inputs.materials.len(), "{profile}");
    }
}
