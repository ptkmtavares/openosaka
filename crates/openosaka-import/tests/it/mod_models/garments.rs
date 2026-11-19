//! Garments: a skin made of OSAKA's joints binds OSAKA's skeleton instead of bringing its own, and the explicit
//! `external_bone` flag.
use crate::support::mod_models::{Gl, decoded, skinned_with};
use crate::support::modpack::Scratch;
use crate::support::modpack::write_files;
use openosaka_content::ModelAsset;
use openosaka_import::modpack::convert_model;
use serde_json::{Value, json};
use std::collections::HashSet;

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

/// A joint's name and the `extras.openosaka` it carries, if any.
type Joint = (&'static str, Option<Value>);

/// A case of [`check`]: its label, the resource name, the joints and whether the model keeps its own skeleton.
type Case = (&'static str, &'static str, Vec<Joint>, bool);

/// `joints` converted as `name`: whether the model keeps its own skeleton. Without one, its bones are the joints
/// (OSAKA's).
fn check(case: &str, name: &str, joints: &[(&str, Option<Value>)], own_skeleton: bool) {
    let model = convert_skin(name, joints);
    assert_eq!(has_own_skeleton(&model), own_skeleton, "{case}");
    if !own_skeleton {
        let bones: Vec<&str> = joints.iter().map(|(joint, _)| *joint).collect();
        assert_eq!(model.materials[0].bone_names, bones, "{case}: a garment's bones are OSAKA's");
    }
}

#[test]
fn a_skin_binds_osaka_or_brings_its_own_skeleton() {
    // A flagged joint is external even when OSAKA has no joint of that name (the build then refuses the unknown
    // bone by name; the converter only normalises). `true` and Int 1 alike; false and 0 are no flag.
    let flagged = |flag: Value| Some(json!({ "external_bone": flag }));
    let (hip, spine, ribbon) = (("Hip", None), ("Spine", None), ("Ribbon", None));
    let cases: [Case; 8] = [
        ("OSAKA's joints", "DRESS", vec![hip.clone(), spine.clone()], false),
        ("an unknown joint", "DRESS", vec![hip.clone(), ribbon.clone()], true),
        ("OSAKA itself", "OSAKA", vec![hip.clone(), spine.clone()], true),
        ("OSAKA in lower case", "osaka", vec![hip.clone(), spine.clone()], true),
        ("flag true", "DRESS", vec![("Hip", flagged(json!(true))), ("Ribbon", flagged(json!(true)))], false),
        ("flag 1", "DRESS", vec![("Hip", flagged(json!(1))), ("Ribbon", flagged(json!(1)))], false),
        ("flag 0 on OSAKA's joints", "DRESS", vec![("Hip", flagged(json!(0))), spine], false),
        ("flag 0 beside an unknown joint", "DRESS", vec![("Hip", flagged(json!(0))), ribbon], true),
    ];
    for (case, name, joints, own_skeleton) in &cases {
        check(case, name, joints, *own_skeleton);
    }
}
