//! Garments: a skin made of OSAKA's joints binds OSAKA's skeleton instead of bringing its own, and the explicit
//! `external_bone` flag.
use super::{Gl, convert_model, decoded, error, skinned_with, write_files};
use crate::modpack::{Scratch, write_mod};
use openosaka_content::ModelAsset;
use serde_json::{Value, json};
use std::collections::HashSet;

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn garments_with_external_bones_bind_osaka_and_unknown_bones_are_refused() {
    let scratch = Scratch::new("model-garment");
    let osaka = scratch.store().load_model("OSAKA").expect("OSAKA");
    let bones: Vec<String> =
        osaka.transforms.iter().filter(|t| t.bind_tail.is_some()).take(2).map(|t| t.name.clone()).collect();
    assert_eq!(bones.len(), 2);
    let garment = |names: [&str; 2]| {
        let mut gl = Gl::new();
        let material = gl.material("dress");
        let joints: Vec<usize> = names
            .iter()
            .map(|n| gl.node(json!({ "name": n, "extras": { "openosaka": { "external_bone": true } } })))
            .collect();
        let skin = gl.skin(&joints);
        let mesh = skinned_with(&mut gl, "Dress", material, [0, 1]);
        let node = gl.node(json!({ "name": "Dress", "mesh": mesh, "skin": skin }));
        gl.roots = [joints, vec![node]].concat();
        gl.glb()
    };
    let source = scratch.src("garment");
    write_mod(&source, "garment-mod", &[("models/PROP.glb", &garment([&bones[0], &bones[1]]))]);
    scratch.add(&source).unwrap_or_else(|e| panic!("add: {e}"));
    let store = scratch.store();
    let model = store.load_model("PROP").expect("PROP");
    assert!(model.transforms.iter().all(|t| t.bind_tail.is_none()), "a garment has no skeleton of its own");
    assert_eq!(model.materials[0].bone_names, bones);
    let assets = openosaka_scene::scene::SceneAssets::resolve(&store, &["OSAKA", "PROP"])
        .unwrap_or_else(|e| panic!("SceneAssets: {e}"));
    let prop = assets.assets.iter().position(|a| a.name == "PROP").expect("PROP asset");
    assert!(
        assets.assets[prop].material_bones[0].iter().all(|binding| assets.assets[binding.asset].name == "OSAKA"),
        "the bones are OSAKA's"
    );

    let source = scratch.src("bad-garment");
    write_mod(&source, "bad-garment", &[("models/PROP.glb", &garment([&bones[0], "NoSuchBone"]))]);
    let message = error(scratch.add(&source));
    assert!(message.contains("NoSuchBone"), "{message}");
}

/// A skinned quad over `joints` (each with the `extras.openosaka` it carries, if any), converted as the resource `name`
/// when OSAKA's skeleton has the joints `Hip` and `Spine`.
fn convert_skin(name: &str, joints: &[(&str, Option<Value>)]) -> ModelAsset {
    let mut gl = Gl::new();
    let material = gl.material("dress");
    let nodes: Vec<usize> = joints
        .iter()
        .map(|(n, extras)| match extras {
            Some(osaka) => gl.node(json!({ "name": n, "extras": { "openosaka": osaka } })),
            None => gl.node(json!({ "name": n })),
        })
        .collect();
    let skin = gl.skin(&nodes);
    let mesh = skinned_with(&mut gl, "Dress", material, [0, 1]);
    let node = gl.node(json!({ "name": "Dress", "mesh": mesh, "skin": skin }));
    gl.roots = [nodes, vec![node]].concat();
    let scratch = Scratch::new("model-skin");
    let dir = scratch.root.join("in");
    write_files(&dir, &[("m.glb", &gl.glb())]);
    let osaka: HashSet<String> = ["Hip", "Spine"].map(String::from).into();
    decoded(&convert_model(name, &dir.join("m.glb"), &osaka).unwrap_or_else(|e| panic!("convert: {e}")))
}

fn has_own_skeleton(model: &ModelAsset) -> bool {
    model.transforms.iter().any(|t| t.bind_tail.is_some())
}

#[test]
fn a_skin_of_osaka_joints_is_a_garment_without_the_flag() {
    let model = convert_skin("DRESS", &[("Hip", None), ("Spine", None)]);
    assert!(!has_own_skeleton(&model), "a garment has no skeleton of its own");
    assert_eq!(model.materials[0].bone_names, ["Hip", "Spine"], "its bones are OSAKA's");
}

#[test]
fn a_skin_with_an_unknown_joint_keeps_its_own_skeleton() {
    let model = convert_skin("DRESS", &[("Hip", None), ("Ribbon", None)]);
    assert!(has_own_skeleton(&model));
}

#[test]
fn models_osaka_with_all_its_joints_stays_a_skeleton() {
    for name in ["OSAKA", "osaka"] {
        assert!(has_own_skeleton(&convert_skin(name, &[("Hip", None), ("Spine", None)])), "{name}");
    }
}

#[test]
fn the_explicit_external_bone_flag_still_wins() {
    // Today's rule, true and Int 1 alike: flagged joints are external even when OSAKA has no joint of that name (the
    // build then refuses the unknown bone by name; the converter only normalises).
    for flag in [json!(true), json!(1)] {
        let osaka = Some(json!({ "external_bone": flag }));
        let model = convert_skin("DRESS", &[("Hip", osaka.clone()), ("Ribbon", osaka)]);
        assert!(!has_own_skeleton(&model), "{flag}");
        assert_eq!(model.materials[0].bone_names, ["Hip", "Ribbon"], "{flag}");
    }
    // A flag that is false (or 0) is no flag: the joints still follow the rule of the whole skin.
    let off = Some(json!({ "external_bone": 0 }));
    assert!(!has_own_skeleton(&convert_skin("DRESS", &[("Hip", off.clone()), ("Spine", None)])));
    assert!(has_own_skeleton(&convert_skin("DRESS", &[("Hip", off), ("Ribbon", None)])));
}
