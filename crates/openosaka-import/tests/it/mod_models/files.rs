//! The files a model names: `uri` buffers and images that must stay inside the model's folder, `data:` URIs, neighbours
//! beside a model in a mod folder or an archive, textures a model brings, and files that are not models.
use super::{Prim, convert_model, decoded, error, png, prop, write_files};
use crate::modpack::{Scratch, mod_toml, stored, write_mod};
use serde_json::json;
use std::collections::HashSet;

fn gltf_with_buffer_uri(uri: &str) -> (Vec<u8>, Vec<u8>) {
    let gl = prop();
    (serde_json::to_vec(&gl.json(Some(uri))).expect("json"), gl.bin.data.clone())
}

#[test]
fn gltf_external_uri_outside_folder_rejected() {
    let scratch = Scratch::new("model-uri");
    let dir = scratch.root.join("in");
    let (text, data) = gltf_with_buffer_uri("prop.bin");
    write_files(&dir, &[("prop.gltf", &text), ("prop.bin", &data)]);
    write_files(&scratch.root, &[("outside.bin", &data)]);
    let converted = convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new())
        .unwrap_or_else(|e| panic!("a buffer next to the file: {e}"));
    assert_eq!(decoded(&converted).geometries.len(), 1);

    for uri in [
        "../outside.bin",
        "%2e%2e/outside.bin",
        "sub/../../outside.bin",
        "/etc/passwd",
        "\\\\host\\share\\x.bin",
        "C:\\x.bin",
        "C:/x.bin",
        "file:///etc/passwd",
        "http://example.com/x.bin",
        "..",
        "",
    ] {
        let (text, _) = gltf_with_buffer_uri(uri);
        write_files(&dir, &[("prop.gltf", &text)]);
        let message = error(convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new()));
        assert!(message.contains("outside the model folder"), "uri {uri:?}: {message}");
    }

    // A link inside the folder to a file outside it is no way out either.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(scratch.root.join("outside.bin"), dir.join("link.bin")).expect("symlink");
        let (text, _) = gltf_with_buffer_uri("link.bin");
        write_files(&dir, &[("prop.gltf", &text)]);
        let message = error(convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new()));
        assert!(message.contains("outside the model folder") || message.contains("symbolic link"), "{message}");
    }

    // An image outside the folder is refused the same way.
    let mut gl = prop();
    gl.images.push(json!({ "uri": "../outside.png" }));
    gl.textures.push(json!({ "source": 0 }));
    gl.materials[0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0 });
    let (data, text) = (gl.bin.data.clone(), serde_json::to_vec(&gl.json(Some("prop.bin"))).expect("json"));
    write_files(&dir, &[("prop.gltf", &text), ("prop.bin", &data), ("../outside.png", &png(4, 4, [1, 2, 3, 255]))]);
    assert!(error(convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new())).contains("outside the model folder"));
}

#[test]
fn gltf_buffers_may_be_embedded_or_percent_encoded_neighbours() {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let base64 = |data: &[u8]| {
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for k in 0..4 {
                if k <= chunk.len() {
                    out.push(TABLE[((n >> (18 - 6 * k)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    };
    let scratch = Scratch::new("model-uri-ok");
    let dir = scratch.root.join("in");
    let gl = prop();
    let embedded = format!("data:application/octet-stream;base64,{}", base64(&gl.bin.data));
    let text = serde_json::to_vec(&gl.json(Some(&embedded))).expect("json");
    write_files(&dir, &[("prop.gltf", &text)]);
    assert_eq!(
        decoded(&convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new()).unwrap_or_else(|e| panic!("{e}")))
            .geometries
            .len(),
        1
    );

    let text = serde_json::to_vec(&gl.json(Some("my%20buffer.bin"))).expect("json");
    write_files(&dir, &[("prop.gltf", &text), ("my buffer.bin", &gl.bin.data)]);
    assert_eq!(
        decoded(&convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new()).unwrap_or_else(|e| panic!("{e}")))
            .geometries
            .len(),
        1
    );

    // A sub-folder below the model is inside the folder.
    let text = serde_json::to_vec(&gl.json(Some("./data/prop.bin"))).expect("json");
    write_files(&dir, &[("prop.gltf", &text), ("data/prop.bin", &gl.bin.data)]);
    assert!(convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new()).is_ok());

    // A buffer that is not there, or shorter than it says, is a rejection.
    let text = serde_json::to_vec(&gl.json(Some("gone.bin"))).expect("json");
    write_files(&dir, &[("prop.gltf", &text)]);
    assert!(error(convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new())).contains("gone.bin"));
    write_files(&dir, &[("gone.bin", &gl.bin.data[..8])]);
    assert!(error(convert_model("PROP", &dir.join("prop.gltf"), &HashSet::new())).contains("gone.bin"));
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn embedded_and_neighbouring_images_become_textures_of_the_mod() {
    let scratch = Scratch::new("model-textures");
    let source = scratch.src("pack");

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
    write_mod(
        &source,
        "tex-mod",
        &[
            ("models/PROP.gltf", &text),
            ("models/prop.bin", &gl.bin.data),
            ("models/side.png", &png(4, 4, [200, 10, 10, 128])),
        ],
    );
    scratch.add(&source).unwrap_or_else(|e| panic!("add: {e}"));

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
    let source = scratch.src("pack");
    let gl = prop();
    let gltf = serde_json::to_vec(&gl.json(Some("prop.bin"))).expect("json");
    write_mod(
        &source,
        "sub-mod",
        &[
            ("models/props/PROP.gltf", &gltf),
            ("models/props/prop.bin", &gl.bin.data),
            ("models/prop.bin", b"not this one"),
        ],
    );
    let report = scratch.add(&source).unwrap_or_else(|e| panic!("add: {e}"));
    assert_eq!(report.build.resources, ["models/props/PROP"]);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn unrecognised_model_files_are_refused_by_name() {
    let scratch = Scratch::new("model-formats");
    for file in ["models/PROP.fbx", "models/PROP.blend", "models/PROP.txt", "models/PROP.json"] {
        let source = scratch.src(&file.replace('/', "_"));
        write_mod(&source, "formats", &[(file, b"x")]);
        let message = error(scratch.add(&source));
        assert!(message.contains(file) && message.contains("unrecognized") && message.contains("glTF"), "{message}");
    }
}
