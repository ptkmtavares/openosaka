//! The files a model names: `uri` buffers and images that must stay inside the model's folder, `data:` URIs, neighbours
//! beside a model in a mod folder or an archive, textures a model brings, and files that are not models.
use crate::support::mod_models::{convert_files, convert_glb, decoded, png, prop};
use crate::support::modpack::{Scratch, error, write_files, write_mod};
use openosaka_content::contract::{DYNAMICS_BONE, HAIR_NAMES};
use openosaka_import::modpack;
use serde_json::json;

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
    let converted =
        convert_files(&scratch, "prop.gltf", &[]).unwrap_or_else(|e| panic!("a buffer next to the file: {e}"));
    assert_eq!(decoded(&converted).geometries.len(), 1);

    for uri in [
        "../outside.bin",
        "%2e%2e/outside.bin",
        "sub/../../outside.bin",
        "/absolute/outside.bin",
        "\\\\host\\share\\x.bin",
        "C:\\x.bin",
        "C:/x.bin",
        "file:///absolute/outside.bin",
        "http://example.com/x.bin",
        "..",
        "",
    ] {
        let (text, _) = gltf_with_buffer_uri(uri);
        let message = error(convert_files(&scratch, "prop.gltf", &[("prop.gltf", &text)]));
        assert!(message.contains("outside the model folder"), "uri {uri:?}: {message}");
    }

    // A link inside the folder to a file outside it is no way out either.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(scratch.root.join("outside.bin"), dir.join("link.bin")).expect("symlink");
        let (text, _) = gltf_with_buffer_uri("link.bin");
        let message = error(convert_files(&scratch, "prop.gltf", &[("prop.gltf", &text)]));
        assert!(message.contains("outside the model folder") || message.contains("symbolic link"), "{message}");
    }

    // An image outside the folder is refused the same way.
    let mut gl = prop();
    gl.images.push(json!({ "uri": "../outside.png" }));
    gl.textures.push(json!({ "source": 0 }));
    gl.materials[0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0 });
    let (data, text) = (gl.bin.data.clone(), serde_json::to_vec(&gl.json(Some("prop.bin"))).expect("json"));
    write_files(&dir, &[("prop.gltf", &text), ("prop.bin", &data), ("../outside.png", &png(4, 4, [1, 2, 3, 255]))]);
    assert!(error(convert_files(&scratch, "prop.gltf", &[])).contains("outside the model folder"));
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
    let gl = prop();
    let embedded = format!("data:application/octet-stream;base64,{}", base64(&gl.bin.data));
    for (case, uri, neighbour) in [
        ("embedded", embedded.as_str(), None),
        ("percent-encoded", "my%20buffer.bin", Some("my buffer.bin")),
        ("subfolder", "./data/prop.bin", Some("data/prop.bin")),
    ] {
        let scratch = Scratch::new("model-uri-ok");
        let text = serde_json::to_vec(&gl.json(Some(uri))).expect("json");
        let mut files = vec![("prop.gltf", text.as_slice())];
        if let Some(path) = neighbour {
            files.push((path, gl.bin.data.as_slice()));
        }
        let converted = convert_files(&scratch, "prop.gltf", &files).unwrap_or_else(|e| panic!("{case}: {e}"));
        assert_eq!(decoded(&converted).geometries.len(), 1, "{case}");
    }

    // A buffer that is not there, or shorter than it says, is a rejection.
    let text = serde_json::to_vec(&gl.json(Some("gone.bin"))).expect("json");
    for (case, data) in [("missing", None), ("short", Some(&gl.bin.data[..8]))] {
        let scratch = Scratch::new("model-uri-bad");
        let mut files = vec![("prop.gltf", text.as_slice())];
        if let Some(data) = data {
            files.push(("gone.bin", data));
        }
        let message = error(convert_files(&scratch, "prop.gltf", &files));
        assert!(message.contains("gone.bin"), "{case}: {message}");
    }
}

#[test]
fn optional_basis_texture_uses_a_supported_source() {
    let scratch = Scratch::new("model-basis-fallback");
    let mut gl = prop();
    gl.images.push(json!({"uri": "fallback.png"}));
    gl.images.push(json!({"uri": "basis.ktx2"}));
    gl.textures.push(json!({"source": 0, "extensions": {"KHR_texture_basisu": {"source": 1}}}));
    gl.materials[0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": 0});
    let mut document = gl.json(Some("prop.bin"));
    document["extensionsUsed"] = json!(["KHR_texture_basisu"]);
    let png = png(4, 4, [1, 2, 3, 255]);
    let png_path = scratch.root.join("source.png");
    std::fs::write(&png_path, &png).unwrap();
    let ktx = openosaka_import::modpack::convert_texture("textures/basis", &png_path).unwrap();
    let bad_ktx = b"\xabKTX 20\xbb\r\n\x1a\ninvalid BasisLZ";
    let jpeg = b"\xff\xd8\xff\xd9";
    let convert = |doc: &serde_json::Value, core: &[u8], basis: &[u8]| {
        let text = serde_json::to_vec(doc).unwrap();
        convert_files(
            &scratch,
            "prop.gltf",
            &[("prop.gltf", &text), ("prop.bin", &gl.bin.data), ("fallback.png", core), ("basis.ktx2", basis)],
        )
    };
    for (case, core, basis) in
        [("PNG fallback", png.as_slice(), bad_ktx.as_slice()), ("KTX2 extension", jpeg.as_slice(), ktx.as_slice())]
    {
        let result = convert(&document, core, basis).unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(decoded(&result).geometries.len(), 1, "{case}");
    }
    let error = convert(&document, jpeg, bad_ktx).unwrap_err().to_string();
    assert!(error.contains("image 0") && error.contains("image 1"), "{error}");
    document["extensionsRequired"] = json!(["KHR_texture_basisu"]);
    let error = convert(&document, &png, bad_ktx).unwrap_err().to_string();
    assert!(error.contains("image 1"), "{error}");
    let result = convert(&document, jpeg, &ktx).expect("required supported KTX2");
    assert_eq!(decoded(&result).geometries.len(), 1);
}

/// A material naming a texture that neither the model nor OSAKA has keeps the game from starting with the mod, so the
/// build refuses it.
#[test]
fn a_material_naming_a_texture_without_an_image_is_refused() {
    let scratch = Scratch::new("model-unbound-texture");
    let content = scratch.root.join("content");
    let mut writer = openosaka_import::ContentWriter::new(&content.join("base")).expect("writer");
    let mut actor = prop();
    for name in ["osakaRoot", DYNAMICS_BONE].into_iter().chain(HAIR_NAMES) {
        let node = actor.node(json!({ "name": name }));
        actor.roots.push(node);
    }
    writer.put("models/OSAKA", "glb", &convert_glb(&actor).expect("actor")).expect("OSAKA");
    writer.finish(Vec::new(), Vec::new()).expect("base");
    let mut gl = prop();
    gl.materials[0]["extras"] = json!({ "openosaka": { "resource": "PICK_WOOD" } });
    let source = scratch.src("pick");
    write_mod(&source, "pick", &[("models/PICK.glb", &gl.glb())]);
    let message = error(modpack::add(&content, &scratch.mods(), &source));
    assert!(message.contains("material") && message.contains("PICK_WOOD"), "{message}");
}
