//! Mod models (spec §6.1): a glTF/GLB becomes the GLB the runtime reads, and is proven with the
//! runtime's own `decode_glb_model` + `validate_model`.
//!
//! The runtime's GLB is narrower than glTF: one skin, `u16` indices, `f32` attributes, one vertex layout per shader, a
//! mesh node has no transform of its own (it hangs under a transform node), and a node's rest pose is the nine Euler
//! scalars of `extras.openosaka.rest` (the quaternion is only a preview). This reader takes what a DCC tool writes and
//! produces exactly that:
//!
//! - vertex order is kept (`JOINTS_0` indices keep the input skin's joint order), so cloth indices of
//!   `extras.openosaka.cloth` stay valid; `TRIANGLES` and `TRIANGLE_STRIP` primitives are kept, other modes refused;
//! - indices, weights, joints, colours and UVs of other component types are converted to the runtime's; a missing
//!   `NORMAL` is generated (smooth), a missing `TEXCOORD_0` is zero, a missing index list is the identity;
//! - `extras.openosaka` on the input (what `openosaka-import` writes: `shader`, `source_type`, `cloth`, `extra`, `resource`,
//!   `rest`, `attribute`, `external_bone`, `influences`, `palette`, `geometry`, `asset.extras.openosaka.textures`) is kept;
//!   whatever it leaves out takes the §6.1 default: `shader` is `skinned` with `JOINTS_0`, `room` with `COLOR_0` and
//!   no texture, else `static`; `influences` is the number of lanes that carry weight (2 to 4);
//! - images (embedded, data URIs or files next to the model) become `textures/<name>` resources of the mod, converted
//!   by [`super::texture_in`]; the model names them;
//! - a file already written by `openosaka-import` (`asset.generator` starting `openosaka-import`) is only validated.
//!
//! The input is a mod's file: nothing in here may panic (the release profile aborts), so every index is a `get`, every
//! offset a checked sum and every count is bounded before anything is allocated from it. Neighbour files (`.bin`,
//! images) are read through a callback that is only handed paths inside the model's own folder.

use super::anim_in::{Gltf, euler, index};
use super::reject;
use super::texture_in::convert_texture_bytes;
use crate::model::{Bin, FLOAT, glb, num, rotation};
use crate::{ImportError, Result};
use openosaka_content::contract::validate_model;
use openosaka_content::model::decode_glb_model;
use openosaka_content::physics::{ClothProfile, NodePhysics};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

/// Largest model file, and the most one buffer or neighbour may be (a mod file is at most this).
pub(super) const MAX_INPUT: u64 = 256 << 20;
/// Vertices of one mesh: the runtime indexes with `u16`.
const MAX_VERTICES: usize = 65_535;
/// Indices of one primitive.
const MAX_INDICES: usize = 4 << 20;
const MAX_NODES: usize = 100_000;
const MAX_MESHES: usize = 10_000;
/// Longest `extras.openosaka` the reader parses when it is a String (what Blender exports): 1 MiB of JSON, far over any real
/// descriptor, so a hostile string cannot make the reader allocate without bound.
const MAX_EXTRAS_JSON: usize = 1 << 20;
const MAX_PRIMITIVES: usize = 100_000;
/// Vertices and indices over the whole model: accessors may all point at the same bytes, so the file size does not
/// bound what a model expands to.
const MAX_TOTAL_VERTICES: usize = 2 << 20;
const MAX_TOTAL_INDICES: usize = 8 << 20;
const MAX_MATERIALS: usize = 10_000;
const MAX_IMAGES: usize = 1_024;
const MAX_BUFFERS: usize = 64;
/// The most joints a skin may have (`JOINTS_0` is `u16`).
const MAX_JOINTS: usize = 65_535;
/// The shader constant block holds this many palette matrices (`openosaka-content`'s `MAX_PALETTE_JOINTS`).
const MAX_PALETTE: usize = 28;
/// The largest glTF `byteStride` (glTF 2.0 caps it at 252 bytes, a multiple of 4 below the 256-byte limit).
const MAX_BYTE_STRIDE: usize = 252;

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const UNSIGNED_SHORT: u32 = 5123;
const TRIANGLES: u64 = 4;
const TRIANGLE_STRIP: u64 = 5;
/// glTF accessor component types (the OpenGL enum values stored in `componentType`).
const COMPONENT_BYTE: u32 = 5120;
const COMPONENT_UNSIGNED_BYTE: u32 = 5121;
const COMPONENT_SHORT: u32 = 5122;
const COMPONENT_UNSIGNED_INT: u32 = 5125;
const COMPONENT_FLOAT: u32 = 5126;
/// Divisors that map a normalized integer accessor onto its float range: the largest magnitude of each type.
const UBYTE_NORM: f32 = 255.0;
const BYTE_NORM: f32 = 127.0;
const USHORT_NORM: f32 = 65535.0;
const SHORT_NORM: f32 = 32767.0;

/// Reads one neighbour of the model, by a path inside the model's folder (see [`neighbour`]).
pub(super) type Files<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>>;
/// Whether every name is a joint of OSAKA's skeleton; asked only when a skinned model other than OSAKA needs it (see
/// [`Reader::nodes`]), so the skeleton is loaded on demand.
pub(super) type OsakaJoints<'a> = &'a dyn Fn(&[String]) -> Result<bool>;

// ------------------------------------------------------------------------------------------------- model IR

/// What the runtime's GLB holds: the converters build it and [`emit`] writes it.
pub(super) struct Model {
    pub nodes: Vec<NodeOut>,
    /// Scene roots, in order (external bones included).
    pub roots: Vec<usize>,
    pub meshes: Vec<MeshOut>,
    pub materials: Vec<MatOut>,
    pub skin: Option<SkinOut>,
    pub textures: Vec<TexOut>,
    /// `asset.extras.openosaka.textures` of the input, kept verbatim.
    pub records: Option<Value>,
}

pub(super) enum Kind {
    Transform {
        rest: [f32; 9],
        attribute: u64,
    },
    Mesh(usize),
    /// A garment's placeholder for a bone of OSAKA's skeleton (`extras.openosaka.external_bone`).
    External,
}

pub(super) struct NodeOut {
    pub name: String,
    pub kind: Kind,
    pub children: Vec<usize>,
    /// `extras.openosaka.physics` of the input node, checked; written back as it came (the runtime decodes it).
    pub physics: Option<Value>,
}

pub(super) struct MeshOut {
    pub name: String,
    pub prims: Vec<PrimOut>,
}

/// `JOINTS_0` and `WEIGHTS_0` of a skinned primitive, one entry per vertex.
pub(super) type SkinData = (Vec<[u16; 4]>, Vec<[f32; 4]>);

pub(super) struct PrimOut {
    pub geometry: Option<String>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Option<Vec<[f32; 4]>>,
    /// `JOINTS_0` and `WEIGHTS_0`.
    pub skin: Option<SkinData>,
    pub indices: Vec<u16>,
    pub strip: bool,
    pub material: usize,
    /// `extras.openosaka.influences` of the input.
    pub influences: Option<u64>,
    pub palette: Option<Value>,
}

pub(super) struct MatOut {
    pub name: String,
    pub rgba: [f32; 4],
    pub texture: Option<usize>,
    /// `extras.openosaka` (`shader` included).
    pub osaka: Map<String, Value>,
}

pub(super) struct SkinOut {
    /// Output node of each joint, in the input skin's order.
    pub joints: Vec<usize>,
    pub inverse_binds: Vec<[f32; 16]>,
}

pub(super) struct TexOut {
    /// The resource name under `textures/`.
    pub logical: String,
    pub ktx2: Vec<u8>,
}

/// A converted model: the GLB and the textures it needs (`textures/<name>` of the mod).
pub(super) struct Converted {
    pub glb: Vec<u8>,
    pub textures: Vec<(String, Vec<u8>)>,
}

// ------------------------------------------------------------------------------------------------ entry points

/// Converts the model file `file` (`.glb` or `.gltf`) to the GLB the runtime reads. `name` is the model's
/// resource name (`<MODEL>.meshes` for a mesh patch). `osaka_joints` are the joint
/// names of OSAKA's skeleton: a skin of a model other than OSAKA whose joints are all among them is a garment (its
/// joints are external bones, flagged or not). Neighbours (`.bin`, images) are read from the file's
/// folder and below; a reference to anything else, a link that leaves the folder included, is refused. The textures
/// the model brings are converted for the check but only the GLB is returned: `mod build` writes them as
/// `textures/<name>` resources.
pub fn convert_model(name: &str, file: &Path, osaka_joints: &HashSet<String>) -> Result<Vec<u8>> {
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let shown = file.display();
    let meta = std::fs::metadata(file).map_err(|e| reject(format!("{shown}: {e}")))?;
    if meta.len() > MAX_INPUT {
        return Err(reject(format!("{shown}: {} bytes exceed the 256 MiB per-file limit", meta.len())));
    }
    let bytes = read_limited(file, MAX_INPUT).map_err(|e| reject(format!("{shown}: {e}")))?;
    let dir = file.parent().unwrap_or_else(|| Path::new("."));
    let files = |rel: &str| read_beside(dir, rel);
    Ok(convert_bytes(name, &ext, &bytes, &files, &|names| Ok(names.iter().all(|n| osaka_joints.contains(n))))?.glb)
}

fn read_limited(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(std::io::Error::other(format!("exceeds the {max}-byte limit")));
    }
    Ok(bytes)
}

