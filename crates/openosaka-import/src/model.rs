//! HGM model -> GLB: same node names/hierarchy, vertex order and strips preserved byte for byte, one
//! skin per model, explicit 4-lane skin weights, `extras.openosaka` carrying the engine-only facts.
use std::collections::{BTreeMap, btree_map::Entry};

use crate::original::hgm::{GeometryData, Hgm, Material, NodeReference};
use openosaka_content::model::NO_TEXTURE;
use openosaka_content::model::glb::{
    ARRAY_BUFFER, ELEMENT_ARRAY_BUFFER, GLB_CHUNK_HEADER_LEN, GLB_HEADER_LEN, UNSIGNED_SHORT,
};
use openosaka_content::{VertexLayout, vertex_layout};
use openosaka_core::math::bind_matrix;
use serde_json::{Map, Number, Value, json};

use crate::vertex::{SkinLanes, field, skin_lanes};
use crate::{ImportError, Result};

pub(crate) use openosaka_content::model::glb::FLOAT;
/// Buffer views start on 4-byte boundaries, so every component type this writer emits (at most 4 bytes) is aligned.
const BUFFER_VIEW_ALIGN: usize = 4;
/// GLB chunks are padded to a 4-byte multiple (BIN with zeros, JSON with spaces); GLB 2.0 requires it.
pub(crate) const GLB_CHUNK_ALIGN: usize = 4;
/// GLB container version written here (glTF 2.0).
const GLB_VERSION: u32 = 2;
/// Bytes in one `f32` component: the stride unit of the vertex layout.
pub(crate) const F32_BYTES: usize = 4;
/// Bytes in one little-endian `u32`: the words of a cloth descriptor.
pub(crate) const U32_BYTES: usize = 4;
/// glTF `TRIANGLE_STRIP`: source index streams are strips with their degenerates kept.
const TRIANGLE_STRIP: u32 = 5;
/// Source material type observed in ROOM; see the material record parser in `original::hgm`.
const ROOM_MATERIAL_TYPE: u32 = 5;
/// Source material types that carry a bone list and render skinned (`hgm.rs` reads bone names for these).
const SKINNED_MATERIAL_TYPES: std::ops::RangeInclusive<u32> = 2..=4;
/// Source material types that carry a dynamic (cloth) descriptor (`hgm.rs` reads it for these).
const DYNAMIC_MATERIAL_TYPES: [u32; 2] = [6, 7];
/// Source's fixed name of the cloth anchor bone (`secondary/cloth.rs` `DynamicCloth` in `openosaka-scene`).
const DYNAMICS_BONE: &str = "DynamicsBone";

pub(crate) fn num(context: &str, value: f32) -> Result<Value> {
    Number::from_f64(f64::from(value))
        .map(Value::Number)
        .ok_or_else(|| ImportError::Contract(format!("{context}: non-finite value")))
}

fn nums(context: &str, values: &[f32]) -> Result<Value> {
    values.iter().map(|v| num(context, *v)).collect::<Result<Vec<_>>>().map(Value::Array)
}

/// Quaternion `[x, y, z, w]` of `Rz * Ry * Rx`, the rotation `openosaka_core::math::local_matrix` builds (checked
/// against it in the tests); `w >= 0`.
pub(crate) fn rotation(rx: f32, ry: f32, rz: f32) -> [f32; 4] {
    let axis = |angle: f32, axis: usize| {
        let (sin, cos) = (f64::from(angle) / 2.0).sin_cos();
        let mut q = [0.0, 0.0, 0.0, cos];
        q[axis] = sin;
        q
    };
    let mul = |a: [f64; 4], b: [f64; 4]| {
        [
            a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
            a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
            a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
            a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
        ]
    };
    let q = mul(mul(axis(rz, 2), axis(ry, 1)), axis(rx, 0));
    let norm = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    let sign = if q[3] < 0.0 { -1.0 } else { 1.0 };
    q.map(|v| (v / norm * sign) as f32)
}

#[derive(Default)]
pub(crate) struct Bin {
    pub(crate) data: Vec<u8>,
    pub(crate) views: Vec<Value>,
    pub(crate) accessors: Vec<Value>,
}

