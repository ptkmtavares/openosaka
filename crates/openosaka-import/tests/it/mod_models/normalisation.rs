//! What the reader normalises: the shader a material gets, the weight lanes of a skin, node transforms, primitive
//! modes and mesh patches.
use super::{Gl, Prim, convert_glb, error, ok, prop, skinned};
use crate::modpack::{Scratch, write_mod};
use openosaka_content::model::{NodeReference, PrimitiveMode, ShaderKind};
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
    let shader = |name: &str| model.materials.iter().find(|m| m.name == name).expect(name).shader;
    assert_eq!(shader("skinned_mat"), ShaderKind::Skinned);
    assert_eq!(shader("room_mat"), ShaderKind::Room);
    assert_eq!(shader("static_mat"), ShaderKind::Static);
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
    assert_eq!(ok(&build(28)).materials[0].bone_names.len(), 28, "28 is the limit");
    let message = error(convert_glb(&build(29)));
    assert!(message.contains("Body[0]") && message.contains("29") && message.contains("28"), "{message}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn glb_missing_required_node_for_osaka_rejected() {
    let scratch = Scratch::new("model-osaka");
    let source = scratch.src("pack");
    write_mod(&source, "no-osaka", &[("models/OSAKA.glb", &prop().glb())]);
    let message = error(scratch.add(&source));
    assert!(message.contains("models/OSAKA") && message.contains("osakaRoot"), "{message}");
    assert!(!scratch.mods().join("no-osaka").exists(), "a refused mod is not installed");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn triangles_mode_primitive_accepted_and_renders_through_scene_assets() {
    use openosaka_scene::scene::SceneAssets;
    let mut gl = prop();
    gl.materials[0]["pbrMetallicRoughness"]["baseColorFactor"] = json!([0.5, 0.25, 1.0, 0.5]);
    let mut strip = Prim::quad(0);
    strip.idx = Some(vec![0, 1, 3, 2]);
    strip.mode = Some(5);
    let mesh = gl.mesh("Strip", &[strip]);
    let strip_node = gl.node(json!({ "name": "Strip", "mesh": mesh, "translation": [3.0, 0.0, 0.0] }));
    gl.roots.push(strip_node);

    let scratch = Scratch::new("model-scene");
    let source = scratch.src("pack");
    write_mod(&source, "prop-mod", &[("models/PROP.glb", &gl.glb())]);
    scratch.add(&source).unwrap_or_else(|e| panic!("add: {e}"));
    let store = scratch.store();
    assert_eq!(store.origin("models/PROP"), Some("prop-mod"), "the model comes from the mod");

    let assets = SceneAssets::resolve(&store, &["PROP"]).unwrap_or_else(|e| panic!("SceneAssets: {e}"));
    let model = &assets.assets[0].model;
    assert_eq!(model.geometries.len(), 2);
    let modes: Vec<PrimitiveMode> = model.geometries.iter().map(|g| g.mode).collect();
    assert_eq!(modes, [PrimitiveMode::Triangles, PrimitiveMode::TriangleStrip], "TRIANGLES is kept, a strip too");
    assert_eq!(model.geometries[0].index_count, 6);
    assert_eq!(model.materials[0].rgba, [0.5, 0.25, 1.0, 0.5], "baseColorFactor");
    // The untextured material binds the base content's white texture.
    assert!(assets.textures.iter().any(|t| t.name == "WHITETEX"));
    // Every mesh has a transform above it: that is what the scene's queue walk needs.
    for (index, node) in model.nodes.iter().enumerate() {
        if matches!(node.reference, NodeReference::Mesh(_)) {
            let mut at = node.parent;
            let mut found = false;
            while let Some(parent) = at {
                found |= matches!(model.nodes[parent].reference, NodeReference::Transform(_));
                at = model.nodes[parent].parent;
            }
            assert!(found, "mesh node {} ({index}) has no transform ancestor", node.name);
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
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn patches_go_through_the_same_normalisation() {
    let scratch = Scratch::new("model-patch");
    let base = scratch.store().load_model("OSAKA").expect("OSAKA");
    // A mesh of OSAKA whose materials are plain skinned ones: the replacement is a static quad.
    let mesh_name = base
        .meshes
        .iter()
        .find(|m| m.submeshes.iter().all(|s| base.materials[s.material_index].cloth.is_none()))
        .expect("a mesh without cloth")
        .name
        .clone();
    let mut gl = Gl::new();
    let material = gl.material("patched_mat");
    let mesh = gl.mesh(&mesh_name, &[Prim::quad(material)]);
    let node = gl.node(json!({ "name": "anything", "mesh": mesh }));
    gl.roots = vec![node];
    let source = scratch.src("pack");
    write_mod(&source, "patch-mod", &[("models/OSAKA.meshes.glb", &gl.glb())]);
    scratch.add(&source).unwrap_or_else(|e| panic!("add: {e}"));
    let merged = scratch.store().load_model("OSAKA").expect("merged OSAKA");
    let index = merged.meshes.iter().position(|m| m.name == mesh_name).expect("mesh");
    let geometry = &merged.geometries[merged.meshes[index].submeshes[0].geometry_index];
    assert_eq!((geometry.vertex_count, geometry.mode), (4, PrimitiveMode::Triangles));

    // A patch bone the base does not have is refused (the skin's joints are the patch's own skeleton).
    let mut gl = Gl::new();
    let material = gl.material("patched_mat");
    let bones: Vec<usize> =
        ["NoSuchBone", "hairMomiL", "hairMomiR", "hairBackC"].iter().map(|n| gl.node(json!({ "name": n }))).collect();
    let skin = gl.skin(&bones);
    let mesh = skinned(&mut gl, &mesh_name, material, [1.0, 0.0, 0.0, 0.0]);
    let body = gl.node(json!({ "name": "p", "mesh": mesh, "skin": skin }));
    gl.roots = [bones, vec![body]].concat();
    let source = scratch.src("bad");
    write_mod(&source, "bad-patch", &[("models/OSAKA.meshes.glb", &gl.glb())]);
    let message = error(scratch.add(&source));
    assert!(message.contains("NoSuchBone"), "{message}");

    // A patch of a mesh the base lacks is refused.
    let mut gl = Gl::new();
    let material = gl.material("m");
    let mesh = gl.mesh("NoSuchMesh", &[Prim::quad(material)]);
    let node = gl.node(json!({ "name": "n", "mesh": mesh }));
    gl.roots = vec![node];
    let source = scratch.src("nomesh");
    write_mod(&source, "no-mesh", &[("models/OSAKA.meshes.glb", &gl.glb())]);
    assert!(error(scratch.add(&source)).contains("NoSuchMesh"));
}
