use std::collections::BTreeMap;
use std::sync::LazyLock;

use openosaka_core::math::{bind_matrix, local_matrix, multiply};
use openosaka_core::{VertexLayout, vertex_layout};
use openosaka_formats::hgm::{GeometryData, Hgm, NodeReference, parse_hgm_with_texture_imports};
use openosaka_import::source::SourcePacks;
use openosaka_import::source::catalog::PACKS;
use openosaka_import::{ImportError, model_to_glb};
use openosaka_testkit::original;
use serde_json::Value;

/// `AUTONOMOUS_MODELS` (autonomous scene + garments + item models), `MENU_MODELS`, `SHOP_MODELS`, `ENDING_MODELS`
/// (`SMOKE` included). Copied: openosaka-import must not depend on openosaka-scene.
const MODELS: &[&str] = &[
    "ROOM",
    "OSAKA",
    "CHAIR",
    "CONGA",
    "DOMOHORNWINKLE",
    "DOOR",
    "DYNAMICSCLOTHPINK",
    "KOTATSU",
    "TV",
    "CLOTH",
    "OSAKANAGASODE",
    "DYNAMICSCLOTHBLUE",
    "CHUCHU",
    "KATAHIMO",
    "MINISKIRT",
    "NAGASODE",
    "TIGHTSKIRT",
    "ETONADRESS",
    "BODYBLADE",
    "BODYVAC",
    "BELTVIBRATOR",
    "DIABOLOS",
    "FLYPANB",
    "FURIN",
    "HOUCHOU",
    "ICECREAM",
    "LIGHTSABER",
    "MILK",
    "OTAMA",
    "PAPAMAKURA",
    "PUNCHINGBAG",
    "REIZOUKO",
    "SEGWAY",
    "SENPUKI",
    "TELEPORTER", //
    "CONFIGMENU", //
    "TSU_HANTV",
    "TVANIMATETEXTURE",
    "MONEYDIAL", //
    "ENDROLL",
    "SMOKE",
];
const CLOTH_MODELS: &[&str] =
    &["DYNAMICSCLOTHPINK", "DYNAMICSCLOTHBLUE", "CHUCHU", "MINISKIRT", "TIGHTSKIRT", "ETONADRESS"];

static SOURCE: LazyLock<SourcePacks> = LazyLock::new(|| {
    let files: Vec<&str> = PACKS.iter().filter(|p| p.file.starts_with("model/model")).map(|p| p.file).collect();
    SourcePacks::load(&original(), &files).expect("load model packs")
});

fn source() -> &'static SourcePacks {
    &SOURCE
}

fn parse(name: &str) -> Hgm<'static> {
    let osaka = parse_hgm_with_texture_imports(source().model("OSAKA").expect("OSAKA").2, &[]).expect("parse OSAKA");
    let imports: Vec<&str> = osaka.textures.iter().map(|t| t.name).collect();
    parse_hgm_with_texture_imports(source().model(name).expect("model").2, &imports).expect("parse model")
}

/// Test stand-in for the importer's texture map: `foo.tga` / `FOO` -> `FOO`.
fn logical(texture: &str) -> Option<String> {
    let lower = texture.to_ascii_lowercase();
    Some(lower.strip_suffix(".tga").unwrap_or(&lower).to_ascii_uppercase())
}

fn convert(name: &str, hgm: &Hgm<'_>) -> Vec<u8> {
    model_to_glb(name, hgm, &logical).unwrap_or_else(|e| panic!("{name}: {e}"))
}

struct Glb {
    json: Value,
    bin: Vec<u8>,
}

fn parse_glb(bytes: &[u8]) -> Glb {
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, bytes.len());
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    let json = serde_json::from_slice(&bytes[20..20 + json_len]).expect("JSON chunk");
    let rest = &bytes[20 + json_len..];
    let bin = if rest.is_empty() {
        Vec::new()
    } else {
        let len = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
        assert_eq!(&rest[4..8], b"BIN\0");
        assert_eq!(rest.len(), 8 + len);
        rest[8..].to_vec()
    };
    Glb { json, bin }
}

