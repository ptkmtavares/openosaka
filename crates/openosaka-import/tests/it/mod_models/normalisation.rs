//! What the reader normalises: the shader a material gets, the weight lanes of a skin, node transforms, primitive
//! modes and mesh patches.
use crate::support::mod_models::{Gl, Prim, convert_glb, ok, skinned};
use crate::support::modpack::error;
use openosaka_content::model::ShaderKind;
use openosaka_content::mods::{validate_prop_model, validate_rigid_model};
use serde_json::json;

#[test]
fn glb_without_extras_gets_inferred_shader() {
    let mut gl = Gl::new();
    let (skin_material, room_material, static_material) =
        (gl.material("skinned_mat"), gl.material("room_mat"), gl.material("static_mat"));
    let bones: Vec<usize> = (0..4).map(|i| gl.node(json!({ "name": format!("bone{i}") }))).collect();
    let skin = gl.skin(&bones);
    let body = skinned(&mut gl, "Body", skin_material, [0.4, 0.3, 0.3, 0.0]);
    let mut room = Prim::quad(room_material);
    room.color = Some(vec![[1.0, 0.5, 0.25, 1.0]; 4]);
    let room = gl.mesh("Room", &[room]);
    let wall = gl.mesh("Wall", &[Prim::quad(static_material)]);
    let mut roots = bones.clone();
    for (name, mesh, skinned) in [("Body", body, true), ("Room", room, false), ("Wall", wall, false)] {
        let mut node = json!({ "name": name, "mesh": mesh });
        if skinned {
            node["skin"] = json!(skin);
        }
        roots.push(gl.node(node));
    }
    gl.roots = roots;
    let model = ok(&gl);
    for (name, expected) in
        [("skinned_mat", ShaderKind::Skinned), ("room_mat", ShaderKind::Room), ("static_mat", ShaderKind::Static)]
    {
        let actual = model.materials.iter().find(|m| m.name == name).expect(name).shader;
        assert_eq!(actual, expected, "material {name}");
    }
    // The room vertices carry the colour; a static one has none.
    let room_geometry =
        &model.geometries[model.meshes.iter().find(|m| m.name == "Room").expect("Room").submeshes[0].geometry_index];
    assert_eq!((room_geometry.stride, room_geometry.mask), (48, 0x0813));
    // 3 lanes carry weight: the vertex has 3 influences (stride 60), not the 4 of the default.
    let body_geometry =
        &model.geometries[model.meshes.iter().find(|m| m.name == "Body").expect("Body").submeshes[0].geometry_index];
    assert_eq!(body_geometry.stride, 60);
    // The skin's joints are the model's skeleton.
    assert_eq!(model.transforms.iter().filter(|t| t.bind_tail.is_some()).count(), 4);
}

#[test]
fn glb_influences_follow_the_lanes_that_carry_weight() {
    for (weights, stride) in [
        ([1.0, 0.0, 0.0, 0.0], 56),
        ([0.5, 0.5, 0.0, 0.0], 56),
        ([0.4, 0.3, 0.3, 0.0], 60),
        ([0.25, 0.25, 0.25, 0.25], 64),
        // A weight in the last lane needs all four.
        ([0.5, 0.0, 0.0, 0.5], 64),
    ] {
        let mut gl = Gl::new();
        let material = gl.material("m");
        let bones: Vec<usize> = (0..4).map(|i| gl.node(json!({ "name": format!("bone{i}") }))).collect();
        let skin = gl.skin(&bones);
        let mesh = skinned(&mut gl, "Body", material, weights);
        let body = gl.node(json!({ "name": "Body", "mesh": mesh, "skin": skin }));
        gl.roots = [bones, vec![body]].concat();
        let model = ok(&gl);
        assert_eq!(model.geometries[0].stride, stride, "weights {weights:?}");
    }
}

