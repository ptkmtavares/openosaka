use openosaka_content::{BuildRecord, ContentStore, SourceHash, hash_file};
use openosaka_testkit::Scratch;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The imported content directory (tier 2): `OPENOSAKA_CONTENT`, read once.
pub(crate) fn base_content() -> &'static Path {
    static CONTENT: LazyLock<PathBuf> = LazyLock::new(openosaka_testkit::content);
    &CONTENT
}

pub(crate) const ZERO: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// `<scratch>/content/base` + `<scratch>/mods`, in a testkit scratch like the other store tests.
pub(crate) struct Tree {
    pub root: PathBuf,
    _scratch: Scratch,
}

impl Tree {
    pub(crate) fn new(name: &str) -> Self {
        let scratch = Scratch::new(&format!("layers-{name}"));
        let root = scratch.to_path_buf();
        std::fs::create_dir_all(root.join("content/base")).expect("create base");
        Self { root, _scratch: scratch }
    }

    pub(crate) fn content(&self) -> PathBuf {
        self.root.join("content")
    }

    pub(crate) fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub(crate) fn open(&self) -> ContentStore {
        ContentStore::open(&self.content()).expect("open layered store")
    }

    pub(crate) fn order(&self, text: &str) {
        std::fs::create_dir_all(self.mods()).expect("create mods");
        std::fs::write(self.mods().join("order.txt"), text).expect("write order.txt");
    }

    pub(crate) fn base(&self, resources: &[(&str, &str, &[u8])], cursors: &[(&str, [u32; 2])]) {
        write_layer(&self.content().join("base"), resources, cursors);
    }

    /// A fresh mod: source folder `mods/<id>` (a `mod.toml` and one file per resource), converted layer
    /// `mods/.built/<id>` and a matching `build.toml`.
    pub(crate) fn install(&self, id: &str, resources: &[(&str, &str, &[u8])], cursors: &[(&str, [u32; 2])]) {
        self.install_api(id, openosaka_content::MOD_API, resources, cursors);
    }

    /// [`install`](Self::install) with the manifest API `api` in the `mod.toml` of the source and of the layer.
    pub(crate) fn install_api(
        &self,
        id: &str,
        api: u32,
        resources: &[(&str, &str, &[u8])],
        cursors: &[(&str, [u32; 2])],
    ) {
        let source = self.mods().join(id);
        std::fs::create_dir_all(source.join("files")).expect("create source");
        let mod_toml = format!("api = {api}\nid = \"{id}\"\nname = \"Mod {id}\"\nversion = \"1.0\"\n");
        std::fs::write(source.join("mod.toml"), &mod_toml).expect("write source mod.toml");
        let mut sources = vec![SourceHash {
            path: "mod.toml".to_owned(),
            blake3: hash_file(&source.join("mod.toml")).expect("hash"),
        }];
        for (n, (_, _, bytes)) in resources.iter().enumerate() {
            let file = source.join(format!("files/{n}.bin"));
            std::fs::write(&file, bytes).expect("write source file");
            sources.push(SourceHash { path: format!("files/{n}.bin"), blake3: hash_file(&file).expect("hash") });
        }
        let built = self.mods().join(".built").join(id);
        write_layer(&built, resources, cursors);
        std::fs::write(built.join("mod.toml"), mod_toml).expect("write built mod.toml");
        BuildRecord { api: openosaka_content::BUILD_API, importer: "0.1.0".to_owned(), sources, warnings: Vec::new() }
            .write(&built)
            .expect("write build.toml");
    }

    pub(crate) fn built(&self, id: &str) -> PathBuf {
        self.mods().join(".built").join(id)
    }
}

/// A layer directory in the `content.toml` format 1 with files holding `bytes`.
pub(crate) fn write_layer(dir: &Path, resources: &[(&str, &str, &[u8])], cursors: &[(&str, [u32; 2])]) {
    let mut toml = String::from("format = 1\nimporter = \"0.1.0\"\nsource = []\n");
    let inline: Vec<String> = cursors
        .iter()
        .map(|(logical, [x, y])| format!("{{ logical = \"{logical}\", hotspot = [{x}, {y}] }}"))
        .collect();
    writeln!(toml, "cursors = [{}]", inline.join(", ")).expect("fmt");
    for (logical, ext, bytes) in resources {
        let file = dir.join(format!("{logical}.{ext}"));
        std::fs::create_dir_all(file.parent().expect("parent")).expect("create resource dir");
        std::fs::write(&file, bytes).expect("write resource");
        write!(toml, "\n[[resources]]\nlogical = \"{logical}\"\nfile = \"{logical}.{ext}\"\nblake3 = \"{ZERO}\"\n")
            .expect("fmt");
    }
    std::fs::create_dir_all(dir).expect("create layer dir");
    std::fs::write(dir.join("content.toml"), toml).expect("write content.toml");
}

impl Tree {
    /// The imported base content fixture (read-only) under this tree's `mods` directory.
    pub(crate) fn open_real(&self) -> ContentStore {
        ContentStore::open_with_mods(base_content(), &self.mods()).expect("open real base with mods")
    }
}

