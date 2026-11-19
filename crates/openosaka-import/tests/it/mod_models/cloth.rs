//! Cloth: `extras.openosaka.cloth` and the garment `physics` profile as Blender writes them (a String holding JSON),
//! checked against the vertices and run through the solver.
use crate::support::mod_models::{Gl, Prim, blender_skirt, convert_glb, ok, skinned_quad, skinned_with, skirt_json};
use crate::support::modpack::error;
use openosaka_content::ModelAsset;
use openosaka_content::model::ShaderKind;
use serde_json::{Value, json};

#[test]
fn cloth_extras_pass_through_and_are_checked_against_the_vertices() {
    let build = |groups: Value| {
        let mut gl = Gl::new();
        let material = gl.material("cloth_mat");
        gl.materials[material]["extras"] = json!({ "openosaka": {
            "shader": "dynamic", "source_type": 6,
            "cloth": { "kind": 6, "groups": groups, "dynamics_bone": "DynamicsBone" },
        } });
        let bones: Vec<usize> = ["DynamicsBone", "b1", "b2"].iter().map(|n| gl.node(json!({ "name": n }))).collect();
        let skin = gl.skin(&bones);
        let mesh = skinned_with(&mut gl, "Skirt", material, [1, 2]);
        let node = gl.node(json!({ "name": "Skirt", "mesh": mesh, "skin": skin }));
        gl.roots = [bones, vec![node]].concat();
        gl
    };
    let model = ok(&build(json!([[1], [2], [3], [0]])));
    let cloth = model.materials[0].cloth.as_ref().expect("cloth");
    assert_eq!(
        (cloth.kind, cloth.groups.clone(), cloth.dynamics_bone.as_str()),
        (6, vec![vec![1], vec![2], vec![3], vec![0]], "DynamicsBone")
    );
    assert_eq!(model.materials[0].shader, ShaderKind::Dynamic);
    assert!(model.materials[0].bone_names.iter().any(|b| b == "DynamicsBone"), "the cloth anchor joins the palette");
    assert_eq!(model.geometries[0].stride, 56, "a type-6 cloth has 2 lanes");
    // The vertex order is the input's: indices past the model's 4 vertices, or a group per vertex missing, are refused.
    let message = error(convert_glb(&build(json!([[1], [2], [3], [4]]))));
    assert!(message.contains("cloth"), "{message}");
    let message = error(convert_glb(&build(json!([[1], [2]]))));
    assert!(message.contains("cloth"), "{message}");
}

#[test]
fn blender_shaped_material_with_a_string_osaka_property_converts() {
    let osaka =
        skirt_json(json!([[1], [2], [3], [0]]), json!({ "class": "skirt", "clearance": 0.08, "friction": 0.25 }));
    let model = ok(&blender_skirt(skinned_quad(), osaka));
    let cloth = model.materials[0].cloth.as_ref().expect("cloth read from the String");
    assert_eq!((cloth.kind, cloth.groups.len()), (6, 4));
    let physics = model.physics.as_ref().expect("the profile reaches the model");
    let (material, profile) = &physics.cloth[0];
    assert_eq!(material, "cloth_mat");
    assert_eq!(
        (profile.clearance, profile.friction, profile.class),
        (0.08, 0.25, openosaka_content::physics::Class::Skirt)
    );
    assert_eq!(
        profile.stick,
        openosaka_content::physics::ClothProfile::skirt().stick,
        "the class fills what it leaves out"
    );
    assert_eq!(physics.profile("cloth_mat"), *profile);
}

