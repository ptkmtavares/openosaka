//! Mod models built through `mod add` against a synthetic base: neighbours of a model in a folder or an archive,
//! subfolders, and embedded or neighbouring images.
use crate::support::mod_models::{Prim, png, prop};
use crate::support::modpack::{Scratch, error, mod_toml, stored, write_files};
use openosaka_content::Origin;
use serde_json::json;

#[test]
fn embedded_and_neighbouring_images_become_textures_of_the_mod() {
    let scratch = Scratch::synthetic("model-textures");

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
    assert_eq!(store.origin("textures/Green_Wall"), Some(Origin::Mod("tex-mod")));
    assert_eq!(store.origin("textures/side"), Some(Origin::Mod("tex-mod")));
    let green = store.load_texture("Green_Wall").expect("texture");
    assert_eq!((green.width, green.height), (8, 8));
    // The scene binds both textures.
    let assets = openosaka_scene::scene::SceneAssets::resolve(
        &store,
        &openosaka_scene::Catalog::of(openosaka_rules::Ruleset::builtin()),
        &["PROP"],
    )
    .unwrap_or_else(|e| panic!("SceneAssets: {e}"));
    assert!(assets.textures.iter().any(|t| t.name == "Green_Wall"));
    assert!(assets.textures.iter().any(|t| t.name == "side" && t.image.alpha), "alpha survives the conversion");
}

#[test]
fn zip_mods_read_model_neighbours_from_the_archive() {
    let scratch = Scratch::synthetic("model-zip");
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
    drop(scratch);

    // The archive's neighbours are the only ones: a file that is not in it is not read from anywhere else.
    let scratch = Scratch::synthetic("model-zip-missing");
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
fn models_in_subfolders_find_their_neighbours_beside_them() {
    let scratch = Scratch::synthetic("model-subfolder");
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
