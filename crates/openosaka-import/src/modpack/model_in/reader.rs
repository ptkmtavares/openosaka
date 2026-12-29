//! Reading a glTF into the runtime's model: the document checks, the buffers, the materials and their textures.
//! [`Reader`] holds the state of one read; its meshes and its nodes are read in [`super::primitive`] and
//! [`super::nodes`].

use super::accessor::Doc;
use super::extras::{finite, osaka_extras};
use super::ir::{MatOut, Model, TexOut};
use super::limits::{MAX_BUFFERS, MAX_IMAGES, MAX_MATERIALS, MAX_MESHES, MAX_NODES};
use super::neighbour::{percent_decode, read_uri};
use super::primitive::infer_shader;
use super::{Files, MAX_INPUT, OsakaJoints};
use crate::modpack::anim_in::{Gltf, index};
use crate::modpack::reject;
use crate::modpack::texture_in::convert_texture_bytes;
use crate::{ImportError, Result};
use openosaka_content::physics::ClothProfile;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::HashMap;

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
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(&openosaka_content::texture::KTX2_IDENTIFIER) {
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
pub(super) struct Usage {
    pub(super) uses: usize,
    pub(super) skinned: usize,
    pub(super) coloured: usize,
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
pub(super) fn read_gltf(
    name: &str,
    is_glb: bool,
    bytes: &[u8],
    files: Files,
    osaka_joints: OsakaJoints,
) -> Result<Model> {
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
    check_extensions(&gltf.json)?;
    let doc = Doc { json: &gltf.json, buffers: load_buffers(&gltf, is_glb, files)? };
    Reader::new(name, &doc, files, osaka_joints).run()
}

pub(super) fn check_extensions(json: &Value) -> Result<()> {
    let Some(required) = json.get("extensionsRequired") else { return Ok(()) };
    let required = required.as_array().ok_or_else(|| reject("extensionsRequired must be an array of strings"))?;
    for extension in required {
        let extension = extension.as_str().ok_or_else(|| reject("extensionsRequired must contain only strings"))?;
        if extension != "KHR_texture_basisu" {
            return Err(reject(format!("required extension `{extension}` is unsupported; export without it")));
        }
    }
    Ok(())
}

pub(super) struct Reader<'a, 'd> {
    pub(super) name: &'a str,
    pub(super) doc: &'a Doc<'d>,
    files: Files<'a>,
    pub(super) osaka_joints: OsakaJoints<'a>,
    /// glTF image -> output texture.
    images: HashMap<usize, usize>,
    /// glTF textures whose optional extension succeeded after the core image failed.
    fallback_textures: HashMap<usize, usize>,
    textures: Vec<TexOut>,
}

impl<'a, 'd> Reader<'a, 'd> {
    fn new(name: &'a str, doc: &'a Doc<'d>, files: Files<'a>, osaka_joints: OsakaJoints<'a>) -> Self {
        Self {
            name,
            doc,
            files,
            osaka_joints,
            images: HashMap::new(),
            fallback_textures: HashMap::new(),
            textures: Vec::new(),
        }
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
                for key in ["shader", "source_type", "extra", "cloth", "resource", "physics", "effect", "maps"] {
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
        if let Some(&texture) = self.fallback_textures.get(&tex) {
            return Ok(texture);
        }
        let texture = self
            .doc
            .array("textures")
            .get(tex)
            .ok_or_else(|| reject(format!("{here}: texture {tex} does not exist")))?;
        let basis = index(texture.pointer("/extensions/KHR_texture_basisu/source"));
        let required = self.doc.json.get("extensionsRequired").and_then(Value::as_array).is_some_and(|extensions| {
            extensions.iter().any(|extension| extension.as_str() == Some("KHR_texture_basisu"))
        });
        let core = index(texture.get("source"));
        if required && texture.pointer("/extensions/KHR_texture_basisu").is_some() {
            let source = basis.ok_or_else(|| reject(format!("{here}: texture {tex} has no Basis image")))?;
            return self.texture_source(tex, source, here);
        }
        match (core, basis) {
            (Some(first), Some(second)) if first == second => self.texture_source(tex, first, here),
            (Some(first), Some(second)) => match self.texture_source(tex, first, here) {
                Ok(texture) => Ok(texture),
                Err(first_error) => match self.texture_source(tex, second, here) {
                    Ok(texture) => {
                        self.fallback_textures.insert(tex, texture);
                        Ok(texture)
                    }
                    Err(second_error) => Err(reject(format!(
                        "{here}: texture {tex}: core image failed ({first_error}); Basis image failed ({second_error})"
                    ))),
                },
            },
            (Some(source), None) | (None, Some(source)) => self.texture_source(tex, source, here),
            (None, None) => Err(reject(format!("{here}: texture {tex} has no image"))),
        }
    }

    fn texture_source(&mut self, tex: usize, source: usize, here: &str) -> Result<usize> {
        let texture = &self.doc.array("textures")[tex];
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
        let logical =
            if self.name.starts_with("openosaka-mod/") { format!("{}/{logical}", self.name) } else { logical };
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_texture_reuses_success_but_not_failures() {
        use std::cell::Cell;

        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 4, 4);
            encoder.set_color(png::ColorType::Rgba);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[255; 64]).unwrap();
        }
        let ktx = convert_texture_bytes("textures/good", "png", &png).unwrap();
        let json = serde_json::json!({
            "textures": [
                {"source": 0, "extensions": {"KHR_texture_basisu": {"source": 1}}},
                {"source": 0, "extensions": {"KHR_texture_basisu": {"source": 2}}},
                {"source": 0, "extensions": {"KHR_texture_basisu": {"source": 0}}}
            ],
            "images": [{"uri": "bad.jpg"}, {"uri": "good.ktx2"}, {"uri": "bad.ktx2"}],
            "materials": [
                {"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
                {"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}
            ]
        });
        let doc = Doc { json: &json, buffers: Vec::new() };
        let bad_reads = Cell::new(0);
        let files = |name: &str| {
            if name == "bad.jpg" {
                bad_reads.set(bad_reads.get() + 1);
                Ok(vec![0xff, 0xd8, 0xff, 0xd9])
            } else if name == "good.ktx2" {
                Ok(ktx.clone())
            } else {
                Ok(vec![])
            }
        };
        let mut reader = Reader::new("model", &doc, &files, &|_| Ok(false));
        let materials = reader.materials().unwrap();
        assert_eq!(materials[0].texture, materials[1].texture);
        assert_eq!(bad_reads.get(), 1);
        let error = reader.texture(1, "other material").unwrap_err().to_string();
        assert!(error.contains("image 0") && error.contains("image 2"), "{error}");
        assert_eq!(bad_reads.get(), 2);
        let error = reader.texture(2, "same source").unwrap_err().to_string();
        assert!(!error.contains("Basis image failed"), "{error}");
        assert_eq!(bad_reads.get(), 3);
    }

    #[test]
    fn required_extensions_are_not_silently_ignored() {
        for extension in ["KHR_texture_transform", "KHR_materials_variants", "KHR_draco_mesh_compression"] {
            let json = serde_json::json!({"asset":{"version":"2.0"},"extensionsRequired":[extension]});
            let error = read_gltf("model", false, json.to_string().as_bytes(), &|_| Ok(vec![]), &|_| Ok(false))
                .err()
                .unwrap()
                .to_string();
            assert!(error.contains(extension), "{error}");
        }
        assert!(check_extensions(&serde_json::json!({"extensionsRequired":["KHR_texture_basisu"]})).is_ok());
        assert!(check_extensions(&serde_json::json!({"extensionsRequired":[42]})).is_err());
    }
}
