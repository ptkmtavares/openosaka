use crate::contract::{validate_model, validate_osaka_model};
use crate::layers::{BuildRecord, MOD_API, parse_order};
use crate::mods::{
    MAX_DECORATION_BYTES, MAX_DECORATIONS, ModManifest, RoomDecoration, parse_decoration, validate_decoration_clip,
    validate_decoration_model, validate_decoration_textures,
};
use crate::mods::{MAX_SOUND_EVENT_BYTES, MAX_SOUND_EVENTS, SoundEventBinding, SoundEventSelector, parse_sound_event};
use crate::patch::{MaterialPatch, apply_material_patches, apply_mesh_patch};
use crate::{
    ClipGroup, ClipMask, ContentError, CursorImage, DecodedSound, DecodedTexture, ModInfo, ModelAsset, Result,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Deserialize)]
struct Manifest {
    format: u32,
    resources: Vec<Resource>,
    cursors: Vec<CursorEntry>,
}

#[derive(Deserialize)]
struct Resource {
    logical: String,
    file: String,
    blake3: String,
}

#[derive(Deserialize)]
struct CursorEntry {
    logical: String,
    hotspot: [u32; 2],
}

fn is_safe_relative(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\\') {
        return false;
    }
    let mut has_component = false;
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
        has_component = true;
    }
    has_component && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Hex length of a BLAKE3 digest: 32 bytes at two hex characters each.
const BLAKE3_HEX_LEN: usize = 64;

