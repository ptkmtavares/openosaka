//! Hostile input: malformed, truncated, oversized or over-budget model files are refused with a message and never panic.
use super::{Gl, Prim, convert_glb, convert_json, error, prop, write_files};
use crate::modpack::Scratch;
use openosaka_import::modpack::convert_model;
use serde_json::{Value, json};
use std::collections::HashSet;

#[test]
fn malformed_gltf_is_refused_with_a_message() {
    #[expect(clippy::type_complexity, reason = "a table of (case name, glTF mutation, expected message)")]
    let cases: Vec<(&str, Box<dyn Fn(&mut Value)>, &str)> = vec![
        ("mode points", Box::new(|j| j["meshes"][0]["primitives"][0]["mode"] = json!(0)), "mode"),
        ("mode fan", Box::new(|j| j["meshes"][0]["primitives"][0]["mode"] = json!(6)), "mode"),
        ("index count not a multiple of 3", Box::new(|j| j["accessors"][3]["count"] = json!(5)), "multiple of 3"),
        ("accessor past the view", Box::new(|j| j["accessors"][0]["count"] = json!(1_000)), "bufferView"),
        ("accessor count huge", Box::new(|j| j["accessors"][0]["count"] = json!(70_000)), "65535"),
        (
            "accessor without view",
            Box::new(|j| {
                j["accessors"][0].as_object_mut().expect("object").remove("bufferView");
            }),
            "bufferView",
        ),
        ("sparse accessor", Box::new(|j| j["accessors"][0]["sparse"] = json!({ "count": 1 })), "sparse"),
        ("missing buffer", Box::new(|j| j["bufferViews"][0]["buffer"] = json!(3)), "buffer"),
        ("negative stride", Box::new(|j| j["bufferViews"][0]["byteStride"] = json!(1)), "byteStride"),
        ("huge offset", Box::new(|j| j["bufferViews"][0]["byteOffset"] = json!(u64::MAX)), "bufferView"),
        ("huge byteLength", Box::new(|j| j["bufferViews"][0]["byteLength"] = json!(u64::MAX)), "bufferView"),
        (
            "second uv set",
            Box::new(|j| {
                j["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0, "texCoord": 1 })
            }),
            "TEXCOORD_0",
        ),
        (
            "texture index out of range",
            Box::new(|j| j["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 9 })),
            "texture",
        ),
        (
            "no POSITION",
            Box::new(|j| {
                j["meshes"][0]["primitives"][0]["attributes"].as_object_mut().expect("object").remove("POSITION");
            }),
            "POSITION",
        ),
        ("material out of range", Box::new(|j| j["meshes"][0]["primitives"][0]["material"] = json!(7)), "material"),
        (
            "node cycle",
            Box::new(|j| {
                j["nodes"] = json!([{ "name": "a", "children": [1] }, { "name": "b", "children": [0] }]);
                j["scenes"] = json!([{ "nodes": [0] }]);
            }),
            "cycle",
        ),
        (
            "two parents",
            Box::new(|j| {
                j["nodes"] =
                    json!([{ "name": "a", "children": [2] }, { "name": "b", "children": [2] }, { "name": "c" }]);
                j["scenes"] = json!([{ "nodes": [0, 1] }]);
            }),
            "parents",
        ),
        ("child out of range", Box::new(|j| j["nodes"][0]["children"] = json!([99])), "child"),
        ("scene node out of range", Box::new(|j| j["scenes"] = json!([{ "nodes": [99] }])), "scene"),
        ("mesh out of range", Box::new(|j| j["nodes"][0]["mesh"] = json!(9)), "mesh"),
        ("not version 2", Box::new(|j| j["asset"]["version"] = json!("1.0")), "version"),
        (
            "draco required",
            Box::new(|j| j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"])),
            "KHR_draco_mesh_compression",
        ),
        ("non finite rotation", Box::new(|j| j["nodes"][0]["rotation"] = json!([0.0, 0.0, 0.0, 0.0])), "rotation"),
        ("scale beyond f32", Box::new(|j| j["nodes"][0]["scale"] = json!([1e39, 1.0, 1.0])), "finite"),
    ];
    for (what, edit, needle) in &cases {
        let result = convert_json(edit);
        let message = result.expect_err(what).to_string();
        assert!(message.contains(needle), "{what}: expected `{needle}` in `{message}`");
    }
}

#[test]
fn truncated_and_corrupted_glb_files_never_panic() {
    let bytes = prop().glb();
    let scratch = Scratch::new("model-truncated");
    let dir = scratch.root.join("in");
    for end in (0..bytes.len()).step_by(7) {
        write_files(&dir, &[("prop.glb", &bytes[..end])]);
        assert!(convert_model("PROP", &dir.join("prop.glb"), &HashSet::new()).is_err(), "prefix of {end} bytes");
    }
    // Byte-by-byte damage to the JSON chunk: refused or converted, never a panic (a panic aborts the test binary).
    let mut damaged = bytes.clone();
    for at in 12..bytes.len().min(700) {
        let saved = damaged[at];
        damaged[at] = damaged[at].wrapping_add(1);
        write_files(&dir, &[("prop.glb", &damaged)]);
        let _ = convert_model("PROP", &dir.join("prop.glb"), &HashSet::new());
        damaged[at] = saved;
    }
    // A GLB that lies about its chunk lengths.
    for patch in [(12usize, u32::MAX), (16, 0), (8, 0), (8, u32::MAX)] {
        let mut lying = bytes.clone();
        lying[patch.0..patch.0 + 4].copy_from_slice(&patch.1.to_le_bytes());
        write_files(&dir, &[("prop.glb", &lying)]);
        let _ = convert_model("PROP", &dir.join("prop.glb"), &HashSet::new());
    }
}

#[test]
fn input_files_over_256_mib_are_refused_unread() {
    let scratch = Scratch::new("model-big");
    let dir = scratch.root.join("in");
    std::fs::create_dir_all(&dir).expect("dir");
    for name in ["big.glb", "big.gltf"] {
        let file = std::fs::File::create(dir.join(name)).expect("file");
        file.set_len((256 << 20) + 1).expect("sparse");
        let message = error(convert_model("PROP", &dir.join(name), &HashSet::new()));
        assert!(message.contains("256 MiB"), "{name}: {message}");
    }
}

#[test]
fn a_model_that_expands_past_the_total_budget_is_refused() {
    // One 65 535-vertex accessor used by 40 primitives: the file stays small, the model would not.
    let mut gl = Gl::new();
    let material = gl.material("m");
    let mut prim = Prim::quad(material);
    prim.pos = (0..65_535).map(|i| [i as f32, 0.0, 0.0]).collect();
    prim.norm = Some(vec![[0.0, 0.0, 1.0]; 65_535]);
    prim.uv = Some(vec![[0.0, 0.0]; 65_535]);
    prim.idx = Some(vec![0, 1, 2]);
    let first = prim.json(&mut gl.bin);
    let primitives: Vec<Value> = (0..40).map(|_| first.clone()).collect();
    gl.meshes.push(json!({ "name": "Big", "primitives": primitives }));
    let node = gl.node(json!({ "name": "Big", "mesh": 0 }));
    gl.roots = vec![node];
    let message = error(convert_glb(&gl));
    assert!(message.contains("total indices"), "{message}");
}
