//! The materials of a GLB: shader kind, source type, colour, texture and cloth definition.
use super::asset::{ClothDef, MaterialDef, ShaderKind};
use super::glb::parse_f32_array;
use super::textures::TextureNames;
use crate::{ContentError, Result};
use serde_json::Value;

/// Reads the `materials` of the document, resolving their textures through `names`.
pub(super) fn read(label: &str, json: &Value, names: &TextureNames<'_>) -> Result<Vec<MaterialDef>> {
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
            Some(idx) => Some(names.resolve(idx as usize)?),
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
    Ok(materials)
}
