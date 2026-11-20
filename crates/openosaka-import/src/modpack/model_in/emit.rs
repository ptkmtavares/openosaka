//! Writing the runtime's GLB from the model the reader built.

use super::accessor::{ARRAY_BUFFER, ELEMENT_ARRAY_BUFFER, TRIANGLE_STRIP, TRIANGLES, UNSIGNED_SHORT};
use super::ir::{Kind, Model};
use crate::Result;
use crate::model::{Bin, FLOAT, glb, num, rotation};
use crate::modpack::reject;
use openosaka_content::physics::NodePhysics;
use serde_json::{Map, Value, json};

/// The runtime's GLB for `model` (the layout `openosaka-import` writes for the base content, minus the source-only
/// facts). Nothing here is checked against the runtime; the caller decodes the result.
pub(super) fn emit(name: &str, model: &Model) -> Result<Vec<u8>> {
    let context = |what: &str| format!("{name}: {what}");
    let mut bin = Bin::default();
    let (gl_meshes, skinned_mesh) = emit_meshes(name, model, &mut bin)?;

    let any_skinned = skinned_mesh.iter().any(|s| *s);
    if any_skinned && model.skin.is_none() {
        return Err(reject(context("primitives have skin but no joints")));
    }

    let (images, gl_textures, gl_materials) = emit_materials(name, model)?;
    let gl_nodes = emit_nodes(name, model, &skinned_mesh)?;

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

fn emit_meshes(name: &str, model: &Model, bin: &mut Bin) -> Result<(Vec<Value>, Vec<bool>)> {
    let context = |what: &str| format!("{name}: {what}");
    let mut gl_meshes = Vec::with_capacity(model.meshes.len());
    let mut skinned_mesh = vec![false; model.meshes.len()];
    let body_mesh = body_meshes(model);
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
                json!(attribute(bin, bytes(&flat3), "VEC3", Some((bounds(min)?, bounds(max)?)))),
            );
            let flat3: Vec<f32> = prim.normals.iter().flatten().copied().collect();
            attributes.insert("NORMAL".into(), json!(attribute(bin, bytes(&flat3), "VEC3", None)));
            let flat2: Vec<f32> = prim.uvs.iter().flatten().copied().collect();
            attributes.insert("TEXCOORD_0".into(), json!(attribute(bin, bytes(&flat2), "VEC2", None)));
            if room && prim.skin.is_none() {
                let colors = prim.colors.clone().unwrap_or_else(|| vec![[1.0; 4]; count]);
                let flat4: Vec<f32> = colors.iter().flatten().copied().collect();
                attributes.insert("COLOR_0".into(), json!(attribute(bin, bytes(&flat4), "VEC4", None)));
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
                let weight_accessor = attribute(bin, bytes(&flat4), "VEC4", None);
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
    Ok((gl_meshes, skinned_mesh))
}

fn body_meshes(model: &Model) -> Vec<bool> {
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
    body_mesh
}

fn emit_materials(name: &str, model: &Model) -> Result<(Vec<Value>, Vec<Value>, Vec<Value>)> {
    let context = |what: &str| format!("{name}: {what}");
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
    Ok((images, gl_textures, gl_materials))
}

fn emit_nodes(name: &str, model: &Model, skinned_mesh: &[bool]) -> Result<Vec<Value>> {
    let context = |what: &str| format!("{name}: {what}");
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
    Ok(gl_nodes)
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
