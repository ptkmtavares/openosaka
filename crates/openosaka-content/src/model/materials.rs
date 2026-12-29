//! The materials of a GLB: shader kind, source type, colour, texture and cloth definition.
use super::asset::{
    ClothDef, MaterialDef, NO_TEXTURE, SOURCE_TYPE_CLOTH_THREE_LANES, SOURCE_TYPE_CLOTH_TWO_LANES, SOURCE_TYPE_ROOM,
    SOURCE_TYPE_SKINNED, SOURCE_TYPE_STATIC, ShaderKind,
};
use super::glb::{optional_index, parse_f32_array};
use super::textures::TextureNames;
use crate::shader::parse_maps;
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
        let texture_name =
            optional_index(&here, &pbr["baseColorTexture"], "index")?.map(|index| names.resolve(index)).transpose()?;
        let resource = texture_name.clone().unwrap_or_else(|| NO_TEXTURE.to_owned());

        let osaka = &gl_mat["extras"]["openosaka"];
        let shader = read_shader(&here, osaka)?;
        let cloth = osaka.get("cloth").map(|cloth| read_cloth(&here, cloth)).transpose()?;
        let source_type = read_source_type(&here, osaka, shader, cloth.as_ref())?;
        let extra = osaka.get("extra").map(|extra| parse_f32_array::<4>(&here, extra)).transpose()?;
        let effect = osaka
            .get("effect")
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| ContentError::Format(format!("{here}: effect is not a string")))
            })
            .transpose()?;
        let maps = match osaka.get("maps") {
            Some(value) => {
                let list = value.as_array().and_then(|list| list.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
                let list =
                    list.ok_or_else(|| ContentError::Format(format!("{here}: maps is not a list of strings")))?;
                parse_maps(&here, &list)?
            }
            None => Vec::new(),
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
            effect,
            maps,
        });
    }
    Ok(materials)
}

fn read_shader(here: &str, osaka: &Value) -> Result<ShaderKind> {
    match osaka.get("shader").and_then(Value::as_str) {
        Some("room") => Ok(ShaderKind::Room),
        Some("static") | None => Ok(ShaderKind::Static),
        Some("skinned") => Ok(ShaderKind::Skinned),
        Some("dynamic") => Ok(ShaderKind::Dynamic),
        Some(other) => Err(ContentError::Contract(format!("{here}: unsupported shader kind {other:?}"))),
    }
}

/// The source type of a material: `extras.openosaka.source_type`, else the type its shader implies. A cloth that does not
/// say its source type is the type of its kind; any other dynamic material is the three-lane type.
fn read_source_type(here: &str, osaka: &Value, shader: ShaderKind, cloth: Option<&ClothDef>) -> Result<u32> {
    if let Some(declared) = optional_index(here, osaka, "source_type")? {
        return u32::try_from(declared).map_err(|_| ContentError::Format(format!("{here}: invalid source_type")));
    }
    Ok(match shader {
        ShaderKind::Room => SOURCE_TYPE_ROOM,
        ShaderKind::Static => SOURCE_TYPE_STATIC,
        ShaderKind::Skinned => SOURCE_TYPE_SKINNED,
        ShaderKind::Dynamic => cloth.map_or(SOURCE_TYPE_CLOTH_THREE_LANES, |cloth| cloth.kind),
    })
}

/// The `cloth` block of a material: its kind (the two dynamic source types), the link groups and the dynamics bone.
fn read_cloth(here: &str, cloth: &Value) -> Result<ClothDef> {
    let kind = cloth["kind"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| ContentError::Format(format!("{here}: cloth missing kind")))?;
    if !matches!(kind, SOURCE_TYPE_CLOTH_TWO_LANES | SOURCE_TYPE_CLOTH_THREE_LANES) {
        return Err(ContentError::Contract(format!("{here}: cloth kind {kind} is neither 6 nor 7")));
    }
    let dynamics_bone = cloth["dynamics_bone"]
        .as_str()
        .ok_or_else(|| ContentError::Format(format!("{here}: cloth missing dynamics_bone")))?
        .to_owned();
    let raw_groups: &[Value] = match cloth.get("groups") {
        None => &[],
        Some(value) => {
            value.as_array().ok_or_else(|| ContentError::Format(format!("{here}: cloth `groups` is not an array")))?
        }
    };
    let mut groups = Vec::with_capacity(raw_groups.len());
    for group in raw_groups {
        let group =
            group.as_array().ok_or_else(|| ContentError::Format(format!("{here}: cloth group is not an array")))?;
        let targets = group
            .iter()
            .map(|target| {
                target
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(|| ContentError::Format(format!("{here}: invalid cloth target index")))
            })
            .collect::<Result<Vec<_>>>()?;
        groups.push(targets);
    }
    Ok(ClothDef { kind, groups, dynamics_bone })
}
