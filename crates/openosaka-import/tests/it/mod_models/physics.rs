//! `extras.openosaka.physics` (documented in `docs/modding/Secondary-Physics.md`): a capsule, volume or body block on a
//! node. The fixtures mimic what Blender's glTF exporter writes (see `docs/modding/Blender-Guide.md`): a custom
//! property named `openosaka` that is a String holding JSON (the UI cannot author a nested object), booleans that come
//! back as Int 1/0, vertices split at UV seams, quads as triangles, and no primitive extras. A real Blender export
//! stays UNVERIFIED.
use crate::support::mod_models::{
    Gl, Prim, blender_skirt, convert_files, convert_glb, decoded, ok, pack, prop, skinned, skinned_quad, skirt_json,
};
use crate::support::modpack::Scratch;
use crate::support::modpack::{error, write_files};
use openosaka_content::model::decode_glb_model;
use openosaka_import::modpack::convert_model;
use serde_json::{Value, json};
use std::collections::HashSet;

#[test]
fn an_explicit_empty_physics_block_survives_on_a_mesh_node() {
    // `{"physics": {}}` on a node with a mesh (which the writer splits into a transform and a `Shape` node) is still the
    // explicit empty override, not "no descriptor".
    let empty = Some(openosaka_content::physics::PhysicsDef::default());
    assert_eq!(ok(&physics_prop(None, None, Some(json!({})), None)).physics, empty);
    let mut gl = prop();
    gl.nodes[0]["extras"] = json!({ "openosaka": { "physics": {} } });
    assert_eq!(ok(&gl).physics, empty, "a root mesh node");
    gl.nodes[0]["translation"] = json!([1.0, 2.0, 3.0]);
    assert_eq!(ok(&gl).physics, empty, "a moved mesh node");
}

/// A skinned body mesh with `weights` on four joints and `body: true`.
fn body_prop(weights: [f32; 4]) -> Gl {
    let mut gl = Gl::new();
    let material = gl.material("skin_mat");
    let bones: Vec<usize> = (0..4).map(|i| gl.node(json!({ "name": format!("bone{i}") }))).collect();
    let skin = gl.skin(&bones);
    let mesh = skinned(&mut gl, "Body", material, weights);
    let body = gl.node(json!({ "name": "Body", "mesh": mesh, "skin": skin,
        "extras": { "openosaka": { "physics": { "body": true } } } }));
    gl.roots = [bones, vec![body]].concat();
    gl
}

#[test]
fn the_body_mesh_always_gets_four_weight_lanes() {
    // The body skin reads 64-byte, four-lane vertices (what the base body is). A Blender body weights as many joints as the
    // artist painted: 2 or 3 would be 56 or 60 bytes, so the writer gives the body mesh all four lanes.
    let stride = |gl: &Gl| ok(gl).geometries[0].stride;
    for weights in [[0.5, 0.5, 0.0, 0.0], [0.4, 0.3, 0.3, 0.0], [0.25, 0.25, 0.25, 0.25]] {
        let mut gl = body_prop(weights);
        // The body node as Blender writes it: a String `openosaka` holding JSON with `body` as Int 1, no primitive extras.
        gl.nodes[4]["extras"] = json!({ "openosaka": json!({ "physics": { "body": 1 } }).to_string() });
        assert_eq!(stride(&gl), 64, "body, weights {weights:?}");
        assert_eq!(ok(&gl).physics.as_ref().and_then(|p| p.body_mesh.as_deref()), Some("Body"));
    }
    // Everything else keeps the rule: the lanes that carry weight, 2 at least.
    let mut gl = body_prop([0.5, 0.5, 0.0, 0.0]);
    gl.nodes[4]["extras"] = json!({ "openosaka": { "physics": { "volume": "whole" } } });
    assert_eq!(stride(&gl), 56, "a skinned mesh that is not the body");
    gl.nodes[4].as_object_mut().expect("node").remove("extras");
    assert_eq!(stride(&gl), 56, "a skinned mesh without physics");
    // `body: 0` is no flag.
    gl.nodes[4]["extras"] = json!({ "openosaka": { "physics": { "body": 0 } } });
    assert_eq!(stride(&gl), 56, "body: 0");
}