#[test]
fn a_blender_shaped_skirt_without_groups_converts_and_the_solver_derives_its_links() {
    // Blender cannot author vertex indices of an exported mesh: `groups` is left out and the links come from the triangles.
    let mut osaka = skirt_json(json!([]), json!({ "class": "skirt" }));
    osaka["cloth"].as_object_mut().expect("cloth").remove("groups");
    let model = ok(&blender_skirt(skinned_quad(), osaka));
    let cloth = model.materials[0].cloth.as_ref().expect("cloth");
    assert_eq!(
        (cloth.kind, cloth.groups.is_empty()),
        (6, true),
        "no groups: the solver derives the links when it builds"
    );
    let profile = model.physics.as_ref().expect("physics").profile("cloth_mat");
    openosaka_scene::secondary::DynamicCloth::new(&model.geometries[0], &model.materials[0], &profile)
        .expect("the solver derives the links of the quad");
    // Groups that are there are still checked against the vertices: a list of the wrong length is refused by name.
    let message = error(convert_glb(&blender_skirt(skinned_quad(), skirt_json(json!([[1], [2]]), json!({})))));
    assert!(message.contains("cloth_mat") && message.contains("groups"), "{message}");
    // Without groups there must be a triangle to link: a mesh with none is refused by name, at build time.
    let mut flat = skinned_quad();
    flat.idx = Some(vec![0, 0, 1]);
    let mut osaka = skirt_json(json!([]), json!({}));
    osaka["cloth"].as_object_mut().expect("cloth").remove("groups");
    let message = error(convert_glb(&blender_skirt(flat, osaka)));
    assert!(message.contains("cloth_mat") && message.contains("triangle"), "{message}");
}

/// Two quads side by side, as an exporter writes them when the UV map is cut along the shared edge: the vertices 4 and 7 repeat
/// 1 and 2 with another UV. The top row (y = 1) hangs from the body's joints; the lower row also weighs the dynamics bone
/// (joint 0), so it is loose.
fn seam_split_strip() -> Prim {
    let mut strip = skinned_quad();
    strip.pos = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0], // quad A
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [1.0, 1.0, 0.0], // quad B: 4 repeats 1, 7 repeats 2
    ];
    strip.norm = Some(vec![[0.0, 0.0, 1.0]; 8]);
    strip.uv = Some((0..8).map(|i| [i as f32 * 0.125, 0.0]).collect());
    let hem = |vertex: usize| strip.pos[vertex][1] == 0.0;
    strip.joints = Some((0..8).map(|v| if hem(v) { [0, 1, 0, 0] } else { [1, 2, 0, 0] }).collect());
    strip.weights = Some(vec![[0.5, 0.5, 0.0, 0.0]; 8]);
    strip.idx = Some(vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    strip
}

/// The solver takes the model: loose points exist, and 60 updates of a swaying body keep every point finite and the welded
/// copies (4 of 1, 7 of 2) together.
fn assert_the_seam_split_cloth_stays_welded(model: &ModelAsset) {
    assert_eq!(model.geometries[0].vertex_count, 8, "the split copies stay separate vertices");
    let at = |vertex: usize| {
        let row = &model.geometries[0].vertex_bytes[vertex * 56..vertex * 56 + 12];
        [0, 4, 8].map(|k| f32::from_le_bytes([row[k], row[k + 1], row[k + 2], row[k + 3]]))
    };
    for (copy, original) in [(4, 1), (7, 2)] {
        assert_eq!(at(copy), at(original), "vertex {copy} repeats vertex {original}");
    }
    let profile = model.physics.as_ref().expect("physics").profile("cloth_mat");
    let mut solver = openosaka_scene::secondary::DynamicCloth::new(&model.geometries[0], &model.materials[0], &profile)
        .expect("cloth");
    assert!(solver.loose().iter().any(|loose| *loose) && solver.loose().iter().any(|loose| !*loose));
    let far = {
        let mut matrix = openosaka_core::math::identity();
        matrix[13] = 1000.0;
        matrix
    };
    let parents = openosaka_scene::secondary::ColliderParents { koshi: far, leg_l1: far, leg_r1: far };
    let mut force = [0.0; 3];
    for update in 0..60 {
        let mut sway = openosaka_core::math::identity();
        sway[12] = (update as f32 * 0.2).sin() * 3.0;
        let palettes = [openosaka_core::math::identity(), sway, sway];
        let frame = openosaka_scene::secondary::ClothFrame { palettes: &palettes, parents, elapsed_ms: 16.7 };
        solver.update(frame, &mut force).expect("the solver steps");
    }
    let points = solver.current_points();
    assert!(points.iter().flatten().all(|value| value.is_finite()), "{points:?}");
    for (copy, original) in [(4, 1), (7, 2)] {
        let apart: f32 = (0..3).map(|k| (points[copy][k] - points[original][k]).powi(2)).sum::<f32>().sqrt();
        assert!(apart < 1.0, "vertex {copy} stays welded to {original}: {apart}");
    }
}

