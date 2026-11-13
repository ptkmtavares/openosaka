//! Static item-model facts: each `004e550c` receiver's model root is `<key>Root`
//! with identity rest TRS, idle visibility (HGM attributes along each mesh's root path) reproduces the furniture
//! meshes drawn in the captured room frame, and the scene item table is loaded by the autonomous scene.

use crate::common::store;
use openosaka_content::{ContentStore, ModelAsset, NodeReference};
use openosaka_scene::scene::{AUTONOMOUS_MODELS, ITEM_MODELS, SceneAssets};

fn item_assets() -> (&'static ContentStore, Vec<&'static str>) {
    (store(), ITEM_MODELS.iter().map(|&(_, model, _)| model).collect())
}

fn mesh_count(model: &ModelAsset) -> usize {
    model.nodes.iter().filter(|node| matches!(node.reference, NodeReference::Mesh(_))).count()
}

/// Sorted mesh node names drawn at idle: every transform on the mesh's node path has a nonzero HGM attribute.
fn idle_visible_meshes(model: &ModelAsset) -> Vec<String> {
    let mut visible = Vec::new();
    for (index, node) in model.nodes.iter().enumerate() {
        if !matches!(node.reference, NodeReference::Mesh(_)) {
            continue;
        }
        let mut hidden = false;
        let mut cursor = Some(index);
        while let Some(current) = cursor {
            let node = &model.nodes[current];
            if let NodeReference::Transform(transform) = node.reference {
                hidden |= model.transforms[transform].attribute == 0;
            }
            cursor = node.parent;
        }
        if !hidden {
            visible.push(node.name.to_owned());
        }
    }
    visible.sort();
    visible
}

#[test]
fn item_table_is_loaded_by_the_autonomous_scene() {
    assert_eq!(ITEM_MODELS.len(), 23, "the 23 004e550c receivers");
    for &(key, model, instance) in ITEM_MODELS {
        assert!(AUTONOMOUS_MODELS.contains(&model), "{key}: {model} is not an autonomous model");
        assert_eq!(instance, format!("{key}_root").as_str(), "{model} element instance root");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_item_model_root_is_named_key_root_with_identity_rest_trs() {
    let (source, names) = item_assets();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    for &(key, model, _) in ITEM_MODELS {
        let asset = assets.assets.iter().find(|asset| asset.name == model).unwrap();
        let root = &asset.model.transforms[asset.model.roots[0]];
        assert_eq!(root.name, format!("{key}Root"), "{model} root transform");
        assert_eq!(root.scalars, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "{model} rest TRS");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn idle_visible_meshes_are_the_captured_furniture_draws() {
    let (source, names) = item_assets();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let model = |name: &str| &assets.assets.iter().find(|asset| asset.name == name).unwrap().model;
    // Furniture with a room instance: the captured frame draws exactly these meshes (controlled-06).
    assert_eq!(idle_visible_meshes(model("DOOR")), ["doorFrameShape", "doorRotShape"]);
    assert_eq!(idle_visible_meshes(model("CHAIR")), ["chairShape"]);
    assert_eq!(idle_visible_meshes(model("CONGA")), ["congaShape"]);
    assert_eq!(idle_visible_meshes(model("KOTATSU")), ["kotatsuBodyShape", "kotatsuShape"]);
    assert_eq!(idle_visible_meshes(model("DOMOHORNWINKLE")), ["domohornBinShape", "domohornFutaShape"]);
    assert_eq!(idle_visible_meshes(model("TV")), ["TvShape"], "the TVbroken subtree is attribute 0");
    // Owned but never drawn: every mesh sits under an attribute-0 `*Init` node.
    for name in ["MILK", "ICECREAM", "HOUCHOU", "OTAMA", "FLYPANB"] {
        assert!(idle_visible_meshes(model(name)).is_empty(), "{name}");
    }
    // No attribute-0 ancestor: every mesh is idle-visible, so only the element gate or placement could hide it.
    let lightsaber = model("LIGHTSABER");
    assert_eq!(idle_visible_meshes(lightsaber).len(), mesh_count(lightsaber));
}
