use crate::physics::{
    CapsuleDef, ClothProfile, MAX_CAPSULES, MAX_CLOTH_PROFILES, MAX_NAME, MAX_VOLUMES, NodePhysics, PhysicsDef,
    VolumeDef,
};
use crate::{ContentError, Result};
use openosaka_core::vertex_layout;
use serde_json::Value;
use std::collections::HashSet;

pub(crate) const UNSIGNED_SHORT: u32 = 5123;
pub(crate) const FLOAT: u32 = 5126;
const MODE_TRIANGLES: u64 = 4;
const MODE_TRIANGLE_STRIP: u64 = 5;
pub(crate) const MAX_PALETTE_JOINTS: usize = 28;
/// Bytes before a GLB's first chunk payload: the 12-byte file header plus the 8-byte JSON chunk header (glTF 2.0).
const GLB_HEADER_LEN: usize = 20;
/// Bytes of a tightly packed `vec3<f32>` attribute (3 components x 4 bytes).
const VEC3_F32_BYTES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// What a scene node points at: a transform or a mesh.
pub enum NodeReference {
    /// Index into `transforms`.
    Transform(usize),
    /// Index into `meshes`.
    Mesh(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Node of the scene tree.
pub struct SceneNode {
    /// Node name.
    pub name: String,
    /// Attribute code from the source model.
    pub attribute: u32,
    /// Parent node index, if any.
    pub parent: Option<usize>,
    /// Child node indices.
    pub children: Vec<usize>,
    /// What the node places or draws.
    pub reference: NodeReference,
}

#[derive(Debug, Clone, PartialEq)]
/// A transform node: a name plus its transform scalars.
pub struct TransformNode {
    /// Transform name.
    pub name: String,
    /// Attribute code from the source model.
    pub attribute: u32,
    /// Nine transform scalars, as the source stores them.
    pub scalars: [f32; 9],
    /// Twelve extra bind-pose values, when the source has them.
    pub bind_tail: Option<[f32; 12]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Shader family a material is drawn with.
pub enum ShaderKind {
    /// Room geometry.
    Room,
    /// Static geometry.
    Static,
    /// Skinned geometry.
    Skinned,
    /// Dynamic geometry.
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Cloth simulation data for a material.
pub struct ClothDef {
    /// Cloth kind code from the source.
    pub kind: u32,
    /// Vertex groups, as lists of vertex indices: `groups[g]` lists the link targets of vertex `g`, one group per vertex.
    /// Empty when the model lists none (`extras.openosaka.cloth.groups` absent): the solver then derives the links from the
    /// triangles of the geometry and welds the vertices an exporter split (`DynamicCloth::new`).
    pub groups: Vec<Vec<u32>>,
    /// Bone that drives the cloth dynamics.
    pub dynamics_bone: String,
}

#[derive(Debug, Clone, PartialEq)]
/// A material of the model.
pub struct MaterialDef {
    /// Material name.
    pub name: String,
    /// Shader family the material is drawn with.
    pub shader: ShaderKind,
    /// Source material type code.
    pub source_type: u32,
    /// Resource name the material resolves to.
    pub resource: String,
    /// The source's resource name: a [`TextureRecord::name`] of this model, a record of OSAKA (garments import
    /// OSAKA's textures), or `__NOTEX__`. GLBs without `extras.openosaka.resource` use [`Self::resource`].
    pub source_resource: String,
    /// Base color; `rgba[3]` is the alpha.
    pub rgba: [f32; 4],
    /// Second color, when the source has one.
    pub extra: Option<[f32; 4]>,
    /// Bone names for skinned materials, in palette order.
    pub bone_names: Vec<String>,
    /// Cloth data, when the material is simulated.
    pub cloth: Option<ClothDef>,
    /// Texture record name the material samples, if any.
    pub texture_name: Option<String>,
}

/// One texture record of the source model (`asset.extras.openosaka.textures`): the resource name materials and
/// texture clip channels use, its source file, the logical texture (`textures/<logical>.ktx2`) and the record words.
/// GLBs without the list get one record per glTF texture (`name` = `logical`, file `<logical>.tga`, zero words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureRecord {
    /// Resource name materials use to refer to this texture.
    pub name: String,
    /// Source file name.
    pub filename: String,
    /// Logical texture name, if the record has one.
    pub logical: Option<String>,
    /// Record words from the source.
    pub fields: [u32; 6],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Primitive topology of a geometry.
pub enum PrimitiveMode {
    /// Triangle strip.
    TriangleStrip,
    /// Independent triangles.
    Triangles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Vertex and index data for one draw geometry.
pub struct GeometryDef {
    /// Geometry name.
    pub name: String,
    /// Number of vertices.
    pub vertex_count: u32,
    /// Packed vertex data.
    pub vertex_bytes: Vec<u8>,
    /// Packed little-endian u16 index data.
    pub index_bytes: Vec<u8>,
    /// Number of indices.
    pub index_count: u32,
    /// Primitive topology.
    pub mode: PrimitiveMode,
    /// Bytes per vertex.
    pub stride: u32,
    /// Attribute mask the vertex data follows.
    pub mask: u32,
}

impl GeometryDef {
    /// Vertex bytes of the geometry.
    pub fn selected_vertices(&self) -> &[u8] {
        &self.vertex_bytes
    }

    /// Indices decoded from the index bytes.
    pub fn indices(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.index_bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    /// The triangles of the geometry as vertex indices, strips unrolled with their winding, the degenerate ones (a repeated
    /// index, what a strip uses to bridge two rows) dropped. An index past the vertices is kept: the caller decides.
    pub fn triangles(&self) -> Vec<[u32; 3]> {
        let indices: Vec<u32> = self.indices().map(u32::from).collect();
        let mut triangles: Vec<[u32; 3]> = match self.mode {
            PrimitiveMode::Triangles => indices.as_chunks::<3>().0.iter().map(|t| [t[0], t[1], t[2]]).collect(),
            PrimitiveMode::TriangleStrip => indices
                .windows(3)
                .enumerate()
                .map(|(n, t)| if n % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] })
                .collect(),
        };
        triangles.retain(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
        triangles
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// One submesh: a material and a geometry of a mesh.
pub struct SubmeshDef {
    /// Name of the material this submesh uses.
    pub material: String,
    /// Name of the geometry this submesh draws.
    pub geometry: String,
    /// Index into `materials`.
    pub material_index: usize,
    /// Index into `geometries`.
    pub geometry_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// A named mesh made of submeshes.
pub struct MeshDef {
    /// Mesh name.
    pub name: String,
    /// Submeshes of the mesh.
    pub submeshes: Vec<SubmeshDef>,
}

#[derive(Debug, Clone, PartialEq)]
/// A decoded model: its scene graph, materials, geometry, meshes, and texture records.
pub struct ModelAsset {
    /// Model name.
    pub name: String,
    /// Scene nodes.
    pub nodes: Vec<SceneNode>,
    /// Transform nodes.
    pub transforms: Vec<TransformNode>,
    /// Materials.
    pub materials: Vec<MaterialDef>,
    /// Geometry buffers.
    pub geometries: Vec<GeometryDef>,
    /// Meshes.
    pub meshes: Vec<MeshDef>,
    /// Root node indices.
    pub roots: Vec<usize>,
    /// Texture records.
    pub textures: Vec<TextureRecord>,
    /// What the modern secondary physics reads about the model: `None` when the file carries no `extras.openosaka.physics` (the
    /// embedded base entry of its name applies, if any), `Some` when it does (even an empty one: it replaces that entry).
    pub physics: Option<crate::physics::PhysicsDef>,
}

pub(crate) fn parse_glb_chunks<'a>(label: &str, bytes: &'a [u8]) -> Result<(Value, &'a [u8])> {
    if bytes.len() < GLB_HEADER_LEN || &bytes[0..4] != b"glTF" {
        return Err(ContentError::Format(format!("{label}: invalid GLB magic")));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(ContentError::Format(format!("{label}: unsupported GLB version {version}")));
    }
    let total_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if total_len != bytes.len() {
        return Err(ContentError::Format(format!(
            "{label}: GLB header length {total_len} != byte length {}",
            bytes.len()
        )));
    }
    let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    if &bytes[16..20] != b"JSON" {
        return Err(ContentError::Format(format!("{label}: first GLB chunk is not JSON")));
    }
    let json_end = GLB_HEADER_LEN
        .checked_add(json_len)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| ContentError::Format(format!("{label}: JSON chunk exceeds GLB bounds")))?;
    let json: Value = serde_json::from_slice(&bytes[GLB_HEADER_LEN..json_end])
        .map_err(|e| ContentError::Format(format!("{label}: invalid GLB JSON: {e}")))?;

    let rest = &bytes[json_end..];
    let bin = if rest.is_empty() {
        &[][..]
    } else {
        if rest.len() < 8 || &rest[4..8] != b"BIN\0" {
            return Err(ContentError::Format(format!("{label}: invalid BIN chunk header")));
        }
        let bin_len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        if 8usize.checked_add(bin_len) != Some(rest.len()) {
            return Err(ContentError::Format(format!(
                "{label}: BIN chunk length {bin_len} does not match remaining {} bytes",
                rest.len() - 8
            )));
        }
        &rest[8..]
    };
    Ok((json, bin))
}

pub(crate) fn read_accessor_elements<'a>(
    label: &str,
    json: &Value,
    bin: &'a [u8],
    accessor_idx: usize,
    expected_type: &str,
    expected_component: u32,
) -> Result<Vec<&'a [u8]>> {
    let accessors = json["accessors"]
        .as_array()
        .ok_or_else(|| ContentError::Format(format!("{label}: missing accessors array")))?;
    let acc = accessors
        .get(accessor_idx)
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} out of bounds")))?;
    let kind = acc["type"]
        .as_str()
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing type")))?;
    if kind != expected_type {
        return Err(ContentError::Format(format!(
            "{label}: accessor {accessor_idx} has type {kind:?}, expected {expected_type:?}"
        )));
    }
    let comp_type = acc["componentType"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing componentType")))?;
    if comp_type != expected_component {
        return Err(ContentError::Format(format!(
            "{label}: accessor {accessor_idx} has componentType {comp_type}, expected {expected_component}"
        )));
    }
    let components = match kind {
        "SCALAR" => 1usize,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => {
            return Err(ContentError::Format(format!("{label}: unsupported accessor type {kind:?}")));
        }
    };
    let comp_width = match comp_type {
        UNSIGNED_SHORT => 2usize,
        FLOAT => 4,
        _ => {
            return Err(ContentError::Format(format!("{label}: unsupported componentType {comp_type}")));
        }
    };
    let elem_size = components * comp_width;
    let count = acc["count"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing count")))?;
    let view_idx = acc["bufferView"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} missing bufferView")))?;
    let views = json["bufferViews"]
        .as_array()
        .ok_or_else(|| ContentError::Format(format!("{label}: missing bufferViews array")))?;
    let view = views
        .get(view_idx)
        .ok_or_else(|| ContentError::Format(format!("{label}: bufferView {view_idx} out of bounds")))?;
    let view_offset = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let view_len = view["byteLength"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: bufferView {view_idx} missing byteLength")))?;
    let view_end = view_offset.checked_add(view_len).filter(|&end| end <= bin.len()).ok_or_else(|| {
        ContentError::Format(format!(
            "{label}: bufferView {view_idx} ({view_offset}..+{view_len}) exceeds BIN ({})",
            bin.len()
        ))
    })?;
    let stride = view.get("byteStride").and_then(Value::as_u64).map_or(elem_size, |s| s as usize);
    if stride < elem_size {
        return Err(ContentError::Format(format!(
            "{label}: bufferView {view_idx} byteStride {stride} < element size {elem_size}"
        )));
    }
    let acc_offset = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let start = view_offset
        .checked_add(acc_offset)
        .ok_or_else(|| ContentError::Format(format!("{label}: accessor {accessor_idx} offset overflow")))?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let span = (count - 1)
        .checked_mul(stride)
        .and_then(|s| s.checked_add(elem_size))
        .and_then(|s| start.checked_add(s))
        .filter(|&end| end <= view_end)
        .ok_or_else(|| {
            ContentError::Format(format!("{label}: accessor {accessor_idx} span exceeds bufferView {view_idx}"))
        })?;
    let _ = span;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = start + i * stride;
        out.push(&bin[off..off + elem_size]);
    }
    Ok(out)
}

fn parse_f32_array<const N: usize>(label: &str, val: &Value) -> Result<[f32; N]> {
    let arr = val.as_array().ok_or_else(|| ContentError::Format(format!("{label}: expected array of {N} floats")))?;
    if arr.len() != N {
        return Err(ContentError::Format(format!("{label}: expected {N} floats, found {}", arr.len())));
    }
    let mut out = [0.0f32; N];
    for (slot, item) in out.iter_mut().zip(arr) {
        let f =
            item.as_f64().ok_or_else(|| ContentError::Format(format!("{label}: non-number in float array")))? as f32;
        if !f.is_finite() {
            return Err(ContentError::Format(format!("{label}: non-finite float")));
        }
        *slot = f;
    }
    Ok(out)
}

fn f32_le(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
}

fn u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// Decodes a GLB model named `name` into a [`ModelAsset`].
pub fn decode_glb_model(name: &str, bytes: &[u8]) -> Result<ModelAsset> {
    let label = format!("model {name}");
    let (json, bin) = parse_glb_chunks(&label, bytes)?;

    // 1. Parse textures/images for texture name lookup.
    let gl_textures = json.get("textures").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let gl_images = json.get("images").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let resolve_texture_name = |tex_idx: usize| -> Result<String> {
        let tex = gl_textures
            .get(tex_idx)
            .ok_or_else(|| ContentError::Format(format!("{label}: texture index {tex_idx} out of bounds")))?;
        if let Some(n) = tex.get("name").and_then(Value::as_str)
            && !n.is_empty()
        {
            return Ok(n.to_owned());
        }
        let img_idx = tex
            .get("source")
            .and_then(Value::as_u64)
            .or_else(|| {
                tex.get("extensions")
                    .and_then(|e| e.get("KHR_texture_basisu"))
                    .and_then(|b| b.get("source"))
                    .and_then(Value::as_u64)
            })
            .ok_or_else(|| ContentError::Format(format!("{label}: texture {tex_idx} has no source image")))?
            as usize;
        let img = gl_images
            .get(img_idx)
            .ok_or_else(|| ContentError::Format(format!("{label}: image index {img_idx} out of bounds")))?;
        if let Some(n) = img.get("name").and_then(Value::as_str)
            && !n.is_empty()
        {
            return Ok(n.to_owned());
        }
        Err(ContentError::Format(format!("{label}: texture {tex_idx} has no logical name")))
    };

    let texture_records =
        match json["asset"]["extras"]["openosaka"].get("textures") {
            Some(records) => {
                let records = records.as_array().ok_or_else(|| {
                    ContentError::Format(format!("{label}: asset.extras.openosaka.textures is not an array"))
                })?;
                let mut out = Vec::with_capacity(records.len());
                for (index, record) in records.iter().enumerate() {
                    let text = |key: &str| {
                        record[key].as_str().map(str::to_owned).ok_or_else(|| {
                            ContentError::Format(format!("{label}: texture record {index} missing {key}"))
                        })
                    };
                    let words = record["fields"].as_array().filter(|words| words.len() == 6).ok_or_else(|| {
                        ContentError::Format(format!("{label}: texture record {index} needs 6 fields"))
                    })?;
                    let mut fields = [0u32; 6];
                    for (slot, word) in fields.iter_mut().zip(words) {
                        *slot = word.as_u64().and_then(|v| u32::try_from(v).ok()).ok_or_else(|| {
                            ContentError::Format(format!("{label}: texture record {index} field is not a u32"))
                        })?;
                    }
                    out.push(TextureRecord {
                        name: text("name")?,
                        filename: text("filename")?,
                        logical: record["logical"].as_str().map(str::to_owned),
                        fields,
                    });
                }
                out
            }
            None => (0..gl_textures.len())
                .map(|index| {
                    resolve_texture_name(index).map(|logical| TextureRecord {
                        name: logical.clone(),
                        filename: format!("{logical}.tga"),
                        logical: Some(logical),
                        fields: [0; 6],
                    })
                })
                .collect::<Result<Vec<_>>>()?,
        };

    // 2. Parse materials.
    let gl_materials = json.get("materials").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let mut materials = Vec::with_capacity(gl_materials.len());
    for (mat_idx, gl_mat) in gl_materials.iter().enumerate() {
        let mat_name = gl_mat
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| ContentError::Format(format!("{label}: material {mat_idx} missing name")))?
            .to_owned();
        let here = format!("{label} material {mat_name}");
        let pbr = &gl_mat["pbrMetallicRoughness"];
        let rgba = match pbr.get("baseColorFactor") {
            Some(v) => parse_f32_array::<4>(&here, v)?,
            None => [1.0, 1.0, 1.0, 1.0],
        };
        let texture_name = match pbr.get("baseColorTexture").and_then(|t| t.get("index")).and_then(Value::as_u64) {
            Some(idx) => Some(resolve_texture_name(idx as usize)?),
            None => None,
        };
        let resource = texture_name.clone().unwrap_or_else(|| "__NOTEX__".to_owned());

        let osaka = &gl_mat["extras"]["openosaka"];
        let shader = match osaka.get("shader").and_then(Value::as_str) {
            Some("room") => ShaderKind::Room,
            Some("static") | None => ShaderKind::Static,
            Some("skinned") => ShaderKind::Skinned,
            Some("dynamic") => ShaderKind::Dynamic,
            Some(other) => {
                return Err(ContentError::Contract(format!("{here}: unsupported shader kind {other:?}")));
            }
        };
        // A cloth that does not say its source type is the type of its kind (6 or 7); any other dynamic material is type 7.
        let cloth_kind = osaka
            .pointer("/cloth/kind")
            .and_then(Value::as_u64)
            .filter(|kind| matches!(kind, 6 | 7))
            .map(|kind| kind as u32);
        let source_type =
            osaka.get("source_type").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).unwrap_or(
                match shader {
                    ShaderKind::Room => 5,
                    ShaderKind::Static => 1,
                    ShaderKind::Skinned => 4,
                    ShaderKind::Dynamic => cloth_kind.unwrap_or(7),
                },
            );
        let extra = match osaka.get("extra") {
            Some(v) => Some(parse_f32_array::<4>(&here, v)?),
            None => None,
        };
        let cloth = match osaka.get("cloth") {
            Some(c) => {
                let kind = c["kind"]
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(|| ContentError::Format(format!("{here}: cloth missing kind")))?;
                let dynamics_bone = c["dynamics_bone"]
                    .as_str()
                    .ok_or_else(|| ContentError::Format(format!("{here}: cloth missing dynamics_bone")))?
                    .to_owned();
                let raw_groups: &[Value] = match c.get("groups") {
                    None => &[],
                    Some(value) => value
                        .as_array()
                        .ok_or_else(|| ContentError::Format(format!("{here}: cloth `groups` is not an array")))?,
                };
                let mut groups = Vec::with_capacity(raw_groups.len());
                for g in raw_groups {
                    let g_arr = g
                        .as_array()
                        .ok_or_else(|| ContentError::Format(format!("{here}: cloth group is not an array")))?;
                    let mut targets = Vec::with_capacity(g_arr.len());
                    for t in g_arr {
                        let target = t
                            .as_u64()
                            .and_then(|v| u32::try_from(v).ok())
                            .ok_or_else(|| ContentError::Format(format!("{here}: invalid cloth target index")))?;
                        targets.push(target);
                    }
                    groups.push(targets);
                }
                Some(ClothDef { kind, groups, dynamics_bone })
            }
            None => None,
        };

        let source_resource = match osaka.get("resource") {
            Some(value) => value
                .as_str()
                .ok_or_else(|| ContentError::Format(format!("{here}: resource is not a string")))?
                .to_owned(),
            None => resource.clone(),
        };
        materials.push(MaterialDef {
            name: mat_name,
            shader,
            source_type,
            resource,
            source_resource,
            rgba,
            extra,
            bone_names: Vec::new(),
            cloth,
            texture_name,
        });
    }

    // 3. Parse nodes and transforms.
    let gl_nodes =
        json["nodes"].as_array().ok_or_else(|| ContentError::Format(format!("{label}: missing nodes array")))?;
    let mesh_count = json.get("meshes").and_then(Value::as_array).map_or(0, Vec::len);
    let mut is_external = vec![false; gl_nodes.len()];
    let mut gl_to_scene_node: Vec<Option<usize>> = vec![None; gl_nodes.len()];
    let mut gl_to_transform: Vec<Option<usize>> = vec![None; gl_nodes.len()];
    let mut nodes: Vec<SceneNode> = Vec::new();
    let mut transforms: Vec<TransformNode> = Vec::new();

    for (gl_idx, gl_node) in gl_nodes.iter().enumerate() {
        let osaka = &gl_node["extras"]["openosaka"];
        if osaka.get("external_bone").and_then(Value::as_bool) == Some(true) {
            is_external[gl_idx] = true;
            continue;
        }
        gl_to_scene_node[gl_idx] = Some(nodes.len());
        let node_name = gl_node["name"]
            .as_str()
            .ok_or_else(|| ContentError::Format(format!("{label}: node {gl_idx} missing name")))?
            .to_owned();
        let here = format!("{label} node {node_name}");

        let reference = if let Some(mesh_val) = gl_node.get("mesh") {
            let mesh_idx = mesh_val
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{here}: invalid mesh index")))?;
            if mesh_idx >= mesh_count {
                return Err(ContentError::Contract(format!(
                    "{here}: mesh index {mesh_idx} out of range ({mesh_count} meshes)"
                )));
            }
            NodeReference::Mesh(mesh_idx)
        } else {
            let attr = osaka.get("attribute").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).unwrap_or(1);
            let scalars = if let Some(rest) = osaka.get("rest") {
                parse_f32_array::<9>(&here, rest)?
            } else {
                let t = match gl_node.get("translation") {
                    Some(v) => parse_f32_array::<3>(&here, v)?,
                    None => [0.0, 0.0, 0.0],
                };
                let s = match gl_node.get("scale") {
                    Some(v) => parse_f32_array::<3>(&here, v)?,
                    None => [1.0, 1.0, 1.0],
                };
                [t[0], t[1], t[2], 0.0, 0.0, 0.0, s[0], s[1], s[2]]
            };
            let t_idx = transforms.len();
            gl_to_transform[gl_idx] = Some(t_idx);
            transforms.push(TransformNode { name: node_name.clone(), attribute: attr, scalars, bind_tail: None });
            NodeReference::Transform(t_idx)
        };

        let node_attr = match reference {
            NodeReference::Mesh(_) => 2,
            NodeReference::Transform(_) => 4,
        };
        nodes.push(SceneNode { name: node_name, attribute: node_attr, parent: None, children: Vec::new(), reference });
    }

    // Wire children and parents.
    for (gl_idx, gl_node) in gl_nodes.iter().enumerate() {
        let Some(scene_idx) = gl_to_scene_node[gl_idx] else {
            continue;
        };
        if let Some(children) = gl_node.get("children").and_then(Value::as_array) {
            let mut mapped_children = Vec::with_capacity(children.len());
            for child_val in children {
                let child_gl = child_val
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or_else(|| ContentError::Format(format!("{label}: invalid child node index")))?;
                let child_scene = gl_to_scene_node.get(child_gl).copied().flatten().ok_or_else(|| {
                    ContentError::Contract(format!("{label}: child node {child_gl} is not a scene node"))
                })?;
                if nodes[child_scene].parent.replace(scene_idx).is_some() {
                    return Err(ContentError::Contract(format!(
                        "{label}: node {} has multiple parents",
                        nodes[child_scene].name
                    )));
                }
                mapped_children.push(child_scene);
            }
            nodes[scene_idx].children = mapped_children;
        }
    }

    // Scene roots (excluding external bone placeholder nodes).
    let raw_roots = json["scenes"]
        .as_array()
        .and_then(|s| s.first())
        .and_then(|s| s["nodes"].as_array())
        .ok_or_else(|| ContentError::Format(format!("{label}: missing scenes[0].nodes")))?;
    let mut roots = Vec::new();
    for root_val in raw_roots {
        let gl_idx = root_val
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| ContentError::Format(format!("{label}: invalid scene root node")))?;
        if *is_external
            .get(gl_idx)
            .ok_or_else(|| ContentError::Format(format!("{label}: scene root {gl_idx} out of bounds")))?
        {
            continue;
        }
        let scene_idx = gl_to_scene_node[gl_idx]
            .ok_or_else(|| ContentError::Format(format!("{label}: scene root {gl_idx} missing scene node")))?;
        if let Some(parent) = nodes[scene_idx].parent {
            return Err(ContentError::Contract(format!(
                "{label}: scene root {} has parent {}",
                nodes[scene_idx].name, nodes[parent].name
            )));
        }
        roots.push(scene_idx);
    }
    // The scene recurses through children from the roots, so the hierarchy must be acyclic: every parent chain
    // ends within `nodes.len()` steps.
    for (start, node) in nodes.iter().enumerate() {
        let mut at = start;
        for _ in 0..=nodes.len() {
            match nodes[at].parent {
                Some(parent) => at = parent,
                None => break,
            }
        }
        if nodes[at].parent.is_some() {
            return Err(ContentError::Contract(format!("{label}: node {} is in a parent cycle", node.name)));
        }
    }

    // 4. Parse skin and populate bind_tail on local joint transforms.
    let mut skin_joint_names: Vec<String> = Vec::new();
    if let Some(skins) = json.get("skins").and_then(Value::as_array)
        && let Some(skin) = skins.first()
    {
        let joints = skin["joints"]
            .as_array()
            .ok_or_else(|| ContentError::Format(format!("{label}: skin missing joints array")))?;
        let ibm_acc = skin["inverseBindMatrices"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| ContentError::Format(format!("{label}: skin missing inverseBindMatrices")))?;
        let ibm_elems = read_accessor_elements(&label, &json, bin, ibm_acc, "MAT4", FLOAT)?;
        if ibm_elems.len() != joints.len() {
            return Err(ContentError::Format(format!(
                "{label}: inverseBindMatrices count {} != joints count {}",
                ibm_elems.len(),
                joints.len()
            )));
        }
        skin_joint_names.reserve(joints.len());
        for (joint_val, ibm_bytes) in joints.iter().zip(ibm_elems) {
            let gl_idx = joint_val
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{label}: invalid skin joint index")))?;
            let gl_node = gl_nodes
                .get(gl_idx)
                .ok_or_else(|| ContentError::Format(format!("{label}: skin joint {gl_idx} out of bounds")))?;
            let joint_name = gl_node["name"]
                .as_str()
                .ok_or_else(|| ContentError::Format(format!("{label}: joint {gl_idx} missing name")))?
                .to_owned();
            skin_joint_names.push(joint_name);

            if !is_external[gl_idx] {
                let t_idx = gl_to_transform[gl_idx].ok_or_else(|| {
                    ContentError::Contract(format!("{label}: non-external joint node {gl_idx} is not a transform"))
                })?;
                let s_idx = gl_to_scene_node[gl_idx].ok_or_else(|| {
                    ContentError::Contract(format!("{label}: non-external joint node {gl_idx} is not a scene node"))
                })?;
                let mut m = [0.0f32; 16];
                for (i, slot) in m.iter_mut().enumerate() {
                    let f = f32_le(ibm_bytes, i * 4);
                    if !f.is_finite() {
                        return Err(ContentError::Format(format!("{label}: non-finite inverseBindMatrix element")));
                    }
                    *slot = f;
                }
                transforms[t_idx].bind_tail =
                    Some([m[0], m[4], m[8], m[12], m[1], m[5], m[9], m[13], m[2], m[6], m[10], m[14]]);
                nodes[s_idx].attribute = 11;
            }
        }
    }

    // 5. Parse meshes & primitives, reconstruct bone palettes and repack vertex buffers.
    let gl_meshes = json.get("meshes").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let mut meshes = Vec::with_capacity(gl_meshes.len());
    let mut geometries = Vec::new();

    for (mesh_idx, gl_mesh) in gl_meshes.iter().enumerate() {
        let mesh_name = gl_mesh["name"]
            .as_str()
            .ok_or_else(|| ContentError::Format(format!("{label}: mesh {mesh_idx} missing name")))?
            .to_owned();
        let prims = gl_mesh["primitives"]
            .as_array()
            .ok_or_else(|| ContentError::Format(format!("{label}: mesh {mesh_name} missing primitives")))?;
        let mut submeshes = Vec::with_capacity(prims.len());

        for (prim_idx, prim) in prims.iter().enumerate() {
            let here = format!("{label} mesh {mesh_name} primitive {prim_idx}");
            let mode = match prim.get("mode").and_then(Value::as_u64).unwrap_or(MODE_TRIANGLES) {
                MODE_TRIANGLE_STRIP => PrimitiveMode::TriangleStrip,
                MODE_TRIANGLES => PrimitiveMode::Triangles,
                other => {
                    return Err(ContentError::Contract(format!("{here}: unsupported primitive mode {other}")));
                }
            };

            let indices_acc = prim["indices"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{here}: missing indices accessor")))?;
            let index_elems = read_accessor_elements(&here, &json, bin, indices_acc, "SCALAR", UNSIGNED_SHORT)?;
            if index_elems.is_empty() {
                return Err(ContentError::Contract(format!("{here}: empty index stream")));
            }
            let index_count = u32::try_from(index_elems.len())
                .map_err(|_| ContentError::Format(format!("{here}: index count overflow")))?;
            let mut index_bytes = Vec::with_capacity(index_elems.len() * 2);
            for el in &index_elems {
                index_bytes.extend_from_slice(el);
            }

            let base_mat_idx = prim["material"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{here}: missing material index")))?;
            if base_mat_idx >= materials.len() {
                return Err(ContentError::Format(format!("{here}: material index {base_mat_idx} out of bounds")));
            }

            let attrs = &prim["attributes"];
            let pos_acc = attrs["POSITION"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{here}: missing POSITION")))?;
            let norm_acc = attrs["NORMAL"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{here}: missing NORMAL")))?;
            let uv_acc = attrs["TEXCOORD_0"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{here}: missing TEXCOORD_0")))?;

            let pos_elems = read_accessor_elements(&here, &json, bin, pos_acc, "VEC3", FLOAT)?;
            let vertex_count = pos_elems.len();
            if vertex_count == 0 {
                return Err(ContentError::Contract(format!("{here}: empty vertex stream")));
            }
            let vertex_count_u32 = u32::try_from(vertex_count)
                .map_err(|_| ContentError::Format(format!("{here}: vertex count overflow")))?;

            for el in &index_elems {
                let idx = u16_le(el, 0);
                if usize::from(idx) >= vertex_count {
                    return Err(ContentError::Contract(format!("{here}: index {idx} >= vertex count {vertex_count}")));
                }
            }

            let norm_elems = read_accessor_elements(&here, &json, bin, norm_acc, "VEC3", FLOAT)?;
            let uv_elems = read_accessor_elements(&here, &json, bin, uv_acc, "VEC2", FLOAT)?;
            if norm_elems.len() != vertex_count || uv_elems.len() != vertex_count {
                return Err(ContentError::Format(format!("{here}: attribute vertex count mismatch")));
            }

            let color_elems = match attrs.get("COLOR_0").and_then(Value::as_u64) {
                Some(acc) => {
                    let els = read_accessor_elements(&here, &json, bin, acc as usize, "VEC4", FLOAT)?;
                    if els.len() != vertex_count {
                        return Err(ContentError::Format(format!("{here}: COLOR_0 count mismatch")));
                    }
                    Some(els)
                }
                None => None,
            };

            let joints_acc = attrs.get("JOINTS_0").and_then(Value::as_u64);
            let weights_acc = attrs.get("WEIGHTS_0").and_then(Value::as_u64);

            let (mask, stride, vertex_bytes, final_mat_idx) = match (joints_acc, weights_acc) {
                (Some(j_acc), Some(w_acc)) => {
                    if skin_joint_names.is_empty() {
                        return Err(ContentError::Contract(format!("{here}: skinned primitive has no skin in model")));
                    }
                    let j_elems = read_accessor_elements(&here, &json, bin, j_acc as usize, "VEC4", UNSIGNED_SHORT)?;
                    let w_elems = read_accessor_elements(&here, &json, bin, w_acc as usize, "VEC4", FLOAT)?;
                    if j_elems.len() != vertex_count || w_elems.len() != vertex_count {
                        return Err(ContentError::Format(format!("{here}: JOINTS_0/WEIGHTS_0 count mismatch")));
                    }

                    let default_lanes = if materials[base_mat_idx].shader == ShaderKind::Dynamic {
                        if materials[base_mat_idx].source_type == 6 { 2u64 } else { 3u64 }
                    } else {
                        4u64
                    };
                    let lanes =
                        prim["extras"]["openosaka"].get("influences").and_then(Value::as_u64).unwrap_or(default_lanes);
                    let (mask, stride, lanes_u8) = match lanes {
                        2 => (0x0cc3u32, 56usize, 2u8),
                        3 => (0x0dc3u32, 60usize, 3u8),
                        4 => (0x0fc3u32, 64usize, 4u8),
                        other => {
                            return Err(ContentError::Contract(format!("{here}: unsupported influence count {other}")));
                        }
                    };
                    let Some(layout) = vertex_layout(mask, stride) else {
                        return Err(ContentError::Contract(format!("{here}: invalid layout")));
                    };
                    let Some((weights_at, _)) = layout.weights else {
                        return Err(ContentError::Contract(format!("{here}: missing weights layout")));
                    };
                    let Some(selectors_at) = layout.selectors else {
                        return Err(ContentError::Contract(format!("{here}: missing selectors layout")));
                    };

                    let mut used_joint = vec![false; skin_joint_names.len()];
                    if let Some(cloth) = &materials[base_mat_idx].cloth
                        && let Some(dyn_idx) = skin_joint_names.iter().position(|n| n == &cloth.dynamics_bone)
                    {
                        used_joint[dyn_idx] = true;
                    }
                    for v in 0..vertex_count {
                        for lane in 0..usize::from(lanes_u8) {
                            let j = usize::from(u16_le(j_elems[v], lane * 2));
                            let w = f32_le(w_elems[v], lane * 4);
                            if !w.is_finite() {
                                return Err(ContentError::Contract(format!(
                                    "{here} vertex {v} lane {lane}: non-finite weight"
                                )));
                            }
                            if w != 0.0 {
                                if j >= skin_joint_names.len() {
                                    return Err(ContentError::Contract(format!(
                                        "{here} vertex {v} lane {lane}: joint {j} >= skin joint count {}",
                                        skin_joint_names.len()
                                    )));
                                }
                                used_joint[j] = true;
                            }
                        }
                    }

                    let mut palette_joints = Vec::new();
                    let mut joint_to_slot = vec![None; skin_joint_names.len()];
                    if let Some(palette) = prim["extras"]["openosaka"].get("palette") {
                        // Explicit source palette order (`extras.openosaka.palette`, joint indices); every weighted
                        // joint must be in it (checked by the selector pass below).
                        let palette = palette
                            .as_array()
                            .ok_or_else(|| ContentError::Format(format!("{here}: palette is not an array")))?;
                        for joint in palette {
                            let j = joint
                                .as_u64()
                                .and_then(|v| usize::try_from(v).ok())
                                .filter(|&j| j < skin_joint_names.len())
                                .ok_or_else(|| {
                                    ContentError::Contract(format!("{here}: invalid palette joint {joint}"))
                                })?;
                            if joint_to_slot[j].is_none() {
                                joint_to_slot[j] = Some(palette_joints.len());
                            }
                            palette_joints.push(j);
                        }
                    } else {
                        for (j, &used) in used_joint.iter().enumerate() {
                            if used {
                                joint_to_slot[j] = Some(palette_joints.len());
                                palette_joints.push(j);
                            }
                        }
                    }
                    if palette_joints.len() > MAX_PALETTE_JOINTS {
                        return Err(ContentError::Contract(format!(
                            "{here}: primitive uses {} joints, exceeding the {MAX_PALETTE_JOINTS}-joint palette limit",
                            palette_joints.len()
                        )));
                    }
                    let bone_names: Vec<String> = palette_joints.iter().map(|&j| skin_joint_names[j].clone()).collect();

                    let mut vbytes = vec![0u8; vertex_count * stride];
                    for v in 0..vertex_count {
                        let dst = &mut vbytes[v * stride..(v + 1) * stride];
                        for k in 0..3 {
                            if !f32_le(pos_elems[v], k * 4).is_finite() || !f32_le(norm_elems[v], k * 4).is_finite() {
                                return Err(ContentError::Contract(format!(
                                    "{here} vertex {v}: non-finite position or normal"
                                )));
                            }
                        }
                        dst[layout.position..layout.position + VEC3_F32_BYTES].copy_from_slice(pos_elems[v]);
                        dst[layout.normal..layout.normal + VEC3_F32_BYTES].copy_from_slice(norm_elems[v]);
                        let w_byte_len = usize::from(lanes_u8) * 4;
                        dst[weights_at..weights_at + w_byte_len].copy_from_slice(&w_elems[v][..w_byte_len]);

                        // Weighted lanes must map to a palette slot; zero-weight and unused lanes keep the slot of
                        // their joint when it has one (the importer records the source selector so), else address 0.
                        for lane in 0..4 {
                            let w = if lane < usize::from(lanes_u8) { f32_le(w_elems[v], lane * 4) } else { 0.0 };
                            let j = usize::from(u16_le(j_elems[v], lane * 2));
                            let slot = joint_to_slot.get(j).copied().flatten();
                            let address = match slot {
                                Some(slot) => (slot * 3) as f32,
                                None if w == 0.0 => 0.0,
                                None => {
                                    return Err(ContentError::Contract(format!(
                                        "{here} vertex {v} lane {lane}: unmapped joint {j}"
                                    )));
                                }
                            };
                            let sel_off = selectors_at + lane * 4;
                            dst[sel_off..sel_off + 4].copy_from_slice(&address.to_le_bytes());
                        }
                        dst[layout.uv..layout.uv + 8].copy_from_slice(uv_elems[v]);
                    }

                    let mat_idx = if materials[base_mat_idx].bone_names.is_empty()
                        || materials[base_mat_idx].bone_names == bone_names
                    {
                        materials[base_mat_idx].bone_names = bone_names;
                        if materials[base_mat_idx].shader == ShaderKind::Static {
                            materials[base_mat_idx].shader = ShaderKind::Skinned;
                        }
                        base_mat_idx
                    } else {
                        let mut cloned = materials[base_mat_idx].clone();
                        cloned.bone_names = bone_names;
                        materials.push(cloned);
                        materials.len() - 1
                    };

                    (mask, stride as u32, vbytes, mat_idx)
                }
                (None, None) => {
                    if matches!(materials[base_mat_idx].shader, ShaderKind::Skinned | ShaderKind::Dynamic) {
                        return Err(ContentError::Contract(format!(
                            "{here}: skinned/dynamic material {} used without JOINTS_0/WEIGHTS_0",
                            materials[base_mat_idx].name
                        )));
                    }
                    if color_elems.is_some() || materials[base_mat_idx].shader == ShaderKind::Room {
                        let (mask, stride) = (0x0813u32, 48usize);
                        let Some(layout) = vertex_layout(mask, stride) else {
                            return Err(ContentError::Contract(format!("{here}: invalid room layout")));
                        };
                        let Some(color_at) = layout.color else {
                            return Err(ContentError::Contract(format!("{here}: missing room color")));
                        };
                        let mut vbytes = vec![0u8; vertex_count * stride];
                        for v in 0..vertex_count {
                            let dst = &mut vbytes[v * stride..(v + 1) * stride];
                            dst[layout.position..layout.position + VEC3_F32_BYTES].copy_from_slice(pos_elems[v]);
                            dst[layout.normal..layout.normal + VEC3_F32_BYTES].copy_from_slice(norm_elems[v]);
                            if let Some(colors) = &color_elems {
                                dst[color_at..color_at + 16].copy_from_slice(colors[v]);
                            } else {
                                for c in 0..4 {
                                    dst[color_at + c * 4..color_at + (c + 1) * 4]
                                        .copy_from_slice(&1.0f32.to_le_bytes());
                                }
                            }
                            dst[layout.uv..layout.uv + 8].copy_from_slice(uv_elems[v]);
                        }
                        (mask, stride as u32, vbytes, base_mat_idx)
                    } else {
                        let (mask, stride) = (0x0803u32, 32usize);
                        let Some(layout) = vertex_layout(mask, stride) else {
                            return Err(ContentError::Contract(format!("{here}: invalid static layout")));
                        };
                        let mut vbytes = vec![0u8; vertex_count * stride];
                        for v in 0..vertex_count {
                            let dst = &mut vbytes[v * stride..(v + 1) * stride];
                            dst[layout.position..layout.position + VEC3_F32_BYTES].copy_from_slice(pos_elems[v]);
                            dst[layout.normal..layout.normal + VEC3_F32_BYTES].copy_from_slice(norm_elems[v]);
                            dst[layout.uv..layout.uv + 8].copy_from_slice(uv_elems[v]);
                        }
                        (mask, stride as u32, vbytes, base_mat_idx)
                    }
                }
                _ => {
                    return Err(ContentError::Contract(format!(
                        "{here}: JOINTS_0 and WEIGHTS_0 must both be present or both absent"
                    )));
                }
            };

            // Groups that are listed cover every vertex; no groups at all means the solver derives the links.
            if let Some(cloth) = materials[final_mat_idx].cloth.as_ref().filter(|cloth| !cloth.groups.is_empty())
                && (cloth.groups.len() != vertex_count || cloth.groups.iter().flatten().any(|&t| t >= vertex_count_u32))
            {
                return Err(ContentError::Contract(format!(
                    "{here}: cloth groups of {} do not match vertex count {vertex_count}",
                    materials[final_mat_idx].name
                )));
            }

            let geom_idx = geometries.len();
            let geom_name = match prim["extras"]["openosaka"].get("geometry") {
                Some(value) => value
                    .as_str()
                    .ok_or_else(|| ContentError::Format(format!("{here}: geometry name is not a string")))?
                    .to_owned(),
                None => format!("{mesh_name}_{geom_idx:03}"),
            };
            let mat_name = materials[final_mat_idx].name.clone();
            geometries.push(GeometryDef {
                name: geom_name.clone(),
                vertex_count: vertex_count_u32,
                vertex_bytes,
                index_bytes,
                index_count,
                mode,
                stride,
                mask,
            });
            submeshes.push(SubmeshDef {
                material: mat_name,
                geometry: geom_name,
                material_index: final_mat_idx,
                geometry_index: geom_idx,
            });
        }

        meshes.push(MeshDef { name: mesh_name, submeshes });
    }

    let physics = physics_of(&label, &json, &materials, &meshes)?;
    Ok(ModelAsset {
        name: name.to_owned(),
        nodes,
        transforms,
        materials,
        geometries,
        meshes,
        roots,
        textures: texture_records,
        physics,
    })
}

/// The model's physics descriptor assembled from the `extras.openosaka.physics` of its materials (a cloth profile for that
/// material) and nodes (a capsule from the node, a volume of the geometries of its mesh, the body skin = its mesh); `None`
/// when no material or node carries one. The blocks are checked here (ranges, unknown keys) and the result by
/// [`PhysicsDef::validate`](crate::physics::PhysicsDef::validate).
fn physics_of(label: &str, json: &Value, materials: &[MaterialDef], meshes: &[MeshDef]) -> Result<Option<PhysicsDef>> {
    // Every count and name is bounded before it is collected: the model is hostile until `validate`, and a model can have
    // 100 000 nodes and primitives.
    let too_many = |here: &str, what: &str, max: usize| {
        ContentError::Contract(format!("{here}: more than {max} {what} in one model (at most {max})"))
    };
    let named = |here: &str, name: &str| {
        if name.len() > MAX_NAME {
            return Err(ContentError::Contract(format!(
                "{here}: the name is {} bytes long, at most {MAX_NAME}",
                name.len()
            )));
        }
        Ok(())
    };
    let mut def = PhysicsDef::default();
    let mut volume_geometries: HashSet<&str> = HashSet::new();
    let mut found = false;
    for gl_mat in json.get("materials").and_then(Value::as_array).into_iter().flatten() {
        let Some(block) = gl_mat.pointer("/extras/openosaka/physics") else { continue };
        found = true;
        let name = gl_mat.get("name").and_then(Value::as_str).unwrap_or_default();
        let here = format!("{label} material {name}: physics");
        named(&here, name)?;
        if def.cloth.len() == MAX_CLOTH_PROFILES {
            return Err(too_many(&here, "cloth profiles", MAX_CLOTH_PROFILES));
        }
        if !materials.iter().any(|material| material.name == name && material.cloth.is_some()) {
            return Err(ContentError::Contract(format!("{here}: only a material with `cloth` has a garment profile")));
        }
        def.cloth.push((name.to_owned(), ClothProfile::parse(block, &here)?));
    }
    for gl_node in json.get("nodes").and_then(Value::as_array).into_iter().flatten() {
        let Some(block) = gl_node.pointer("/extras/openosaka/physics") else { continue };
        found = true;
        let name = gl_node.get("name").and_then(Value::as_str).unwrap_or_default();
        let here = format!("{label} node {name}: physics");
        named(&here, name)?;
        let node = NodePhysics::parse(block, &here)?;
        if let Some(capsule) = node.capsule {
            if def.capsules.len() == MAX_CAPSULES {
                return Err(too_many(&here, "capsules", MAX_CAPSULES));
            }
            def.capsules.push(CapsuleDef {
                from: name.to_owned(),
                to: capsule.to,
                radius: capsule.radius,
                meets: capsule.meets,
                ignore_skin: capsule.ignore_skin,
            });
        }
        if node.volume.is_some() || node.body {
            let mesh = gl_node
                .get("mesh")
                .and_then(Value::as_u64)
                .and_then(|index| usize::try_from(index).ok())
                .and_then(|index| meshes.get(index))
                .ok_or_else(|| {
                    ContentError::Contract(format!("{here}: `volume` and `body` need a node with a mesh"))
                })?;
            if let Some(cut) = node.volume {
                for submesh in &mesh.submeshes {
                    if volume_geometries.insert(submesh.geometry.as_str()) {
                        if def.volumes.len() == MAX_VOLUMES {
                            return Err(too_many(&here, "volumes", MAX_VOLUMES));
                        }
                        named(&here, &submesh.geometry)?;
                        def.volumes.push(VolumeDef { geometry: submesh.geometry.clone(), cut });
                    }
                }
            }
            named(&here, &mesh.name)?;
            if node.body && def.body_mesh.replace(mesh.name.clone()).is_some() {
                return Err(ContentError::Contract(format!(
                    "{here}: a second `body` mesh (a model has one body skin)"
                )));
            }
        }
    }
    Ok(found.then_some(def))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JSON-only GLB (no BIN chunk) around `json`.
    fn glb(json: &str) -> Vec<u8> {
        let mut chunk = json.as_bytes().to_vec();
        while !chunk.len().is_multiple_of(4) {
            chunk.push(b' ');
        }
        let mut out = b"glTF".to_vec();
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(20 + chunk.len() as u32).to_le_bytes());
        out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&chunk);
        out
    }

    fn contract(json: &str) -> String {
        match decode_glb_model("hostile", &glb(json)) {
            Err(ContentError::Contract(message)) => message,
            other => panic!("expected a contract error, got {other:?}"),
        }
    }

    #[test]
    fn a_valid_two_node_hierarchy_decodes() {
        let model = decode_glb_model(
            "ok",
            &glb(r#"{"nodes":[{"name":"A","children":[1]},{"name":"B"}],"scenes":[{"nodes":[0]}]}"#),
        )
        .unwrap();
        assert_eq!((model.roots.as_slice(), model.nodes[1].parent), (&[0][..], Some(0)));
    }

    #[test]
    fn an_out_of_range_mesh_index_is_refused() {
        let message = contract(r#"{"nodes":[{"name":"A","mesh":0}],"scenes":[{"nodes":[0]}]}"#);
        assert!(message.contains("node A: mesh index 0 out of range"), "{message}");
    }

    #[test]
    fn a_root_with_a_parent_is_refused() {
        let message = contract(r#"{"nodes":[{"name":"A","children":[1]},{"name":"B"}],"scenes":[{"nodes":[0,1]}]}"#);
        assert!(message.contains("scene root B has parent A"), "{message}");
    }

    #[test]
    fn a_parent_cycle_is_refused() {
        let message =
            contract(r#"{"nodes":[{"name":"A","children":[1]},{"name":"B","children":[0]}],"scenes":[{"nodes":[0]}]}"#);
        assert!(message.contains("has parent"), "{message}");
        // A cycle not reachable from the roots.
        let message = contract(
            r#"{"nodes":[{"name":"R"},{"name":"C","children":[2]},{"name":"D","children":[1]}],"scenes":[{"nodes":[0]}]}"#,
        );
        assert!(message.contains("node C is in a parent cycle"), "{message}");
    }
}
