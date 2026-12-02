//! The meshes of a GLB: primitives, bone palettes and the repack of the vertex buffers into the runtime layouts.
use super::asset::{GeometryDef, MaterialDef, MeshDef, PrimitiveMode, ShaderKind, SubmeshDef};
use super::glb::{FLOAT, UNSIGNED_SHORT, f32_le, optional_index, read_accessor_elements, u16_le};
use crate::vertex::{ROOM, SKIN2, SKIN3, SKIN4, STATIC, vertex_layout};
use crate::{ContentError, Result};
use serde_json::Value;

const MODE_TRIANGLES: usize = 4;
const MODE_TRIANGLE_STRIP: usize = 5;
pub(crate) const MAX_PALETTE_JOINTS: usize = 28;
/// Bytes of a tightly packed `vec3<f32>` attribute (3 components x 4 bytes).
const VEC3_F32_BYTES: usize = 12;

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

            let indices_acc = prim["indices"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| ContentError::Format(format!("{here}: missing indices accessor")))?;
            let index_elems = read_accessor_elements(&here, json, bin, indices_acc, "SCALAR", UNSIGNED_SHORT, false)?;
            if index_elems.is_empty() {
                return Err(ContentError::Contract(format!("{here}: empty index stream")));
            }
            let index_count = u32::try_from(index_elems.len())
                .map_err(|_| ContentError::Format(format!("{here}: index count overflow")))?;
            let mut index_bytes = Vec::with_capacity(index_elems.len() * 2);
            for el in index_elems.iter() {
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

            let pos_elems = read_accessor_elements(&here, json, bin, pos_acc, "VEC3", FLOAT, false)?;
            let vertex_count = pos_elems.len();
            if vertex_count == 0 {
                return Err(ContentError::Contract(format!("{here}: empty vertex stream")));
            }
            let vertex_count_u32 = u32::try_from(vertex_count)
                .map_err(|_| ContentError::Format(format!("{here}: vertex count overflow")))?;

            for el in index_elems.iter() {
                let idx = u16_le(el, 0);
                if usize::from(idx) >= vertex_count {
                    return Err(ContentError::Contract(format!("{here}: index {idx} >= vertex count {vertex_count}")));
                }
            }

            let norm_elems = read_accessor_elements(&here, json, bin, norm_acc, "VEC3", FLOAT, false)?;
            let uv_elems = read_accessor_elements(&here, json, bin, uv_acc, "VEC2", FLOAT, false)?;
            if norm_elems.len() != vertex_count || uv_elems.len() != vertex_count {
                return Err(ContentError::Format(format!("{here}: attribute vertex count mismatch")));
            }

            let color_elems = match optional_index(&here, attrs, "COLOR_0")? {
                Some(acc) => {
                    let els = read_accessor_elements(&here, json, bin, acc, "VEC4", FLOAT, false)?;
                    if els.len() != vertex_count {
                        return Err(ContentError::Format(format!("{here}: COLOR_0 count mismatch")));
                    }
                    Some(els)
                }
                None => None,
            };
            for (name, elements) in [
                ("POSITION", Some(&pos_elems)),
                ("NORMAL", Some(&norm_elems)),
                ("TEXCOORD_0", Some(&uv_elems)),
                ("COLOR_0", color_elems.as_ref()),
            ] {
                if let Some(elements) = elements {
                    for (vertex, element) in elements.iter().enumerate() {
                        if element.as_chunks::<4>().0.iter().any(|word| !f32_le(word, 0).is_finite()) {
                            return Err(ContentError::Contract(format!("{here} vertex {vertex}: non-finite {name}")));
                        }
                    }
                }
            }

            let joints_acc = optional_index(&here, attrs, "JOINTS_0")?;
            let weights_acc = optional_index(&here, attrs, "WEIGHTS_0")?;

            let (mask, stride, vertex_bytes, final_mat_idx) = match (joints_acc, weights_acc) {
                (Some(j_acc), Some(w_acc)) => {
                    if skin_joint_names.is_empty() {
                        return Err(ContentError::Contract(format!("{here}: skinned primitive has no skin in model")));
                    }
                    let j_elems = read_accessor_elements(&here, json, bin, j_acc, "VEC4", UNSIGNED_SHORT, false)?;
                    let w_elems = read_accessor_elements(&here, json, bin, w_acc, "VEC4", FLOAT, false)?;
                    if j_elems.len() != vertex_count || w_elems.len() != vertex_count {
                        return Err(ContentError::Format(format!("{here}: JOINTS_0/WEIGHTS_0 count mismatch")));
                    }

                    let default_lanes = if materials[base_mat_idx].shader == ShaderKind::Dynamic {
                        if materials[base_mat_idx].source_type == 6 { 2usize } else { 3usize }
                    } else {
                        4usize
                    };
                    let lanes =
                        optional_index(&here, &prim["extras"]["openosaka"], "influences")?.unwrap_or(default_lanes);
                    let ((mask, stride), lanes_u8) = match lanes {
                        2 => (SKIN2, 2u8),
                        3 => (SKIN3, 3u8),
                        4 => (SKIN4, 4u8),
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
                            let j = usize::from(u16_le(&j_elems[v], lane * 2));
                            let w = f32_le(&w_elems[v], lane * 4);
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
                        dst[layout.position..layout.position + VEC3_F32_BYTES].copy_from_slice(&pos_elems[v]);
                        dst[layout.normal..layout.normal + VEC3_F32_BYTES].copy_from_slice(&norm_elems[v]);
                        let w_byte_len = usize::from(lanes_u8) * 4;
                        dst[weights_at..weights_at + w_byte_len].copy_from_slice(&w_elems[v][..w_byte_len]);

                        // Weighted lanes must map to a palette slot; zero-weight and unused lanes keep the slot of
                        // their joint when it has one (the importer records the source selector so), else address 0.
                        for lane in 0..4 {
                            let w = if lane < usize::from(lanes_u8) { f32_le(&w_elems[v], lane * 4) } else { 0.0 };
                            let j = usize::from(u16_le(&j_elems[v], lane * 2));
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
                        dst[layout.uv..layout.uv + 8].copy_from_slice(&uv_elems[v]);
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
                        let (mask, stride) = ROOM;
                        let Some(layout) = vertex_layout(mask, stride) else {
                            return Err(ContentError::Contract(format!("{here}: invalid room layout")));
                        };
                        let Some(color_at) = layout.color else {
                            return Err(ContentError::Contract(format!("{here}: missing room color")));
                        };
                        let mut vbytes = vec![0u8; vertex_count * stride];
                        for v in 0..vertex_count {
                            let dst = &mut vbytes[v * stride..(v + 1) * stride];
                            dst[layout.position..layout.position + VEC3_F32_BYTES].copy_from_slice(&pos_elems[v]);
                            dst[layout.normal..layout.normal + VEC3_F32_BYTES].copy_from_slice(&norm_elems[v]);
                            if let Some(colors) = &color_elems {
                                dst[color_at..color_at + 16].copy_from_slice(&colors[v]);
                            } else {
                                for c in 0..4 {
                                    dst[color_at + c * 4..color_at + (c + 1) * 4]
                                        .copy_from_slice(&1.0f32.to_le_bytes());
                                }
                            }
                            dst[layout.uv..layout.uv + 8].copy_from_slice(&uv_elems[v]);
                        }
                        (mask, stride as u32, vbytes, base_mat_idx)
                    } else {
                        let (mask, stride) = STATIC;
                        let Some(layout) = vertex_layout(mask, stride) else {
                            return Err(ContentError::Contract(format!("{here}: invalid static layout")));
                        };
                        let mut vbytes = vec![0u8; vertex_count * stride];
                        for v in 0..vertex_count {
                            let dst = &mut vbytes[v * stride..(v + 1) * stride];
                            dst[layout.position..layout.position + VEC3_F32_BYTES].copy_from_slice(&pos_elems[v]);
                            dst[layout.normal..layout.normal + VEC3_F32_BYTES].copy_from_slice(&norm_elems[v]);
                            dst[layout.uv..layout.uv + 8].copy_from_slice(&uv_elems[v]);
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
    Ok((meshes, geometries))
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