fn is_hex64(s: &str) -> bool {
    s.len() == BLAKE3_HEX_LEN && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// One layer's validated `content.toml`: resources `(logical, file, ext)` and cursor hotspots.
struct LayerManifest {
    resources: Vec<(String, String, String)>,
    cursors: Vec<(String, [u32; 2])>,
}

/// Reads and validates `<root>/content.toml` (format 1); the base and every mod layer share it.
fn read_layer_manifest(root: &Path) -> Result<LayerManifest> {
    let manifest_path = root.join("content.toml");
    let text = std::fs::read_to_string(&manifest_path)?;
    let manifest: Manifest =
        toml::from_str(&text).map_err(|e| ContentError::Format(format!("{}: {e}", manifest_path.display())))?;

    if manifest.format != 1 {
        return Err(ContentError::Contract(format!(
            "unsupported content.toml format {} (expected 1)",
            manifest.format
        )));
    }

    let mut resources = Vec::with_capacity(manifest.resources.len());
    let mut exact = BTreeSet::new();
    let mut lower_keys = BTreeSet::new();

    for res in manifest.resources {
        if !is_safe_relative(&res.logical) {
            return Err(ContentError::Contract(format!("unsafe logical resource path {:?}", res.logical)));
        }
        if !is_safe_relative(&res.file) {
            return Err(ContentError::Contract(format!("unsafe resource file path {:?}", res.file)));
        }
        let Some(ext) = res.file.strip_prefix(&res.logical).and_then(|s| s.strip_prefix('.')) else {
            return Err(ContentError::Contract(format!(
                "resource file {:?} does not match logical name {:?}",
                res.file, res.logical
            )));
        };
        if ext.is_empty() || ext.contains('/') || ext.contains('.') {
            return Err(ContentError::Contract(format!(
                "invalid extension {:?} for logical resource {:?}",
                ext, res.logical
            )));
        }
        if !is_hex64(&res.blake3) {
            return Err(ContentError::Contract(format!(
                "invalid blake3 digest {:?} for {:?}",
                res.blake3, res.logical
            )));
        }
        if !lower_keys.insert(res.logical.to_ascii_lowercase()) {
            return Err(ContentError::Contract(format!("duplicate logical resource {:?}", res.logical)));
        }
        let ext = ext.to_owned();
        exact.insert(res.logical.clone());
        resources.push((res.logical, res.file, ext));
    }

    let mut cursors = Vec::with_capacity(manifest.cursors.len());
    let mut cursor_keys = BTreeSet::new();
    for cur in manifest.cursors {
        if !is_safe_relative(&cur.logical) {
            return Err(ContentError::Contract(format!("unsafe cursor logical path {:?}", cur.logical)));
        }
        if !exact.contains(&cur.logical) {
            return Err(ContentError::Contract(format!("cursor {:?} has no matching resource entry", cur.logical)));
        }
        if !cursor_keys.insert(cur.logical.to_ascii_lowercase()) {
            return Err(ContentError::Contract(format!("duplicate cursor entry {:?}", cur.logical)));
        }
        cursors.push((cur.logical, cur.hotspot));
    }

    Ok(LayerManifest { resources, cursors })
}

/// Which mod layers `open_layers` applies on top of the base.
#[derive(Clone, Copy)]
enum Layers<'a> {
    All,
    /// The layers listed before this id.
    Before(&'a str),
    Ordered(&'a [String]),
    BaseOnly,
}

/// Where a logical resource currently comes from: layer `layer` (0 = base, `n` = `mods[n - 1]`), file `file`
/// (relative to that layer's root, spelled as that layer spelled it) with extension `ext`.
struct Entry {
    file: String,
    ext: String,
    layer: usize,
}

/// One layer's patches of a model (`models/<NAME>.meshes`, `models/<NAME>.materials`), as `(file, ext)`. Unlike
/// the resources they are not overridden by later layers: every layer's patch applies, in layer order.
#[derive(Default)]
struct LayerPatch {
    meshes: Option<(String, String)>,
    materials: Option<(String, String)>,
}

/// Resolved content repository: `<content_dir>/base` plus the fresh mod layers `<mods>/.built/<id>`.
///
/// Logical names are searched ASCII case-insensitively; the canonical spelling is the one of the first layer that
/// has the resource (the base wins), and later layers replace what a name resolves to. The blake3 digests in
/// `content.toml` are not verified at runtime; mod freshness is [`BuildRecord::is_fresh`] on the mod's source.
pub struct ContentStore {
    /// `roots[0]` is the base directory, `roots[n]` the root of `mods[n - 1]`.
    roots: Vec<PathBuf>,
    mods_dir: PathBuf,
    mods: Vec<ModInfo>,
    warnings: Vec<String>,
    decorations: Vec<RoomDecoration>,
    sound_events: Vec<SoundEventBinding>,
    /// Canonical spelling -> current provider; sorted by canonical spelling (the order `list_prefix` returns).
    resources: BTreeMap<String, Entry>,
    /// ASCII-lowercase name -> canonical spelling.
    canonical: BTreeMap<String, String>,
    /// ASCII-lowercase name -> hotspot of the last layer that declared one.
    cursors: BTreeMap<String, [u32; 2]>,
    /// ASCII-lowercase `models/<NAME>` -> layer -> that layer's patches of the model.
    patches: BTreeMap<String, BTreeMap<usize, LayerPatch>>,
}

impl ContentStore {
    /// Base plus the mods listed in `<content_dir>/../mods/order.txt`.
    pub fn open(content_dir: &Path) -> Result<Self> {
        let sibling = match (content_dir.file_name(), content_dir.parent()) {
            (Some(_), Some(parent)) => parent.join("mods"),
            _ => content_dir.join("../mods"),
        };
        Self::open_with_mods(content_dir, &sibling)
    }

    /// Opens the base content plus every mod layer in `mods_dir`.
    pub fn open_with_mods(content_dir: &Path, mods_dir: &Path) -> Result<Self> {
        Self::open_layers(content_dir, mods_dir, Layers::All)
    }

    /// Base plus the layers listed before `id` in `order.txt` (all of them when `id` is not listed yet), with the
    /// same freshness checks: the context a mod is built or validated against.
    pub fn open_before(content_dir: &Path, mods_dir: &Path, id: &str) -> Result<Self> {
        Self::open_layers(content_dir, mods_dir, Layers::Before(id))
    }

    /// Opens a proposed order without modifying order.txt.
    pub fn open_ordered(content_dir: &Path, mods_dir: &Path, ids: &[String]) -> Result<Self> {
        Self::open_layers(content_dir, mods_dir, Layers::Ordered(ids))
    }

    /// The base content of this store alone, with the same `mods_dir` (so callers keep protecting it): the
    /// fallback when the layers of a mod make the world fail to build.
    pub fn base_only(&self) -> Result<Self> {
        let content_dir = self.roots[0].parent().unwrap_or(&self.roots[0]);
        Self::open_layers(content_dir, &self.mods_dir, Layers::BaseOnly)
    }

    fn open_layers(content_dir: &Path, mods_dir: &Path, layers: Layers<'_>) -> Result<Self> {
        let base_dir = content_dir.join("base");
        let base = read_layer_manifest(&base_dir)?;
        let mut store = Self {
            roots: vec![base_dir],
            mods_dir: mods_dir.to_path_buf(),
            mods: Vec::new(),
            warnings: Vec::new(),
            decorations: Vec::new(),
            sound_events: Vec::new(),
            resources: BTreeMap::new(),
            canonical: BTreeMap::new(),
            cursors: BTreeMap::new(),
            patches: BTreeMap::new(),
        };
        store.merge(0, base);
        let (ids, mut warnings, stop_before) = match layers {
            Layers::BaseOnly => return Ok(store),
            Layers::Ordered(ids) => (ids.to_vec(), Vec::new(), None),
            Layers::All | Layers::Before(_) => {
                let (ids, warnings) = match std::fs::read_to_string(mods_dir.join("order.txt")) {
                    Ok(text) => parse_order(&text),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), Vec::new()),
                    Err(e) => (Vec::new(), vec![format!("order.txt unreadable, no mods applied: {e}")]),
                };
                let before = match layers {
                    Layers::Before(id) => Some(id),
                    _ => None,
                };
                (ids, warnings, before)
            }
        };
        for id in ids {
            if stop_before == Some(id.as_str()) {
                break;
            }
            match load_layer(mods_dir, &id, &store.mods) {
                Ok((info, manifest, decorations, sound_events)) => {
                    store.roots.push(info.root.clone());
                    store.mods.push(info);
                    store.merge(store.roots.len() - 1, manifest);
                    store.decorations.extend(decorations);
                    store.sound_events.extend(sound_events);
                }
                Err(reason) => warnings.push(format!("mod `{id}` ignored: {reason}")),
            }
        }
        store.warnings = warnings;
        Ok(store)
    }

    /// Applies one validated layer: later layers win by lowercase key, the first spelling stays canonical.
    fn merge(&mut self, layer: usize, manifest: LayerManifest) {
        for (logical, file, ext) in manifest.resources {
            let lower = logical.to_ascii_lowercase();
            if let Some((model, is_meshes)) = patch_target(&lower) {
                let slot = self.patches.entry(model).or_default().entry(layer).or_default();
                let found = Some((file.clone(), ext.clone()));
                if is_meshes {
                    slot.meshes = found;
                } else {
                    slot.materials = found;
                }
            }
            let entry = Entry { file, ext, layer };
            match self.canonical.get(&lower) {
                Some(canonical) => {
                    self.resources.insert(canonical.clone(), entry);
                }
                None => {
                    self.canonical.insert(lower, logical.clone());
                    self.resources.insert(logical, entry);
                }
            }
        }
        for (logical, hotspot) in manifest.cursors {
            self.cursors.insert(logical.to_ascii_lowercase(), hotspot);
        }
    }

    /// Applied mod layers, in load order.
    pub fn mods(&self) -> &[ModInfo] {
        &self.mods
    }

    /// Admitted decorations in layer and slug order.
    pub fn room_decorations(&self) -> &[RoomDecoration] {
        &self.decorations
    }

    /// Admitted sound bindings in layer and declaration order.
    pub fn sound_events(&self) -> &[SoundEventBinding] {
        &self.sound_events
    }

    /// Loads and validates a decoration and its owned clips at scene composition.
    pub fn load_decoration(&self, decor: &RoomDecoration) -> Result<(ModelAsset, Vec<ClipGroup>)> {
        if !self.decorations.contains(decor) {
            return Err(ContentError::Contract(format!("unknown decoration {}", decor.id)));
        }
        let (owner, _) = decor
            .id
            .split_once(':')
            .ok_or_else(|| ContentError::Contract(format!("invalid decoration {}", decor.id)))?;
        let logical = format!("models/{}", decor.model);
        if self.origin(&logical) != Some(owner) || self.patches.contains_key(&logical.to_ascii_lowercase()) {
            return Err(ContentError::Contract(format!(
                "decoration {}: model {logical} is not exclusively owned or has patches",
                decor.id
            )));
        }
        let model = self.load_model(&decor.model)?;
        validate_decoration_model(&model)?;
        validate_decoration_textures(&model, &|name| self.origin(&format!("textures/{name}")) == Some(owner))?;
        let mut clips = Vec::new();
        if let Some(animation) = &decor.animation {
            clips.reserve(animation.variants.len());
            for variant in &animation.variants {
                let logical = format!("anims/{}", variant.clip);
                if self.origin(&logical) != Some(owner) {
                    return Err(ContentError::Contract(format!(
                        "decoration {}: clip {logical} is not owned by its mod",
                        decor.id
                    )));
                }
                let clip = self.load_anim(&variant.clip)?;
                validate_decoration_clip(&model, &clip)?;
                clips.push(clip);
            }
        }
        Ok((model, clips))
    }

    /// One line per mod left out (or `order.txt` line dropped), saying why.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// `"base"` or the id of the mod whose file the logical name currently resolves to.
    pub fn origin(&self, logical: &str) -> Option<&str> {
        let layer = self.entry(logical)?.1.layer;
        Some(match layer {
            0 => "base",
            n => self.mods[n - 1].id.as_str(),
        })
    }

    /// Like [`origin`](Self::origin) for a model, but a mod's `.meshes`/`.materials` patch counts too: the highest layer
    /// among the file the name resolves to and the patches `load_model` applies on top of it (the patches of the layers
    /// at or above the provider). `"base"` for a model no mod touches.
    pub fn model_origin(&self, logical: &str) -> Option<&str> {
        let (_, entry) = self.entry(logical)?;
        let patched = self
            .patches
            .get(&logical.to_ascii_lowercase())
            .and_then(|layers| layers.range(entry.layer..).next_back())
            .map_or(entry.layer, |(&layer, _)| layer);
        Some(match patched {
            0 => "base",
            n => self.mods[n - 1].id.as_str(),
        })
    }

    /// The base directory followed by every applied layer's directory.
    pub fn roots(&self) -> Vec<&Path> {
        self.roots.iter().map(PathBuf::as_path).collect()
    }

    /// The `mods` directory this store was opened with (it need not exist).
    pub fn mods_dir(&self) -> &Path {
        &self.mods_dir
    }

    fn entry(&self, logical: &str) -> Option<(&str, &Entry)> {
        let canonical = self.canonical.get(&logical.to_ascii_lowercase())?;
        let (canonical, entry) = self.resources.get_key_value(canonical)?;
        Some((canonical.as_str(), entry))
    }

    /// Hotspot of a cursor image in texels, if the content table lists one.
    pub fn cursor_hotspot(&self, logical: &str) -> Option<[u32; 2]> {
        self.cursors.get(&logical.to_ascii_lowercase()).copied()
    }

    /// Where a resource's file is, after checking its logical path and file extension.
    fn resource_path(&self, logical: &str, expected_ext: &str) -> Result<PathBuf> {
        if !is_safe_relative(logical) {
            return Err(ContentError::Contract(format!("unsafe logical resource path {logical:?}")));
        }
        if expected_ext.is_empty()
            || expected_ext.contains('/')
            || expected_ext.contains('\\')
            || expected_ext.contains('.')
        {
            return Err(ContentError::Contract(format!("invalid expected extension {expected_ext:?}")));
        }
        let Some((entry_logical, entry)) = self.entry(logical) else {
            return Err(ContentError::Missing(logical.to_owned()));
        };
        if entry.ext != expected_ext {
            return Err(ContentError::Contract(format!(
                "resource {entry_logical:?} has file {:?}, expected {:?}",
                entry.file,
                format!("{entry_logical}.{expected_ext}")
            )));
        }
        Ok(self.roots[entry.layer].join(&entry.file))
    }

    /// Reads a resource's bytes after checking its logical path and file extension.
    pub fn read_bytes(&self, logical: &str, expected_ext: &str) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.resource_path(logical, expected_ext)?)?)
    }

    /// Logical names starting with `prefix` (ASCII case-insensitive), in canonical-spelling order.
    pub fn list_prefix(&self, prefix: &str) -> Vec<&str> {
        let prefix = prefix.as_bytes();
        self.resources
            .keys()
            .map(String::as_str)
            .filter(|k| k.as_bytes().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)))
            .collect()
    }

    /// Decodes `textures/<name>` from KTX2 to RGBA8 with its whole mip chain.
    pub fn load_texture(&self, name: &str) -> Result<DecodedTexture> {
        let short = name.strip_prefix("textures/").unwrap_or(name);
        let logical = format!("textures/{short}");
        let bytes = self.read_bytes(&logical, "ktx2")?;
        crate::texture::decode_ktx2_rgba(&bytes)
    }

    /// Loads `textures/<name>` as a [`TextureImage`](crate::TextureImage): dimensions and the alpha flag are known up front;
    /// the pixels are decoded on demand, from the file, which the image remembers instead of holding its bytes.
    pub fn load_texture_image(&self, name: &str) -> Result<crate::TextureImage> {
        let short = name.strip_prefix("textures/").unwrap_or(name);
        // Absolute, so a working directory that changes while the game runs cannot break a later decode.
        let path = std::path::absolute(self.resource_path(&format!("textures/{short}"), "ktx2")?)?;
        Ok(crate::TextureImage::from_ktx2(std::fs::read(&path)?)?.stored_at(path))
    }

    /// Decodes the splash screen image.
    pub fn load_splash(&self) -> Result<DecodedTexture> {
        let bytes = self.read_bytes("ui/splash", "ktx2")?;
        crate::texture::decode_ktx2_rgba(&bytes)
    }

    /// Decodes the cursor `ui/<name>` and its hotspot.
    pub fn load_cursor(&self, name: &str) -> Result<CursorImage> {
        let short = name.strip_prefix("ui/").unwrap_or(name);
        let logical = format!("ui/{short}");
        let bytes = self.read_bytes(&logical, "ktx2")?;
        let raw_hotspot = self.cursor_hotspot(&logical).ok_or_else(|| {
            ContentError::Contract(format!("cursor {logical:?} has no hotspot entry in content.toml"))
        })?;
        let hx = u16::try_from(raw_hotspot[0]).map_err(|_| {
            ContentError::Contract(format!("cursor {logical:?} hotspot x={} overflows u16", raw_hotspot[0]))
        })?;
        let hy = u16::try_from(raw_hotspot[1]).map_err(|_| {
            ContentError::Contract(format!("cursor {logical:?} hotspot y={} overflows u16", raw_hotspot[1]))
        })?;
        let mut tex = crate::texture::decode_ktx2_rgba(&bytes)?;
        let rgba = tex
            .mips
            .drain(..1)
            .next()
            .ok_or_else(|| ContentError::Format(format!("cursor {logical:?} has no mip levels")))?;
        Ok(CursorImage { width: tex.width, height: tex.height, rgba, hotspot: (hx, hy) })
    }

    /// Decodes the `ui/clip_<size>` clip mask.
    pub fn load_clip_mask(&self, size: u32) -> Result<ClipMask> {
        let logical = format!("ui/clip_{size}");
        let bytes = self.read_bytes(&logical, "ktx2")?;
        crate::ui::decode_clip_mask(&bytes, size)
    }

    /// Decodes the Opus sound `sounds/<name>`.
    pub fn load_sound(&self, name: &str) -> Result<DecodedSound> {
        let short = name.strip_prefix("sounds/").unwrap_or(name);
        let logical = format!("sounds/{short}");
        let bytes = self.read_bytes(&logical, "opus")?;
        crate::sound::decode_opus_sound(short, &bytes)
    }

    /// The model, with the `<NAME>.meshes.glb` and then the `<NAME>.materials.toml` of every layer from the one
    /// that provides the model's GLB upward applied in layer order (a later layer that replaces the whole model
    /// discards the patches of the layers below it; a patch in the providing layer applies on top of its GLB),
    /// checked against the model contract ([`validate_model`], and the OSAKA scene contract). A patch that fails here
    /// passed the mod build when it was built, so it is a contract violation.
    pub fn load_model(&self, name: &str) -> Result<ModelAsset> {
        let short = name.strip_prefix("models/").unwrap_or(name);
        let logical = format!("models/{short}");
        let bytes = self.read_bytes(&logical, "glb")?;
        let provider = self.entry(&logical).map_or(0, |(_, entry)| entry.layer);
        let mut model = crate::model::decode_glb_model(short, &bytes)?;
        if let Some(layers) = self.patches.get(&logical.to_ascii_lowercase()) {
            for (&layer, patch) in layers.range(provider..) {
                self.apply_layer_patch(&mut model, layer, patch).map_err(|reason| {
                    let owner = match layer {
                        0 => "base".to_owned(),
                        n => format!("mod `{}`", self.mods[n - 1].id),
                    };
                    ContentError::Contract(format!("{owner}: {logical}: {reason}"))
                })?;
            }
        }
        validate_model(&model)?;
        if short.eq_ignore_ascii_case("OSAKA") {
            validate_osaka_model(&model)?;
        }
        Ok(model)
    }

    /// One layer's meshes patch, then its materials patch; the reason it cannot apply, if any.
    fn apply_layer_patch(
        &self,
        model: &mut ModelAsset,
        layer: usize,
        patch: &LayerPatch,
    ) -> std::result::Result<(), String> {
        let read = |(file, ext): &(String, String), expected: &str| {
            if ext != expected {
                return Err(format!("{file}: expected a .{expected} file"));
            }
            std::fs::read(self.roots[layer].join(file)).map_err(|e| format!("{file}: {e}"))
        };
        let reason = |e: ContentError| match e {
            ContentError::Io(e) => e.to_string(),
            ContentError::Format(m) | ContentError::Missing(m) | ContentError::Contract(m) => m,
        };
        if let Some(meshes) = &patch.meshes {
            let bytes = read(meshes, "glb")?;
            let patch = crate::model::decode_glb_model(&format!("{}.meshes", model.name), &bytes).map_err(reason)?;
            let known = model.textures.len();
            apply_mesh_patch(model, &patch).map_err(reason)?;
            for logical in model.textures[known..].iter().filter_map(|record| record.logical.as_deref()) {
                self.require_texture(logical)?;
            }
        }
        if let Some(materials) = &patch.materials {
            let bytes = read(materials, "toml")?;
            let text = String::from_utf8(bytes).map_err(|e| format!("{}: {e}", materials.0))?;
            let patches = MaterialPatch::parse(&text).map_err(reason)?;
            for logical in patches.iter().filter_map(MaterialPatch::texture_logical) {
                self.require_texture(logical)?;
            }
            apply_material_patches(model, &patches).map_err(reason)?;
        }
        Ok(())
    }

    fn require_texture(&self, logical: &str) -> std::result::Result<(), String> {
        match self.entry(&format!("textures/{logical}")) {
            Some((_, entry)) if entry.ext == "ktx2" => Ok(()),
            _ => Err(format!("texture textures/{logical} does not exist")),
        }
    }

    /// Decodes the animation clip group `anims/<group>` from GLB.
    pub fn load_anim(&self, group: &str) -> Result<ClipGroup> {
        let short = group.strip_prefix("anims/").unwrap_or(group);
        let logical = format!("anims/{short}");
        let bytes = self.read_bytes(&logical, "glb")?;
        crate::anim::decode_glb_anim(short, &bytes)
    }
}

