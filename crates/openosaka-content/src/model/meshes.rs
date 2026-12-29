//! The meshes of a GLB: primitives, bone palettes and the repack of the vertex buffers into the runtime layouts.
use super::asset::{GeometryDef, MaterialDef, MeshDef, PrimitiveMode, ShaderKind, SubmeshDef, cloth_layout};
use super::glb::{
    AccessorElements, AccessorRequest, AccessorType, ComponentType, optional_index, read_accessor_elements,
};
use crate::vertex::{ROOM, ROOM_LAYOUT, STATIC, STATIC_LAYOUT, SkinLayout, VertexLayout, skin_layout};
use crate::{ContentError, Result};
use serde_json::Value;

/// glTF primitive mode `TRIANGLES`.
const MODE_TRIANGLES: usize = 4;
/// glTF primitive mode `TRIANGLE_STRIP`.
const MODE_TRIANGLE_STRIP: usize = 5;
/// Bone slots of a primitive's palette: the shader constant block holds 28 joints.
pub(crate) const MAX_PALETTE_JOINTS: usize = 28;
/// Bytes of a `vec4<f32>` colour.
const VEC4_F32_BYTES: usize = 16;
/// Bytes of one `f32`.
const F32_BYTES: usize = 4;
/// Bone-register address of palette slot `n` is `3 * n`: each joint takes three vector registers.
const REGISTERS_PER_JOINT: usize = 3;

/// The accessors of one primitive, validated against each other.
struct PrimitiveSource<'a> {
    index_bytes: Vec<u8>,
    index_count: u32,
    vertex_count: usize,
    positions: AccessorElements<'a>,
    normals: AccessorElements<'a>,
    uvs: AccessorElements<'a>,
    colors: Option<AccessorElements<'a>>,
}