/// `rel` (already checked by [`neighbour`]) under `dir`, never through a link that leaves it.
fn read_beside(dir: &Path, rel: &str) -> Result<Vec<u8>> {
    let outside = || reject(format!("`{rel}` points outside the model folder (symbolic link)"));
    let root = dir.canonicalize().map_err(|e| reject(format!("{}: {e}", dir.display())))?;
    let real = root.join(rel).canonicalize().map_err(|e| reject(format!("`{rel}`: {e}")))?;
    if !real.starts_with(&root) {
        return Err(outside());
    }
    if !real.is_file() {
        return Err(reject(format!("`{rel}` is not a file")));
    }
    read_limited(&real, MAX_INPUT).map_err(|e| reject(format!("`{rel}`: {e}")))
}

/// The conversion on bytes already read. `ext` is lowercase (`glb` or `gltf`).
pub(super) fn convert_bytes(
    name: &str,
    ext: &str,
    bytes: &[u8],
    files: Files,
    osaka_joints: OsakaJoints,
) -> Result<Converted> {
    if bytes.len() as u64 > MAX_INPUT {
        return Err(reject("file exceeds the 256 MiB limit"));
    }
    let model = match ext {
        "glb" | "gltf" => {
            if ext == "glb" && already_runtime_format(bytes) {
                check(name, bytes)?;
                return Ok(Converted { glb: bytes.to_vec(), textures: Vec::new() });
            }
            read_gltf(name, ext == "glb", bytes, files, osaka_joints)?
        }
        other => {
            return Err(reject(format!(
                "unsupported model extension: .{other} (accepted: .glb, .gltf; export the model as glTF/GLB)"
            )));
        }
    };
    let glb = emit(name, &model)?;
    check(name, &glb)?;
    Ok(Converted { glb, textures: model.textures.into_iter().map(|t| (t.logical, t.ktx2)).collect() })
}

/// The runtime's own loader and the model contract.
fn check(name: &str, glb: &[u8]) -> Result<()> {
    let model = decode_glb_model(name, glb).map_err(|e| reject(e.to_string()))?;
    if model.physics.is_some() && name.to_ascii_lowercase().ends_with(".meshes") {
        return Err(reject(format!(
            "{name}: a mesh patch cannot carry `physics` (it is read from the whole model: ship `models/{}.glb`)",
            name.trim_end_matches(".meshes").trim_end_matches(".MESHES")
        )));
    }
    validate_model(&model).map_err(|e| reject(e.to_string()))
}

/// `openosaka-import` wrote this file (`asset.generator`): it is the runtime's format already.
///
/// The generator string is the file's own claim, so it is trusted only for what the runtime reads as it is: a file whose
/// `extras.openosaka` is a String anywhere (the Blender form, which the runtime loader does not read) goes through the reader
/// like any glTF. The rest is checked by the runtime's own loader and the model contract in [`check`], the same code that reads it
/// when the game runs.
fn already_runtime_format(bytes: &[u8]) -> bool {
    Gltf::parse(bytes).is_ok_and(|g| {
        let says_so = g
            .json
            .pointer("/asset/generator")
            .and_then(Value::as_str)
            .is_some_and(|generator| generator.starts_with("openosaka-import"));
        let is_string = |element: &Value| element.pointer("/extras/openosaka").is_some_and(Value::is_string);
        let any_string =
            |key: &str| g.json.get(key).and_then(Value::as_array).is_some_and(|list| list.iter().any(is_string));
        let primitives_have_one = g.json.get("meshes").and_then(Value::as_array).is_some_and(|meshes| {
            meshes
                .iter()
                .filter_map(|mesh| mesh.get("primitives").and_then(Value::as_array))
                .any(|prims| prims.iter().any(is_string))
        });
        says_so
            && !is_string(&g.json["asset"])
            && !any_string("materials")
            && !any_string("nodes")
            && !primitives_have_one
    })
}

// -------------------------------------------------------------------------------------------- neighbour paths

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        if b == b'%' {
            let hex = bytes.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            at += 3;
        } else {
            out.push(b);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The path a model's `uri` (percent-encoded) names, inside the model's folder: `/`-separated,
/// relative, with no `..`, `:` (drive or scheme), `\` or control character. Anything else is outside the folder.
fn neighbour(reference: &str, what: &str) -> Result<String> {
    let outside = || {
        reject(format!(
            "{what}: `{reference}` points outside the model folder (only files alongside the model or in its subfolders are accepted)"
        ))
    };
    let decoded = percent_decode(reference).ok_or_else(outside)?;
    if decoded.is_empty()
        || decoded.starts_with('/')
        || decoded.contains(['\\', ':'])
        || decoded.chars().any(char::is_control)
    {
        return Err(outside());
    }
    let mut parts = Vec::new();
    for part in decoded.split('/') {
        match part {
            "." => {}
            "" | ".." => return Err(outside()),
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(outside());
    }
    Ok(parts.join("/"))
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in text.bytes() {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The bytes a glTF `uri` names: a `data:` URI or a neighbour file.
fn read_uri(uri: &str, files: Files, what: &str) -> Result<Vec<u8>> {
    let Some(data) = uri.get(..5).filter(|scheme| scheme.eq_ignore_ascii_case("data:")).map(|_| &uri[5..]) else {
        return files(&neighbour(uri, what)?).map_err(|e| match e {
            ImportError::Mod(message) => ImportError::Mod(format!("{what}: {message}")),
            other => other,
        });
    };
    let (head, payload) = data.split_once(',').ok_or_else(|| reject(format!("{what}: `data:` URI is missing `,`")))?;
    if !head.to_ascii_lowercase().ends_with(";base64") {
        return Err(reject(format!("{what}: only base64 `data:` URIs are supported")));
    }
    if payload.len() as u64 / 4 * 3 > MAX_INPUT {
        return Err(reject(format!("{what}: `data:` URI exceeds the 256 MiB limit")));
    }
    base64(payload).ok_or_else(|| reject(format!("{what}: invalid base64 in `data:` URI")))
}

// ------------------------------------------------------------------------------------------- accessor reading

/// One accessor, checked against its view and buffer.
struct Raw<'d> {
    data: &'d [u8],
    start: usize,
    stride: usize,
    count: usize,
    component: u32,
    ncomp: usize,
    normalized: bool,
}

impl Raw<'_> {
    fn width(&self) -> usize {
        match self.component {
            COMPONENT_BYTE | COMPONENT_UNSIGNED_BYTE => 1,
            COMPONENT_SHORT | UNSIGNED_SHORT => 2,
            // Float and unsigned-int components are four bytes; other component types fall through here.
            _ => crate::model::F32_BYTES,
        }
    }

    /// Component `k` of element `i` as a float (integers: normalized when the accessor says so).
    fn float(&self, i: usize, k: usize) -> Option<f32> {
        let at = i.checked_mul(self.stride)?.checked_add(self.start)?.checked_add(k.checked_mul(self.width())?)?;
        let bytes = self.data.get(at..at.checked_add(self.width())?)?;
        let v = match (self.component, self.normalized) {
            (COMPONENT_FLOAT, _) => return Some(f32::from_le_bytes(bytes.try_into().ok()?)),
            (COMPONENT_UNSIGNED_BYTE, true) => f32::from(bytes[0]) / UBYTE_NORM,
            (COMPONENT_UNSIGNED_BYTE, false) => f32::from(bytes[0]),
            (COMPONENT_BYTE, true) => (f32::from(bytes[0] as i8) / BYTE_NORM).max(-1.0),
            (COMPONENT_BYTE, false) => f32::from(bytes[0] as i8),
            (UNSIGNED_SHORT, true) => f32::from(u16::from_le_bytes(bytes.try_into().ok()?)) / USHORT_NORM,
            (UNSIGNED_SHORT, false) => f32::from(u16::from_le_bytes(bytes.try_into().ok()?)),
            (COMPONENT_SHORT, true) => (f32::from(i16::from_le_bytes(bytes.try_into().ok()?)) / SHORT_NORM).max(-1.0),
            (COMPONENT_SHORT, false) => f32::from(i16::from_le_bytes(bytes.try_into().ok()?)),
            (COMPONENT_UNSIGNED_INT, _) => u32::from_le_bytes(bytes.try_into().ok()?) as f32,
            _ => return None,
        };
        Some(v)
    }

    /// Unsigned component `k` of element `i` (`u8`, `u16` or `u32` accessors).
    fn uint(&self, i: usize, k: usize) -> Option<u32> {
        let at = i.checked_mul(self.stride)?.checked_add(self.start)?.checked_add(k.checked_mul(self.width())?)?;
        let bytes = self.data.get(at..at.checked_add(self.width())?)?;
        match self.component {
            COMPONENT_UNSIGNED_BYTE => Some(u32::from(bytes[0])),
            UNSIGNED_SHORT => Some(u32::from(u16::from_le_bytes(bytes.try_into().ok()?))),
            COMPONENT_UNSIGNED_INT => Some(u32::from_le_bytes(bytes.try_into().ok()?)),
            _ => None,
        }
    }
}

/// The input document, with its buffers loaded.
struct Doc<'a> {
    json: &'a Value,
    buffers: Vec<Cow<'a, [u8]>>,
}

impl Doc<'_> {
    fn array(&self, key: &str) -> &[Value] {
        self.json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
    }

    /// Accessor `idx` of one of `kinds` (`SCALAR`, `VEC3`...), at most `max` elements.
    fn accessor(&self, idx: usize, kinds: &[&str], max: usize, here: &str) -> Result<Raw<'_>> {
        let this = format!("{here}: accessor {idx}");
        let found = self.array("accessors").get(idx).ok_or_else(|| reject(format!("{this} does not exist")))?;
        if found.get("sparse").is_some() {
            return Err(reject(format!(
                "{this} is sparse (`sparse`), which is unsupported; export data without a sparse accessor"
            )));
        }
        let kind = found.get("type").and_then(Value::as_str).unwrap_or_default();
        let ncomp = match kind {
            "SCALAR" => 1usize,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return Err(reject(format!("{this}: unsupported type `{kind}`"))),
        };
        if !kinds.contains(&kind) {
            return Err(reject(format!("{this} is {kind}, expected one of {}", kinds.join(" or "))));
        }
        let component = index(found.get("componentType"))
            .and_then(|c| u32::try_from(c).ok())
            .filter(|c| matches!(*c, COMPONENT_BYTE..=UNSIGNED_SHORT | COMPONENT_UNSIGNED_INT | COMPONENT_FLOAT))
            .ok_or_else(|| reject(format!("{this}: invalid componentType")))?;
        let count = index(found.get("count")).ok_or_else(|| reject(format!("{this}: invalid `count`")))?;
        if count == 0 {
            return Err(reject(format!("{this} has no elements")));
        }
        if count > max {
            return Err(reject(format!("{this} has {count} elements; the maximum here is {max}")));
        }
        let normalized = found.get("normalized").and_then(Value::as_bool).unwrap_or(false);
        let view_index = index(found.get("bufferView"))
            .ok_or_else(|| reject(format!("{this} has no bufferView (accessor has no data)")))?;
        let view = self
            .array("bufferViews")
            .get(view_index)
            .ok_or_else(|| reject(format!("{this}: bufferView {view_index} does not exist")))?;
        let buffer = index(view.get("buffer"))
            .and_then(|b| self.buffers.get(b))
            .ok_or_else(|| reject(format!("{this}: bufferView {view_index} uses a missing buffer")))?;
        let view_start = view.get("byteOffset").map_or(Some(0), |_| index(view.get("byteOffset")));
        let view_len = index(view.get("byteLength"));
        let view_end = view_start
            .zip(view_len)
            .and_then(|(start, len)| start.checked_add(len))
            .filter(|&end| end <= buffer.len())
            .ok_or_else(|| reject(format!("{this}: bufferView {view_index} extends past the end of the buffer")))?;
        let raw = Raw { data: buffer, start: 0, stride: 0, count, component, ncomp, normalized };
        let element = ncomp.checked_mul(raw.width()).ok_or_else(|| reject(format!("{this}: invalid size")))?;
        let stride = match view.get("byteStride") {
            // Index accessors are always tightly packed.
            _ if kind == "SCALAR" => element,
            None => element,
            Some(_) => index(view.get("byteStride"))
                .filter(|&s| (element..=MAX_BYTE_STRIDE).contains(&s))
                .ok_or_else(|| reject(format!("{this}: invalid byteStride for bufferView {view_index} (must be {element} to {MAX_BYTE_STRIDE})")))?,
        };
        let offset = found.get("byteOffset").map_or(Some(0), |_| index(found.get("byteOffset")));
        let first = view_start
            .zip(offset)
            .and_then(|(a, b)| a.checked_add(b))
            .ok_or_else(|| reject(format!("{this}: invalid byteOffset")))?;
        (count - 1)
            .checked_mul(stride)
            .and_then(|span| span.checked_add(element))
            .and_then(|span| first.checked_add(span))
            .filter(|&end| end <= view_end)
            .ok_or_else(|| reject(format!("{this} extends past bufferView {view_index}")))?;
        Ok(Raw { start: first, stride, ..raw })
    }

    /// `count * ncomp` finite floats.
    fn floats(&self, raw: &Raw, here: &str) -> Result<Vec<f32>> {
        let mut out = Vec::with_capacity(raw.count * raw.ncomp);
        for i in 0..raw.count {
            for k in 0..raw.ncomp {
                let v = raw
                    .float(i, k)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| reject(format!("{here}: non-finite value or out-of-buffer data at element {i}")))?;
                out.push(v);
            }
        }
        Ok(out)
    }

    /// An attribute of `ncomp` floats per vertex: `FLOAT`, or a normalized `u8`/`u16` when `normalized_ok`.
    fn attribute<const N: usize>(
        &self,
        idx: usize,
        what: &str,
        normalized_ok: bool,
        vertices: Option<usize>,
        here: &str,
    ) -> Result<Vec<[f32; N]>> {
        let kind = match N {
            2 => "VEC2",
            3 => "VEC3",
            _ => "VEC4",
        };
        let raw = self.accessor(idx, &[kind], MAX_VERTICES, &format!("{here}, {what}"))?;
        let integer = raw.component != COMPONENT_FLOAT;
        if integer
            && !(normalized_ok && raw.normalized && matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT))
        {
            return Err(reject(format!(
                "{here}: {what} must be FLOAT{}",
                if normalized_ok { " or normalized u8/u16" } else { "" }
            )));
        }
        if vertices.is_some_and(|n| n != raw.count) {
            return Err(reject(format!(
                "{here}: {what} has {} elements; POSITION has {}",
                raw.count,
                vertices.unwrap_or_default()
            )));
        }
        let flat = self.floats(&raw, &format!("{here}, {what}"))?;
        Ok(flat.as_chunks::<N>().0.iter().map(|c| std::array::from_fn(|k| c[k])).collect())
    }
}

