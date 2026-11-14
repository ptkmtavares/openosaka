//! Mod models: `modpack::convert_model` turns a glTF/GLB into the GLB the runtime reads
//! and proves it with the runtime's own `decode_glb_model` + `validate_model`. The input glTF files are built here.
use crate::modpack::{Scratch, error, mod_toml, stored, write_files, write_mod};
use openosaka_content::ModelAsset;
use openosaka_content::contract::validate_model;
use openosaka_content::model::{NodeReference, PrimitiveMode, ShaderKind, decode_glb_model};
use openosaka_import::modpack::convert_model;
use serde_json::{Value, json};
use std::collections::HashSet;

// ------------------------------------------------------------------------------------------------ glTF builder

#[derive(Default)]
struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn view(&mut self, bytes: &[u8]) -> usize {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        self.views.push(json!({ "buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len() }));
        self.data.extend_from_slice(bytes);
        self.views.len() - 1
    }

    fn accessor(&mut self, bytes: &[u8], component: u32, count: usize, kind: &str) -> usize {
        let view = self.view(bytes);
        self.accessors.push(json!({ "bufferView": view, "componentType": component, "count": count, "type": kind }));
        self.accessors.len() - 1
    }

    fn floats<const N: usize>(&mut self, data: &[[f32; N]], kind: &str) -> usize {
        let bytes: Vec<u8> = data.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        self.accessor(&bytes, 5126, data.len(), kind)
    }

    fn u16s<const N: usize>(&mut self, data: &[[u16; N]], kind: &str) -> usize {
        let bytes: Vec<u8> = data.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        self.accessor(&bytes, 5123, data.len(), kind)
    }

    fn indices(&mut self, data: &[u16]) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.accessor(&bytes, 5123, data.len(), "SCALAR")
    }
}

/// One primitive's data; `json` stores it in a [`Bin`].
#[derive(Clone)]
struct Prim {
    pos: Vec<[f32; 3]>,
    norm: Option<Vec<[f32; 3]>>,
    uv: Option<Vec<[f32; 2]>>,
    color: Option<Vec<[f32; 4]>>,
    joints: Option<Vec<[u16; 4]>>,
    weights: Option<Vec<[f32; 4]>>,
    idx: Option<Vec<u16>>,
    mode: Option<u32>,
    material: usize,
    extras: Option<Value>,
}

impl Prim {
    /// Two triangles over a unit square in the XY plane (counter-clockwise seen from +Z).
    fn quad(material: usize) -> Self {
        Self {
            pos: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            norm: Some(vec![[0.0, 0.0, 1.0]; 4]),
            uv: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
            color: None,
            joints: None,
            weights: None,
            idx: Some(vec![0, 1, 2, 0, 2, 3]),
            mode: None,
            material,
            extras: None,
        }
    }

    fn json(&self, bin: &mut Bin) -> Value {
        let mut attributes = serde_json::Map::new();
        attributes.insert("POSITION".into(), json!(bin.floats(&self.pos, "VEC3")));
        if let Some(n) = &self.norm {
            attributes.insert("NORMAL".into(), json!(bin.floats(n, "VEC3")));
        }
        if let Some(uv) = &self.uv {
            attributes.insert("TEXCOORD_0".into(), json!(bin.floats(uv, "VEC2")));
        }
        if let Some(c) = &self.color {
            attributes.insert("COLOR_0".into(), json!(bin.floats(c, "VEC4")));
        }
        if let Some(j) = &self.joints {
            attributes.insert("JOINTS_0".into(), json!(bin.u16s(j, "VEC4")));
        }
        if let Some(w) = &self.weights {
            attributes.insert("WEIGHTS_0".into(), json!(bin.floats(w, "VEC4")));
        }
        let mut prim = json!({ "attributes": attributes, "material": self.material });
        if let Some(idx) = &self.idx {
            prim["indices"] = json!(bin.indices(idx));
        }
        if let Some(mode) = self.mode {
            prim["mode"] = json!(mode);
        }
        if let Some(extras) = &self.extras {
            prim["extras"] = extras.clone();
        }
        prim
    }
}

/// A glTF document under construction.
struct Gl {
    bin: Bin,
    nodes: Vec<Value>,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    skins: Vec<Value>,
    textures: Vec<Value>,
    images: Vec<Value>,
    roots: Vec<usize>,
}

impl Gl {
    fn new() -> Self {
        Self {
            bin: Bin::default(),
            nodes: Vec::new(),
            meshes: Vec::new(),
            materials: Vec::new(),
            skins: Vec::new(),
            textures: Vec::new(),
            images: Vec::new(),
            roots: Vec::new(),
        }
    }

    fn material(&mut self, name: &str) -> usize {
        self.materials
            .push(json!({ "name": name, "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }));
        self.materials.len() - 1
    }

    fn mesh(&mut self, name: &str, prims: &[Prim]) -> usize {
        let primitives: Vec<Value> = prims.iter().map(|p| p.json(&mut self.bin)).collect();
        self.meshes.push(json!({ "name": name, "primitives": primitives }));
        self.meshes.len() - 1
    }

    fn node(&mut self, node: Value) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// A skin over `joints` (node indices) with identity inverse bind matrices.
    fn skin(&mut self, joints: &[usize]) -> usize {
        let identity: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let ibm = self.bin.floats(&vec![identity; joints.len()], "MAT4");
        self.skins.push(json!({ "joints": joints, "inverseBindMatrices": ibm }));
        self.skins.len() - 1
    }

    /// The glTF JSON; `buffer_uri` is the uri of the one buffer (`None` = the GLB chunk).
    fn json(&self, buffer_uri: Option<&str>) -> Value {
        let mut buffer = json!({ "byteLength": self.bin.data.len() });
        if let Some(uri) = buffer_uri {
            buffer["uri"] = json!(uri);
        }
        let mut root = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": self.roots }],
            "nodes": self.nodes,
            "meshes": self.meshes,
            "materials": self.materials,
            "buffers": [buffer],
            "bufferViews": self.bin.views,
            "accessors": self.bin.accessors,
        });
        if !self.skins.is_empty() {
            root["skins"] = json!(self.skins);
        }
        if !self.textures.is_empty() {
            root["textures"] = json!(self.textures);
            root["images"] = json!(self.images);
        }
        root
    }

    fn glb(&self) -> Vec<u8> {
        pack(&self.json(None), &self.bin.data)
    }
}

fn pack(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(json).expect("json");
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut bin = bin.to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let total = 12 + 8 + text.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    out
}

/// A single static quad: one root node with one mesh, one material.
fn prop() -> Gl {
    let mut gl = Gl::new();
    let material = gl.material("wall");
    let mesh = gl.mesh("Quad", &[Prim::quad(material)]);
    let node = gl.node(json!({ "name": "Quad", "mesh": mesh }));
    gl.roots = vec![node];
    gl
}

// --------------------------------------------------------------------------------------------------- helpers

/// `files` written under `scratch/in/` and `main` converted with the path API.
fn convert_files(scratch: &Scratch, main: &str, files: &[(&str, &[u8])]) -> openosaka_import::Result<Vec<u8>> {
    let dir = scratch.root.join("in");
    write_files(&dir, files);
    convert_model("PROP", &dir.join(main), &HashSet::new())
}

fn decoded(bytes: &[u8]) -> ModelAsset {
    let model =
        decode_glb_model("PROP", bytes).unwrap_or_else(|e| panic!("the runtime refuses the converted GLB: {e}"));
    validate_model(&model).unwrap_or_else(|e| panic!("the converted GLB breaks the contract: {e}"));
    model
}

fn convert_glb(gl: &Gl) -> openosaka_import::Result<Vec<u8>> {
    let scratch = Scratch::new("model-glb");
    convert_files(&scratch, "prop.glb", &[("prop.glb", &gl.glb())])
}

fn ok(gl: &Gl) -> ModelAsset {
    decoded(&convert_glb(gl).unwrap_or_else(|e| panic!("convert: {e}")))
}

fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = ::png::Encoder::new(&mut out, width, height);
    encoder.set_color(::png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&rgba.repeat(width as usize * height as usize)).expect("png");
    drop(writer); // writes the IEND chunk
    out
}

// ------------------------------------------------------------------------------------------------ glTF uri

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

// ------------------------------------------------------------------------------------------- normalisation

/// A skinned quad of `lanes` influences: vertex weights `weights`, all joints distinct per lane.
fn skinned(gl: &mut Gl, mesh: &str, material: usize, weights: [f32; 4]) -> usize {
    let mut prim = Prim::quad(material);
    prim.joints = Some(vec![[0, 1, 2, 3]; 4]);
    prim.weights = Some(vec![weights; 4]);
    gl.mesh(mesh, &[prim])
}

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

// ------------------------------------------------------------------------------------------- hostile input

fn convert_json(edit: impl Fn(&mut Value)) -> openosaka_import::Result<Vec<u8>> {
    let gl = prop();
    let mut json = gl.json(None);
    edit(&mut json);
    let scratch = Scratch::new("model-hostile");
    convert_files(&scratch, "prop.glb", &[("prop.glb", &pack(&json, &gl.bin.data))])
}

#[test]
fn malformed_gltf_is_refused_with_a_message() {
    #[expect(clippy::type_complexity, reason = "a table of (case name, glTF mutation, expected message)")]
    let cases: Vec<(&str, Box<dyn Fn(&mut Value)>, &str)> = vec![
        ("mode points", Box::new(|j| j["meshes"][0]["primitives"][0]["mode"] = json!(0)), "mode"),
        ("mode fan", Box::new(|j| j["meshes"][0]["primitives"][0]["mode"] = json!(6)), "mode"),
        ("index count not a multiple of 3", Box::new(|j| j["accessors"][3]["count"] = json!(5)), "multiple of 3"),
        ("accessor past the view", Box::new(|j| j["accessors"][0]["count"] = json!(1_000)), "bufferView"),
        ("accessor count huge", Box::new(|j| j["accessors"][0]["count"] = json!(70_000)), "65535"),
        (
            "accessor without view",
            Box::new(|j| {
                j["accessors"][0].as_object_mut().expect("object").remove("bufferView");
            }),
            "bufferView",
        ),
        ("sparse accessor", Box::new(|j| j["accessors"][0]["sparse"] = json!({ "count": 1 })), "sparse"),
        ("missing buffer", Box::new(|j| j["bufferViews"][0]["buffer"] = json!(3)), "buffer"),
        ("negative stride", Box::new(|j| j["bufferViews"][0]["byteStride"] = json!(1)), "byteStride"),
        ("huge offset", Box::new(|j| j["bufferViews"][0]["byteOffset"] = json!(u64::MAX)), "bufferView"),
        ("huge byteLength", Box::new(|j| j["bufferViews"][0]["byteLength"] = json!(u64::MAX)), "bufferView"),
        (
            "second uv set",
            Box::new(|j| {
                j["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0, "texCoord": 1 })
            }),
            "TEXCOORD_0",
        ),
        (
            "texture index out of range",
            Box::new(|j| j["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 9 })),
            "texture",
        ),
        (
            "no POSITION",
            Box::new(|j| {
                j["meshes"][0]["primitives"][0]["attributes"].as_object_mut().expect("object").remove("POSITION");
            }),
            "POSITION",
        ),
        ("material out of range", Box::new(|j| j["meshes"][0]["primitives"][0]["material"] = json!(7)), "material"),
        (
            "node cycle",
            Box::new(|j| {
                j["nodes"] = json!([{ "name": "a", "children": [1] }, { "name": "b", "children": [0] }]);
                j["scenes"] = json!([{ "nodes": [0] }]);
            }),
            "cycle",
        ),
        (
            "two parents",
            Box::new(|j| {
                j["nodes"] =
                    json!([{ "name": "a", "children": [2] }, { "name": "b", "children": [2] }, { "name": "c" }]);
                j["scenes"] = json!([{ "nodes": [0, 1] }]);
            }),
            "parents",
        ),
        ("child out of range", Box::new(|j| j["nodes"][0]["children"] = json!([99])), "child"),
        ("scene node out of range", Box::new(|j| j["scenes"] = json!([{ "nodes": [99] }])), "scene"),
        ("mesh out of range", Box::new(|j| j["nodes"][0]["mesh"] = json!(9)), "mesh"),
        ("not version 2", Box::new(|j| j["asset"]["version"] = json!("1.0")), "version"),
        (
            "draco required",
            Box::new(|j| j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"])),
            "KHR_draco_mesh_compression",
        ),
        ("non finite rotation", Box::new(|j| j["nodes"][0]["rotation"] = json!([0.0, 0.0, 0.0, 0.0])), "rotation"),
        ("scale beyond f32", Box::new(|j| j["nodes"][0]["scale"] = json!([1e39, 1.0, 1.0])), "finite"),
    ];
    for (what, edit, needle) in &cases {
        let result = convert_json(edit);
        let message = result.expect_err(what).to_string();
        assert!(message.contains(needle), "{what}: expected `{needle}` in `{message}`");
    }
}

#[test]
fn truncated_and_corrupted_glb_files_never_panic() {
    let bytes = prop().glb();
    let scratch = Scratch::new("model-truncated");
    let dir = scratch.root.join("in");
    for end in (0..bytes.len()).step_by(7) {
        write_files(&dir, &[("prop.glb", &bytes[..end])]);
        assert!(convert_model("PROP", &dir.join("prop.glb"), &HashSet::new()).is_err(), "prefix of {end} bytes");
    }
    // Byte-by-byte damage to the JSON chunk: refused or converted, never a panic (a panic aborts the test binary).
    let mut damaged = bytes.clone();
    for at in 12..bytes.len().min(700) {
        let saved = damaged[at];
        damaged[at] = damaged[at].wrapping_add(1);
        write_files(&dir, &[("prop.glb", &damaged)]);
        let _ = convert_model("PROP", &dir.join("prop.glb"), &HashSet::new());
        damaged[at] = saved;
    }
    // A GLB that lies about its chunk lengths.
    for patch in [(12usize, u32::MAX), (16, 0), (8, 0), (8, u32::MAX)] {
        let mut lying = bytes.clone();
        lying[patch.0..patch.0 + 4].copy_from_slice(&patch.1.to_le_bytes());
        write_files(&dir, &[("prop.glb", &lying)]);
        let _ = convert_model("PROP", &dir.join("prop.glb"), &HashSet::new());
    }
}

#[test]
fn input_files_over_256_mib_are_refused_unread() {
    let scratch = Scratch::new("model-big");
    let dir = scratch.root.join("in");
    std::fs::create_dir_all(&dir).expect("dir");
    for name in ["big.glb", "big.gltf"] {
        let file = std::fs::File::create(dir.join(name)).expect("file");
        file.set_len((256 << 20) + 1).expect("sparse");
        let message = error(convert_model("PROP", &dir.join(name), &HashSet::new()));
        assert!(message.contains("256 MiB"), "{name}: {message}");
    }
}

// ------------------------------------------------------------------------------------- mods, as `mod add` sees them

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

/// A skinned quad whose two lanes weight `joints[0]` and `joints[1]`.
fn skinned_with(gl: &mut Gl, mesh: &str, material: usize, lanes: [u16; 2]) -> usize {
    let mut prim = Prim::quad(material);
    prim.joints = Some(vec![[lanes[0], lanes[1], 0, 0]; 4]);
    prim.weights = Some(vec![[0.5, 0.5, 0.0, 0.0]; 4]);
    gl.mesh(mesh, &[prim])
}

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

/// A skinned quad over `joints` (each with the `extras.openosaka` it carries, if any), converted as the resource `name`
/// when OSAKA's skeleton has the joints `Hip` and `Spine`.
fn convert_skin(name: &str, joints: &[(&str, Option<Value>)]) -> ModelAsset {
    let mut gl = Gl::new();
    let material = gl.material("dress");
    let nodes: Vec<usize> = joints
        .iter()
        .map(|(n, extras)| match extras {
            Some(osaka) => gl.node(json!({ "name": n, "extras": { "openosaka": osaka } })),
            None => gl.node(json!({ "name": n })),
        })
        .collect();
    let skin = gl.skin(&nodes);
    let mesh = skinned_with(&mut gl, "Dress", material, [0, 1]);
    let node = gl.node(json!({ "name": "Dress", "mesh": mesh, "skin": skin }));
    gl.roots = [nodes, vec![node]].concat();
    let scratch = Scratch::new("model-skin");
    let dir = scratch.root.join("in");
    write_files(&dir, &[("m.glb", &gl.glb())]);
    let osaka: HashSet<String> = ["Hip", "Spine"].map(String::from).into();
    decoded(&convert_model(name, &dir.join("m.glb"), &osaka).unwrap_or_else(|e| panic!("convert: {e}")))
}

fn has_own_skeleton(model: &ModelAsset) -> bool {
    model.transforms.iter().any(|t| t.bind_tail.is_some())
}

#[test]
fn a_skin_of_osaka_joints_is_a_garment_without_the_flag() {
    let model = convert_skin("DRESS", &[("Hip", None), ("Spine", None)]);
    assert!(!has_own_skeleton(&model), "a garment has no skeleton of its own");
    assert_eq!(model.materials[0].bone_names, ["Hip", "Spine"], "its bones are OSAKA's");
}

#[test]
fn a_skin_with_an_unknown_joint_keeps_its_own_skeleton() {
    let model = convert_skin("DRESS", &[("Hip", None), ("Ribbon", None)]);
    assert!(has_own_skeleton(&model));
}

#[test]
fn models_osaka_with_all_its_joints_stays_a_skeleton() {
    for name in ["OSAKA", "osaka"] {
        assert!(has_own_skeleton(&convert_skin(name, &[("Hip", None), ("Spine", None)])), "{name}");
    }
}

#[test]
fn the_explicit_external_bone_flag_still_wins() {
    // Today's rule, true and Int 1 alike: flagged joints are external even when OSAKA has no joint of that name (the
    // build then refuses the unknown bone by name; the converter only normalises).
    for flag in [json!(true), json!(1)] {
        let osaka = Some(json!({ "external_bone": flag }));
        let model = convert_skin("DRESS", &[("Hip", osaka.clone()), ("Ribbon", osaka)]);
        assert!(!has_own_skeleton(&model), "{flag}");
        assert_eq!(model.materials[0].bone_names, ["Hip", "Ribbon"], "{flag}");
    }
    // A flag that is false (or 0) is no flag: the joints still follow the rule of the whole skin.
    let off = Some(json!({ "external_bone": 0 }));
    assert!(!has_own_skeleton(&convert_skin("DRESS", &[("Hip", off.clone()), ("Spine", None)])));
    assert!(has_own_skeleton(&convert_skin("DRESS", &[("Hip", off), ("Ribbon", None)])));
}

#[test]
fn a_model_that_expands_past_the_total_budget_is_refused() {
    // One 65 535-vertex accessor used by 40 primitives: the file stays small, the model would not.
    let mut gl = Gl::new();
    let material = gl.material("m");
    let mut prim = Prim::quad(material);
    prim.pos = (0..65_535).map(|i| [i as f32, 0.0, 0.0]).collect();
    prim.norm = Some(vec![[0.0, 0.0, 1.0]; 65_535]);
    prim.uv = Some(vec![[0.0, 0.0]; 65_535]);
    prim.idx = Some(vec![0, 1, 2]);
    let first = prim.json(&mut gl.bin);
    let primitives: Vec<Value> = (0..40).map(|_| first.clone()).collect();
    gl.meshes.push(json!({ "name": "Big", "primitives": primitives }));
    let node = gl.node(json!({ "name": "Big", "mesh": 0 }));
    gl.roots = vec![node];
    let message = error(convert_glb(&gl));
    assert!(message.contains("total indices"), "{message}");
}

// ------------------------------------------------------------------------------------------------- physics extras
//
// `extras.openosaka.physics` (documented in `docs/modding/Secondary-Physics.md`): a cloth profile on a material, a capsule / volume / body block on a
// node. The fixtures mimic what Blender's glTF exporter writes (see `docs/modding/Blender-Guide.md`): a custom property named `openosaka` that
// is a String holding JSON (the UI cannot author a nested object), booleans that come back as Int 1/0, vertices split at UV
// seams, quads as triangles, and no primitive extras. A real Blender export stays UNVERIFIED.

/// A skirt over the joints `DynamicsBone`, `b1`, `b2`, as Blender writes it: `openosaka` on the material is a String of JSON.
/// `strip` is the cloth's primitive; `groups` and `physics` go into the JSON.
fn blender_skirt(strip: Prim, osaka: Value) -> Gl {
    let mut gl = Gl::new();
    let material = gl.material("cloth_mat");
    gl.materials[material]["extras"] = json!({ "openosaka": osaka.to_string() });
    let bones: Vec<usize> = ["DynamicsBone", "b1", "b2"].iter().map(|n| gl.node(json!({ "name": n }))).collect();
    let skin = gl.skin(&bones);
    let mut strip = strip;
    strip.material = material;
    let mesh = gl.mesh("Skirt", &[strip]);
    let node = gl.node(json!({ "name": "Skirt", "mesh": mesh, "skin": skin }));
    gl.roots = [bones, vec![node]].concat();
    gl
}

/// The quad of [`Prim::quad`], skinned onto the joints 1 and 2.
fn skinned_quad() -> Prim {
    let mut prim = Prim::quad(0);
    prim.joints = Some(vec![[1, 2, 0, 0]; 4]);
    prim.weights = Some(vec![[0.5, 0.5, 0.0, 0.0]; 4]);
    prim
}

fn skirt_json(groups: Value, physics: Value) -> Value {
    json!({ "shader": "dynamic", "source_type": 6,
        "cloth": { "kind": 6, "groups": groups, "dynamics_bone": "DynamicsBone" }, "physics": physics })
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