/// `("models/<name>", is_meshes)` when the lowercase logical name is a model patch resource.
fn patch_target(lower: &str) -> Option<(String, bool)> {
    let rest = lower.strip_prefix("models/")?;
    let (model, is_meshes) = match (rest.strip_suffix(".meshes"), rest.strip_suffix(".materials")) {
        (Some(model), _) => (model, true),
        (_, Some(model)) => (model, false),
        _ => return None,
    };
    (!model.is_empty()).then(|| (format!("models/{model}"), is_meshes))
}

/// One mod layer: everything that must hold for the game to apply `<mods>/.built/<id>`, else why not. The source
/// is hashed last (after `mod.toml` and `content.toml` were read) so a layer that is broken anyway costs nothing.
fn load_layer(
    mods_dir: &Path,
    id: &str,
    admitted: &[ModInfo],
) -> std::result::Result<(ModInfo, LayerManifest, Vec<RoomDecoration>, Vec<SoundEventBinding>), String> {
    let rebuild = format!("run `openosaka mod build {id}`");
    let built = mods_dir.join(".built").join(id);
    if !built.is_dir() {
        return Err(format!("no converted layer; {rebuild}"));
    }
    let record = match BuildRecord::read(&built) {
        Ok(record) => record,
        Err(ContentError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("no build.toml; {rebuild}"));
        }
        Err(e) => return Err(format!("{e}; {rebuild}")),
    };
    if record.api != MOD_API {
        return Err(format!("build.toml api {} is not supported (expected {MOD_API})", record.api));
    }
    let folder = mods_dir.join(id);
    let zip = mods_dir.join(format!("{id}.zip"));
    let source = if folder.is_dir() {
        folder
    } else if zip.is_file() {
        zip
    } else {
        return Err(format!("source `{id}` or `{id}.zip` not found in {}; {rebuild}", mods_dir.display()));
    };
    let toml_path = built.join("mod.toml");
    let info: ModManifest = std::fs::read_to_string(&toml_path)
        .map_err(|e| format!("{}: {e}", toml_path.display()))
        .and_then(|text| ModManifest::parse(&text).map_err(|e| format!("{}: {e}", toml_path.display())))?;
    if info.id != id {
        return Err(format!("mod.toml id {:?} does not match the folder name", info.id));
    }
    info.check_requirements(admitted).map_err(|e| e.to_string())?;
    let manifest = read_layer_manifest(&built).map_err(|e| e.to_string())?;
    // Hashing the whole source is the expensive step: it comes last, so a layer that is broken anyway costs nothing.
    match record.is_fresh(&source) {
        Ok(true) => {}
        Ok(false) => return Err(format!("the source changed since the last build; {rebuild}")),
        Err(e) => return Err(format!("source unreadable: {e}")),
    }
    let decorations = read_decorations(&built, id, info.api, &manifest)?;
    let sound_events = read_sound_events(&built, id, info.api, &manifest, &decorations)?;
    Ok((
        ModInfo { id: info.id, name: info.name, version: info.version, root: built },
        manifest,
        decorations,
        sound_events,
    ))
}