// --------------------------------------------------------------------------------------------------- reading

/// `extras.openosaka` of a glTF element as an object. Blender can only author a String custom property for a nested block, so
/// the value may be an object (what `openosaka-import` and hand-written glTF carry) or a String holding the JSON of one. `extras`
/// is the element's `extras` (anything but an object has no `openosaka`); `what` names the element in the errors. A String over
/// [`MAX_EXTRAS_JSON`] bytes, one that is not JSON and one that is not an object are refused.
fn osaka_extras(extras: Option<&Value>, what: &str) -> Result<Option<Map<String, Value>>> {
    let Some(value) = extras.and_then(|extras| extras.get("openosaka")) else { return Ok(None) };
    match value {
        Value::Object(map) => Ok(Some(map.clone())),
        Value::String(text) => {
            if text.len() > MAX_EXTRAS_JSON {
                return Err(reject(format!(
                    "{what}: `extras.openosaka` is a String of {} bytes, at most {MAX_EXTRAS_JSON}",
                    text.len()
                )));
            }
            match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(map)) => Ok(Some(map)),
                Ok(_) => Err(reject(format!("{what}: `extras.openosaka` is a String, but its JSON is not an object"))),
                Err(error) => {
                    Err(reject(format!("{what}: `extras.openosaka` is a String that is not valid JSON ({error})")))
                }
            }
        }
        _ => Err(reject(format!("{what}: `extras.openosaka` must be an object or a String of JSON"))),
    }
}

fn finite<const N: usize>(value: Option<&Value>, what: &str) -> Result<Option<[f32; N]>> {
    let Some(value) = value else { return Ok(None) };
    let items =
        value.as_array().filter(|a| a.len() == N).ok_or_else(|| reject(format!("{what}: expected {N} numbers")))?;
    let mut out = [0.0f32; N];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = item
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .ok_or_else(|| reject(format!("{what}: invalid or non-finite number")))?;
    }
    Ok(Some(out))
}

/// Largest per-component difference at which a node's rest scalars count as the identity (our choice).
const IDENTITY_EPS: f32 = 1e-6;
/// Smallest rotation quaternion norm accepted; below it the rotation is zero or undefined.
const UNIT_NORM_MIN: f64 = 1e-6;
/// Smallest matrix column length accepted; a zero-length column has no rotation axis.
const MIN_MATRIX_SCALE: f64 = 1e-9;

const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// A boolean custom property: `true`, or the Int `1` Blender exports for a checked box.
fn flag(value: &Value) -> bool {
    value.as_bool() == Some(true) || value.as_f64() == Some(1.0)
}

fn is_identity(rest: &[f32; 9]) -> bool {
    rest.iter().zip(IDENTITY).all(|(a, b)| (a - b).abs() < IDENTITY_EPS)
}

/// Quaternion `[x, y, z, w]` of a column-major 4x4 matrix's rotation part (columns of unit length).
fn matrix_quaternion(m: [[f64; 3]; 3]) -> [f64; 4] {
    // m[column][row]
    let (m00, m10, m20) = (m[0][0], m[0][1], m[0][2]);
    let (m01, m11, m21) = (m[1][0], m[1][1], m[1][2]);
    let (m02, m12, m22) = (m[2][0], m[2][1], m[2][2]);
    let trace = m00 + m11 + m22;
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s]
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s]
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [(m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s]
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [(m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s]
    }
}

fn unit_quaternion(q: [f64; 4], what: &str) -> Result<[f32; 4]> {
    let norm = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !(norm.is_finite() && norm > UNIT_NORM_MIN) {
        return Err(reject(format!("{what}: zero or invalid rotation")));
    }
    Ok(q.map(|v| (v / norm) as f32))
}