#[test]
fn glb_with_more_than_28_joints_in_a_primitive_rejected_with_primitive_name() {
    let build = |used: usize| {
        let mut gl = Gl::new();
        let material = gl.material("m");
        let bones: Vec<usize> = (0..40).map(|i| gl.node(json!({ "name": format!("bone{i}") }))).collect();
        let skin = gl.skin(&bones);
        // `used` vertices, each fully weighted on its own joint.
        let mut prim = Prim::quad(material);
        prim.pos = (0..used).map(|i| [i as f32, 0.0, 0.0]).collect();
        prim.norm = Some(vec![[0.0, 0.0, 1.0]; used]);
        prim.uv = Some(vec![[0.0, 0.0]; used]);
        prim.joints = Some((0..used).map(|i| [i as u16, 0, 0, 0]).collect());
        prim.weights = Some(vec![[1.0, 0.0, 0.0, 0.0]; used]);
        prim.idx = Some(vec![0, 1, 2]);
        let mesh = gl.mesh("Body", &[prim]);
        let body = gl.node(json!({ "name": "Body", "mesh": mesh, "skin": skin }));
        gl.roots = [bones, vec![body]].concat();
        gl
    };
    for (used, accepted) in [(28, true), (29, false)] {
        let result = convert_glb(&build(used));
        if accepted {
            let model = crate::support::mod_models::decoded(&result.expect("28 joints accepted"));
            assert_eq!(model.materials[0].bone_names.len(), used, "{used} joints");
        } else {
            let message = error(result);
            assert!(
                message.contains("Body[0]") && message.contains("29") && message.contains("28"),
                "{used} joints: {message}"
            );
        }
    }
}

#[test]
fn node_transforms_become_rest_scalars_and_meshes_get_a_transform_parent() {
    let mut gl = Gl::new();
    let material = gl.material("m");
    let mesh = gl.mesh("Quad", &[Prim::quad(material)]);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    // `arm`: translated, turned 90 degrees about Z, scaled. Its child `Quad` is a mesh node with an identity
    // transform (as a re-exported base model has) and stays one node; `Free` is a mesh node at the root.
    let quad = gl.node(json!({ "name": "QuadShape", "mesh": mesh }));
    let arm = gl.node(json!({ "name": "arm", "translation": [1.0, 2.0, 3.0], "rotation": [0.0, 0.0, half, half], "scale": [2.0, 3.0, 4.0], "children": [quad] }));
    let free = gl.node(json!({ "name": "Free", "mesh": mesh, "translation": [5.0, 0.0, 0.0] }));
    // A node with a matrix.
    let matrix = gl.node(json!({ "name": "moved", "matrix": [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 7.0, 8.0, 9.0, 1.0] }));
    gl.roots = vec![arm, free, matrix];
    let model = ok(&gl);
    let transform =
        |name: &str| model.transforms.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("transform {name}"));
    let arm = transform("arm").scalars;
    let want = [1.0, 2.0, 3.0, 0.0, 0.0, std::f32::consts::FRAC_PI_2, 2.0, 3.0, 4.0];
    for (got, want) in arm.iter().zip(want) {
        assert!((got - want).abs() < 1e-5, "arm rest {arm:?} != {want:?}");
    }
    assert_eq!(transform("moved").scalars, [7.0, 8.0, 9.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    assert_eq!(
        transform("Free").scalars[..3],
        [5.0, 0.0, 0.0],
        "a mesh node with a transform gets a transform of its own"
    );
    let quad = model.nodes.iter().position(|n| n.name == "QuadShape").expect("the identity mesh node keeps its name");
    let parent = model.nodes[quad].parent.expect("parent");
    assert_eq!(model.nodes[parent].name, "arm", "no transform was added for an identity mesh node");
    assert_eq!(model.meshes.len(), 1);
}

#[test]
fn a_prop_bends_on_joints_of_its_own_and_on_no_others() {
    let mut gl = Gl::new();
    let material = gl.material("m");
    let bones: Vec<usize> = (0..4).map(|i| gl.node(json!({ "name": format!("bone{i}") }))).collect();
    let skin = gl.skin(&bones);
    let mesh = skinned(&mut gl, "Body", material, [0.4, 0.3, 0.3, 0.0]);
    let body = gl.node(json!({ "name": "Body", "mesh": mesh, "skin": skin }));
    gl.roots = [bones, vec![body]].concat();
    let mut model = ok(&gl);
    validate_prop_model(&model).expect("a skin over its own joints");
    assert!(validate_rigid_model(&model).is_err(), "it is no rigid model");

    // The same skin with a joint left to another model.
    let joint = model.transforms.iter_mut().find(|node| node.name == "bone1").expect("bone1");
    joint.bind_tail = None;
    assert!(validate_prop_model(&model).is_err(), "a joint the model does not bring");
}