/// Reads the `meshes` of the document into meshes and geometries. A skinned primitive fixes the bone names of its
/// material (cloning the material when two primitives disagree), so `materials` may grow.
pub(super) fn read(
    label: &str,
    json: &Value,
    bin: &[u8],
    materials: &mut Vec<MaterialDef>,
    skin_joint_names: &[String],
) -> Result<(Vec<MeshDef>, Vec<GeometryDef>)> {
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
            let mode = match optional_index(&here, prim, "mode")?.unwrap_or(MODE_TRIANGLES) {
                MODE_TRIANGLE_STRIP => PrimitiveMode::TriangleStrip,
                MODE_TRIANGLES => PrimitiveMode::Triangles,
                other => {
                    return Err(ContentError::Contract(format!("{here}: unsupported primitive mode {other}")));
                }
            };
            let source = read_primitive_source(&here, json, bin, prim)?;
            let base_mat_idx = required_index(&here, prim, "material")?;
            if base_mat_idx >= materials.len() {
                return Err(ContentError::Format(format!("{here}: material index {base_mat_idx} out of bounds")));
            }
            let attrs = &prim["attributes"];
            let joints = optional_index(&here, attrs, "JOINTS_0")?;
            let weights = optional_index(&here, attrs, "WEIGHTS_0")?;

            let ((mask, stride), vertex_bytes, final_mat_idx) = match (joints, weights) {
                (Some(joints), Some(weights)) => {
                    let skinned = SkinnedPrimitive { here: &here, json, bin, prim, joints, weights };
                    repack_skinned(&skinned, &source, materials, base_mat_idx, skin_joint_names)?
                }
                (None, None) => {
                    if matches!(materials[base_mat_idx].shader, ShaderKind::Skinned | ShaderKind::Dynamic) {
                        return Err(ContentError::Contract(format!(
                            "{here}: skinned/dynamic material {} used without JOINTS_0/WEIGHTS_0",
                            materials[base_mat_idx].name
                        )));
                    }
                    let (key, layout) = if source.colors.is_some() || materials[base_mat_idx].shader == ShaderKind::Room
                    {
                        (ROOM, &ROOM_LAYOUT)
                    } else {
                        (STATIC, &STATIC_LAYOUT)
                    };
                    (key, repack_flat(&source, layout), base_mat_idx)
                }
                _ => {
                    return Err(ContentError::Contract(format!(
                        "{here}: JOINTS_0 and WEIGHTS_0 must both be present or both absent"
                    )));
                }
            };

            // Groups that are listed cover every vertex; no groups at all means the solver derives the links.
            let vertex_count_u32 = u32::try_from(source.vertex_count)
                .map_err(|_| ContentError::Format(format!("{here}: vertex count overflow")))?;
            if let Some(cloth) = materials[final_mat_idx].cloth.as_ref().filter(|cloth| !cloth.groups.is_empty())
                && (cloth.groups.len() != source.vertex_count
                    || cloth.groups.iter().flatten().any(|&t| t >= vertex_count_u32))
            {
                return Err(ContentError::Contract(format!(
                    "{here}: cloth groups of {} do not match vertex count {}",
                    materials[final_mat_idx].name, source.vertex_count
                )));
            }

            let geom_idx = geometries.len();
            let geom_name = geometry_name(&here, prim, &mesh_name, geom_idx)?;
            let mat_name = materials[final_mat_idx].name.clone();
            geometries.push(GeometryDef {
                name: geom_name.clone(),
                vertex_count: vertex_count_u32,
                vertex_bytes,
                index_bytes: source.index_bytes,
                index_count: source.index_count,
                mode,
                stride: u32::try_from(stride).map_err(|_| ContentError::Format(format!("{here}: stride overflow")))?,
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
    Ok((meshes, geometries))
}

/// A required non-negative integer field.
fn required_index(here: &str, value: &Value, key: &str) -> Result<usize> {
    optional_index(here, value, key)?.ok_or_else(|| ContentError::Format(format!("{here}: missing {key}")))
}

/// Reads the index, position, normal, UV and colour accessors of a primitive and checks them against each other.
fn read_primitive_source<'a>(here: &str, json: &Value, bin: &'a [u8], prim: &Value) -> Result<PrimitiveSource<'a>> {
    let indices_accessor = required_index(here, prim, "indices")?;
    let indices = read_accessor_elements(
        here,
        json,
        bin,
        indices_accessor,
        AccessorRequest::new(AccessorType::Scalar, ComponentType::UnsignedShort),
    )?;
    if indices.is_empty() {
        return Err(ContentError::Contract(format!("{here}: empty index stream")));
    }
    let index_count =
        u32::try_from(indices.len()).map_err(|_| ContentError::Format(format!("{here}: index count overflow")))?;
    let index_bytes =
        indices.contiguous().map_or_else(|| indices.iter().flatten().copied().collect::<Vec<u8>>(), <[u8]>::to_vec);

    let attrs = &prim["attributes"];
    let position_accessor = required_index(here, attrs, "POSITION")?;
    let positions = read_accessor_elements(
        here,
        json,
        bin,
        position_accessor,
        AccessorRequest::new(AccessorType::Vec3, ComponentType::Float),
    )?;
    let vertex_count = positions.len();
    if vertex_count == 0 {
        return Err(ContentError::Contract(format!("{here}: empty vertex stream")));
    }
    for chunk in index_bytes.as_chunks::<2>().0 {
        let index = u16::from_le_bytes(*chunk);
        if usize::from(index) >= vertex_count {
            return Err(ContentError::Contract(format!("{here}: index {index} >= vertex count {vertex_count}")));
        }
    }
    let normal_accessor = required_index(here, attrs, "NORMAL")?;
    let normals = read_accessor_elements(
        here,
        json,
        bin,
        normal_accessor,
        AccessorRequest::new(AccessorType::Vec3, ComponentType::Float),
    )?;
    let uv_accessor = required_index(here, attrs, "TEXCOORD_0")?;
    let uvs = read_accessor_elements(
        here,
        json,
        bin,
        uv_accessor,
        AccessorRequest::new(AccessorType::Vec2, ComponentType::Float),
    )?;
    if normals.len() != vertex_count || uvs.len() != vertex_count {
        return Err(ContentError::Format(format!("{here}: attribute vertex count mismatch")));
    }
    let colors = optional_index(here, attrs, "COLOR_0")?
        .map(|accessor| {
            let colors = read_accessor_elements(
                here,
                json,
                bin,
                accessor,
                AccessorRequest::new(AccessorType::Vec4, ComponentType::Float),
            )?;
            if colors.len() != vertex_count {
                return Err(ContentError::Format(format!("{here}: COLOR_0 count mismatch")));
            }
            Ok(colors)
        })
        .transpose()?;
    ensure_finite(here, "POSITION", &positions)?;
    ensure_finite(here, "NORMAL", &normals)?;
    ensure_finite(here, "TEXCOORD_0", &uvs)?;
    if let Some(colors) = &colors {
        ensure_finite(here, "COLOR_0", colors)?;
    }
    Ok(PrimitiveSource { index_bytes, index_count, vertex_count, positions, normals, uvs, colors })
}