#[test]
fn a_runtime_format_glb_with_a_string_osaka_is_not_trusted_unread() {
    // A file that says `openosaka-import` wrote it skips the reader; its String `extras.openosaka` must not be ignored for that.
    let mut gl = physics_prop(None, None, None, None);
    gl.nodes[2]["extras"] = json!({ "openosaka": json!({ "physics": { "volume": "whole" } }).to_string() });
    let mut json = gl.json(None);
    json["asset"]["generator"] = json!("openosaka-import");
    let scratch = Scratch::new("model-generator");
    let bytes = convert_files(&scratch, "prop.glb", &[("prop.glb", &pack(&json, &gl.bin.data))]).expect("convert");
    let physics = decoded(&bytes).physics.expect("the String block was read");
    assert_eq!(physics.volumes.len(), 1);
}

#[test]
fn physics_counts_and_names_are_bounded_before_anything_is_collected() {
    // Many volumes in one mesh: refused by count (the scan of the known volumes is a set lookup, not a rescan).
    let mut gl = Gl::new();
    let material = gl.material("wall");
    let prims: Vec<Prim> = (0..300).map(|_| Prim::quad(material)).collect();
    let mesh = gl.mesh("Floor", &prims);
    let node = gl.node(
        json!({ "name": "Floor", "mesh": mesh, "extras": { "openosaka": { "physics": { "volume": "whole" } } } }),
    );
    gl.roots = vec![node];
    let message = error(convert_glb(&gl));
    assert!(message.contains("volumes") && message.contains("at most"), "{message}");
    // Many cloth profiles.
    let mut gl = Gl::new();
    for i in 0..100 {
        let material = gl.material(&format!("cloth{i}"));
        gl.materials[material]["extras"] = json!({ "openosaka": skirt_json(json!([[1], [2], [3], [0]]), json!({})) });
    }
    let message = error(convert_glb(&gl));
    assert!(message.contains("cloth") && message.contains("at most"), "{message}");
    // Names over the bound: a capsule's bone, a volume's geometry, the body mesh.
    let long = "n".repeat(300);
    let mut gl = physics_prop(None, None, None, None);
    gl.nodes[0]["name"] = json!(long);
    gl.nodes[0]["extras"] = json!({ "openosaka": { "physics": { "capsule": { "to": "Knee", "radius": 1.0 } } } });
    assert!(error(convert_glb(&gl)).contains("256"));
    let mut gl = physics_prop(None, None, Some(json!({ "volume": "whole" })), None);
    gl.meshes[0]["primitives"][0]["extras"] = json!({ "openosaka": { "geometry": long } });
    assert!(error(convert_glb(&gl)).contains("256"));
    let mut gl = physics_prop(None, None, Some(json!({ "body": true })), None);
    gl.meshes[0]["name"] = json!(long);
    assert!(error(convert_glb(&gl)).contains("256"));
}

/// Bones `Hip` > `Knee` and two meshes, as a static prop: `physics` blocks per node (`None`: no extras).
fn physics_prop(hip: Option<Value>, knee: Option<Value>, seat: Option<Value>, floor: Option<Value>) -> Gl {
    let mut gl = Gl::new();
    let material = gl.material("wall");
    let (seat_mesh, floor_mesh) = (gl.mesh("Seat", &[Prim::quad(material)]), gl.mesh("Floor", &[Prim::quad(material)]));
    let extras = |osaka: Option<Value>| osaka.map(|physics| json!({ "openosaka": { "physics": physics } }));
    let with = |mut node: Value, osaka: Option<Value>| {
        if let Some(extras) = extras(osaka) {
            node["extras"] = extras;
        }
        node
    };
    let knee = gl.node(with(json!({ "name": "Knee", "translation": [0.0, -1.0, 0.0] }), knee));
    let hip = gl.node(with(json!({ "name": "Hip", "children": [knee] }), hip));
    let seat = gl.node(with(json!({ "name": "Seat", "mesh": seat_mesh }), seat));
    let floor = gl.node(with(json!({ "name": "Floor", "mesh": floor_mesh }), floor));
    gl.roots = vec![hip, seat, floor];
    gl
}