/// The nine rest scalars `[t, euler rx ry rz, s]` of a glTF node (`matrix`, or `translation`/`rotation`/`scale`).
fn rest_of(node: &Value, what: &str) -> Result<[f32; 9]> {
    if let Some(m) = finite::<16>(node.get("matrix"), &format!("{what}: matrix"))? {
        let m = m.map(f64::from);
        let column = |c: usize| [m[4 * c], m[4 * c + 1], m[4 * c + 2]];
        let length = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let mut scale = [length(column(0)), length(column(1)), length(column(2))];
        if scale.iter().any(|s| !s.is_finite() || *s < MIN_MATRIX_SCALE) {
            return Err(reject(format!("{what}: matrix has zero scale")));
        }
        let [a, b, c] = [column(0), column(1), column(2)];
        let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
        if det < 0.0 {
            scale[0] = -scale[0];
        }
        let unit = |v: [f64; 3], s: f64| [v[0] / s, v[1] / s, v[2] / s];
        let q = unit_quaternion(matrix_quaternion([unit(a, scale[0]), unit(b, scale[1]), unit(c, scale[2])]), what)?;
        let e = euler(q, None);
        return Ok([
            m[12] as f32,
            m[13] as f32,
            m[14] as f32,
            e[0],
            e[1],
            e[2],
            scale[0] as f32,
            scale[1] as f32,
            scale[2] as f32,
        ]);
    }
    let t = finite::<3>(node.get("translation"), &format!("{what}: translation"))?.unwrap_or([0.0; 3]);
    let s = finite::<3>(node.get("scale"), &format!("{what}: scale"))?.unwrap_or([1.0; 3]);
    let e = match finite::<4>(node.get("rotation"), &format!("{what}: rotation"))? {
        Some(q) => euler(unit_quaternion(q.map(f64::from), what)?, None),
        None => [0.0; 3],
    };
    Ok([t[0], t[1], t[2], e[0], e[1], e[2], s[0], s[1], s[2]])
}

/// A resource name under `textures/` made of a file or image name: a `.png` or `.ktx2` extension is dropped and what is
/// not `[A-Za-z0-9_-]` becomes `_`.
fn texture_name(raw: &str) -> Option<String> {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = match last.rsplit_once('.') {
        Some((stem, ext)) if ["png", "ktx2"].contains(&ext.to_ascii_lowercase().as_str()) => stem,
        _ => last,
    };
    let name: String =
        stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    (!name.trim_matches('_').is_empty()).then_some(name)
}

/// The extension that picks the decoder of an image: `png` or `ktx2` by its content, else by its MIME type.
fn image_ext(bytes: &[u8], mime: Option<&str>) -> Option<&'static str> {
    const KTX2: &[u8] = b"\xabKTX 20\xbb\r\n\x1a\n";
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(KTX2) {
        return Some("ktx2");
    }
    match mime {
        Some("image/png") => Some("png"),
        Some("image/ktx2") => Some("ktx2"),
        _ => None,
    }
}

/// How the primitives that use a material look.
#[derive(Default, Clone, Copy)]
struct Usage {
    uses: usize,
    skinned: usize,
    coloured: usize,
}

/// Buffers of the document: the GLB's BIN chunk (buffer 0) and the `uri` ones.
fn load_buffers<'a>(gltf: &'a Gltf<'a>, is_glb: bool, files: Files) -> Result<Vec<Cow<'a, [u8]>>> {
    let list = gltf.array("buffers");
    if list.len() > MAX_BUFFERS {
        return Err(reject(format!("model has {} buffers; the maximum is {MAX_BUFFERS}", list.len())));
    }
    let mut total = 0u64;
    let mut out = Vec::with_capacity(list.len());
    for (i, buffer) in list.iter().enumerate() {
        let declared =
            index(buffer.get("byteLength")).ok_or_else(|| reject(format!("buffer {i}: invalid byteLength")))?;
        let data: Cow<'a, [u8]> = match buffer.get("uri") {
            None if i == 0 && is_glb => Cow::Borrowed(gltf.bin),
            None => return Err(reject(format!("buffer {i} has no `uri`: only buffer 0 of a .glb uses the BIN chunk"))),
            Some(uri) => {
                let uri = uri.as_str().ok_or_else(|| reject(format!("buffer {i}: `uri` is not a string")))?;
                Cow::Owned(read_uri(uri, files, &format!("buffer {i}"))?)
            }
        };
        if data.len() < declared {
            let shown = buffer
                .get("uri")
                .and_then(Value::as_str)
                .filter(|u| !u.starts_with("data:"))
                .map_or_else(String::new, |u| format!(" (`{u}`)"));
            return Err(reject(format!(
                "buffer {i}{shown}: contains {} bytes, but the model declares {declared}",
                data.len()
            )));
        }
        total = total.saturating_add(data.len() as u64);
        if total > MAX_INPUT {
            return Err(reject("model buffers exceed the 256 MiB limit"));
        }
        out.push(data);
    }
    Ok(out)
}

/// Reads a glTF (`is_glb`: the binary container) into the runtime's model.
fn read_gltf(name: &str, is_glb: bool, bytes: &[u8], files: Files, osaka_joints: OsakaJoints) -> Result<Model> {
    let gltf = if is_glb {
        Gltf::parse(bytes)?
    } else {
        let json: Value =
            serde_json::from_slice(bytes).map_err(|e| reject(format!("not a valid glTF: invalid JSON ({e})")))?;
        if !json.is_object() {
            return Err(reject("not a valid glTF: JSON must be an object"));
        }
        Gltf { json, bin: &[] }
    };
    let version = gltf.json.pointer("/asset/version").and_then(Value::as_str).unwrap_or_default();
    if !version.starts_with("2.") && version != "2" {
        return Err(reject(format!("only glTF 2.x is supported (version `{version}`)")));
    }
    for required in
        gltf.json.get("extensionsRequired").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
    {
        if ["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_mesh_quantization"].contains(&required) {
            return Err(reject(format!("required extension `{required}` is unsupported; export without it")));
        }
    }
    let doc = Doc { json: &gltf.json, buffers: load_buffers(&gltf, is_glb, files)? };
    Reader::new(name, &doc, files, osaka_joints).run()
}

struct Reader<'a, 'd> {
    name: &'a str,
    doc: &'a Doc<'d>,
    files: Files<'a>,
    osaka_joints: OsakaJoints<'a>,
    /// glTF image -> output texture.
    images: HashMap<usize, usize>,
    textures: Vec<TexOut>,
}

impl<'a, 'd> Reader<'a, 'd> {
    fn new(name: &'a str, doc: &'a Doc<'d>, files: Files<'a>, osaka_joints: OsakaJoints<'a>) -> Self {
        Self { name, doc, files, osaka_joints, images: HashMap::new(), textures: Vec::new() }
    }

    fn run(mut self) -> Result<Model> {
        let doc = self.doc;
        if doc.array("meshes").len() > MAX_MESHES
            || doc.array("nodes").len() > MAX_NODES
            || doc.array("materials").len() > MAX_MATERIALS
        {
            return Err(reject(format!(
                "model exceeds the limits ({MAX_NODES} nodes, {MAX_MESHES} meshes, {MAX_MATERIALS} materials)"
            )));
        }
        let mut materials = self.materials()?;
        let mut usage = vec![Usage::default(); materials.len()];
        let meshes = self.meshes(&mut materials, &mut usage)?;
        for (material, usage) in materials.iter_mut().zip(&usage) {
            infer_shader(material, *usage)?;
        }
        let (nodes, roots, skin) = self.nodes(&meshes)?;
        self.check_skin(&meshes, skin.as_ref())?;
        let records =
            osaka_extras(doc.json.pointer("/asset/extras"), "asset")?.and_then(|osaka| osaka.get("textures").cloned());
        Ok(Model { nodes, roots, meshes, materials, skin, textures: self.textures, records })
    }

    // ------------------------------------------------------------------------------------------ materials