/// Refuses NaN and infinite floats in an attribute: they would reach the renderer and the collider bounds.
fn ensure_finite(here: &str, name: &str, elements: &AccessorElements<'_>) -> Result<()> {
    for (vertex, element) in elements.iter().enumerate() {
        if element.as_chunks::<F32_BYTES>().0.iter().any(|word| !f32::from_le_bytes(*word).is_finite()) {
            return Err(ContentError::Contract(format!("{here} vertex {vertex}: non-finite {name}")));
        }
    }
    Ok(())
}

fn put(dst: &mut [u8], at: usize, src: &[u8]) {
    dst[at..at + src.len()].copy_from_slice(src);
}

fn lane_u16(bytes: &[u8], lane: usize) -> u16 {
    u16::from_le_bytes([bytes[lane * 2], bytes[lane * 2 + 1]])
}

fn lane_f32(bytes: &[u8], lane: usize) -> f32 {
    let at = lane * F32_BYTES;
    f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The vertex buffer of a static or room primitive; a room vertex without a colour accessor is opaque white.
fn repack_flat(source: &PrimitiveSource<'_>, layout: &VertexLayout) -> Vec<u8> {
    let stride = layout.stride;
    let mut bytes = vec![0u8; source.vertex_count * stride];
    for (v, dst) in bytes.chunks_exact_mut(stride).enumerate() {
        put(dst, layout.position, &source.positions[v]);
        put(dst, layout.normal, &source.normals[v]);
        if let Some(color_at) = layout.color {
            match &source.colors {
                Some(colors) => put(dst, color_at, &colors[v]),
                None => {
                    for channel in 0..VEC4_F32_BYTES / F32_BYTES {
                        put(dst, color_at + channel * F32_BYTES, &1.0f32.to_le_bytes());
                    }
                }
            }
        }
        put(dst, layout.uv, &source.uvs[v]);
    }
    bytes
}

/// What a skinned primitive reads besides the source accessors.
struct SkinnedPrimitive<'a> {
    here: &'a str,
    json: &'a Value,
    bin: &'a [u8],
    prim: &'a Value,
    joints: usize,
    weights: usize,
}

