//! A body mod that ships no model: a rig patch and a mesh patch over the base OSAKA.

use super::{Env, Example, base_bytes, join_glb, run_game};
use openosaka_content::model::{NodeReference, decode_glb_model};
use openosaka_content::{ModelAsset, Origin, TransformNode};
use openosaka_import::modpack;
use serde_json::json;
use std::fmt::Write as _;

/// A mesh patch with one triangle named `name`, weighted to the new joint `joint` and to `head`.
fn skinned_triangle(name: &str, joint: &str) -> Vec<u8> {
    let mut bin = Vec::new();
    for [x, y, z] in [[0.5f32, 9.0, 0.0], [1.5, 9.0, 0.0], [1.0, 8.0, 0.0]] {
        bin.extend([x, y, z].iter().flat_map(|value| value.to_le_bytes()));
    }
    for _ in 0..3 {
        bin.extend_from_slice(&[0, 1, 0, 0]);
    }
    for _ in 0..3 {
        bin.extend([0.75f32, 0.25, 0.0, 0.0].iter().flat_map(|value| value.to_le_bytes()));
    }
    bin.extend([0u16, 1, 2].iter().flat_map(|index| index.to_le_bytes()));
    bin.extend_from_slice(&[0, 0]);
    let binds_at = bin.len();
    for _ in 0..2 {
        for element in 0..16u8 {
            bin.extend_from_slice(&f32::from(u8::from(element % 5 == 0)).to_le_bytes());
        }
    }
    let view = |offset: usize, length: usize| json!({ "buffer": 0, "byteOffset": offset, "byteLength": length });
    let accessor = |view: usize, component: u32, count: usize, kind: &str| json!({ "bufferView": view, "componentType": component, "count": count, "type": kind });
    let document = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1, 2] }],
        "nodes": [{ "name": joint }, { "name": "head" }, { "name": name, "mesh": 0, "skin": 0 }],
        "skins": [{ "joints": [0, 1], "inverseBindMatrices": 4 }],
        "meshes": [{ "name": name, "primitives": [{
            "attributes": { "POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2 }, "indices": 3, "material": 0,
        }] }],
        "materials": [{ "name": "extra", "pbrMetallicRoughness": { "baseColorFactor": [0.9, 0.2, 0.2, 1.0] } }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [view(0, 36), view(36, 12), view(48, 48), view(96, 6), view(binds_at, 128)],
        "accessors": [
            accessor(0, 5126, 3, "VEC3"), accessor(1, 5121, 3, "VEC4"), accessor(2, 5126, 3, "VEC4"),
            accessor(3, 5123, 3, "SCALAR"), accessor(4, 5126, 2, "MAT4"),
        ],
    });
    join_glb(&document, &bin)
}

fn transform<'a>(model: &'a ModelAsset, name: &str) -> &'a TransformNode {
    model.transforms.iter().find(|transform| transform.name == name).unwrap_or_else(|| panic!("no node {name}"))
}

/// A rig patch moves a joint, hides the hair, moves her hips and adds a joint and a mesh, which the mesh patch fills
/// and weights to the new joint: the game loads the merged body and runs with it, and the build says that clips write
/// the hips' position.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_rig_and_a_mesh_patch_change_the_body_and_the_game_runs() {
    let base = decode_glb_model("OSAKA", &base_bytes("models/OSAKA.glb")).expect("base OSAKA");
    let mut rig = String::new();
    for name in ["udeL1", "koshi"] {
        let [x, y, z, ..] = transform(&base, name).scalars;
        writeln!(rig, "[[node]]\nname = \"{name}\"\nposition = [{:?}, {y:?}, {z:?}]", x + 0.1).expect("fmt");
    }
    rig.push_str(
        "[[node]]\nname = \"osaka2003EHair\"\nhidden = true\n\
         [[joint]]\nname = \"longHairL1\"\nparent = \"head\"\nposition = [0.8, 1.5, 0.0]\n\
         [[mesh]]\nname = \"extraShape\"\n",
    );
    let env = Env::new("rig");
    let report = env.install(&Example {
        id: "long-hair",
        files: vec![
            ("models/OSAKA.rig.toml".to_owned(), rig.into_bytes()),
            ("models/OSAKA.meshes.glb".to_owned(), skinned_triangle("extraShape", "longHairL1")),
        ],
    });
    let warnings = &report.build.warnings;
    assert!(warnings.len() == 1 && warnings[0].contains("`koshi`") && warnings[0].contains("`anims/"), "{warnings:?}");

    let store = env.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.model_origin("models/OSAKA"), Some(Origin::Mod("long-hair")));
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Base), "no model is shipped");
    let merged = store.load_model("OSAKA").expect("merged OSAKA");
    assert!(transform(&merged, "longHairL1").bind_tail.is_some());
    assert_eq!(transform(&merged, "osaka2003EHair").attribute, 0);
    // Her hands rest where their binds say: the hips moved both 0.1 to the side, and the left arm moved as far again.
    for (hand, moved) in [("teL", 0.2), ("teR", 0.1)] {
        let across = |model: &ModelAsset| transform(model, hand).bind_tail.expect(hand)[3];
        let shift = across(&base) - across(&merged);
        assert!((shift - moved).abs() < 0.01, "{hand}: bound {shift} further out, not {moved}");
    }
    let extra = merged.meshes.iter().find(|mesh| mesh.name == "extraShape").expect("new mesh");
    assert_eq!(merged.materials[extra.submeshes[0].material_index].bone_names, ["longHairL1", "head"]);
    let parent_of = |name: &str| {
        let holder =
            merged.nodes.iter().find(|node| node.name == name && matches!(node.reference, NodeReference::Transform(_)));
        let parent = holder.and_then(|node| node.parent).unwrap_or_else(|| panic!("{name} has no parent"));
        merged.nodes[parent].name.as_str()
    };
    assert_eq!(parent_of("extraShape"), parent_of("osaka2003E"), "beside the other skinned meshes");

    let listing = modpack::targets(&env.content(), &env.mods(), None, Some("OSAKA")).expect("targets");
    for line in ["longHairL1 [joint]  at [0.8, 1.5, 0.0]", "osaka2003EHair [hidden]  at ["] {
        assert!(listing.contains(line), "{line}: {listing}");
    }
    run_game(&store, 120);
}
