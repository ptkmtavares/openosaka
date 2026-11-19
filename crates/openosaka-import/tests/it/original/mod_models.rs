//! Mod models built through `mod add` against content imported from the original game: neighbours of a model in a
//! folder or an archive, garments, and patches.
use crate::support::mod_models::{Gl, Prim, png, prop, skinned, skinned_with};
use crate::support::modpack::{Scratch, error, mod_toml, stored, write_files, write_mod};
use openosaka_content::model::{NodeReference, PrimitiveMode};
use serde_json::json;

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn embedded_and_neighbouring_images_become_textures_of_the_mod() {
    let scratch = Scratch::new("model-textures");

    let mut gl = prop();
    let embedded = png(8, 8, [10, 200, 30, 255]);
    let view = gl.bin.view(&embedded);
    gl.images.push(json!({ "name": "Green Wall.png", "mimeType": "image/png", "bufferView": view }));
    gl.images.push(json!({ "uri": "side.png" }));
    gl.textures.push(json!({ "source": 0 }));
    gl.textures.push(json!({ "source": 1 }));
    gl.materials[0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0 });
    let second = gl.material("side");
    gl.materials[second]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 1 });
    let mesh = gl.mesh("Side", &[Prim::quad(second)]);
    let side = gl.node(json!({ "name": "Side", "mesh": mesh, "translation": [0.0, 2.0, 0.0] }));
    gl.roots.push(side);
    let text = serde_json::to_vec(&gl.json(Some("prop.bin"))).expect("json");
    scratch
        .build_mod(
            "tex-mod",
            &[
                ("models/PROP.gltf", &text),
                ("models/prop.bin", &gl.bin.data),
                ("models/side.png", &png(4, 4, [200, 10, 10, 128])),
            ],
        )
        .unwrap_or_else(|e| panic!("add: {e}"));

    let store = scratch.store();
    let model = store.load_model("PROP").expect("PROP");
    let wall = model.materials.iter().find(|m| m.name == "wall").expect("wall");
    assert_eq!(wall.texture_name.as_deref(), Some("Green_Wall"), "the image's name, made a safe resource name");
    let side = model.materials.iter().find(|m| m.name == "side").expect("side");
    assert_eq!(side.texture_name.as_deref(), Some("side"), "the file's stem");
    assert_eq!(store.origin("textures/Green_Wall"), Some("tex-mod"));
    assert_eq!(store.origin("textures/side"), Some("tex-mod"));
    let green = store.load_texture("Green_Wall").expect("texture");
    assert_eq!((green.width, green.height), (8, 8));
    // The scene binds both textures.
    let assets =
        openosaka_scene::scene::SceneAssets::resolve(&store, &["PROP"]).unwrap_or_else(|e| panic!("SceneAssets: {e}"));
    assert!(assets.textures.iter().any(|t| t.name == "Green_Wall"));
    assert!(assets.textures.iter().any(|t| t.name == "side" && t.image.alpha), "alpha survives the conversion");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn zip_mods_read_model_neighbours_from_the_archive() {
    let scratch = Scratch::new("model-zip");
    let gl = prop();
    let gltf = serde_json::to_vec(&gl.json(Some("PROP.bin"))).expect("json");
    let manifest = mod_toml("zip-mod");
    let archive = scratch.root.join("src/zip-mod.zip");
    stored(
        &archive,
        &[("mod.toml", manifest.as_bytes()), ("models/PROP.gltf", &gltf), ("models/PROP.bin", &gl.bin.data)],
    );
    let report = scratch.add(&archive).unwrap_or_else(|e| panic!("add: {e}"));
    assert_eq!(report.build.resources, ["models/PROP"]);
    assert_eq!(scratch.store().load_model("PROP").expect("PROP").geometries.len(), 1);

    // The archive's neighbours are the only ones: a file that is not in it is not read from anywhere else.
    let scratch = Scratch::new("model-zip-missing");
    write_files(&scratch.root, &[("models/PROP.bin", &gl.bin.data)]);
    let archive = scratch.root.join("src/zip-mod.zip");
    stored(&archive, &[("mod.toml", manifest.as_bytes()), ("models/PROP.gltf", &gltf)]);
    let message = error(scratch.add(&archive));
    assert!(message.contains("models/PROP.gltf") && message.contains("PROP.bin"), "{message}");
    for uri in ["../PROP.bin", "/PROP.bin", "models/../PROP.bin"] {
        let gltf = serde_json::to_vec(&gl.json(Some(uri))).expect("json");
        stored(
            &archive,
            &[("mod.toml", manifest.as_bytes()), ("models/PROP.gltf", &gltf), ("models/PROP.bin", &gl.bin.data)],
        );
        let message = error(scratch.add(&archive));
        assert!(message.contains("outside the model folder"), "uri {uri}: {message}");
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn models_in_subfolders_find_their_neighbours_beside_them() {
    let scratch = Scratch::new("model-subfolder");
    let gl = prop();
    let gltf = serde_json::to_vec(&gl.json(Some("prop.bin"))).expect("json");
    let report = scratch
        .build_mod(
            "sub-mod",
            &[
                ("models/props/PROP.gltf", &gltf),
                ("models/props/prop.bin", &gl.bin.data),
                ("models/prop.bin", b"not this one"),
            ],
        )
        .unwrap_or_else(|e| panic!("add: {e}"));
    assert_eq!(report.build.resources, ["models/props/PROP"]);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn garments_with_external_bones_bind_osaka_and_unknown_bones_are_refused() {
    let scratch = Scratch::new("model-garment");
    let osaka = scratch.store().load_model("OSAKA").expect("OSAKA");
    let bones: Vec<String> =
        osaka.transforms.iter().filter(|t| t.bind_tail.is_some()).take(2).map(|t| t.name.clone()).collect();
    assert_eq!(bones.len(), 2);
    let garment = |names: [&str; 2]| {
        let mut gl = Gl::new();
        let material = gl.material("dress");
        let joints: Vec<usize> = names
            .iter()
            .map(|n| gl.node(json!({ "name": n, "extras": { "openosaka": { "external_bone": true } } })))
            .collect();
        let skin = gl.skin(&joints);
        let mesh = skinned_with(&mut gl, "Dress", material, [0, 1]);
        let node = gl.node(json!({ "name": "Dress", "mesh": mesh, "skin": skin }));
        gl.roots = [joints, vec![node]].concat();
        gl.glb()
    };
    let source = scratch.src("garment");
    write_mod(&source, "garment-mod", &[("models/PROP.glb", &garment([&bones[0], &bones[1]]))]);
    scratch.add(&source).unwrap_or_else(|e| panic!("add: {e}"));
    let store = scratch.store();
    let model = store.load_model("PROP").expect("PROP");
    assert!(model.transforms.iter().all(|t| t.bind_tail.is_none()), "a garment has no skeleton of its own");
    assert_eq!(model.materials[0].bone_names, bones);
    let assets = openosaka_scene::scene::SceneAssets::resolve(&store, &["OSAKA", "PROP"])
        .unwrap_or_else(|e| panic!("SceneAssets: {e}"));
    let prop = assets.assets.iter().position(|a| a.name == "PROP").expect("PROP asset");
    assert!(
        assets.assets[prop].material_bones[0].iter().all(|binding| assets.assets[binding.asset].name == "OSAKA"),
        "the bones are OSAKA's"
    );

    let source = scratch.src("bad-garment");
    write_mod(&source, "bad-garment", &[("models/PROP.glb", &garment([&bones[0], "NoSuchBone"]))]);
    let message = error(scratch.add(&source));
    assert!(message.contains("NoSuchBone"), "{message}");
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