fn read_decorations(
    root: &Path,
    id: &str,
    api: u32,
    manifest: &LayerManifest,
) -> std::result::Result<Vec<RoomDecoration>, String> {
    let mut declarations: Vec<_> =
        manifest.resources.iter().filter(|(logical, _, _)| logical.starts_with("decor/")).collect();
    declarations.sort_by(|a, b| a.0.cmp(&b.0));
    if declarations.len() > MAX_DECORATIONS || (api != 2 && !declarations.is_empty()) {
        return Err(format!("decor declarations require API 2 and at most {MAX_DECORATIONS} entries"));
    }
    let mut result = Vec::with_capacity(declarations.len());
    for (logical, file, ext) in declarations {
        let prefix = format!("decor/{id}/");
        let slug = logical.strip_prefix(&prefix).ok_or_else(|| format!("{logical}: wrong decoration owner"))?;
        if ext != "toml" || !crate::is_valid_mod_id(slug) {
            return Err(format!("{logical}: invalid decoration resource"));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(root.join(file))
            .map_err(|e| format!("{file}: {e}"))?
            .take((MAX_DECORATION_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{file}: {e}"))?;
        let text = std::str::from_utf8(&bytes).map_err(|e| format!("{file}: {e}"))?;
        let decor = parse_decoration(id, slug, text).map_err(|e| format!("{file}: {e}"))?;
        let mut companions = vec![format!("models/{}", decor.model)];
        if let Some(cycle) = &decor.animation {
            companions.extend(cycle.variants.iter().map(|variant| format!("anims/{}", variant.clip)));
        }
        for companion in companions {
            if !manifest
                .resources
                .iter()
                .any(|(name, file, ext)| name == &companion && ext == "glb" && root.join(file).is_file())
            {
                return Err(format!("{file}: missing owned companion {companion}.glb"));
            }
        }
        result.push(decor);
    }
    Ok(result)
}

fn read_sound_events(
    root: &Path,
    id: &str,
    api: u32,
    manifest: &LayerManifest,
    decorations: &[RoomDecoration],
) -> std::result::Result<Vec<SoundEventBinding>, String> {
    let mut declarations: Vec<_> =
        manifest.resources.iter().filter(|(logical, _, _)| logical.starts_with("sound-events/")).collect();
    declarations.sort_by(|a, b| a.0.cmp(&b.0));
    if declarations.len() > MAX_SOUND_EVENTS || (api != 2 && !declarations.is_empty()) {
        return Err(format!("sound-events require API 2 and at most {MAX_SOUND_EVENTS} entries"));
    }
    let mut result = Vec::with_capacity(declarations.len());
    let mut selectors = BTreeSet::new();
    for (logical, file, ext) in declarations {
        let prefix = format!("sound-events/{id}/");
        let slug = logical.strip_prefix(&prefix).ok_or_else(|| format!("{logical}: wrong sound-event owner"))?;
        if ext != "toml" || !crate::is_valid_mod_id(slug) {
            return Err(format!("{logical}: invalid sound-event resource"));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(root.join(file))
            .map_err(|e| format!("{file}: {e}"))?
            .take((MAX_SOUND_EVENT_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{file}: {e}"))?;
        let text = std::str::from_utf8(&bytes).map_err(|e| format!("{file}: {e}"))?;
        let binding = parse_sound_event(id, slug, text).map_err(|e| format!("{file}: {e}"))?;
        if !selectors.insert(binding.selector.clone()) {
            return Err(format!("{file}: duplicate selector"));
        }
        let sound = format!("sounds/{}", binding.member);
        if !manifest
            .resources
            .iter()
            .any(|(name, path, ext)| name == &sound && ext == "opus" && root.join(path).is_file())
        {
            return Err(format!("{file}: missing owned sound {sound}.opus"));
        }
        if let SoundEventSelector::DecorCycle { decor, clip } = &binding.selector {
            let valid = decorations
                .iter()
                .find(|entry| &entry.id == decor)
                .and_then(|entry| entry.animation.as_ref())
                .is_some_and(|cycle| {
                    cycle.variants.iter().any(|variant| variant.clip.rsplit('/').next() == Some(clip.as_str()))
                });
            if !valid {
                return Err(format!("{file}: missing owned decoration variant {decor}/{clip}"));
            }
        }
        result.push(binding);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_bytes_rejects_extension_mismatch() {
        let mut resources = BTreeMap::new();
        resources.insert(
            "models/OSAKA".to_owned(),
            Entry { file: "models/OSAKA.glb".to_owned(), ext: "glb".to_owned(), layer: 0 },
        );
        let canonical = BTreeMap::from([("models/osaka".to_owned(), "models/OSAKA".to_owned())]);
        let store = ContentStore {
            roots: vec![PathBuf::from(".")],
            mods_dir: PathBuf::new(),
            mods: Vec::new(),
            warnings: Vec::new(),
            decorations: Vec::new(),
            sound_events: Vec::new(),
            resources,
            canonical,
            cursors: BTreeMap::new(),
            patches: BTreeMap::new(),
        };
        let err =
            store.read_bytes("models/OSAKA", "ktx2").expect_err("mismatched extension must return Contract error");
        assert!(matches!(err, ContentError::Contract(_)), "got {err:?}");
    }

    #[test]
    fn mod_decoration_layer_admission_requires_owned_companions() {
        let scratch = openosaka_testkit::Scratch::new("decor-admission");
        std::fs::write(
            scratch.join("lamp.toml"),
            "position = [0, 1, 2]\ncycle_ticks = 10\n[[animations]]\nclip = 'bob'\nweight = 1\n",
        )
        .expect("declaration");
        std::fs::write(scratch.join("model.glb"), b"model").expect("model");
        std::fs::write(scratch.join("bob.glb"), b"clip").expect("clip");
        let mut manifest = LayerManifest {
            resources: vec![
                ("decor/a/lamp".into(), "lamp.toml".into(), "toml".into()),
                ("models/openosaka-mod/a/decor/lamp".into(), "model.glb".into(), "glb".into()),
            ],
            cursors: Vec::new(),
        };
        assert!(read_decorations(&scratch, "a", 1, &manifest).is_err());
        assert!(read_decorations(&scratch, "a", 2, &manifest).is_err());
        manifest.resources.push(("anims/openosaka-mod/a/decor/lamp/bob".into(), "bob.glb".into(), "glb".into()));
        assert_eq!(read_decorations(&scratch, "a", 2, &manifest).expect("valid declaration")[0].id, "a:lamp");
        assert!(read_decorations(&scratch, "b", 2, &manifest).is_err());
    }

    #[test]
    fn mod_sound_event_admission_requires_owned_sound_and_strict_declarations() {
        let scratch = openosaka_testkit::Scratch::new("sound-event-admission");
        std::fs::write(scratch.join("event.toml"), "event = 'action-start'\naction = 'stand'\nsound = 'tap'\n")
            .expect("declaration");
        std::fs::write(scratch.join("tap.opus"), b"sound").expect("sound");
        let mut manifest = LayerManifest {
            resources: vec![("sound-events/a/start".into(), "event.toml".into(), "toml".into())],
            cursors: Vec::new(),
        };
        assert!(read_sound_events(&scratch, "a", 1, &manifest, &[]).is_err());
        assert!(read_sound_events(&scratch, "a", 2, &manifest, &[]).is_err());
        manifest.resources.push(("sounds/openosaka-mod/a/tap".into(), "tap.opus".into(), "opus".into()));
        let bindings = read_sound_events(&scratch, "a", 2, &manifest, &[]).expect("valid event");
        assert_eq!(bindings[0].member, "openosaka-mod/a/tap");
        manifest.resources.push(("sound-events/a/duplicate".into(), "event.toml".into(), "toml".into()));
        assert!(read_sound_events(&scratch, "a", 2, &manifest, &[]).is_err());
    }
}