#[test]
fn blender_booleans_as_ints_are_accepted() {
    // The capsule block as a String (a bone's custom property in Pose Mode), `ignore_skin` and `body` as Int 1.
    let hip = json!({ "capsule": { "to": "Knee", "radius": 3.5, "meets": ["hair", "dress"], "ignore_skin": 1 } });
    let mut gl = physics_prop(None, None, Some(json!({ "body": 1, "volume": { "cut": { "top": 6.0 } } })), None);
    gl.nodes[1]["extras"] = json!({ "openosaka": json!({ "physics": hip }).to_string() });
    let model = ok(&gl);
    let physics = model.physics.as_ref().expect("physics");
    assert_eq!(physics.capsules.len(), 1);
    let capsule = &physics.capsules[0];
    assert_eq!((capsule.from.as_str(), capsule.to.as_str(), capsule.radius), ("Hip", "Knee", Some(3.5)));
    assert!(
        capsule.ignore_skin && capsule.meets.is_some_and(|meets| meets.has(openosaka_content::physics::Meets::HAIR))
    );
    assert_eq!(physics.body_mesh.as_deref(), Some("Seat"), "body: 1 marks the node's mesh");
    assert_eq!(physics.volumes.len(), 1);
    assert_eq!(physics.volumes[0].cut, openosaka_content::physics::Cut::Top(6.0));
}

#[test]
fn a_physics_string_that_is_not_json_names_the_element() {
    let mut gl = prop();
    gl.nodes[0]["extras"] = json!({ "openosaka": "{\"physics\": " });
    let message = error(convert_glb(&gl));
    assert!(message.contains("node `Quad`") && message.contains("not valid JSON"), "{message}");

    let mut gl = prop();
    gl.materials[0]["extras"] = json!({ "openosaka": "[1, 2]" });
    let message = error(convert_glb(&gl));
    assert!(message.contains("material `wall`") && message.contains("not an object"), "{message}");

    let mut gl = prop();
    gl.materials[0]["extras"] = json!({ "openosaka": 7 });
    assert!(error(convert_glb(&gl)).contains("material `wall`"));
}