impl Glb {
    fn array(&self, key: &str) -> &[Value] {
        self.json[key].as_array().map_or(&[], Vec::as_slice)
    }

    /// Elements of an accessor as raw little-endian bytes, honouring `byteOffset` and the view's `byteStride`.
    fn elements(&self, accessor: usize) -> Vec<&[u8]> {
        let a = &self.array("accessors")[accessor];
        let view = &self.array("bufferViews")[a["bufferView"].as_u64().unwrap() as usize];
        let components = match a["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => panic!("type {other}"),
        };
        let width = match a["componentType"].as_u64().unwrap() {
            5126 => 4,
            5123 => 2,
            other => panic!("component {other}"),
        };
        let size = components * width;
        let stride = view["byteStride"].as_u64().map_or(size, |s| s as usize);
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let count = a["count"].as_u64().unwrap() as usize;
        assert!(
            start + stride * (count - 1) + size
                <= view["byteOffset"].as_u64().unwrap_or(0) as usize + view["byteLength"].as_u64().unwrap() as usize
        );
        (0..count).map(|i| &self.bin[start + i * stride..start + i * stride + size]).collect()
    }

    fn floats(&self, accessor: usize) -> Vec<Vec<f32>> {
        self.elements(accessor)
            .iter()
            .map(|e| e.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
            .collect()
    }

    fn shorts(&self, accessor: usize) -> Vec<Vec<u16>> {
        self.elements(accessor)
            .iter()
            .map(|e| e.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect())
            .collect()
    }

    fn mesh(&self, name: &str) -> &Value {
        self.array("meshes").iter().find(|m| m["name"] == name).unwrap_or_else(|| panic!("glTF mesh {name}"))
    }

    fn node_name(&self, node: usize) -> &str {
        self.array("nodes")[node]["name"].as_str().unwrap()
    }
}

type Mat = [f64; 16];

/// Column-major product `a * b`.
fn mat_mul(a: &Mat, b: &Mat) -> Mat {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    out
}

fn identity() -> Mat {
    let mut m = [0.0; 16];
    for i in 0..4 {
        m[i * 5] = 1.0;
    }
    m
}

fn f64s(value: &Value) -> Vec<f64> {
    value.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect()
}

/// Local matrix `T * R * S` (column-vector, column-major) of a glTF node as the file stores it.
fn node_local(node: &Value) -> Mat {
    let t = node.get("translation").map_or(vec![0.0; 3], f64s);
    let q = node.get("rotation").map_or(vec![0.0, 0.0, 0.0, 1.0], f64s);
    let s = node.get("scale").map_or(vec![1.0; 3], f64s);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [
        1.0 - 2.0 * (y * y + z * z),
        2.0 * (x * y + z * w),
        2.0 * (x * z - y * w),
        2.0 * (x * y - z * w),
        1.0 - 2.0 * (x * x + z * z),
        2.0 * (y * z + x * w),
        2.0 * (x * z + y * w),
        2.0 * (y * z - x * w),
        1.0 - 2.0 * (x * x + y * y),
    ];
    let mut m = identity();
    for c in 0..3 {
        for row in 0..3 {
            m[c * 4 + row] = r[c * 3 + row] * s[c];
        }
        m[12 + c] = t[c];
    }
    m
}

/// World matrices of every glTF node (column-vector), from the file only.
fn node_globals(glb: &Glb) -> Vec<Mat> {
    let nodes = glb.array("nodes");
    let mut parent = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        for child in node["children"].as_array().into_iter().flatten() {
            parent[child.as_u64().unwrap() as usize] = Some(i);
        }
    }
    let mut globals: Vec<Option<Mat>> = vec![None; nodes.len()];
    fn resolve(i: usize, nodes: &[Value], parent: &[Option<usize>], globals: &mut Vec<Option<Mat>>) -> Mat {
        if let Some(m) = globals[i] {
            return m;
        }
        let local = node_local(&nodes[i]);
        let m = match parent[i] {
            Some(p) => mat_mul(&resolve(p, nodes, parent, globals), &local),
            None => local,
        };
        globals[i] = Some(m);
        m
    }
    (0..nodes.len()).map(|i| resolve(i, nodes, &parent, &mut globals)).collect()
}

