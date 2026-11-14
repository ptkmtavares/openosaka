//! Physics of a mod's models: a prop renamed or carrying its own volumes, too many volumes, and a patch that removes a
//! geometry a descriptor names.
use super::{Env, Example, base_bytes, base_content, join_glb, run_game, split_glb};
use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
use openosaka_runtime::session::{Session, SessionConfig, SessionError};
use serde_json::{Value, json};

/// The base `CHAIR` with its first geometry renamed (`chairShape_000` -> `seatCushion`), as a modder who rebuilt the seat
/// leaves it; `physics` is the `extras.openosaka.physics` block of the mesh node `chairShape`, if any.
fn renamed_chair(physics: Option<Value>) -> Vec<u8> {
    let (mut json, bin) = split_glb(&base_bytes("models/CHAIR.glb"));
    let mut renamed = 0;
    for mesh in json["meshes"].as_array_mut().expect("meshes") {
        for primitive in mesh["primitives"].as_array_mut().expect("primitives") {
            if primitive["extras"]["openosaka"]["geometry"] == "chairShape_000" {
                primitive["extras"]["openosaka"]["geometry"] = json!("seatCushion");
                renamed += 1;
            }
        }
    }
    assert_eq!(renamed, 1, "the base CHAIR has the geometry chairShape_000");
    if let Some(physics) = physics {
        let node = json["nodes"].as_array_mut().expect("nodes").iter_mut().find(|n| n["name"] == "chairShape");
        node.expect("the mesh node chairShape")["extras"]["openosaka"]["physics"] = physics;
    }
    join_glb(&json, &bin)
}

/// Runs a session on `store` with the secondary physics on for a few ticks and returns what the collider world reports:
/// `(skipped lines, room volumes)`.
fn world_report(store: &ContentStore) -> (Vec<String>, Option<usize>) {
    let mut config = SessionConfig::new(1);
    config.visual = VisualOptions { secondary_physics: true, ..VisualOptions::default() };
    Session::with(store, &config, |session: &mut Session<'_>| -> Result<_, SessionError> {
        session.step(30)?;
        let physics = session.physics();
        Ok((physics.skipped, physics.volumes))
    })
    .expect("the session runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_chair_with_another_mesh_name_builds_and_the_game_runs_with_a_warning() {
    let base = world_report(&ContentStore::open(base_content()).expect("base content"));
    assert_eq!(base, (Vec::new(), Some(7)), "the base room: five room volumes, the kotatsu top and the chair seat");
    let env = Env::new("renamed-chair");
    let example = Example { id: "chair-mod", files: vec![("models/CHAIR.glb".into(), renamed_chair(None))] };
    env.install(&example);
    let store = env.store();
    assert_eq!(store.mods().len(), 1);
    // The base descriptor of CHAIR names `chairShape_000`; the mod's chair has no such geometry. The world builds with the
    // mod (no base-only fallback: the line names the mod), drops that one volume and keeps the other six.
    let (skipped, volumes) = world_report(&store);
    assert_eq!(
        skipped,
        ["warning: chair-mod/CHAIR: collider volume chairShape_000 skipped: its mesh is missing from the scene"]
    );
    assert_eq!(volumes, Some(6));
    run_game(&store, 120);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_prop_with_its_own_volume_is_in_the_collider_world() {
    // The same renamed chair, now carrying its own physics: its mesh node says its geometries are room volumes. It replaces the
    // base entry of CHAIR, so nothing is looked up by a base name and nothing is skipped.
    let env = Env::new("chair-volume");
    let physics = json!({ "volume": { "top": 6.0 } });
    env.install(&Example {
        id: "chair-volume",
        files: vec![("models/CHAIR.glb".into(), renamed_chair(Some(physics)))],
    });
    let store = env.store();
    let model = store.load_model("CHAIR").expect("the mod's CHAIR");
    let own = model.physics.as_ref().expect("the model carries its physics");
    assert_eq!(own.volumes.len(), 2, "both geometries of the mesh node: {:?}", own.volumes);
    assert!(own.volumes.iter().any(|volume| volume.geometry == "seatCushion"));
    let (skipped, volumes) = world_report(&store);
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(volumes, Some(5 + 1 + 2), "the room, the kotatsu and the chair's own two volumes");
    run_game(&store, 120);
}

/// The base `CHAIR` whose mesh `chairShape` has `count` primitives (copies of the first), geometries `vol_000`.., and the volume
/// block `"whole"` on its mesh node: `count` volumes of one model.
fn chair_with_volumes(count: usize) -> Vec<u8> {
    let (mut json, bin) = split_glb(&base_bytes("models/CHAIR.glb"));
    let mesh = json["meshes"].as_array_mut().expect("meshes").iter_mut().find(|m| m["name"] == "chairShape");
    let primitives = &mut mesh.expect("the mesh chairShape")["primitives"];
    let first = primitives[0].clone();
    *primitives = Value::Array(
        (0..count)
            .map(|i| {
                let mut copy = first.clone();
                copy["extras"]["openosaka"]["geometry"] = json!(format!("vol_{i:03}"));
                copy
            })
            .collect(),
    );
    let node = json["nodes"].as_array_mut().expect("nodes").iter_mut().find(|n| n["name"] == "chairShape");
    node.expect("the mesh node chairShape")["extras"]["openosaka"]["physics"] = json!({ "volume": "whole" });
    join_glb(&json, &bin)
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn volumes_past_what_the_world_holds_are_skipped_with_a_warning() {
    // 64 volumes of one model fit the descriptor, but with the room's and the kotatsu's the world would hold 70.
    let env = Env::new("many-volumes");
    env.install(&Example { id: "many-volumes", files: vec![("models/CHAIR.glb".into(), chair_with_volumes(64))] });
    let store = env.store();
    let (skipped, volumes) = world_report(&store);
    assert_eq!(volumes, Some(64), "the world holds 64 volumes");
    assert_eq!(skipped.len(), 70 - 64, "{skipped:?}");
    assert!(
        skipped.iter().all(|line| line.starts_with("warning: ") && line.contains("too many volumes")),
        "{skipped:?}"
    );
    run_game(&store, 60);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_later_mesh_patch_that_removes_a_geometry_a_mod_model_names_is_a_contract_error() {
    // The physics of a model is validated on the model as the loader assembles it, after the patches of every layer: a patch
    // that renames the geometry the lower layer's descriptor refers to is refused with the name, not left to fail the world.
    let env = Env::new("patched-volume");
    let physics = json!({ "volume": { "top": 6.0 } });
    env.install(&Example { id: "a-chair", files: vec![("models/CHAIR.glb".into(), renamed_chair(Some(physics)))] });
    let (mut json, bin) = split_glb(&renamed_chair(None));
    for mesh in json["meshes"].as_array_mut().expect("meshes") {
        for primitive in mesh["primitives"].as_array_mut().expect("primitives") {
            if primitive["extras"]["openosaka"]["geometry"] == "seatCushion" {
                primitive["extras"]["openosaka"]["geometry"] = json!("seatBetter");
            }
        }
    }
    let patch = Example { id: "b-patch", files: vec![("models/CHAIR.meshes.glb".into(), join_glb(&json, &bin))] };
    patch.write(&env.src(patch.id));
    match env.add(&env.src(patch.id)) {
        Err(error) => assert!(error.to_string().contains("seatCushion"), "{error}"),
        Ok(_) => {
            let error = env.store().load_model("CHAIR").expect_err("the merged model breaks its descriptor");
            assert!(error.to_string().contains("seatCushion"), "{error}");
        }
    }
}
