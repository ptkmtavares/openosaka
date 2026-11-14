//! Mod models: `modpack::convert_model` turns a glTF/GLB into the GLB the runtime reads
//! and proves it with the runtime's own `decode_glb_model` + `validate_model`. The input glTF files are built here (the
//! builder below); the tests are by concern in the child modules.
mod cloth;
mod files;
mod garments;
mod hostile;
mod normalisation;
mod physics;

use crate::modpack::{Scratch, error, write_files};
use openosaka_content::ModelAsset;
use openosaka_content::contract::validate_model;
use openosaka_content::model::decode_glb_model;
use openosaka_import::modpack::convert_model;
use serde_json::{Value, json};
use std::collections::HashSet;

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

/// A skinned quad of `lanes` influences: vertex weights `weights`, all joints distinct per lane.
fn skinned(gl: &mut Gl, mesh: &str, material: usize, weights: [f32; 4]) -> usize {
    let mut prim = Prim::quad(material);
    prim.joints = Some(vec![[0, 1, 2, 3]; 4]);
    prim.weights = Some(vec![weights; 4]);
    gl.mesh(mesh, &[prim])
}

fn convert_json(edit: impl Fn(&mut Value)) -> openosaka_import::Result<Vec<u8>> {
    let gl = prop();
    let mut json = gl.json(None);
    edit(&mut json);
    let scratch = Scratch::new("model-hostile");
    convert_files(&scratch, "prop.glb", &[("prop.glb", &pack(&json, &gl.bin.data))])
}

/// A skinned quad whose two lanes weight `joints[0]` and `joints[1]`.
fn skinned_with(gl: &mut Gl, mesh: &str, material: usize, lanes: [u16; 2]) -> usize {
    let mut prim = Prim::quad(material);
    prim.joints = Some(vec![[lanes[0], lanes[1], 0, 0]; 4]);
    prim.weights = Some(vec![[0.5, 0.5, 0.0, 0.0]; 4]);
    gl.mesh(mesh, &[prim])
}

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