#[test]
fn hostile_physics_is_refused() {
    let cloth = |physics: Value| {
        error(convert_glb(&blender_skirt(skinned_quad(), skirt_json(json!([[1], [2], [3], [0]]), physics))))
    };
    let node = |physics: Value| error(convert_glb(&physics_prop(Some(physics), None, None, None)));
    // A number that is not one, an unknown key, a class that does not exist, a value out of range, a bad type.
    assert!(node(json!({ "capsule": { "to": "Knee", "radius": "NaN" } })).contains("radius"));
    assert!(node(json!({ "capsule": { "to": "Knee", "radius": 1e9 } })).contains("radius"));
    assert!(node(json!({ "capsule": { "to": "Knee", "bogus": 1 } })).contains("bogus"));
    assert!(node(json!({ "capsule": { "to": "Nowhere", "radius": 2.0 } })).contains("Nowhere"));
    assert!(node(json!({ "bogus": 1 })).contains("bogus"));
    assert!(node(json!({ "volume": "half" })).contains("volume"), "a volume on a node without a mesh");
    assert!(node(json!({ "body": 2 })).contains("body"));
    assert!(cloth(json!({ "class": 7 })).contains("class"));
    assert!(cloth(json!({ "class": "tent" })).contains("class"));
    assert!(cloth(json!({ "clearance": 5 })).contains("clearance"));
    assert!(cloth(json!({ "swing": { "wobble": 1 } })).contains("wobble"));
    assert!(cloth(json!({ "meets": ["hair", "dress", "floor"] })).contains("meets"));
    // A physics block on a material without cloth, or on an external bone.
    let mut gl = prop();
    gl.materials[0]["extras"] = json!({ "openosaka": { "physics": { "class": "skirt" } } });
    let message = error(convert_glb(&gl));
    assert!(message.contains("material `wall`") && message.contains("cloth"), "{message}");
    // Ten thousand capsules: the model is refused by count, with the bound in the message.
    let mut gl = Gl::new();
    let material = gl.material("wall");
    let mesh = gl.mesh("Quad", &[Prim::quad(material)]);
    let mut roots: Vec<usize> = (0..10_000)
        .map(|i| gl.node(json!({ "name": format!("bone{i}"), "extras": { "openosaka": { "physics": { "capsule": { "to": "bone0", "radius": 1.0 } } } } })))
        .collect();
    roots.push(gl.node(json!({ "name": "Quad", "mesh": mesh })));
    gl.roots = roots;
    let message = error(convert_glb(&gl));
    assert!(message.contains("capsules") && message.contains("at most"), "{message}");
    // A 2 MiB String: refused by length, not parsed.
    let mut gl = prop();
    gl.materials[0]["extras"] = json!({ "openosaka": format!("{{\"x\": \"{}\"}}", "a".repeat(2 << 20)) });
    let message = error(convert_glb(&gl));
    assert!(message.contains("material `wall`") && message.contains("at most"), "{message}");
    // A mesh patch carries no physics.
    let scratch = Scratch::new("model-physics-patch");
    let dir = scratch.root.join("in");
    let glb = physics_prop(None, None, Some(json!({ "volume": "whole" })), None).glb();
    write_files(&dir, &[("p.glb", &glb)]);
    let message = error(convert_model("PROP.meshes", &dir.join("p.glb"), &HashSet::new()));
    assert!(message.contains("mesh patch") && message.contains("physics"), "{message}");
}

#[test]
fn physics_survives_the_round_trip() {
    use openosaka_content::physics::{Cut, Meets};
    let hip = json!({ "capsule": { "to": "Knee", "radius": 3.0, "meets": ["hair"] } });
    let model = ok(&physics_prop(
        Some(hip),
        None,
        Some(json!({ "volume": { "top": 6.0 } })),
        Some(json!({ "volume": "whole", "body": true })),
    ));
    // Convert, then decode the written GLB again with the runtime's own loader: the same descriptor.
    let bytes = convert_glb(&physics_prop(
        Some(json!({ "capsule": { "to": "Knee", "radius": 3.0, "meets": ["hair"] } })),
        None,
        Some(json!({ "volume": { "top": 6.0 } })),
        Some(json!({ "volume": "whole", "body": true })),
    ))
    .expect("convert");
    let again = decode_glb_model("PROP", &bytes).expect("decode");
    assert_eq!(again.physics, model.physics);
    let physics = again.physics.as_ref().expect("physics");
    let geometry = |mesh: usize| again.geometries[again.meshes[mesh].submeshes[0].geometry_index].name.clone();
    let (seat, floor) = (geometry(0), geometry(1));
    assert_eq!(physics.capsules.len(), 1);
    assert_eq!((physics.capsules[0].meets, physics.capsules[0].radius), (Some(Meets::HAIR), Some(3.0)));
    let volumes: Vec<(String, Cut)> = physics.volumes.iter().map(|v| (v.geometry.clone(), v.cut)).collect();
    assert_eq!(volumes, [(seat, Cut::Top(6.0)), (floor, Cut::Whole)]);
    assert_eq!(physics.body_mesh.as_deref(), Some("Floor"));
    // No physics anywhere: no descriptor at all (the base entry of the name applies), not an empty one.
    assert_eq!(ok(&prop()).physics, None);
    // An explicit empty block is an override.
    assert_eq!(
        ok(&physics_prop(Some(json!({})), None, None, None)).physics,
        Some(openosaka_content::physics::PhysicsDef::default())
    );
}