    fn materials(&mut self) -> Result<Vec<MatOut>> {
        let list = self.doc.array("materials");
        let mut out = Vec::with_capacity(list.len().max(1));
        for (i, material) in list.iter().enumerate() {
            let name = material
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("material{i}"), str::to_owned);
            let here = format!("material `{name}`");
            let pbr = material.get("pbrMetallicRoughness");
            let rgba = finite::<4>(pbr.and_then(|p| p.get("baseColorFactor")), &format!("{here}: baseColorFactor"))?
                .unwrap_or([1.0; 4]);
            let texture = match pbr.and_then(|p| p.get("baseColorTexture")) {
                Some(reference) => {
                    if let Some(set) = reference.get("texCoord").and_then(Value::as_u64).filter(|&set| set != 0) {
                        return Err(reject(format!(
                            "{here}: only TEXCOORD_0 is supported (texture uses texCoord set {set})"
                        )));
                    }
                    let tex = index(reference.get("index"))
                        .ok_or_else(|| reject(format!("{here}: baseColorTexture has no `index`")))?;
                    Some(self.texture(tex, &here)?)
                }
                None => None,
            };
            let mut osaka = Map::new();
            if let Some(extras) = osaka_extras(material.get("extras"), &here)? {
                for key in ["shader", "source_type", "extra", "cloth", "resource", "physics"] {
                    if let Some(value) = extras.get(key) {
                        osaka.insert(key.to_owned(), value.clone());
                    }
                }
                if let Some(block) = osaka.get("physics") {
                    if !osaka.contains_key("cloth") {
                        return Err(reject(format!(
                            "{here}: `physics` is the profile of a garment: the material needs `cloth`"
                        )));
                    }
                    ClothProfile::parse(block, &format!("{here}: physics")).map_err(|e| reject(e.to_string()))?;
                }
            }
            out.push(MatOut { name, rgba, texture, osaka });
        }
        Ok(out)
    }

    /// The output texture of glTF texture `tex`: its image, converted once.
    fn texture(&mut self, tex: usize, here: &str) -> Result<usize> {
        let texture = self
            .doc
            .array("textures")
            .get(tex)
            .ok_or_else(|| reject(format!("{here}: texture {tex} does not exist")))?;
        let source = index(texture.get("source"))
            .or_else(|| index(texture.pointer("/extensions/KHR_texture_basisu/source")))
            .ok_or_else(|| reject(format!("{here}: texture {tex} has no image")))?;
        if let Some(&done) = self.images.get(&source) {
            return Ok(done);
        }
        if self.images.len() >= MAX_IMAGES {
            return Err(reject(format!("model uses more than {MAX_IMAGES} images")));
        }
        let image = self
            .doc
            .array("images")
            .get(source)
            .ok_or_else(|| reject(format!("{here}: image {source} does not exist")))?;
        let what = format!("image {source}");
        let uri = image.get("uri").and_then(Value::as_str);
        let bytes: Vec<u8> = match (uri, index(image.get("bufferView"))) {
            (Some(uri), _) => read_uri(uri, self.files, &what)?,
            (None, Some(view)) => self.view_bytes(view, &what)?.to_vec(),
            (None, None) => return Err(reject(format!("{what}: has neither `uri` nor `bufferView`"))),
        };
        let file_name = uri.filter(|u| !u.starts_with("data:")).and_then(percent_decode);
        let mime = image.get("mimeType").and_then(Value::as_str);
        let ext = image_ext(&bytes, mime).ok_or_else(|| {
            reject(format!("{what}: unsupported image format (accepted: PNG and KTX2; convert the image to PNG)"))
        })?;
        let logical = [
            image.get("name").and_then(Value::as_str),
            file_name.as_deref(),
            texture.get("name").and_then(Value::as_str),
        ]
        .into_iter()
        .flatten()
        .find_map(texture_name)
        .unwrap_or_else(|| format!("{}_image{source}", texture_name(self.name).unwrap_or_else(|| "model".to_owned())));
        if let Some(clash) = self.textures.iter().find(|t| t.logical.eq_ignore_ascii_case(&logical)) {
            return Err(reject(format!(
                "two model images resolve to the same resource `textures/{}`; rename one",
                clash.logical
            )));
        }
        let ktx2 = convert_texture_bytes(&format!("textures/{logical}"), ext, &bytes).map_err(|e| match e {
            ImportError::Mod(message) => ImportError::Mod(format!("{what} (`textures/{logical}`): {message}")),
            other => other,
        })?;
        self.textures.push(TexOut { logical, ktx2 });
        self.images.insert(source, self.textures.len() - 1);
        Ok(self.textures.len() - 1)
    }

    fn view_bytes(&self, view: usize, what: &str) -> Result<&[u8]> {
        let found = self
            .doc
            .array("bufferViews")
            .get(view)
            .ok_or_else(|| reject(format!("{what}: bufferView {view} does not exist")))?;
        let buffer = index(found.get("buffer"))
            .and_then(|b| self.doc.buffers.get(b))
            .ok_or_else(|| reject(format!("{what}: bufferView {view} uses a missing buffer")))?;
        let start = found.get("byteOffset").map_or(Some(0), |_| index(found.get("byteOffset")));
        let end = start.zip(index(found.get("byteLength"))).and_then(|(s, l)| s.checked_add(l));
        start
            .zip(end)
            .and_then(|(s, e)| buffer.get(s..e))
            .ok_or_else(|| reject(format!("{what}: bufferView {view} extends past the end of the buffer")))
    }

    // ---------------------------------------------------------------------------------------------- meshes

    fn meshes(&self, materials: &mut Vec<MatOut>, usage: &mut Vec<Usage>) -> Result<Vec<MeshOut>> {
        let list = self.doc.array("meshes");
        let (mut total, mut vertices, mut indices) = (0usize, 0usize, 0usize);
        let mut out = Vec::with_capacity(list.len());
        for (m, mesh) in list.iter().enumerate() {
            let name = mesh
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("mesh{m}"), str::to_owned);
            let prims = mesh
                .get("primitives")
                .and_then(Value::as_array)
                .filter(|p| !p.is_empty())
                .ok_or_else(|| reject(format!("mesh `{name}` has no primitives")))?;
            total += prims.len();
            if total > MAX_PRIMITIVES {
                return Err(reject(format!("model exceeds {MAX_PRIMITIVES} primitives")));
            }
            let mut converted = Vec::with_capacity(prims.len());
            for (p, prim) in prims.iter().enumerate() {
                let prim = self.primitive(&name, p, prim, materials)?;
                usage.resize(materials.len(), Usage::default());
                let u = &mut usage[prim.material];
                u.uses += 1;
                u.skinned += usize::from(prim.skin.is_some());
                u.coloured += usize::from(prim.colors.is_some());
                vertices += prim.positions.len();
                indices += prim.indices.len();
                if vertices > MAX_TOTAL_VERTICES || indices > MAX_TOTAL_INDICES {
                    return Err(reject(format!(
                        "model exceeds {MAX_TOTAL_VERTICES} vertices or {MAX_TOTAL_INDICES} total indices"
                    )));
                }
                converted.push(prim);
            }
            out.push(MeshOut { name, prims: converted });
        }

        Ok(out)
    }

    fn primitive(&self, mesh: &str, p: usize, prim: &Value, materials: &mut Vec<MatOut>) -> Result<PrimOut> {
        let doc = self.doc;
        let osaka = osaka_extras(prim.get("extras"), &format!("mesh `{mesh}` primitive {p}"))?;
        let osaka = osaka.as_ref();
        let geometry = osaka.and_then(|o| o.get("geometry")).and_then(Value::as_str).map(str::to_owned);
        let here =
            format!("mesh `{mesh}` primitive {p} (`{}`)", geometry.clone().unwrap_or_else(|| format!("{mesh}[{p}]")));
        let strip = match prim.get("mode").map_or(Some(TRIANGLES), Value::as_u64) {
            Some(TRIANGLES) => false,
            Some(TRIANGLE_STRIP) => true,
            other => {
                return Err(reject(format!(
                    "{here}: unsupported mode {} (only TRIANGLES, 4, and TRIANGLE_STRIP, 5)",
                    other.map_or("invalid".to_owned(), |m| m.to_string())
                )));
            }
        };
        let attributes = prim
            .get("attributes")
            .and_then(Value::as_object)
            .ok_or_else(|| reject(format!("{here}: missing `attributes`")))?;
        let attr = |key: &str| -> Result<Option<usize>> {
            attributes
                .get(key)
                .map(|v| index(Some(v)).ok_or_else(|| reject(format!("{here}: invalid {key} accessor"))))
                .transpose()
        };
        let position = attr("POSITION")?.ok_or_else(|| reject(format!("{here}: missing POSITION")))?;
        let positions = doc.attribute::<3>(position, "POSITION", false, None, &here)?;
        let count = positions.len();
        let uvs = match attr("TEXCOORD_0")? {
            Some(a) => doc.attribute::<2>(a, "TEXCOORD_0", true, Some(count), &here)?,
            None => vec![[0.0; 2]; count],
        };
        let colors = match attr("COLOR_0")? {
            Some(a) => {
                // VEC3 or VEC4; the runtime has RGBA.
                let raw = doc.accessor(a, &["VEC3", "VEC4"], MAX_VERTICES, &format!("{here}, COLOR_0"))?;
                if raw.count != count {
                    return Err(reject(format!("{here}: COLOR_0 has {} elements; POSITION has {count}", raw.count)));
                }
                if raw.component != COMPONENT_FLOAT
                    && !(raw.normalized && matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT))
                {
                    return Err(reject(format!("{here}: COLOR_0 must be FLOAT or normalized u8/u16")));
                }
                let flat = doc.floats(&raw, &format!("{here}, COLOR_0"))?;
                Some(
                    flat.chunks_exact(raw.ncomp)
                        .map(|c| [c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0)])
                        .collect::<Vec<_>>(),
                )
            }
            None => None,
        };
        let skin = match (attr("JOINTS_0")?, attr("WEIGHTS_0")?) {
            (Some(j), Some(w)) => {
                let raw = doc.accessor(j, &["VEC4"], MAX_VERTICES, &format!("{here}, JOINTS_0"))?;
                if raw.count != count || !matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT) {
                    return Err(reject(format!("{here}: JOINTS_0 must be VEC4 u8 or u16 with one element per vertex")));
                }
                let mut joints = Vec::with_capacity(count);
                for i in 0..count {
                    let mut lane = [0u16; 4];
                    for (k, slot) in lane.iter_mut().enumerate() {
                        let value = raw.uint(i, k).and_then(|v| u16::try_from(v).ok());
                        *slot = value
                            .ok_or_else(|| reject(format!("{here}: JOINTS_0 extends past the end of the buffer")))?;
                    }
                    joints.push(lane);
                }
                let weights = doc.attribute::<4>(w, "WEIGHTS_0", true, Some(count), &here)?;
                Some((joints, weights))
            }
            (None, None) => None,
            _ => {
                return Err(reject(format!(
                    "{here}: JOINTS_0 and WEIGHTS_0 must either both be present or both be absent"
                )));
            }
        };
        let indices = match index(prim.get("indices")) {
            Some(a) => {
                let raw = doc.accessor(a, &["SCALAR"], MAX_INDICES, &format!("{here}, indices"))?;
                if !matches!(raw.component, COMPONENT_UNSIGNED_BYTE | UNSIGNED_SHORT | COMPONENT_UNSIGNED_INT) {
                    return Err(reject(format!("{here}: indices must be u8, u16, or u32")));
                }
                (0..raw.count)
                    .map(|i| {
                        raw.uint(i, 0)
                            .filter(|&v| (v as usize) < count)
                            .and_then(|v| u16::try_from(v).ok())
                            .ok_or_else(|| reject(format!("{here}: index {i} points outside the {count} vertices")))
                    })
                    .collect::<Result<Vec<u16>>>()?
            }
            None if prim.get("indices").is_some() => return Err(reject(format!("{here}: invalid `indices`"))),
            None => (0..count).map(|i| i as u16).collect(),
        };
        if indices.len() < 3 || (!strip && indices.len() % 3 != 0) {
            return Err(reject(format!(
                "{here}: {} indices; {} ",
                indices.len(),
                if strip {
                    "a TRIANGLE_STRIP requires at least 3"
                } else {
                    "TRIANGLES requires a multiple of 3 (and at least 3)"
                }
            )));
        }
        let normals = match attr("NORMAL")? {
            Some(a) => doc.attribute::<3>(a, "NORMAL", false, Some(count), &here)?,
            None => smooth_normals(&positions, &indices, strip),
        };
        let material = match prim.get("material") {
            None => default_material(materials),
            Some(m) => index(Some(m))
                .filter(|&m| m < doc.array("materials").len())
                .ok_or_else(|| reject(format!("{here}: material {m} does not exist")))?,
        };
        if materials.len() > MAX_MATERIALS {
            return Err(reject(format!("model exceeds {MAX_MATERIALS} materials")));
        }
        Ok(PrimOut {
            geometry,
            positions,
            normals,
            uvs,
            colors,
            skin,
            indices,
            strip,
            material,
            influences: osaka.and_then(|o| o.get("influences")).and_then(Value::as_u64),
            palette: osaka.and_then(|o| o.get("palette")).cloned(),
        })
    }
}