impl Bin {
    pub(crate) fn view(&mut self, bytes: &[u8], target: Option<u32>, stride: Option<usize>) -> usize {
        while !self.data.len().is_multiple_of(BUFFER_VIEW_ALIGN) {
            self.data.push(0);
        }
        let mut view = json!({ "buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len() });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        if let Some(stride) = stride {
            view["byteStride"] = json!(stride);
        }
        self.data.extend_from_slice(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    pub(crate) fn accessor(&mut self, accessor: Value) -> usize {
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }
}

/// Accessors of one geometry. Vertex bytes are stored once, interleaved with the source stride, so every attribute is
/// a view into the source bytes (bit-exact by construction).
struct GeometryAccessors {
    position: usize,
    normal: usize,
    uv: usize,
    color: Option<usize>,
    indices: usize,
}

fn geometry_accessors(
    bin: &mut Bin,
    context: &str,
    layout: &VertexLayout,
    vertex_count: usize,
    vertex_bytes: &[u8],
    index_bytes: &[u8],
    index_count: usize,
) -> Result<GeometryAccessors> {
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for vertex in vertex_bytes.chunks_exact(layout.stride) {
        for axis in 0..3 {
            let value = field(vertex, layout.position + F32_BYTES * axis);
            if !value.is_finite() {
                return Err(ImportError::Contract(format!("{context}: non-finite position")));
            }
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    let vertex_view = bin.view(vertex_bytes, Some(ARRAY_BUFFER), Some(layout.stride));
    let attribute = |bin: &mut Bin, offset: usize, kind: &str, extra: Option<(Value, Value)>| {
        let mut accessor = json!({
            "bufferView": vertex_view, "byteOffset": offset, "componentType": FLOAT, "count": vertex_count, "type": kind,
        });
        if let Some((min, max)) = extra {
            accessor["min"] = min;
            accessor["max"] = max;
        }
        bin.accessor(accessor)
    };
    let position = attribute(bin, layout.position, "VEC3", Some((nums(context, &min)?, nums(context, &max)?)));
    let normal = attribute(bin, layout.normal, "VEC3", None);
    let color = layout.color.map(|offset| attribute(bin, offset, "VEC4", None));
    let uv = attribute(bin, layout.uv, "VEC2", None);
    let index_view = bin.view(index_bytes, Some(ELEMENT_ARRAY_BUFFER), None);
    let indices = bin.accessor(json!({
        "bufferView": index_view, "componentType": UNSIGNED_SHORT, "count": index_count, "type": "SCALAR",
    }));
    Ok(GeometryAccessors { position, normal, uv, color, indices })
}

/// `cloth` extras of a type-6/7 material: `secondary/cloth.rs` rule. Every `u32::MAX` closes a group; the other words are the
/// target vertices of the group's source vertex. `groups[g]` lists the targets of vertex `g` in descriptor order (one
/// entry per vertex, empty groups kept).
fn cloth(context: &str, material: &Material<'_>, vertex_count: Option<usize>) -> Result<Value> {
    let descriptor = material.dynamic_descriptor.ok_or_else(|| {
        ImportError::Contract(format!("{context}: type-{} material has no dynamic descriptor", material.material_type))
    })?;
    let words: Vec<u32> =
        descriptor.as_chunks::<U32_BYTES>().0.iter().map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
    if words.last() != Some(&u32::MAX) {
        return Err(ImportError::Contract(format!("{context}: cloth descriptor does not end with a group separator")));
    }
    let mut groups: Vec<Vec<u32>> = vec![Vec::new()];
    for word in &words {
        if *word == u32::MAX {
            groups.push(Vec::new());
        } else if let Some(group) = groups.last_mut() {
            group.push(*word);
        }
    }
    groups.pop();
    if let Some(count) = vertex_count
        && (groups.len() != count || words.iter().any(|w| *w != u32::MAX && *w as usize >= count))
    {
        return Err(ImportError::Contract(format!(
            "{context}: cloth descriptor has {} groups / out-of-range targets for {count} vertices",
            groups.len()
        )));
    }
    Ok(json!({ "kind": material.material_type, "groups": groups, "dynamics_bone": DYNAMICS_BONE }))
}

/// Per-material shader of the original (`room` | `static` | `skinned` | `dynamic`), from its geometry layout.
fn shader_of(material: &Material<'_>, layout: &VertexLayout) -> &'static str {
    if DYNAMIC_MATERIAL_TYPES.contains(&material.material_type) {
        "dynamic"
    } else if layout.weights.is_some() {
        "skinned"
    } else if layout.color.is_some() {
        "room"
    } else {
        "static"
    }
}

fn shader_by_type(material: &Material<'_>) -> &'static str {
    let t = material.material_type;
    if DYNAMIC_MATERIAL_TYPES.contains(&t) {
        "dynamic"
    } else if SKINNED_MATERIAL_TYPES.contains(&t) {
        "skinned"
    } else if t == ROOM_MATERIAL_TYPE {
        "room"
    } else {
        "static"
    }
}

/// Converts one HGM model into a GLB. `textures` maps a texture to its logical name (`textures/<NAME>.ktx2`): it
/// receives the HGM texture filename of the model's own textures, or the material's resource name when the material
/// imports a texture owned by OSAKA; `None` is a contract violation (`__NOTEX__` never asks).
///
/// Bones a material names that this model does not own (garments use OSAKA's skeleton) become placeholder joint
/// nodes with the bone's name, an identity inverse bind matrix and `extras.openosaka.external_bone`.
pub fn model_to_glb(name: &str, hgm: &Hgm<'_>, textures: &dyn Fn(&str) -> Option<String>) -> Result<Vec<u8>> {
    let context = |what: &str| format!("{name}: {what}");
    let mut transform_node: Vec<Option<usize>> = vec![None; hgm.transforms.len()];
    for (index, node) in hgm.nodes.iter().enumerate() {
        if let NodeReference::Transform(transform) = node.reference
            && transform_node[transform].replace(index).is_some()
        {
            return Err(ImportError::Contract(format!("{name}: transform {} is referenced by two nodes", node.name)));
        }
    }

    // Skin joints: every bound transform, in transform order, then the external bones in first-use order.
    let mut joint_nodes: Vec<usize> = Vec::new();
    let mut inverse_binds: Vec<[f32; 16]> = Vec::new();
    let mut transform_joint: Vec<Option<usize>> = vec![None; hgm.transforms.len()];
    for (index, transform) in hgm.transforms.iter().enumerate() {
        if let Some(tail) = &transform.bind_tail {
            let node = transform_node[index].ok_or_else(|| {
                ImportError::Contract(format!("{name}: bone {} is not in the scene hierarchy", transform.name))
            })?;
            transform_joint[index] = Some(joint_nodes.len());
            joint_nodes.push(node);
            // glTF skinning is `jointGlobal * inverseBind` in column-vector order; the source palette is the row-vector
            // product `B * G`, so the file's bind rows (`bind_matrix`, row-major) stored as the column-major
            // accessor are exactly `B^T`, and `G^T * B^T = (B * G)^T` equals the source palette at rest.
            inverse_binds.push(bind_matrix(tail));
        }
    }
    let local_joints = joint_nodes.len();
    let mut externals: Vec<&str> = Vec::new();

    let mut bin = Bin::default();
    let mut geometry_cache: BTreeMap<usize, GeometryAccessors> = BTreeMap::new();
    let mut skin_cache: BTreeMap<(usize, usize), (usize, usize, u8)> = BTreeMap::new();
    let mut slot_cache: BTreeMap<usize, Vec<u16>> = BTreeMap::new();
    let mut material_shader: Vec<Option<&'static str>> = vec![None; hgm.materials.len()];
    let mut material_vertices: Vec<Option<usize>> = vec![None; hgm.materials.len()];
    let mut gl_meshes: Vec<Value> = Vec::new();
    let mut mesh_slot: Vec<Option<(usize, bool)>> = vec![None; hgm.meshes.len()];

    for (mesh_index, mesh) in hgm.meshes.iter().enumerate() {
        let mut primitives = Vec::with_capacity(mesh.submeshes.len());
        let mut skinned = false;
        for submesh in &mesh.submeshes {
            let (geometry_index, material_index) = (submesh.geometry_index, submesh.material_index);
            let geometry = &hgm.geometries[geometry_index];
            let material = &hgm.materials[material_index];
            let here = format!("{name}: {}/{}", mesh.name, geometry.name);
            let GeometryData::Vertices { vertex_count, vertex_bytes, streams } = &geometry.data else {
                return Err(ImportError::Contract(format!("{here}: skipped geometry payload")));
            };
            let layout = geometry.stride.and_then(|stride| vertex_layout(geometry.mask, stride)).ok_or_else(|| {
                ImportError::Contract(format!(
                    "{here}: unqualified vertex layout mask=0x{:x} stride={:?}",
                    geometry.mask, geometry.stride
                ))
            })?;
            let [stream] = streams.as_slice() else {
                return Err(ImportError::Contract(format!(
                    "{here}: {} index streams, expected exactly one",
                    streams.len()
                )));
            };
            if *vertex_count == 0 || stream.index_count == 0 {
                return Err(ImportError::Contract(format!("{here}: empty vertex or index stream")));
            }
            if let Entry::Vacant(slot) = geometry_cache.entry(geometry_index) {
                slot.insert(geometry_accessors(
                    &mut bin,
                    &here,
                    &layout,
                    *vertex_count as usize,
                    vertex_bytes,
                    stream.index_bytes,
                    stream.index_count as usize,
                )?);
            }
            let accessors = &geometry_cache[&geometry_index];
            let mut attributes = Map::new();
            attributes.insert("POSITION".into(), json!(accessors.position));
            attributes.insert("NORMAL".into(), json!(accessors.normal));
            attributes.insert("TEXCOORD_0".into(), json!(accessors.uv));
            if let Some(color) = accessors.color {
                attributes.insert("COLOR_0".into(), json!(color));
            }
            let shader = shader_of(material, &layout);
            match material_shader[material_index].replace(shader) {
                Some(previous) if previous != shader => {
                    return Err(ImportError::Contract(format!(
                        "{here}: material {} is used with two shaders",
                        material.name
                    )));
                }
                _ => {}
            }
            material_vertices[material_index].get_or_insert(*vertex_count as usize);
            // `geometry` keeps the HGM geometry record name (several records share a numeric suffix, so it is not
            // derivable from the mesh name); scene code identifies geometries by it.
            let mut primitive = json!({
                "mode": TRIANGLE_STRIP, "indices": accessors.indices, "material": material_index,
                "extras": { "openosaka": { "geometry": geometry.name } },
            });
            if layout.weights.is_some() {
                let key = (geometry_index, material_index);
                if let Entry::Vacant(skin_slot) = skin_cache.entry(key) {
                    if let Entry::Vacant(slot) = slot_cache.entry(material_index) {
                        let slots = material
                            .bone_names
                            .iter()
                            .map(|bone| {
                                let local = hgm
                                    .transforms
                                    .iter()
                                    .position(|t| t.name == *bone && t.bind_tail.is_some())
                                    .and_then(|transform| transform_joint[transform]);
                                let joint = local.unwrap_or_else(|| {
                                    let external = externals.iter().position(|e| e == bone).unwrap_or_else(|| {
                                        externals.push(bone);
                                        externals.len() - 1
                                    });
                                    local_joints + external
                                });
                                u16::try_from(joint)
                                    .map_err(|_| ImportError::Contract(format!("{here}: more than 65535 joints")))
                            })
                            .collect::<Result<Vec<_>>>()?;
                        slot.insert(slots);
                    }
                    let SkinLanes { lanes, joints, weights } = skin_lanes(
                        &format!("{here} material {}", material.name),
                        vertex_bytes,
                        &layout,
                        &slot_cache[&material_index],
                    )?;
                    let joint_bytes: Vec<u8> = joints.iter().flatten().flat_map(|j| j.to_le_bytes()).collect();
                    let weight_bytes: Vec<u8> = weights.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
                    let joint_view = bin.view(&joint_bytes, Some(ARRAY_BUFFER), None);
                    let joints_accessor = bin.accessor(json!({
                        "bufferView": joint_view, "componentType": UNSIGNED_SHORT, "count": joints.len(), "type": "VEC4",
                    }));
                    let weight_view = bin.view(&weight_bytes, Some(ARRAY_BUFFER), None);
                    let weights_accessor = bin.accessor(json!({
                        "bufferView": weight_view, "componentType": FLOAT, "count": weights.len(), "type": "VEC4",
                    }));
                    skin_slot.insert((joints_accessor, weights_accessor, lanes));
                }
                let (joints, weights, lanes) = skin_cache[&key];
                attributes.insert("JOINTS_0".into(), json!(joints));
                attributes.insert("WEIGHTS_0".into(), json!(weights));
                primitive["extras"]["openosaka"]["influences"] = json!(lanes);
                // The material's bone palette in HGM order (joint indices): palette rows and selectors keep it.
                primitive["extras"]["openosaka"]["palette"] = json!(slot_cache[&material_index]);
                skinned = true;
            } else if DYNAMIC_MATERIAL_TYPES.contains(&material.material_type) {
                return Err(ImportError::Contract(format!(
                    "{here}: dynamic material {} on a non-skin layout",
                    material.name
                )));
            }
            primitive["attributes"] = Value::Object(attributes);
            primitives.push(primitive);
        }
        if !primitives.is_empty() {
            mesh_slot[mesh_index] = Some((gl_meshes.len(), skinned));
            gl_meshes.push(json!({ "name": mesh.name, "primitives": primitives }));
        }
    }
    let any_skinned = mesh_slot.iter().flatten().any(|(_, skinned)| *skinned);
    if any_skinned && local_joints + externals.len() == 0 {
        return Err(ImportError::Contract(context("skinned primitives but no joints")));
    }

    // Materials, textures and images.
    let mut images: Vec<Value> = Vec::new();
    let mut gl_textures: Vec<Value> = Vec::new();
    let mut texture_of: BTreeMap<String, usize> = BTreeMap::new();
    let mut gl_materials: Vec<Value> = Vec::with_capacity(hgm.materials.len());
    for (index, material) in hgm.materials.iter().enumerate() {
        let here = format!("{name}: material {}", material.name);
        let key = match (material.resource, material.texture_index) {
            (NO_TEXTURE, _) => None,
            (_, Some(texture)) => Some(hgm.textures[texture].filename),
            (resource, None) => Some(resource),
        };
        let texture = match key {
            None => None,
            Some(key) => {
                let logical = textures(key)
                    .ok_or_else(|| ImportError::Contract(format!("{here}: texture {key:?} has no logical name")))?;
                Some(match texture_of.get(&logical) {
                    Some(texture) => *texture,
                    None => {
                        images.push(json!({ "uri": format!("../textures/{logical}.ktx2"), "mimeType": "image/ktx2", "name": logical }));
                        // `source` repeats the image because the glTF schema requires it; KHR_texture_basisu names it too.
                        gl_textures.push(json!({
                            "name": logical, "source": images.len() - 1,
                            "extensions": { "KHR_texture_basisu": { "source": images.len() - 1 } },
                        }));
                        texture_of.insert(logical, gl_textures.len() - 1);
                        gl_textures.len() - 1
                    }
                })
            }
        };
        let mut pbr =
            json!({ "baseColorFactor": nums(&here, &material.rgba)?, "metallicFactor": 0.0, "roughnessFactor": 1.0 });
        if let Some(texture) = texture {
            pbr["baseColorTexture"] = json!({ "index": texture });
        }
        let mut osaka = json!({
            "shader": material_shader[index].unwrap_or_else(|| shader_by_type(material)),
            "source_type": material.material_type,
            "transparency": num(&here, 1.0 - material.rgba[3])?,
            // HGM resource name: a texture record of this model (`textures`), an OSAKA record (imported), or `__NOTEX__`.
            "resource": material.resource,
        });
        if DYNAMIC_MATERIAL_TYPES.contains(&material.material_type) {
            osaka["cloth"] = cloth(&here, material, material_vertices[index])?;
        }
        if let Some(extra) = &material.extra {
            osaka["extra"] = nums(&here, extra)?;
        }
        gl_materials.push(json!({
            "name": material.name, "pbrMetallicRoughness": pbr, "doubleSided": true,
            "alphaMode": if material.rgba[3] != 1.0 { "BLEND" } else { "OPAQUE" },
            "extras": { "openosaka": osaka },
        }));
    }

    // Nodes: scene nodes in HGM order, then the external-bone placeholders.
    let mut gl_nodes: Vec<Value> = Vec::with_capacity(hgm.nodes.len() + externals.len());
    for node in &hgm.nodes {
        let mut gl = json!({ "name": node.name });
        if !node.children.is_empty() {
            gl["children"] = json!(node.children);
        }
        match node.reference {
            NodeReference::Transform(index) => {
                let transform = &hgm.transforms[index];
                let here = format!("{name}: node {}", node.name);
                let [tx, ty, tz, rx, ry, rz, sx, sy, sz] = transform.scalars;
                gl["translation"] = nums(&here, &[tx, ty, tz])?;
                gl["rotation"] = nums(&here, &rotation(rx, ry, rz))?;
                gl["scale"] = nums(&here, &[sx, sy, sz])?;
                gl["extras"] = json!({ "openosaka": {
                    "attribute": transform.attribute,
                    "visible": transform.attribute != 0,
                    "rest": nums(&here, &transform.scalars)?,
                } });
            }
            NodeReference::Mesh(index) => {
                if let Some((mesh, skinned)) = mesh_slot[index] {
                    gl["mesh"] = json!(mesh);
                    if skinned {
                        gl["skin"] = json!(0);
                    }
                }
                gl["extras"] = json!({ "openosaka": { "attribute": node.attribute, "visible": true } });
            }
        }
        gl_nodes.push(gl);
    }
    let mut scene_nodes = Vec::with_capacity(hgm.roots.len() + externals.len());
    scene_nodes.extend_from_slice(&hgm.roots);
    for external in &externals {
        scene_nodes.push(gl_nodes.len());
        gl_nodes
            .push(json!({ "name": external, "extras": { "openosaka": { "external_bone": true, "visible": true } } }));
        joint_nodes.push(gl_nodes.len() - 1);
        inverse_binds.push(bind_matrix(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]));
    }

    let mut root = Map::new();
    // HGM texture records (name, file, the six record words) in record order, with their logical texture.
    let texture_records = hgm.textures.iter().map(|texture| json!({
        "name": texture.name, "filename": texture.filename, "logical": textures(texture.filename), "fields": texture.fields,
    })).collect::<Vec<_>>();
    root.insert(
        "asset".into(),
        json!({ "version": "2.0", "generator": "openosaka-import", "extras": { "openosaka": {
        "source_model": name, "textures": texture_records,
    } } }),
    );
    root.insert("scene".into(), json!(0));
    root.insert("scenes".into(), json!([{ "name": name, "nodes": scene_nodes }]));
    root.insert("nodes".into(), Value::Array(gl_nodes));
    if !gl_meshes.is_empty() {
        root.insert("meshes".into(), Value::Array(gl_meshes));
    }
    if any_skinned {
        let ibm_bytes: Vec<u8> = inverse_binds.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let view = bin.view(&ibm_bytes, None, None);
        let accessor = bin.accessor(
            json!({ "bufferView": view, "componentType": FLOAT, "count": inverse_binds.len(), "type": "MAT4" }),
        );
        root.insert("skins".into(), json!([{ "name": name, "joints": joint_nodes, "inverseBindMatrices": accessor }]));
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
        while !bin.data.len().is_multiple_of(GLB_CHUNK_ALIGN) {
            bin.data.push(0);
        }
        root.insert("buffers".into(), json!([{ "byteLength": bin.data.len() }]));
        root.insert("bufferViews".into(), Value::Array(bin.views));
        root.insert("accessors".into(), Value::Array(bin.accessors));
    }
    glb(&Value::Object(root), &bin.data)
}

/// Binary glTF container: 12-byte header, JSON chunk padded with spaces, BIN chunk padded with zeros (omitted if empty).
pub(crate) fn glb(root: &Value, bin: &[u8]) -> Result<Vec<u8>> {
    let mut json = serde_json::to_vec(root).map_err(|e| ImportError::Encode(format!("glTF JSON: {e}")))?;
    while !json.len().is_multiple_of(GLB_CHUNK_ALIGN) {
        json.push(b' ');
    }
    let padded_bin = bin
        .len()
        .checked_add((GLB_CHUNK_ALIGN - bin.len() % GLB_CHUNK_ALIGN) % GLB_CHUNK_ALIGN)
        .ok_or_else(|| ImportError::Encode("GLB exceeds 4 GiB".into()))?;
    let bin_chunk = if bin.is_empty() { 0 } else { GLB_CHUNK_HEADER_LEN + padded_bin };
    let total = GLB_HEADER_LEN + GLB_CHUNK_HEADER_LEN + json.len() + bin_chunk;
    let total32 = u32::try_from(total).map_err(|_| ImportError::Encode("GLB exceeds 4 GiB".into()))?;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&GLB_VERSION.to_le_bytes());
    out.extend_from_slice(&total32.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    if !bin.is_empty() {
        out.extend_from_slice(&(padded_bin as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(bin);
        out.resize(total, 0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glb_pads_unaligned_binary_chunk() {
        let glb = glb(&serde_json::json!({}), &[1, 2, 3]).unwrap();
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let bin_header = GLB_HEADER_LEN + GLB_CHUNK_HEADER_LEN + json_len;
        assert_eq!(u32::from_le_bytes(glb[bin_header..bin_header + 4].try_into().unwrap()), 4);
        assert_eq!(&glb[bin_header + 8..], &[1, 2, 3, 0]);
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
    }
}