/// The layout key, vertex buffer and material of a skinned primitive.
fn repack_skinned(
    skinned: &SkinnedPrimitive<'_>,
    source: &PrimitiveSource<'_>,
    materials: &mut Vec<MaterialDef>,
    base_mat_idx: usize,
    skin_joint_names: &[String],
) -> Result<((u32, usize), Vec<u8>, usize)> {
    let SkinnedPrimitive { here, json, bin, prim, joints, weights } = *skinned;
    if skin_joint_names.is_empty() {
        return Err(ContentError::Contract(format!("{here}: skinned primitive has no skin in model")));
    }
    let j_elems = read_accessor_elements(
        here,
        json,
        bin,
        joints,
        AccessorRequest::new(AccessorType::Vec4, ComponentType::UnsignedShort),
    )?;
    let w_elems = read_accessor_elements(
        here,
        json,
        bin,
        weights,
        AccessorRequest::new(AccessorType::Vec4, ComponentType::Float),
    )?;
    if j_elems.len() != source.vertex_count || w_elems.len() != source.vertex_count {
        return Err(ContentError::Format(format!("{here}: JOINTS_0/WEIGHTS_0 count mismatch")));
    }
    let material = &materials[base_mat_idx];
    let default_lanes = if material.shader == ShaderKind::Dynamic {
        cloth_layout(material.source_type).map_or(3, |layout| layout.lanes)
    } else {
        4
    };
    let lanes = optional_index(here, &prim["extras"]["openosaka"], "influences")?.unwrap_or(default_lanes);
    let skin = skin_layout(lanes)
        .ok_or_else(|| ContentError::Contract(format!("{here}: unsupported influence count {lanes}")))?;
    let (palette_joints, joint_to_slot) =
        skin_palette(here, prim, material, skin_joint_names, usize::from(skin.lanes), &j_elems, &w_elems)?;
    let bone_names: Vec<String> = palette_joints.iter().map(|&j| skin_joint_names[j].clone()).collect();
    let bytes = skinned_vertices(here, source, &skin, &j_elems, &w_elems, &joint_to_slot)?;
    Ok((skin.key, bytes, bind_palette(materials, base_mat_idx, bone_names)))
}