/// The material of a primitive without one: a plain white one, added on first use.
fn default_material(materials: &mut Vec<MatOut>) -> usize {
    if let Some(at) = materials.iter().position(|m| m.name == "default") {
        return at;
    }
    materials.push(MatOut { name: "default".to_owned(), rgba: [1.0; 4], texture: None, osaka: Map::new() });
    materials.len() - 1
}

/// §6.1: `skinned` with `JOINTS_0`, `room` with `COLOR_0` and no texture, else `static`; `extras.openosaka.shader` wins.
fn infer_shader(material: &mut MatOut, usage: Usage) -> Result<()> {
    if material.osaka.contains_key("shader") {
        return Ok(());
    }
    if usage.skinned != 0 && usage.skinned != usage.uses {
        return Err(reject(format!(
            "material `{}` is used by primitives both with and without JOINTS_0; split it into separate materials",
            material.name
        )));
    }
    let shader = if usage.skinned != 0 {
        "skinned"
    } else if usage.uses != 0 && usage.coloured == usage.uses && material.texture.is_none() {
        "room"
    } else {
        "static"
    };
    material.osaka.insert("shader".to_owned(), json!(shader));
    Ok(())
}

/// Area-weighted vertex normals (vertex order kept); a vertex no triangle reaches faces +Y.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u16], strip: bool) -> Vec<[f32; 3]> {
    let mut sums = vec![[0.0f64; 3]; positions.len()];
    let mut add = |a: u16, b: u16, c: u16| {
        let at = |i: u16| positions.get(usize::from(i)).map(|p| p.map(f64::from));
        let (Some(pa), Some(pb), Some(pc)) = (at(a), at(b), at(c)) else { return };
        let (u, v) = ([pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]], [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]]);
        let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for i in [a, b, c] {
            if let Some(sum) = sums.get_mut(usize::from(i)) {
                for k in 0..3 {
                    sum[k] += cross[k];
                }
            }
        }
    };
    if strip {
        for (n, w) in indices.windows(3).enumerate() {
            if n % 2 == 0 {
                add(w[0], w[1], w[2]);
            } else {
                add(w[1], w[0], w[2]);
            }
        }
    } else {
        for t in indices.as_chunks::<3>().0 {
            add(t[0], t[1], t[2]);
        }
    }
    sums.into_iter()
        .map(|s| {
            let length = s.iter().map(|c| c * c).sum::<f64>().sqrt();
            if length.is_finite() && length > 1e-20 {
                [(s[0] / length) as f32, (s[1] / length) as f32, (s[2] / length) as f32]
            } else {
                [0.0, 1.0, 0.0]
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------- nodes

impl Reader<'_, '_> {
    /// The runtime's nodes: a transform per glTF node, and a mesh node (under a transform) per node with a mesh.
    fn nodes(&self, meshes: &[MeshOut]) -> Result<(Vec<NodeOut>, Vec<usize>, Option<SkinOut>)> {
        let doc = self.doc;
        let input = doc.array("nodes");
        let n = input.len();
        let mesh_count = doc.array("meshes").len();
        let skin_count = doc.array("skins").len();
        let name_of = |i: usize| {
            input[i]
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("node{i}"), str::to_owned)
        };

        // Which skin the model uses: the one its mesh nodes name (one per model).
        let mut skin_index: Option<usize> = None;
        let mut parent: Vec<Option<usize>> = vec![None; n];
        for (i, node) in input.iter().enumerate() {
            let what = format!("node `{}`", name_of(i));
            if let Some(mesh) = node.get("mesh") {
                index(Some(mesh))
                    .filter(|&m| m < mesh_count)
                    .ok_or_else(|| reject(format!("{what}: mesh {mesh} does not exist")))?;
            }
            if let Some(skin) = node.get("skin") {
                let skin = index(Some(skin))
                    .filter(|&s| s < skin_count)
                    .ok_or_else(|| reject(format!("{what}: skin {skin} does not exist")))?;
                if node.get("mesh").is_some() && skin_index.replace(skin).is_some_and(|previous| previous != skin) {
                    return Err(reject(
                        "model uses more than one skin; the runtime uses one per model (combine the skeletons)",
                    ));
                }
            }
            for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
                let c = index(Some(child))
                    .filter(|&c| c < n)
                    .ok_or_else(|| reject(format!("{what}: child {child} does not exist")))?;
                if parent[c].replace(i).is_some() {
                    return Err(reject(format!(
                        "node `{}` has two parents (`{}` and another)",
                        name_of(c),
                        name_of(i)
                    )));
                }
            }
        }
        // A node chain that closes on itself is unreachable from any root: find it with one walk per node.
        let mut state = vec![0u8; n];
        for start in 0..n {
            let (mut path, mut at) = (Vec::new(), Some(start));
            while let Some(a) = at {
                match state[a] {
                    1 => return Err(reject(format!("node `{}` is part of a node cycle", name_of(a)))),
                    2 => break,
                    _ => {}
                }
                state[a] = 1;
                path.push(a);
                at = parent[a];
            }
            for a in path {
                state[a] = 2;
            }
        }
        let skinned_mesh = meshes.iter().any(|m| m.prims.iter().any(|p| p.skin.is_some()));
        let skin_json = match (skin_index, skinned_mesh) {
            (Some(s), _) => doc.array("skins").get(s),
            (None, true) => return Err(reject("primitives use JOINTS_0, but no mesh node has `skin`")),
            (None, false) => None,
        };
        let joint_nodes: Vec<usize> = match skin_json {
            Some(skin) if skinned_mesh => {
                let joints =
                    skin.get("joints").and_then(Value::as_array).ok_or_else(|| reject("skin has no `joints`"))?;
                if joints.is_empty() || joints.len() > MAX_JOINTS {
                    return Err(reject(format!("skin has {} joints; expected 1 to {MAX_JOINTS}", joints.len())));
                }
                joints
                    .iter()
                    .map(|j| {
                        index(Some(j))
                            .filter(|&j| j < n)
                            .ok_or_else(|| reject(format!("skin references missing node {j}")))
                    })
                    .collect::<Result<_>>()?
            }
            _ => Vec::new(),
        };
        let joint_set: HashSet<usize> = joint_nodes.iter().copied().collect();
        // A skin whose joints all exist in OSAKA's skeleton is a garment: every joint is an external bone, flagged or
        // not. The actor itself (`OSAKA`, or its mesh patch) is never one: a replacement body has exactly those joints.
        let actor = self.name.eq_ignore_ascii_case("OSAKA") || self.name.eq_ignore_ascii_case("OSAKA.meshes");
        let garment = if joint_nodes.is_empty() || actor {
            false
        } else {
            let names: Vec<String> = joint_nodes.iter().map(|&j| name_of(j)).collect();
            (self.osaka_joints)(&names)?
        };

        let scene = doc.json.get("scene").and_then(Value::as_u64).map_or(0, |s| s as usize);
        let listed: Vec<usize> = match doc.array("scenes").get(scene) {
            Some(s) => s
                .get("nodes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|r| {
                    index(Some(r))
                        .filter(|&r| r < n)
                        .ok_or_else(|| reject(format!("scene references missing node {r}")))
                })
                .collect::<Result<_>>()?,
            None if doc.array("scenes").is_empty() => (0..n).filter(|&i| parent[i].is_none()).collect(),
            None => return Err(reject(format!("scene {scene} does not exist"))),
        };

        // Depth-first from the roots (explicit stack: a hostile chain must not overflow the call stack).
        let mut out: Vec<NodeOut> = Vec::new();
        let mut roots = Vec::new();
        let mut mapped: Vec<Option<usize>> = vec![None; n];
        let mut stack: Vec<(usize, Option<usize>, bool)> = listed.iter().rev().map(|&r| (r, None, false)).collect();
        while let Some((i, parent_out, has_transform)) = stack.pop() {
            if mapped[i].is_some() {
                return Err(reject(format!("node `{}` appears more than once in the hierarchy", name_of(i))));
            }
            let node = &input[i];
            let name = name_of(i);
            let what = format!("node `{name}`");
            let extras = osaka_extras(node.get("extras"), &what)?;
            let extras = extras.as_ref();
            let physics = match extras.and_then(|e| e.get("physics")) {
                Some(block) => {
                    NodePhysics::parse(block, &format!("{what}: physics")).map_err(|e| reject(e.to_string()))?;
                    Some(block.clone())
                }
                None => None,
            };
            let children: Vec<usize> = node
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| index(Some(c)))
                .collect();
            let attach = |out: &mut Vec<NodeOut>, roots: &mut Vec<usize>, id: usize| match parent_out {
                Some(p) => out[p].children.push(id),
                None => roots.push(id),
            };
            if extras.and_then(|e| e.get("external_bone")).is_some_and(flag) || (garment && joint_set.contains(&i)) {
                // A garment's armature may nest its bones: they all become external roots.
                if !children.is_empty() && !garment {
                    return Err(reject(format!("{what}: an external bone (`external_bone`) cannot have children")));
                }
                if physics.is_some() {
                    return Err(reject(format!("{what}: an external bone has no `physics` (it is a bone of OSAKA's)")));
                }
                out.push(NodeOut { name, kind: Kind::External, children: Vec::new(), physics: None });
                mapped[i] = Some(out.len() - 1);
                roots.push(out.len() - 1);
                stack.extend(children.iter().rev().map(|&c| (c, None, false)));
                continue;
            }
            let rest = match finite::<9>(extras.and_then(|e| e.get("rest")), &format!("{what}: extras.openosaka.rest"))?
            {
                Some(rest) => rest,
                None if node.get("skin").is_some() && node.get("mesh").is_some() => IDENTITY, // a skinned mesh ignores its node's transform
                None => rest_of(node, &what)?,
            };
            let attribute = extras.and_then(|e| e.get("attribute")).and_then(Value::as_u64).unwrap_or(1);
            let carries_mesh = node.get("mesh").is_some();
            let (inner, outer) = if carries_mesh {
                let mesh = index(node.get("mesh")).unwrap_or_default();
                let needs_transform = !is_identity(&rest) || !has_transform || joint_set.contains(&i);
                if needs_transform {
                    // The capsule belongs to the bone (the transform), the volume and the body to the mesh under it.
                    let (bone, shape) = split_physics(physics);
                    out.push(NodeOut {
                        name: name.clone(),
                        kind: Kind::Transform { rest, attribute },
                        children: Vec::new(),
                        physics: bone,
                    });
                    let transform = out.len() - 1;
                    out.push(NodeOut {
                        name: format!("{name}Shape"),
                        kind: Kind::Mesh(mesh),
                        children: Vec::new(),
                        physics: shape,
                    });
                    let shape = out.len() - 1;
                    out[transform].children.push(shape);
                    (transform, transform)
                } else {
                    out.push(NodeOut { name, kind: Kind::Mesh(mesh), children: Vec::new(), physics });
                    (out.len() - 1, out.len() - 1)
                }
            } else {
                if physics.as_ref().is_some_and(|block| block.get("volume").is_some() || block.get("body").is_some()) {
                    return Err(reject(format!("{what}: `volume` and `body` of `physics` need a node with a mesh")));
                }
                out.push(NodeOut { name, kind: Kind::Transform { rest, attribute }, children: Vec::new(), physics });
                (out.len() - 1, out.len() - 1)
            };
            attach(&mut out, &mut roots, outer);
            mapped[i] = Some(inner);
            let below = has_transform || matches!(out[inner].kind, Kind::Transform { .. });
            for &child in children.iter().rev() {
                stack.push((child, Some(inner), below));
            }
        }

        let skin = match skin_json {
            Some(skin) if skinned_mesh => {
                let mut joints = Vec::with_capacity(joint_nodes.len());
                for &j in &joint_nodes {
                    let at =
                        mapped[j].ok_or_else(|| reject(format!("skin joint `{}` is not in the scene", name_of(j))))?;
                    joints.push(at);
                }
                let inverse_binds = match index(skin.get("inverseBindMatrices")) {
                    Some(a) => {
                        let raw = doc.accessor(a, &["MAT4"], MAX_JOINTS, "skin, inverseBindMatrices")?;
                        if raw.component != COMPONENT_FLOAT || raw.count != joints.len() {
                            return Err(reject(format!(
                                "skin: inverseBindMatrices must be MAT4 FLOAT with {} matrices",
                                joints.len()
                            )));
                        }
                        doc.floats(&raw, "skin, inverseBindMatrices")?
                            .as_chunks::<16>()
                            .0
                            .iter()
                            .map(|m| std::array::from_fn(|k| m[k]))
                            .collect()
                    }
                    None => vec![
                        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
                        joints.len()
                    ],
                };
                Some(SkinOut { joints, inverse_binds })
            }
            _ => None,
        };
        Ok((out, roots, skin))
    }

    /// Weighted joints are joints of the skin, and one primitive's palette fits the shader's constant block.
    fn check_skin(&self, meshes: &[MeshOut], skin: Option<&SkinOut>) -> Result<()> {
        for mesh in meshes.iter() {
            for (p, prim) in mesh.prims.iter().enumerate() {
                let Some((joints, weights)) = &prim.skin else { continue };
                let name = prim.geometry.clone().unwrap_or_else(|| format!("{}[{p}]", mesh.name));
                let here = format!("mesh `{}` primitive {p} (`{name}`)", mesh.name);
                let Some(skin) = skin else {
                    return Err(reject(format!("{here}: uses JOINTS_0 but the model has no skin")));
                };
                let mut used: HashSet<u16> = HashSet::new();
                for (v, (lane_joints, lane_weights)) in joints.iter().zip(weights).enumerate() {
                    for (lane, (&joint, &weight)) in lane_joints.iter().zip(lane_weights).enumerate() {
                        if weight < 0.0 {
                            return Err(reject(format!("{here}: negative weight at vertex {v}, lane {lane}")));
                        }
                        if weight != 0.0 {
                            if usize::from(joint) >= skin.joints.len() {
                                return Err(reject(format!(
                                    "{here}: vertex {v}, lane {lane}: joint {joint} does not exist (skin has {})",
                                    skin.joints.len()
                                )));
                            }
                            used.insert(joint);
                        }
                    }
                }
                if used.len() > MAX_PALETTE {
                    return Err(reject(format!(
                        "{here}: primitive uses {} distinct joints, exceeding the limit of {MAX_PALETTE} per primitive (split the mesh into parts)",
                        used.len()
                    )));
                }
            }
        }
        Ok(())
    }
}