/// Joint matrices `jointGlobal * inverseBind` of the model's skin.
fn joint_matrices(glb: &Glb) -> Vec<(String, bool, Mat)> {
    let skin = &glb.array("skins")[0];
    let globals = node_globals(glb);
    let ibm = glb.floats(skin["inverseBindMatrices"].as_u64().unwrap() as usize);
    skin["joints"]
        .as_array()
        .unwrap()
        .iter()
        .zip(&ibm)
        .map(|(joint, ibm)| {
            let node = joint.as_u64().unwrap() as usize;
            let ibm: Mat = std::array::from_fn(|i| f64::from(ibm[i]));
            let external = glb.array("nodes")[node]["extras"]["openosaka"]["external_bone"] == true;
            (glb.node_name(node).to_owned(), external, mat_mul(&globals[node], &ibm))
        })
        .collect()
}

/// Rest globals as the scene computes them (`pose.rs`: row-vector `local * parent`), indexed by transform.
fn rest_globals(hgm: &Hgm<'_>) -> Vec<[f32; 16]> {
    let mut globals = vec![[0.0f32; 16]; hgm.transforms.len()];
    for node in &hgm.nodes {
        let NodeReference::Transform(t) = node.reference else { continue };
        let local = local_matrix(&hgm.transforms[t].scalars);
        globals[t] = match node.parent.map(|p| hgm.nodes[p].reference) {
            Some(NodeReference::Transform(p)) => multiply(&local, &globals[p]),
            _ => local,
        };
    }
    globals
}

fn skin_layout(geometry: &openosaka_formats::hgm::Geometry<'_>) -> VertexLayout {
    vertex_layout(geometry.mask, geometry.stride.unwrap()).expect("qualified layout")
}

