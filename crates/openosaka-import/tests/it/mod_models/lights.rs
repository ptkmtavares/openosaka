//! `extras.openosaka.light` (documented in `docs/modding/Model-Extras.md`) through the mod converter.
use serde_json::json;

use crate::support::mod_models::{Gl, Prim, convert_glb, ok};
use crate::support::modpack::error;

/// A quad with a light on its mesh node and a light on an empty node below it.
fn lantern(mesh_light: serde_json::Value, bulb_light: serde_json::Value) -> Gl {
    let mut gl = Gl::new();
    let material = gl.material("wall");
    let mesh = gl.mesh("Paper", &[Prim::quad(material)]);
    let bulb = gl.node(json!({
        "name": "Bulb", "translation": [0.0, 2.0, 0.0], "extras": { "openosaka": { "light": bulb_light } }
    }));
    let paper = gl.node(json!({
        "name": "Paper", "mesh": mesh, "children": [bulb],
        "extras": { "openosaka": json!({ "light": mesh_light }).to_string() }
    }));
    gl.roots = vec![paper];
    gl
}

#[test]
fn a_light_stays_with_its_node_and_a_meshed_node_gets_a_transform_for_it() {
    let model = ok(&lantern(json!({ "color": [1, 0, 0], "radius": 30 }), json!({ "color": [0, 1, 0], "radius": 5.5 })));
    let lit: Vec<_> =
        model.lights.iter().map(|light| (model.nodes[light.node].name.as_str(), light.color, light.radius)).collect();
    assert_eq!(lit, [("Paper", [1.0, 0.0, 0.0], 30.0), ("Bulb", [0.0, 1.0, 0.0], 5.5)], "in node order");
    // The meshed node is a transform (which a clip scales) with its shape under it.
    let paper = &model.nodes[model.lights[0].node];
    assert!(model.transforms.iter().any(|transform| transform.name == "Paper"));
    assert!(paper.children.iter().any(|&child| model.nodes[child].name == "PaperShape"));
}

#[test]
fn a_bad_light_names_its_node() {
    let good = json!({ "color": [1, 1, 1], "radius": 10 });
    for (bad, said) in [
        (json!({ "color": [2, 0, 0], "radius": 10 }), "`color`"),
        (json!({ "color": [1, 0, 0], "radius": -1 }), "`radius`"),
        (json!({ "color": [1, 0, 0], "radius": 10, "intensity": 2 }), "`intensity`"),
    ] {
        let message = error(convert_glb(&lantern(good.clone(), bad)));
        assert!(message.contains("node `Bulb`") && message.contains(said), "{message}");
    }
}