/// The `physics` of a node that becomes a transform with a mesh under it: the `capsule` stays on the transform (the bone), the
/// `volume` and `body` go to the mesh node.
fn split_physics(physics: Option<Value>) -> (Option<Value>, Option<Value>) {
    let Some(Value::Object(block)) = physics else { return (None, None) };
    if block.is_empty() {
        // The explicit empty override (`{"physics": {}}`) has to reach the decoder: it lives on the mesh node.
        return (None, Some(Value::Object(block)));
    }
    let (mut bone, mut shape) = (Map::new(), Map::new());
    for (key, value) in block {
        if key == "capsule" {
            bone.insert(key, value)
        } else {
            shape.insert(key, value)
        };
    }
    let wrap = |map: Map<String, Value>| (!map.is_empty()).then_some(Value::Object(map));
    (wrap(bone), wrap(shape))
}

/// Weight lanes the runtime reads from the vertices of a dynamic cloth material: two for a type 6 cloth, three for a type 7
/// (`source_type`, else `cloth.kind`, the same rule as the decoder). `None` for any other material.
fn cloth_lanes(osaka: &Map<String, Value>) -> Option<usize> {
    if osaka.get("shader").and_then(Value::as_str) != Some("dynamic") {
        return None;
    }
    let kind = osaka.get("source_type").and_then(Value::as_u64).or_else(|| osaka.get("cloth")?.get("kind")?.as_u64());
    match kind {
        Some(6) => Some(2),
        Some(7) => Some(3),
        _ => None,
    }
}

// ----------------------------------------------------------------------------------------------------- emit