/// The palette of a skinned primitive: its joints in slot order and the slot of each skin joint. An explicit
/// `extras.openosaka.palette` keeps the source order; otherwise the weighted joints (and the cloth's dynamics bone) in
/// joint order.
fn skin_palette(
    here: &str,
    prim: &Value,
    material: &MaterialDef,
    joint_names: &[String],
    lanes: usize,
    j_elems: &AccessorElements<'_>,
    w_elems: &AccessorElements<'_>,
) -> Result<(Vec<usize>, Vec<Option<usize>>)> {
    let mut used_joint = vec![false; joint_names.len()];
    if let Some(cloth) = &material.cloth
        && let Some(dyn_idx) = joint_names.iter().position(|n| n == &cloth.dynamics_bone)
    {
        used_joint[dyn_idx] = true;
    }
    for (v, (j, w)) in j_elems.iter().zip(w_elems.iter()).enumerate() {
        for lane in 0..lanes {
            let joint = usize::from(lane_u16(j, lane));
            let weight = lane_f32(w, lane);
            if !weight.is_finite() {
                return Err(ContentError::Contract(format!("{here} vertex {v} lane {lane}: non-finite weight")));
            }
            if weight != 0.0 {
                if joint >= joint_names.len() {
                    return Err(ContentError::Contract(format!(
                        "{here} vertex {v} lane {lane}: joint {joint} >= skin joint count {}",
                        joint_names.len()
                    )));
                }
                used_joint[joint] = true;
            }
        }
    }

    let mut palette_joints = Vec::new();
    let mut joint_to_slot = vec![None; joint_names.len()];
    if let Some(palette) = prim["extras"]["openosaka"].get("palette") {
        // Every weighted joint must be in an explicit palette (checked by the selector pass).
        let palette =
            palette.as_array().ok_or_else(|| ContentError::Format(format!("{here}: palette is not an array")))?;
        for joint in palette {
            let j = joint
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .filter(|&j| j < joint_names.len())
                .ok_or_else(|| ContentError::Contract(format!("{here}: invalid palette joint {joint}")))?;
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
    Ok((palette_joints, joint_to_slot))
}

/// The skinned vertex buffer. Weighted lanes must map to a palette slot; zero-weight and unused lanes keep the slot of
/// their joint when it has one (the importer records the source selector so), else address 0.
fn skinned_vertices(
    here: &str,
    source: &PrimitiveSource<'_>,
    skin: &SkinLayout,
    j_elems: &AccessorElements<'_>,
    w_elems: &AccessorElements<'_>,
    joint_to_slot: &[Option<usize>],
) -> Result<Vec<u8>> {
    let layout = &skin.layout;
    let weight_bytes = usize::from(skin.lanes) * F32_BYTES;
    let mut bytes = vec![0u8; source.vertex_count * layout.stride];
    for (v, dst) in bytes.chunks_exact_mut(layout.stride).enumerate() {
        let (j, w) = (&j_elems[v], &w_elems[v]);
        put(dst, layout.position, &source.positions[v]);
        put(dst, layout.normal, &source.normals[v]);
        put(dst, skin.weights_at, &w[..weight_bytes]);
        for lane in 0..4 {
            let weight = if lane < usize::from(skin.lanes) { lane_f32(w, lane) } else { 0.0 };
            let joint = usize::from(lane_u16(j, lane));
            let address = match joint_to_slot.get(joint).copied().flatten() {
                Some(slot) => (slot * REGISTERS_PER_JOINT) as f32,
                None if weight == 0.0 => 0.0,
                None => {
                    return Err(ContentError::Contract(format!(
                        "{here} vertex {v} lane {lane}: unmapped joint {joint}"
                    )));
                }
            };
            put(dst, skin.selectors_at + lane * F32_BYTES, &address.to_le_bytes());
        }
        put(dst, layout.uv, &source.uvs[v]);
    }
    Ok(bytes)
}

/// Gives the material of `base` the primitive's bone palette, cloning it when another primitive fixed a different one.
fn bind_palette(materials: &mut Vec<MaterialDef>, base: usize, bone_names: Vec<String>) -> usize {
    let material = &mut materials[base];
    if material.bone_names.is_empty() || material.bone_names == bone_names {
        material.bone_names = bone_names;
        if material.shader == ShaderKind::Static {
            material.shader = ShaderKind::Skinned;
        }
        base
    } else {
        let mut cloned = material.clone();
        cloned.bone_names = bone_names;
        materials.push(cloned);
        materials.len() - 1
    }
}

/// The geometry's name: `extras.openosaka.geometry`, else `<mesh>_<number>`.
fn geometry_name(here: &str, prim: &Value, mesh_name: &str, geom_idx: usize) -> Result<String> {
    match prim["extras"]["openosaka"].get("geometry") {
        Some(value) => value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| ContentError::Format(format!("{here}: geometry name is not a string"))),
        None => Ok(format!("{mesh_name}_{geom_idx:03}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn material(shader: ShaderKind) -> MaterialDef {
        MaterialDef {
            name: "material".into(),
            shader,
            source_type: 1,
            resource: String::new(),
            source_resource: String::new(),
            rgba: [1.0; 4],
            extra: None,
            bone_names: Vec::new(),
            cloth: None,
            texture_name: None,
            effect: None,
            maps: Vec::new(),
        }
    }

    #[test]
    fn rejects_nonfinite_vertex_attributes() {
        let document = json!({
            "meshes": [{"name": "mesh", "primitives": [{
                "indices": 0, "material": 0,
                "attributes": {"POSITION": 1, "NORMAL": 2, "TEXCOORD_0": 3, "COLOR_0": 4}
            }]}],
            "bufferViews": [{"byteLength": 50}],
            "accessors": [
                {"bufferView": 0, "byteOffset": 0, "componentType": 5123, "count": 1, "type": "SCALAR"},
                {"bufferView": 0, "byteOffset": 2, "componentType": 5126, "count": 1, "type": "VEC3"},
                {"bufferView": 0, "byteOffset": 14, "componentType": 5126, "count": 1, "type": "VEC3"},
                {"bufferView": 0, "byteOffset": 26, "componentType": 5126, "count": 1, "type": "VEC2"},
                {"bufferView": 0, "byteOffset": 34, "componentType": 5126, "count": 1, "type": "VEC4"}
            ]
        });
        assert!(read("test", &document, &[0; 50], &mut vec![material(ShaderKind::Room)], &[]).is_ok());
        for offset in [2, 14, 26, 34] {
            let mut bytes = [0; 50];
            bytes[offset..offset + 4].copy_from_slice(&f32::NAN.to_le_bytes());
            let error = read("test", &document, &bytes, &mut vec![material(ShaderKind::Room)], &[]).unwrap_err();
            assert!(error.to_string().contains("non-finite"), "offset {offset}: {error}");
        }
    }
}
