//! Hostile input: malformed, truncated, oversized or over-budget model files are refused with a message and never panic.
use crate::hostile::{check, cuts, damaged, damages, edit_cases, edited, peak_bytes, within_ceiling};
use crate::support::mod_models::{
    Gl, Prim, blender_skirt, convert_glb, convert_json, decoded, pack, png, prop, skinned_quad, skirt_json,
};
use crate::support::modpack::Scratch;
use crate::support::modpack::{error, write_files};
use openosaka_import::modpack::convert_model;
use proptest::prelude::{TestCaseError, prop_assert};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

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
        ("stride below element size", Box::new(|j| j["bufferViews"][0]["byteStride"] = json!(1)), "byteStride"),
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
        ("zero quaternion", Box::new(|j| j["nodes"][0]["rotation"] = json!([0.0, 0.0, 0.0, 0.0])), "rotation"),
        ("scale beyond f32", Box::new(|j| j["nodes"][0]["scale"] = json!([1e39, 1.0, 1.0])), "finite"),
    ];
    for (what, edit, needle) in &cases {
        let result = convert_json(edit);
        let message = result.expect_err(what).to_string();
        assert!(message.contains(needle), "{what}: expected `{needle}` in `{message}`");
    }
}

/// Valid models to damage: a plain prop, one with an embedded texture, and a Blender skirt whose `openosaka` extras (cloth
/// and physics) are a String of JSON.
fn seeds() -> Vec<Gl> {
    let mut textured = prop();
    let view = textured.bin.view(&png(8, 8, [10, 200, 30, 255]));
    textured.images.push(json!({ "mimeType": "image/png", "bufferView": view }));
    textured.textures.push(json!({ "source": 0 }));
    textured.materials[0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0 });
    let physics = json!({ "class": "skirt", "clearance": 0.08, "friction": 0.25 });
    let skirt = blender_skirt(skinned_quad(), skirt_json(json!([[1], [2], [3], [0]]), physics));
    let seeds = vec![prop(), textured, skirt];
    for (index, seed) in seeds.iter().enumerate() {
        convert_glb(seed).unwrap_or_else(|e| panic!("seed {index} is a valid model: {e}"));
    }
    seeds
}

/// Converts `bytes` as `prop.glb`: refused, or a GLB the runtime's own loader accepts, within the allocation ceiling.
fn refused_or_valid(dir: &Path, bytes: &[u8]) -> Result<(), TestCaseError> {
    write_files(dir, &[("prop.glb", bytes)]);
    let (result, peak) = peak_bytes(|| convert_model("PROP", &dir.join("prop.glb"), &HashSet::new()));
    within_ceiling(peak)?;
    if let Ok(converted) = result {
        decoded(&converted);
    }
    Ok(())
}

#[test]
fn a_model_cut_short_is_refused() {
    let seeds: Vec<Vec<u8>> = seeds().iter().map(Gl::glb).collect();
    let scratch = Scratch::new("model-cut");
    let dir = scratch.root.join("in");
    check(512, cuts(&seeds), |(seed, len)| {
        write_files(&dir, &[("prop.glb", &seeds[seed][..len])]);
        let result = convert_model("PROP", &dir.join("prop.glb"), &HashSet::new());
        prop_assert!(result.is_err(), "a prefix of {len} of {} bytes was accepted", seeds[seed].len());
        Ok(())
    });
}

#[test]
fn a_damaged_model_file_is_refused_or_converted_to_a_valid_glb() {
    let seeds: Vec<Vec<u8>> = seeds().iter().map(Gl::glb).collect();
    let scratch = Scratch::new("model-damaged");
    let dir = scratch.root.join("in");
    check(1_500, damages(&seeds), |case| refused_or_valid(&dir, &damaged(&seeds, &case)));
}

#[test]
fn a_model_with_edited_gltf_values_is_refused_or_converted_to_a_valid_glb() {
    let models = seeds();
    let docs: Vec<Value> = models.iter().map(|gl| gl.json(None)).collect();
    let scratch = Scratch::new("model-edited");
    let dir = scratch.root.join("in");
    check(3_000, edit_cases(&docs), |case| {
        let index = case.0;
        refused_or_valid(&dir, &pack(&edited(&docs, &case), &models[index].bin.data))
    });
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
        assert!(message.contains(&(256u64 << 20).to_string()), "{name}: {message}");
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