/// The runtime's GLB for `model` (the layout `openosaka-import` writes for the base content, minus the source-only
/// facts). Nothing here is checked against the runtime; the caller decodes the result.
pub(super) fn emit(name: &str, model: &Model) -> Result<Vec<u8>> {
    let context = |what: &str| format!("{name}: {what}");
    let mut bin = Bin::default();
    let mut gl_meshes = Vec::with_capacity(model.meshes.len());
    let mut skinned_mesh = vec![false; model.meshes.len()];
    // The body skin reads 64-byte, four-lane vertices (the base body is), whatever a Blender export weighs per vertex.
    let mut body_mesh = vec![false; model.meshes.len()];
    for node in &model.nodes {
        if let (Kind::Mesh(m), Some(block)) = (&node.kind, &node.physics)
            && NodePhysics::parse(block, "").is_ok_and(|physics| physics.body)
            && let Some(slot) = body_mesh.get_mut(*m)
        {
            *slot = true;
        }
    }
    for (m, mesh) in model.meshes.iter().enumerate() {
        let mut primitives = Vec::with_capacity(mesh.prims.len());
        for (p, prim) in mesh.prims.iter().enumerate() {
            let here = context(&format!("{}[{p}]", mesh.name));
            let material = model
                .materials
                .get(prim.material)
                .ok_or_else(|| reject(format!("{here}: material is not in the list")))?;
            let room = material.osaka.get("shader").and_then(Value::as_str) == Some("room");
            let count = prim.positions.len();
            let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for position in &prim.positions {
                for k in 0..3 {
                    min[k] = min[k].min(position[k]);
                    max[k] = max[k].max(position[k]);
                }
            }
            let bytes = |data: &[f32]| -> Vec<u8> { data.iter().flat_map(|v| v.to_le_bytes()).collect() };
            let attribute = |bin: &mut Bin, data: Vec<u8>, kind: &str, extra: Option<(Value, Value)>| {
                let view = bin.view(&data, Some(ARRAY_BUFFER), None);
                let mut accessor = json!({ "bufferView": view, "componentType": FLOAT, "count": count, "type": kind });
                if let Some((min, max)) = extra {
                    accessor["min"] = min;
                    accessor["max"] = max;
                }
                bin.accessor(accessor)
            };
            let bounds = |v: [f32; 3]| -> Result<Value> {
                v.iter().map(|c| num(&here, *c)).collect::<Result<Vec<_>>>().map(Value::Array)
            };
            let mut attributes = Map::new();
            let flat3: Vec<f32> = prim.positions.iter().flatten().copied().collect();
            attributes.insert(
                "POSITION".into(),
                json!(attribute(&mut bin, bytes(&flat3), "VEC3", Some((bounds(min)?, bounds(max)?)))),
            );
            let flat3: Vec<f32> = prim.normals.iter().flatten().copied().collect();
            attributes.insert("NORMAL".into(), json!(attribute(&mut bin, bytes(&flat3), "VEC3", None)));
            let flat2: Vec<f32> = prim.uvs.iter().flatten().copied().collect();
            attributes.insert("TEXCOORD_0".into(), json!(attribute(&mut bin, bytes(&flat2), "VEC2", None)));
            if room && prim.skin.is_none() {
                let colors = prim.colors.clone().unwrap_or_else(|| vec![[1.0; 4]; count]);
                let flat4: Vec<f32> = colors.iter().flatten().copied().collect();
                attributes.insert("COLOR_0".into(), json!(attribute(&mut bin, bytes(&flat4), "VEC4", None)));
            }
            let index_bytes: Vec<u8> = prim.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let index_view = bin.view(&index_bytes, Some(ELEMENT_ARRAY_BUFFER), None);
            let indices = bin.accessor(json!({ "bufferView": index_view, "componentType": UNSIGNED_SHORT, "count": prim.indices.len(), "type": "SCALAR" }));
            let mut osaka = Map::new();
            if let Some(geometry) = &prim.geometry {
                osaka.insert("geometry".into(), json!(geometry));
            }
            if let Some((joints, weights)) = &prim.skin {
                let joint_bytes: Vec<u8> = joints.iter().flatten().flat_map(|j| j.to_le_bytes()).collect();
                let view = bin.view(&joint_bytes, Some(ARRAY_BUFFER), None);
                let joint_accessor = bin.accessor(
                    json!({ "bufferView": view, "componentType": UNSIGNED_SHORT, "count": count, "type": "VEC4" }),
                );
                let flat4: Vec<f32> = weights.iter().flatten().copied().collect();
                let weight_accessor = attribute(&mut bin, bytes(&flat4), "VEC4", None);
                attributes.insert("JOINTS_0".into(), json!(joint_accessor));
                attributes.insert("WEIGHTS_0".into(), json!(weight_accessor));
                // The lanes the runtime reads: up to the last one that carries weight, 2 at least; the body mesh has all 4.
                // A dynamic cloth reads the lanes of its type (6: two, 7: three) whatever the vertices weigh, as long as no
                // vertex weighs more of them: Blender cannot write `influences`, and a skirt whose vertices all have two
                // joints is still a type 7 cloth. More weight than the type reads keeps the count of the weights, so the
                // contract refuses the layout by name.
                let used = weights
                    .iter()
                    .map(|w| w.iter().rposition(|x| *x != 0.0).map_or(0, |last| last + 1))
                    .max()
                    .unwrap_or(0);
                let cloth_lanes = cloth_lanes(&material.osaka).filter(|lanes| used <= *lanes);
                let lanes = if body_mesh[m] {
                    4
                } else {
                    prim.influences.unwrap_or(cloth_lanes.unwrap_or(used.clamp(2, 4)) as u64)
                };
                osaka.insert("influences".into(), json!(lanes));
                if let Some(palette) = &prim.palette {
                    osaka.insert("palette".into(), palette.clone());
                }
                skinned_mesh[m] = true;
            }
            let mut primitive = json!({
                "mode": if prim.strip { TRIANGLE_STRIP } else { TRIANGLES },
                "indices": indices, "material": prim.material, "attributes": Value::Object(attributes),
            });
            if !osaka.is_empty() {
                primitive["extras"] = json!({ "openosaka": osaka });
            }
            primitives.push(primitive);
        }
        gl_meshes.push(json!({ "name": mesh.name, "primitives": primitives }));
    }
    let any_skinned = skinned_mesh.iter().any(|s| *s);
    if any_skinned && model.skin.is_none() {
        return Err(reject(context("primitives have skin but no joints")));
    }

    let mut images = Vec::new();
    let mut gl_textures = Vec::new();
    for (i, texture) in model.textures.iter().enumerate() {
        images.push(json!({ "uri": format!("../textures/{}.ktx2", texture.logical), "mimeType": "image/ktx2", "name": texture.logical }));
        gl_textures.push(
            json!({ "name": texture.logical, "source": i, "extensions": { "KHR_texture_basisu": { "source": i } } }),
        );
    }
    let mut gl_materials = Vec::with_capacity(model.materials.len());
    for material in &model.materials {
        let here = context(&format!("material {}", material.name));
        let mut pbr = json!({ "baseColorFactor": material.rgba.iter().map(|c| num(&here, *c)).collect::<Result<Vec<_>>>()?, "metallicFactor": 0.0, "roughnessFactor": 1.0 });
        if let Some(texture) = material.texture {
            pbr["baseColorTexture"] = json!({ "index": texture });
        }
        let mut osaka = material.osaka.clone();
        osaka.insert("transparency".into(), num(&here, 1.0 - material.rgba[3])?);
        gl_materials.push(json!({
            "name": material.name, "pbrMetallicRoughness": pbr, "doubleSided": true,
            "alphaMode": if material.rgba[3] != 1.0 { "BLEND" } else { "OPAQUE" },
            "extras": { "openosaka": osaka },
        }));
    }

    let mut gl_nodes = Vec::with_capacity(model.nodes.len());
    for node in &model.nodes {
        let here = context(&format!("node {}", node.name));
        let mut gl = json!({ "name": node.name });
        if !node.children.is_empty() {
            gl["children"] = json!(node.children);
        }
        match &node.kind {
            Kind::Transform { rest, attribute } => {
                let [tx, ty, tz, rx, ry, rz, sx, sy, sz] = *rest;
                let nums = |values: &[f32]| values.iter().map(|v| num(&here, *v)).collect::<Result<Vec<_>>>();
                gl["translation"] = json!(nums(&[tx, ty, tz])?);
                gl["rotation"] = json!(nums(&rotation(rx, ry, rz))?);
                gl["scale"] = json!(nums(&[sx, sy, sz])?);
                gl["extras"] = json!({ "openosaka": { "attribute": attribute, "visible": *attribute as i64 != 0, "rest": nums(rest)? } });
                if let Some(physics) = &node.physics {
                    gl["extras"]["openosaka"]["physics"] = physics.clone();
                }
            }
            Kind::Mesh(mesh) => {
                gl["mesh"] = json!(mesh);
                if skinned_mesh.get(*mesh).copied().unwrap_or(false) {
                    gl["skin"] = json!(0);
                }
                gl["extras"] = json!({ "openosaka": { "attribute": 2, "visible": true } });
                if let Some(physics) = &node.physics {
                    gl["extras"]["openosaka"]["physics"] = physics.clone();
                }
            }
            Kind::External => {
                gl["extras"] = json!({ "openosaka": { "external_bone": true, "visible": true } });
            }
        }
        gl_nodes.push(gl);
    }

    let mut root = Map::new();
    let mut asset = json!({ "version": "2.0", "generator": "openosaka-import (mod model)" });
    if let Some(records) = &model.records {
        asset["extras"] = json!({ "openosaka": { "textures": records } });
    }
    root.insert("asset".into(), asset);
    root.insert("scene".into(), json!(0));
    root.insert("scenes".into(), json!([{ "name": name, "nodes": model.roots }]));
    root.insert("nodes".into(), Value::Array(gl_nodes));
    if !gl_meshes.is_empty() {
        root.insert("meshes".into(), Value::Array(gl_meshes));
    }
    if any_skinned && let Some(skin) = &model.skin {
        let ibm: Vec<u8> = skin.inverse_binds.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let view = bin.view(&ibm, None, None);
        let accessor = bin.accessor(
            json!({ "bufferView": view, "componentType": FLOAT, "count": skin.inverse_binds.len(), "type": "MAT4" }),
        );
        root.insert("skins".into(), json!([{ "name": name, "joints": skin.joints, "inverseBindMatrices": accessor }]));
    }
    if !gl_materials.is_empty() {
        root.insert("materials".into(), Value::Array(gl_materials));
    }
    if !images.is_empty() {
        root.insert("images".into(), Value::Array(images));
        root.insert("textures".into(), Value::Array(gl_textures));
        root.insert("extensionsUsed".into(), json!(["KHR_texture_basisu"]));
    }
    if !bin.data.is_empty() {
        while !bin.data.len().is_multiple_of(4) {
            bin.data.push(0);
        }
        root.insert("buffers".into(), json!([{ "byteLength": bin.data.len() }]));
        root.insert("bufferViews".into(), Value::Array(bin.views));
        root.insert("accessors".into(), Value::Array(bin.accessors));
    }
    glb(&Value::Object(root), &bin.data)
}
