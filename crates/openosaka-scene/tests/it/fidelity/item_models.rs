//! Compare idle furniture visibility with the captured room frame.

use crate::support::{builtin_catalog, item_assets};
use openosaka_content::{ModelAsset, NodeReference};
use openosaka_scene::scene::SceneAssets;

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
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn idle_visible_meshes_are_the_captured_furniture_draws() {
    let (source, names) = item_assets();
    let assets = SceneAssets::resolve(source, &builtin_catalog(), &names).unwrap();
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
