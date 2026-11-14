//! The textures of a GLB: the logical name of a glTF texture and the model's texture records.
use super::asset::TextureRecord;
use crate::{ContentError, Result};
use serde_json::Value;

/// The `textures` and `images` of a GLB, to name a texture by its logical resource.
pub(super) struct TextureNames<'a> {
    label: &'a str,
    textures: &'a [Value],
    images: &'a [Value],
}

impl<'a> TextureNames<'a> {
    pub(super) fn new(label: &'a str, json: &'a Value) -> Self {
        let textures = json.get("textures").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let images = json.get("images").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        Self { label, textures, images }
    }

    fn len(&self) -> usize {
        self.textures.len()
    }

    /// The logical name of texture `tex_idx`: its own name, else its image's.
    pub(super) fn resolve(&self, tex_idx: usize) -> Result<String> {
        let (label, gl_textures, gl_images) = (self.label, self.textures, self.images);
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
    }
}

/// The model's texture records: those the importer wrote in `asset.extras.openosaka.textures`, else one per glTF texture
/// named by `names`.
pub(super) fn records(label: &str, json: &Value, names: &TextureNames<'_>) -> Result<Vec<TextureRecord>> {
    Ok(match json["asset"]["extras"]["openosaka"].get("textures") {
        Some(records) => {
            let records = records.as_array().ok_or_else(|| {
                ContentError::Format(format!("{label}: asset.extras.openosaka.textures is not an array"))
            })?;
            let mut out = Vec::with_capacity(records.len());
            for (index, record) in records.iter().enumerate() {
                let text = |key: &str| {
                    record[key]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| ContentError::Format(format!("{label}: texture record {index} missing {key}")))
                };
                let words = record["fields"]
                    .as_array()
                    .filter(|words| words.len() == 6)
                    .ok_or_else(|| ContentError::Format(format!("{label}: texture record {index} needs 6 fields")))?;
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
        None => (0..names.len())
            .map(|index| {
                names.resolve(index).map(|logical| TextureRecord {
                    name: logical.clone(),
                    filename: format!("{logical}.tga"),
                    logical: Some(logical),
                    fields: [0; 6],
                })
            })
            .collect::<Result<Vec<_>>>()?,
    })
}