#[test]
fn a_seam_split_strip_carries_its_vertex_order_and_the_welding_groups() {
    // The groups the author lists weld the copies with zero-length links.
    let groups = json!([[1, 3], [0, 2, 4], [1, 3, 7], [0, 2], [1, 5, 7], [4, 6], [5, 7], [2, 4, 6]]);
    let model = ok(&blender_skirt(seam_split_strip(), skirt_json(groups.clone(), json!({ "class": "skirt" }))));
    let cloth = model.materials[0].cloth.as_ref().expect("cloth");
    assert_eq!(serde_json::to_value(&cloth.groups).expect("groups"), groups, "vertex order and the links are carried");
    for (copy, original) in [(4, 1), (7, 2)] {
        assert!(cloth.groups[copy].contains(&(original as u32)), "vertex {copy}'s group welds it to {original}");
    }
    assert_the_seam_split_cloth_stays_welded(&model);
}

#[test]
fn a_seam_split_strip_without_groups_stays_one_welded_cloth() {
    // The same exporter output with no `groups` at all: the solver derives the triangles' edges and welds the copies itself.
    let mut osaka = skirt_json(json!([]), json!({ "class": "skirt" }));
    osaka["cloth"].as_object_mut().expect("cloth").remove("groups");
    let model = ok(&blender_skirt(seam_split_strip(), osaka));
    assert!(model.materials[0].cloth.as_ref().expect("cloth").groups.is_empty());
    assert_the_seam_split_cloth_stays_welded(&model);
}

#[test]
fn a_cloth_the_solver_cannot_build_is_refused_by_name() {
    let groups = json!([[1], [2], [3], [0]]);
    let skirt = |prim: Prim, osaka: Value| error(convert_glb(&blender_skirt(prim, osaka)));
    // A type 6 skirt reads two lanes per vertex: a third weight makes 60-byte vertices.
    let mut three = skinned_quad();
    three.joints = Some(vec![[1, 2, 0, 0]; 4]);
    three.weights = Some(vec![[0.4, 0.3, 0.3, 0.0]; 4]);
    let message = skirt(three, skirt_json(groups.clone(), json!({})));
    assert!(message.contains("cloth_mat") && message.contains("56"), "{message}");
    // A cloth with no link at all.
    let message = skirt(skinned_quad(), skirt_json(json!([[], [], [], []]), json!({})));
    assert!(message.contains("cloth_mat") && message.contains("link"), "{message}");
    // `source_type` omitted follows `cloth.kind` (it was 7 whatever the kind).
    let mut osaka = skirt_json(groups, json!({}));
    osaka.as_object_mut().expect("object").remove("source_type");
    let model = ok(&blender_skirt(skinned_quad(), osaka));
    assert_eq!(model.materials[0].source_type, 6);
}

#[test]
fn a_type7_cloth_weighed_on_two_joints_still_gets_the_type7_layout() {
    // Blender cannot write `influences`: a type 7 cloth whose vertices all have two joints is still 60-byte vertices.
    let mut osaka = skirt_json(json!([[1], [2], [3], [0]]), json!({}));
    osaka["source_type"] = json!(7);
    osaka["cloth"]["kind"] = json!(7);
    let model = ok(&blender_skirt(skinned_quad(), osaka));
    assert_eq!(model.geometries[0].stride, 60);
}

#[test]
fn a_cloth_whose_dynamics_bone_is_not_in_the_palette_is_a_build_error_naming_the_material() {
    let mut osaka = skirt_json(json!([[1], [2], [3], [0]]), json!({ "class": "skirt" }));
    osaka["cloth"]["dynamics_bone"] = json!("NoSuchBone");
    let message = error(convert_glb(&blender_skirt(skinned_quad(), osaka)));
    assert!(
        message.contains("cloth_mat") && message.contains("NoSuchBone") && message.contains("palette"),
        "{message}"
    );
}