fn f32_at(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn glbs_validate_and_are_deterministic() {
    let out = std::env::var_os("OPENOSAKA_RUNTIME").map(|r| std::path::PathBuf::from(r).join("content-import/models"));
    if let Some(out) = &out {
        std::fs::create_dir_all(out).unwrap();
    }
    for name in MODELS {
        let hgm = parse(name);
        let glb = convert(name, &hgm);
        assert_eq!(glb, convert(name, &hgm), "{name}: two conversions differ");
        openosaka_content::model::decode_glb_model(name, &glb)
            .unwrap_or_else(|e| panic!("{name}: the runtime's decoder rejects the GLB: {e}"));
        if let Some(out) = &out {
            std::fs::write(out.join(format!("{name}.glb")), &glb).unwrap();
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn vertex_order_and_positions_are_preserved() {
    for name in MODELS {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        for mesh in &hgm.meshes {
            let gl_mesh = glb.mesh(mesh.name);
            for (submesh, primitive) in mesh.submeshes.iter().zip(gl_mesh["primitives"].as_array().unwrap()) {
                let geometry = &hgm.geometries[submesh.geometry_index];
                let stride = geometry.stride.unwrap();
                let layout = skin_layout(geometry);
                let GeometryData::Vertices { vertex_count, vertex_bytes, .. } = &geometry.data else { panic!() };
                let attributes = &primitive["attributes"];
                let position = glb.elements(attributes["POSITION"].as_u64().unwrap() as usize);
                assert_eq!(position.len(), *vertex_count as usize, "{name}/{}", geometry.name);
                let normal = glb.elements(attributes["NORMAL"].as_u64().unwrap() as usize);
                let uv = glb.elements(attributes["TEXCOORD_0"].as_u64().unwrap() as usize);
                let color = attributes.get("COLOR_0").map(|a| glb.elements(a.as_u64().unwrap() as usize));
                assert_eq!(color.is_some(), layout.color.is_some(), "{name}/{}: COLOR_0 only for Room", geometry.name);
                for i in 0..position.len() {
                    let vertex = &vertex_bytes[i * stride..(i + 1) * stride];
                    assert_eq!(
                        position[i],
                        &vertex[layout.position..layout.position + 12],
                        "{name}/{} POSITION[{i}]",
                        geometry.name
                    );
                    assert_eq!(
                        normal[i],
                        &vertex[layout.normal..layout.normal + 12],
                        "{name}/{} NORMAL[{i}]",
                        geometry.name
                    );
                    assert_eq!(uv[i], &vertex[layout.uv..layout.uv + 8], "{name}/{} TEXCOORD_0[{i}]", geometry.name);
                    if let (Some(color), Some(offset)) = (&color, layout.color) {
                        assert_eq!(color[i], &vertex[offset..offset + 16], "{name}/{} COLOR_0[{i}]", geometry.name);
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn index_streams_are_identical() {
    for name in MODELS {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        for mesh in &hgm.meshes {
            let primitives = glb.mesh(mesh.name)["primitives"].as_array().unwrap();
            assert_eq!(primitives.len(), mesh.submeshes.len(), "{name}/{}: one primitive per submesh", mesh.name);
            for (submesh, primitive) in mesh.submeshes.iter().zip(primitives) {
                let GeometryData::Vertices { streams, .. } = &hgm.geometries[submesh.geometry_index].data else {
                    panic!()
                };
                let [stream] = streams.as_slice() else { panic!("{name}: one stream expected") };
                assert_eq!(primitive["mode"], 5, "{name}/{}: TRIANGLE_STRIP", mesh.name);
                let indices = glb.elements(primitive["indices"].as_u64().unwrap() as usize);
                assert_eq!(indices.len(), stream.index_count as usize);
                let flat: Vec<u8> = indices.concat();
                assert_eq!(flat, stream.index_bytes, "{name}/{}: index bytes", mesh.name);
                assert_eq!(primitive["material"].as_u64().unwrap() as usize, submesh.material_index);
            }
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn node_names_and_parents_are_preserved() {
    for name in MODELS {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        let nodes = glb.array("nodes");
        assert!(nodes.len() >= hgm.nodes.len());
        for (i, node) in hgm.nodes.iter().enumerate() {
            assert_eq!(nodes[i]["name"], node.name, "{name}: node {i} name");
            let children: Vec<usize> =
                nodes[i]["children"].as_array().into_iter().flatten().map(|c| c.as_u64().unwrap() as usize).collect();
            assert_eq!(children, node.children, "{name}/{}: children", node.name);
            for child in &node.children {
                assert_eq!(hgm.nodes[*child].parent, Some(i));
            }
            let extras = &nodes[i]["extras"]["openosaka"];
            match node.reference {
                NodeReference::Transform(t) => {
                    let transform = &hgm.transforms[t];
                    assert_eq!(extras["attribute"], transform.attribute, "{name}/{}: attribute", node.name);
                    assert_eq!(extras["visible"], transform.attribute as i32 != 0);
                    // The nine source scalars are exported bit-exact (f32 -> f64 -> JSON -> f64 -> f32).
                    let rest: Vec<u32> = extras["rest"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| (v.as_f64().unwrap() as f32).to_bits())
                        .collect();
                    assert_eq!(rest, transform.scalars.map(f32::to_bits), "{name}/{}: rest bits", node.name);
                    // The glTF TRS composes to the transpose of the source row-vector local matrix.
                    let ours = node_local(&nodes[i]);
                    let source = local_matrix(&transform.scalars);
                    for c in 0..4 {
                        for r in 0..4 {
                            let want = f64::from(source[c * 4 + r]);
                            assert!(
                                (ours[c * 4 + r] - want).abs() <= 1e-5 * (1.0 + want.abs()),
                                "{name}/{}: local[{r}][{c}] {} vs {want}",
                                node.name,
                                ours[c * 4 + r]
                            );
                        }
                    }
                }
                NodeReference::Mesh(m) => {
                    assert_eq!(glb.mesh(hgm.meshes[m].name)["name"], node.name);
                    assert_eq!(nodes[i]["mesh"].as_u64().is_some(), !hgm.meshes[m].submeshes.is_empty());
                }
            }
        }
        let scene_roots: Vec<usize> =
            glb.array("scenes")[0]["nodes"].as_array().unwrap().iter().map(|n| n.as_u64().unwrap() as usize).collect();
        assert_eq!(&scene_roots[..hgm.roots.len()], hgm.roots.as_slice(), "{name}: scene roots");
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn skinned_rest_positions_match_shader_formula() {
    let osaka_hgm = parse("OSAKA");
    let osaka_glb = parse_glb(&convert("OSAKA", &osaka_hgm));
    let osaka_globals = rest_globals(&osaka_hgm);
    let osaka_joints: BTreeMap<String, Mat> =
        joint_matrices(&osaka_glb).into_iter().filter(|(_, external, _)| !external).map(|(n, _, m)| (n, m)).collect();
    let (mut max_error, mut vertices, mut off_unit_sum, mut dropped_lanes, mut externals) =
        (0.0f64, 0usize, 0usize, 0usize, 0usize);
    for name in MODELS {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        let globals = rest_globals(&hgm);
        let has_skin = hgm
            .meshes
            .iter()
            .flat_map(|m| &m.submeshes)
            .any(|s| skin_layout(&hgm.geometries[s.geometry_index]).weights.is_some());
        assert_eq!(has_skin, glb.json.get("skins").is_some(), "{name}: skin present iff a skinned primitive exists");
        if !has_skin {
            continue;
        }
        let joints = joint_matrices(&glb);
        // Source palette of a bone at rest: `B * G` (row-vector), local bone first, OSAKA's otherwise (`assets.rs`).
        let mut palette = |bone: &str| -> [f32; 16] {
            let local = hgm.transforms.iter().enumerate().find(|(_, t)| t.name == bone && t.bind_tail.is_some());
            let (t, hgm_owner, owner_globals) = match local {
                Some((t, _)) => (t, &hgm, &globals),
                None => {
                    externals += 1;
                    let t = osaka_hgm
                        .transforms
                        .iter()
                        .position(|t| t.name == bone && t.bind_tail.is_some())
                        .unwrap_or_else(|| panic!("{name}: bone {bone} resolves nowhere"));
                    (t, &osaka_hgm, &osaka_globals)
                }
            };
            multiply(&bind_matrix(&hgm_owner.transforms[t].bind_tail.unwrap()), &owner_globals[t])
        };
        for mesh in &hgm.meshes {
            let primitives = glb.mesh(mesh.name)["primitives"].as_array().unwrap();
            for (submesh, primitive) in mesh.submeshes.iter().zip(primitives) {
                let geometry = &hgm.geometries[submesh.geometry_index];
                let material = &hgm.materials[submesh.material_index];
                let layout = skin_layout(geometry);
                let Some((weights_at, lanes)) = layout.weights else { continue };
                let selectors_at = layout.selectors.unwrap();
                let GeometryData::Vertices { vertex_bytes, .. } = &geometry.data else { panic!() };
                let palettes: Vec<[f32; 16]> = material.bone_names.iter().map(|bone| palette(bone)).collect();
                let attributes = &primitive["attributes"];
                let joint_lanes = glb.shorts(attributes["JOINTS_0"].as_u64().unwrap() as usize);
                let weight_lanes = glb.floats(attributes["WEIGHTS_0"].as_u64().unwrap() as usize);
                assert_eq!(primitive["extras"]["openosaka"]["influences"], lanes);
                for (i, vertex) in vertex_bytes.chunks_exact(layout.stride).enumerate() {
                    let p: [f32; 3] = std::array::from_fn(|k| f32_at(vertex, layout.position + 4 * k));
                    // `scene.wgsl::skin_vertex`: explicit weights, constant-register address `3 * slot`.
                    let row = |m: &[f32; 16], r: usize| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
                    let mut shader = [0.0f32; 3];
                    for lane in 0..usize::from(lanes) {
                        let w = f32_at(vertex, weights_at + 4 * lane);
                        let address = f32_at(vertex, selectors_at + 4 * lane) as u32;
                        let slot = (address / 3) as usize;
                        if !address.is_multiple_of(3) || slot >= palettes.len() {
                            assert_eq!(
                                w, 0.0,
                                "{name}/{} vertex {i}: weighted lane outside the palette",
                                geometry.name
                            );
                            dropped_lanes += 1;
                            continue;
                        }
                        for (r, out) in shader.iter_mut().enumerate() {
                            *out = if lane == 0 {
                                row(&palettes[slot], r) * w
                            } else {
                                row(&palettes[slot], r) * w + *out
                            };
                        }
                    }
                    // glTF rule: `sum_i w_i * jointGlobal_i * inverseBind_i * p`, joints from the file, external bones
                    // from OSAKA's GLB by name.
                    let mut gltf = [0.0f64; 3];
                    let mut sum = 0.0f64;
                    for lane in 0..4 {
                        let w = f64::from(weight_lanes[i][lane]);
                        sum += w;
                        if w == 0.0 {
                            continue;
                        }
                        let (joint_name, external, own) = &joints[joint_lanes[i][lane] as usize];
                        let m = if *external { osaka_joints[joint_name] } else { *own };
                        for r in 0..3 {
                            gltf[r] += w
                                * (m[r] * f64::from(p[0])
                                    + m[4 + r] * f64::from(p[1])
                                    + m[8 + r] * f64::from(p[2])
                                    + m[12 + r]);
                        }
                    }
                    if (sum - 1.0).abs() > 1e-3 {
                        off_unit_sum += 1;
                    }
                    vertices += 1;
                    for r in 0..3 {
                        let error = (gltf[r] - f64::from(shader[r])).abs();
                        max_error = max_error.max(error);
                        assert!(
                            error <= 1e-4,
                            "{name}/{} vertex {i} axis {r}: glTF {} vs shader {}",
                            geometry.name,
                            gltf[r],
                            shader[r]
                        );
                    }
                }
            }
        }
    }
    println!(
        "skinned vertices {vertices}, max error {max_error:e}, vertices with weight sum != 1: {off_unit_sum}, \
              dropped zero-weight lanes {dropped_lanes}, external-bone palette lookups {externals}"
    );
    assert!(vertices > 0);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn joints_name_the_material_bones() {
    // Independent of positions: every selector lane's joint node carries `material.bone_names[address / 3]` (unused
    // and zero-weight lanes too, so the source selectors survive); unused lanes have weight 0.
    for name in ["OSAKA", "DYNAMICSCLOTHPINK", "CLOTH", "ETONADRESS"] {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        let skin_joints: Vec<usize> =
            glb.array("skins")[0]["joints"].as_array().unwrap().iter().map(|j| j.as_u64().unwrap() as usize).collect();
        for mesh in &hgm.meshes {
            for (submesh, primitive) in mesh.submeshes.iter().zip(glb.mesh(mesh.name)["primitives"].as_array().unwrap())
            {
                let geometry = &hgm.geometries[submesh.geometry_index];
                let layout = skin_layout(geometry);
                let (Some((weights_at, lanes)), Some(selectors_at)) = (layout.weights, layout.selectors) else {
                    continue;
                };
                let GeometryData::Vertices { vertex_bytes, .. } = &geometry.data else { panic!() };
                let joint_lanes = glb.shorts(primitive["attributes"]["JOINTS_0"].as_u64().unwrap() as usize);
                let weight_lanes = glb.floats(primitive["attributes"]["WEIGHTS_0"].as_u64().unwrap() as usize);
                let bones = &hgm.materials[submesh.material_index].bone_names;
                for (i, vertex) in vertex_bytes.chunks_exact(layout.stride).enumerate() {
                    for lane in 0..4 {
                        let weight =
                            if lane < usize::from(lanes) { f32_at(vertex, weights_at + 4 * lane) } else { 0.0 };
                        assert_eq!(weight_lanes[i][lane], weight, "{name} vertex {i} lane {lane}: weight");
                        let slot = f32_at(vertex, selectors_at + 4 * lane) as usize / 3;
                        assert_eq!(
                            glb.node_name(skin_joints[joint_lanes[i][lane] as usize]),
                            bones[slot],
                            "{name} vertex {i} lane {lane}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn cloth_descriptors_round_trip() {
    for name in CLOTH_MODELS {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        let mut seen = 0;
        for (index, material) in hgm.materials.iter().enumerate() {
            let osaka = &glb.array("materials")[index]["extras"]["openosaka"];
            assert_eq!(osaka["source_type"], material.material_type);
            let Some(descriptor) = material.dynamic_descriptor else {
                assert!(osaka.get("cloth").is_none(), "{name}/{}: cloth only for type 6/7", material.name);
                continue;
            };
            seen += 1;
            let cloth = &osaka["cloth"];
            assert_eq!(cloth["kind"], material.material_type);
            assert_eq!(cloth["dynamics_bone"], "DynamicsBone");
            // Same walk as `secondary.rs`: u32::MAX advances the group, other words are targets of that group.
            let (mut groups, mut pairs): (Vec<Vec<u32>>, Vec<u32>) = (vec![Vec::new()], Vec::new());
            for word in descriptor.as_chunks::<4>().0 {
                let value = u32::from_le_bytes(*word);
                if value == u32::MAX {
                    groups.push(Vec::new());
                } else {
                    groups.last_mut().unwrap().push(value);
                    pairs.push(value);
                }
            }
            assert!(groups.pop().unwrap().is_empty());
            let decode = |v: &Value| -> Vec<Vec<u32>> {
                v.as_array()
                    .unwrap()
                    .iter()
                    .map(|g| g.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect())
                    .collect()
            };
            assert_eq!(decode(&cloth["groups"]), groups, "{name}/{}: groups", material.name);
            assert!(cloth.get("targets").is_none(), "{name}/{}: groups is the single source of truth", material.name);
            let used = hgm
                .meshes
                .iter()
                .flat_map(|m| &m.submeshes)
                .find(|s| s.material_index == index)
                .expect("cloth material is drawn");
            let GeometryData::Vertices { vertex_count, .. } = &hgm.geometries[used.geometry_index].data else {
                panic!()
            };
            assert_eq!(groups.len(), *vertex_count as usize, "{name}/{}: one group per vertex", material.name);
            assert!(pairs.iter().all(|p| *p < *vertex_count));
            assert_eq!(osaka["shader"], "dynamic");
        }
        assert!(seen > 0, "{name}: has a cloth material");
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn dynamics_bone_is_local_when_the_garment_owns_it() {
    for name in CLOTH_MODELS {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        let owned = hgm.transforms.iter().any(|t| t.name == "DynamicsBone" && t.bind_tail.is_some());
        let joints = joint_matrices(&glb);
        let found = joints.iter().find(|(n, _, _)| n == "DynamicsBone");
        println!("{name}: garment owns DynamicsBone = {owned}");
        match (owned, found) {
            (true, Some((_, external, _))) => assert!(!external, "{name}: owned DynamicsBone must be a real joint"),
            (false, Some((_, external, _))) => assert!(external, "{name}: absent DynamicsBone must be marked external"),
            (_, None) => panic!("{name}: DynamicsBone is not a skin joint"),
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn textures_materials_and_shaders() {
    let mut saw_extra = false;
    for name in MODELS {
        let hgm = parse(name);
        let glb = parse_glb(&convert(name, &hgm));
        let materials = glb.array("materials");
        assert_eq!(materials.len(), hgm.materials.len());
        let mut used_texture = false;
        for (material, gl) in hgm.materials.iter().zip(materials) {
            assert_eq!(gl["name"], material.name);
            let factor: Vec<f32> = gl["pbrMetallicRoughness"]["baseColorFactor"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap() as f32)
                .collect();
            assert_eq!(factor, material.rgba, "{name}/{}: baseColorFactor", material.name);
            assert_eq!(gl["extras"]["openosaka"]["transparency"].as_f64().unwrap() as f32, 1.0 - material.rgba[3]);
            match material.extra {
                Some(extra) => {
                    let got: Vec<u32> = gl["extras"]["openosaka"]["extra"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| (v.as_f64().unwrap() as f32).to_bits())
                        .collect();
                    assert_eq!(got, extra.map(f32::to_bits), "{name}/{}: extra bits", material.name);
                    saw_extra = true;
                }
                None => assert!(
                    gl["extras"]["openosaka"].get("extra").is_none(),
                    "{name}/{}: extra present for a material without one",
                    material.name
                ),
            }
            let texture = gl["pbrMetallicRoughness"].get("baseColorTexture");
            assert_eq!(
                texture.is_some(),
                material.resource != "__NOTEX__",
                "{name}/{}: texture iff not __NOTEX__",
                material.name
            );
            if let Some(texture) = texture {
                used_texture = true;
                let texture = &glb.array("textures")[texture["index"].as_u64().unwrap() as usize];
                let image = &glb.array("images")[texture["source"].as_u64().unwrap() as usize];
                let expected = match material.texture_index {
                    Some(i) => logical(hgm.textures[i].filename).unwrap(),
                    None => logical(material.resource).unwrap(),
                };
                assert_eq!(image["uri"], format!("../textures/{expected}.ktx2"));
                assert_eq!(image["mimeType"], "image/ktx2");
                assert_eq!(texture["extensions"]["KHR_texture_basisu"]["source"], texture["source"]);
            }
        }
        let used: Vec<&str> = glb.array("extensionsUsed").iter().map(|e| e.as_str().unwrap()).collect();
        assert_eq!(used.contains(&"KHR_texture_basisu"), used_texture);
        assert!(glb.json.get("extensionsRequired").is_none());
    }
    assert!(saw_extra, "no corpus material carries an extra tuple; the check is vacuous");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn unmappable_texture_is_a_contract_error() {
    let hgm = parse("ROOM");
    let error = model_to_glb("ROOM", &hgm, &|_| None).expect_err("textures without a logical name must fail");
    assert!(matches!(error, ImportError::Contract(_)), "{error}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn weighted_selector_outside_palette_is_a_contract_error() {
    let hgm = parse("BODYBLADE");
    let mut bad = parse("BODYBLADE");
    // Drop a bone from the palette: weighted lanes pointing at it are now outside the palette.
    bad.materials.iter_mut().for_each(|m| {
        m.bone_names.truncate(1);
        m.bone_indices.truncate(1);
    });
    model_to_glb("BODYBLADE", &hgm, &logical).expect("intact model converts");
    let error = model_to_glb("BODYBLADE", &bad, &logical).expect_err("truncated palette must fail");
    assert!(matches!(error, ImportError::Contract(m) if m.contains("outside")), "contract error naming the palette");
}