/// A mod in the converted layout whose files are `(logical, ext, bytes)`.
pub(crate) fn install_files(tree: &Tree, id: &str, files: &[(&str, &str, Vec<u8>)]) {
    let resources: Vec<(&str, &str, &[u8])> = files.iter().map(|(l, e, b)| (*l, *e, b.as_slice())).collect();
    tree.install(id, &resources, &[]);
}

pub(crate) fn split_glb(bytes: &[u8]) -> (Value, Vec<u8>) {
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().expect("len")) as usize;
    let json: Value = serde_json::from_slice(&bytes[20..20 + json_len]).expect("GLB JSON");
    let rest = &bytes[20 + json_len..];
    let bin = if rest.is_empty() { Vec::new() } else { rest[8..].to_vec() };
    (json, bin)
}

pub(crate) fn join_glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(json).expect("serialize GLB JSON");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let mut bin = bin.to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

/// `glb` with every node called `from` renamed to `to`.
pub(crate) fn rename_node_glb(glb: &[u8], from: &str, to: &str) -> Vec<u8> {
    let (mut json, bin) = split_glb(glb);
    let mut renamed = 0;
    for node in json["nodes"].as_array_mut().expect("nodes") {
        if node["name"] == from {
            node["name"] = json!(to);
            renamed += 1;
        }
    }
    assert!(renamed > 0, "no node {from}");
    join_glb(&json, &bin)
}

fn accessor_elements(json: &Value, bin: &[u8], accessor: usize) -> (Vec<u8>, usize) {
    let acc = &json["accessors"][accessor];
    let components = match acc["type"].as_str().expect("type") {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        other => panic!("accessor type {other}"),
    };
    let width = match acc["componentType"].as_u64().expect("componentType") {
        5123 => 2,
        5126 => 4,
        other => panic!("component type {other}"),
    };
    let size = components * width;
    let view = &json["bufferViews"][acc["bufferView"].as_u64().expect("bufferView") as usize];
    let stride = view["byteStride"].as_u64().map_or(size, |s| s as usize);
    let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = acc["count"].as_u64().expect("count") as usize;
    let mut out = Vec::with_capacity(count * size);
    for index in 0..count {
        out.extend_from_slice(&bin[start + index * stride..start + index * stride + size]);
    }
    (out, count)
}

pub(crate) const HAIR_MESH: &str = "osaka2003EHairShape";

/// What a mod author would ship to replace OSAKA's hair: `osaka_glb` reduced to the `osaka2003EHairShape` mesh (the
/// skin, nodes and materials stay), each vertex attribute repeated `factor` times (`factor > 1` gives a mesh with
/// more vertices than the base, the indices unchanged), and `material_suffix` appended to every material name.
pub(crate) fn hair_patch_glb(osaka_glb: &[u8], factor: usize, material_suffix: &str) -> Vec<u8> {
    let (mut json, mut bin) = split_glb(osaka_glb);
    let meshes = json["meshes"].as_array().expect("meshes").clone();
    let hair = meshes.iter().position(|m| m["name"] == HAIR_MESH).expect("hair mesh");
    let mut mesh = meshes[hair].clone();
    for node in json["nodes"].as_array_mut().expect("nodes") {
        match node.get("mesh").and_then(Value::as_u64) {
            Some(index) if index as usize == hair => node["mesh"] = json!(0),
            Some(_) => {
                node.as_object_mut().expect("node").remove("mesh");
            }
            None => {}
        }
    }
    if factor > 1 {
        for primitive in mesh["primitives"].as_array_mut().expect("primitives") {
            let attributes = primitive["attributes"].as_object().expect("attributes").clone();
            for (name, accessor) in attributes {
                let accessor = accessor.as_u64().expect("accessor") as usize;
                let (elements, count) = accessor_elements(&json, &bin, accessor);
                while !bin.len().is_multiple_of(4) {
                    bin.push(0);
                }
                let offset = bin.len();
                for _ in 0..factor {
                    bin.extend_from_slice(&elements);
                }
                let view = json["bufferViews"].as_array().expect("views").len();
                json["bufferViews"]
                    .as_array_mut()
                    .expect("views")
                    .push(json!({ "buffer": 0, "byteOffset": offset, "byteLength": elements.len() * factor }));
                let mut grown = json["accessors"][accessor].clone();
                grown["bufferView"] = json!(view);
                grown["count"] = json!(count * factor);
                grown.as_object_mut().expect("accessor").remove("byteOffset");
                let index = json["accessors"].as_array().expect("accessors").len();
                json["accessors"].as_array_mut().expect("accessors").push(grown);
                primitive["attributes"][name] = json!(index);
            }
        }
        json["buffers"][0]["byteLength"] = json!(bin.len());
    }
    json["meshes"] = json!([mesh]);
    for material in json["materials"].as_array_mut().expect("materials") {
        let name = format!("{}{material_suffix}", material["name"].as_str().expect("material name"));
        material["name"] = json!(name);
    }
    join_glb(&json, &bin)
}

/// `glb` with the mesh `from` renamed to `to`.
pub(crate) fn rename_mesh_glb(glb: &[u8], from: &str, to: &str) -> Vec<u8> {
    let (mut json, bin) = split_glb(glb);
    let mesh = json["meshes"].as_array_mut().expect("meshes").iter_mut().find(|m| m["name"] == from).expect("mesh");
    mesh["name"] = json!(to);
    join_glb(&json, &bin)
}
