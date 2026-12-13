use crate::contract::{validate_model, validate_osaka_model};
use crate::layers::{BUILD_API, BuildRecord, parse_order};
use crate::mods::{
    MAX_DECORATION_BYTES, MAX_DECORATIONS, ModManifest, RoomDecoration, parse_decoration, validate_decoration_clip,
    validate_decoration_model, validate_decoration_textures,
};
use crate::mods::{MAX_RULE_FILE_BYTES, MAX_RULE_FILES, ModRules, RULES_MANIFEST_API, RuleFile};
use crate::mods::{MAX_SOUND_EVENT_BYTES, MAX_SOUND_EVENTS, SoundEventBinding, SoundEventSelector, parse_sound_event};
use crate::patch::{MaterialPatch, apply_material_patches, apply_mesh_patch};
use crate::{ClipGroup, ClipMask, ContentError, CursorImage, DecodedTexture, Member, ModInfo, ModelAsset, Result};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The layer that supplies a resource, with mod identifiers distinct from the built-in base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin<S> {
    /// The built-in content layer.
    Base,
    /// A mod layer identified by its id.
    Mod(S),
}

impl<S: std::fmt::Display> std::fmt::Display for Origin<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Base => f.write_str("base"),
            Self::Mod(id) => id.fmt(f),
        }
    }
}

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
    hotspot: (u16, u16),
}

fn is_safe_relative(rel: &str) -> bool {
    rel.split('/').all(|part| {
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':']) || part.ends_with([' ', '.']) {
            return false;
        }
        let stem = part.split('.').next().unwrap_or("");
        if ["CON", "PRN", "AUX", "NUL"].iter().any(|reserved| stem.eq_ignore_ascii_case(reserved)) {
            return false;
        }
        let bytes = stem.as_bytes();
        !(bytes.len() == 4
            && (bytes[..3].eq_ignore_ascii_case(b"COM") || bytes[..3].eq_ignore_ascii_case(b"LPT"))
            && matches!(bytes[3], b'1'..=b'9'))
    })
}

/// Hex length of a BLAKE3 digest: 32 bytes at two hex characters each.
const BLAKE3_HEX_LEN: usize = 64;

fn is_hex64(s: &str) -> bool {
    s.len() == BLAKE3_HEX_LEN && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

struct ManifestResource {
    logical: String,
    file: String,
    ext: String,
}

/// One layer's validated resources and cursor hotspots.
struct LayerManifest {
    resources: Vec<ManifestResource>,
    cursors: Vec<(String, (u16, u16))>,
}

/// Reads and validates `<root>/content.toml` (format 1); the base and every mod layer share it.
fn read_layer_manifest(root: &Path) -> Result<LayerManifest> {
    let manifest_path = root.join(crate::CONTENT_MANIFEST_FILE);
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
        resources.push(ManifestResource { logical: res.logical, file: res.file, ext });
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

/// Removes a resource-kind prefix without changing the spelling of the resource name.
fn short_name<'a>(name: &'a str, prefix: &str) -> &'a str {
    match name.get(..prefix.len()) {
        Some(head) if head.eq_ignore_ascii_case(prefix) => &name[prefix.len()..],
        _ => name,
    }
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
    content_dir: PathBuf,
    mods_dir: PathBuf,
    mods: Vec<ModInfo>,
    warnings: Vec<String>,
    decorations: Vec<RoomDecoration>,
    sound_events: Vec<SoundEventBinding>,
    rules: Vec<ModRules>,
    /// Canonical spelling -> current provider; sorted by canonical spelling (the order `list_prefix` returns).
    resources: BTreeMap<String, Entry>,
    /// ASCII-lowercase name -> canonical spelling.
    canonical: BTreeMap<String, String>,
    /// ASCII-lowercase name -> hotspot of the last layer that declared one.
    cursors: BTreeMap<String, (u16, u16)>,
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
        Self::open_layers(&self.content_dir, &self.mods_dir, Layers::BaseOnly)
    }

    fn open_layers(content_dir: &Path, mods_dir: &Path, layers: Layers<'_>) -> Result<Self> {
        let base_dir = content_dir.join("base");
        let base = read_layer_manifest(&base_dir)?;
        let mut store = Self {
            roots: vec![base_dir],
            content_dir: content_dir.to_path_buf(),
            mods_dir: mods_dir.to_path_buf(),
            mods: Vec::new(),
            warnings: Vec::new(),
            decorations: Vec::new(),
            sound_events: Vec::new(),
            rules: Vec::new(),
            resources: BTreeMap::new(),
            canonical: BTreeMap::new(),
            cursors: BTreeMap::new(),
            patches: BTreeMap::new(),
        };
        store.merge(0, base);
        let (ids, mut warnings, stop_before) = match layers {
            Layers::BaseOnly => return Ok(store),
            Layers::Ordered(ids) => (Cow::Borrowed(ids), Vec::new(), None),
            Layers::All | Layers::Before(_) => {
                let crate::OrderFile { ids, warnings } = match crate::read_order_file(mods_dir) {
                    Ok(text) => parse_order(&text),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => crate::OrderFile::default(),
                    Err(e) => crate::OrderFile {
                        ids: Vec::new(),
                        warnings: vec![format!("order.txt unreadable, no mods applied: {e}")],
                    },
                };
                let before = match layers {
                    Layers::Before(id) => Some(id),
                    _ => None,
                };
                (Cow::Owned(ids), warnings, before)
            }
        };
        let mut seen = BTreeSet::new();
        for id in ids.iter() {
            if stop_before == Some(id.as_str()) {
                break;
            }
            if !seen.insert(id.as_str()) {
                warnings.push(format!("mod `{id}` is listed again, the first position is kept"));
                continue;
            }
            match load_layer(mods_dir, id, &store.mods) {
                Ok(LoadedLayer { info, manifest, decorations, sound_events, rules }) => {
                    store.roots.push(info.root.clone());
                    store.mods.push(info);
                    store.merge(store.roots.len() - 1, manifest);
                    store.decorations.extend(decorations);
                    store.sound_events.extend(sound_events);
                    store.rules.extend(rules);
                }
                Err(reason) => warnings.push(format!("mod `{id}` ignored: {reason}")),
            }
        }
        store.warnings = warnings;
        Ok(store)
    }

    /// Applies one validated layer: later layers win by lowercase key, the first spelling stays canonical.
    fn merge(&mut self, layer: usize, manifest: LayerManifest) {
        for ManifestResource { logical, file, ext } in manifest.resources {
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

    /// The rule files of the applied mods that have any, in layer order: what the rules of the session are built from
    /// after the game's own.
    pub fn mod_rules(&self) -> &[ModRules] {
        &self.rules
    }

    /// A digest of the applied mods' rule files (their owners, names and text, in order), `None` when no applied mod has
    /// rules. Two sessions with the same digest ran the same rules.
    pub fn rules_fingerprint(&self) -> Option<String> {
        if self.rules.is_empty() {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        let mut field = |text: &str| {
            hasher.update(&(text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        };
        for rules in &self.rules {
            field(&rules.id);
            for file in &rules.files {
                field(&file.name);
                field(&file.source);
            }
        }
        Some(hasher.finalize().to_hex().to_string())
    }

    /// The same store without the layers `skipped` names, each with the reason it is left out (`(id, reason)`), which
    /// becomes a warning like any layer that cannot be applied. A mod that requires one of them is left out as well, with
    /// its own warning; the warnings of this store are kept.
    pub fn without_mods(&self, skipped: &[(&str, &str)]) -> Result<Self> {
        let ids: Vec<String> = self
            .mods
            .iter()
            .filter(|info| !skipped.iter().any(|(id, _)| *id == info.id))
            .map(|info| info.id.clone())
            .collect();
        let mut store = Self::open_layers(&self.content_dir, &self.mods_dir, Layers::Ordered(&ids))?;
        let mut warnings = self.warnings.clone();
        warnings.extend(skipped.iter().map(|(id, reason)| format!("mod `{id}` ignored: {reason}")));
        warnings.append(&mut store.warnings);
        store.warnings = warnings;
        Ok(store)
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
        let owner = Origin::Mod(owner);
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

    /// The layer whose file the logical name currently resolves to.
    pub fn origin(&self, logical: &str) -> Option<Origin<&str>> {
        let layer = self.entry(logical)?.1.layer;
        Some(match layer {
            0 => Origin::Base,
            n => Origin::Mod(self.mods[n - 1].id.as_str()),
        })
    }

    /// The spelling under which the logical name resolves, if any.
    pub fn canonical_name(&self, logical: &str) -> Option<&str> {
        self.entry(logical).map(|(canonical, _)| canonical)
    }

    /// Like [`origin`](Self::origin) for a model, but a mod's `.meshes`/`.materials` patch counts too: the highest layer
    /// among the file the name resolves to and the patches `load_model` applies on top of it (the patches of the layers
    /// at or above the provider). [`Origin::Base`] for a model no mod touches.
    pub fn model_origin(&self, logical: &str) -> Option<Origin<&str>> {
        let (_, entry) = self.entry(logical)?;
        let patched = self
            .patches
            .get(&logical.to_ascii_lowercase())
            .and_then(|layers| layers.range(entry.layer..).next_back())
            .map_or(entry.layer, |(&layer, _)| layer);
        Some(match patched {
            0 => Origin::Base,
            n => Origin::Mod(self.mods[n - 1].id.as_str()),
        })
    }

    /// The base directory followed by every applied layer's directory.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// The directory containing the base content.
    pub fn content_dir(&self) -> &Path {
        &self.content_dir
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
    pub fn cursor_hotspot(&self, logical: &str) -> Option<(u16, u16)> {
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
        let short = short_name(name, "textures/");
        let logical = format!("textures/{short}");
        let bytes = self.read_bytes(&logical, "ktx2")?;
        crate::texture::decode_ktx2_rgba(&bytes)
    }

    /// Loads `textures/<name>` as a [`TextureImage`](crate::TextureImage): dimensions and the alpha flag are known up front;
    /// the pixels are decoded on demand, from the file, which the image remembers instead of holding its bytes.
    pub fn load_texture_image(&self, name: &str) -> Result<crate::TextureImage> {
        let short = short_name(name, "textures/");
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
        let short = short_name(name, "ui/");
        let logical = format!("ui/{short}");
        let bytes = self.read_bytes(&logical, "ktx2")?;
        let (hx, hy) = self.cursor_hotspot(&logical).ok_or_else(|| {
            ContentError::Contract(format!("cursor {logical:?} has no hotspot entry in content.toml"))
        })?;
        let tex = crate::texture::decode_ktx2_rgba(&bytes)?;
        if u32::from(hx) >= tex.width || u32::from(hy) >= tex.height {
            return Err(ContentError::Contract(format!("cursor {logical:?} hotspot is outside the image")));
        }
        let rgba = tex
            .mips
            .into_iter()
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
    pub fn load_sound(&self, name: &str) -> Result<Member> {
        let short = short_name(name, "sounds/");
        let logical = format!("sounds/{short}");
        let bytes = self.read_bytes(&logical, "opus")?;
        crate::sound::decode_opus_sound(short, &bytes)
    }

    /// The model, with the `<NAME>.meshes.glb` and then the `<NAME>.materials.toml` of every layer from the one
    /// that provides the model's GLB upward applied in layer order (a later layer that replaces the whole model
    /// discards the patches of the layers below it; a patch in the providing layer applies on top of its GLB),
    /// checked against the model contract ([`validate_model`], and the OSAKA scene contract).
    pub fn load_model(&self, name: &str) -> Result<ModelAsset> {
        let short = short_name(name, "models/");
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
                    ContentError::Layer { layer: owner, logical: logical.clone(), source: Box::new(reason) }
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
    fn apply_layer_patch(&self, model: &mut ModelAsset, layer: usize, patch: &LayerPatch) -> Result<()> {
        let read = |(file, ext): &(String, String), expected: &str| -> Result<Vec<u8>> {
            if ext != expected {
                return Err(ContentError::Contract(format!("{file}: expected a .{expected} file")));
            }
            Ok(std::fs::read(self.roots[layer].join(file))?)
        };
        if let Some(meshes) = &patch.meshes {
            let bytes = read(meshes, "glb")?;
            let patch = crate::model::decode_glb_model(&format!("{}.meshes", model.name), &bytes)?;
            let known = model.textures.len();
            apply_mesh_patch(model, &patch)?;
            for logical in model.textures[known..].iter().filter_map(|record| record.logical.as_deref()) {
                self.require_texture(logical)?;
            }
        }
        if let Some(materials) = &patch.materials {
            let bytes = read(materials, "toml")?;
            let text = String::from_utf8(bytes).map_err(|e| ContentError::Format(format!("{}: {e}", materials.0)))?;
            let patches = MaterialPatch::parse(&text)?;
            for logical in patches.iter().filter_map(MaterialPatch::texture_logical) {
                self.require_texture(logical)?;
            }
            apply_material_patches(model, &patches)?;
        }
        Ok(())
    }

    fn require_texture(&self, logical: &str) -> Result<()> {
        match self.entry(&format!("textures/{logical}")) {
            Some((_, entry)) if entry.ext == "ktx2" => Ok(()),
            _ => Err(ContentError::Missing(format!("texture textures/{logical} does not exist"))),
        }
    }

    /// Decodes the animation clip group `anims/<group>` from GLB.
    pub fn load_anim(&self, group: &str) -> Result<ClipGroup> {
        let short = short_name(group, "anims/");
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
struct LoadedLayer {
    info: ModInfo,
    manifest: LayerManifest,
    decorations: Vec<RoomDecoration>,
    sound_events: Vec<SoundEventBinding>,
    rules: Option<ModRules>,
}

fn load_layer(mods_dir: &Path, id: &str, admitted: &[ModInfo]) -> std::result::Result<LoadedLayer, String> {
    let rebuild = format!("run `openosaka mod build {id}`");
    let built = crate::built_dir(mods_dir, id);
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
    if record.api != BUILD_API {
        return Err(format!("build.toml api {} is not supported (expected {BUILD_API})", record.api));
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
    let toml_path = built.join(crate::MANIFEST_FILE);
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
    let rules = read_rules(&built, id, info.api, &manifest)?;
    Ok(LoadedLayer {
        info: ModInfo { id: info.id, name: info.name, version: info.version, root: built },
        manifest,
        decorations,
        sound_events,
        rules,
    })
}

/// The resources `<namespace>/<id>/<slug>` of `manifest` with the extension `ext_wanted`, sorted by name. `min_api` is
/// the first manifest API that permits the namespace.
fn declarations<'a>(
    manifest: &'a LayerManifest,
    namespace: &str,
    ext_wanted: &str,
    id: &str,
    api: u32,
    min_api: u32,
    max: usize,
) -> std::result::Result<Vec<(&'a str, &'a str)>, String> {
    let kind = format!("{namespace}/");
    let owner = format!("{namespace}/{id}/");
    let mut entries = Vec::new();
    for ManifestResource { logical, file, ext } in &manifest.resources {
        if !logical.get(..kind.len()).is_some_and(|part| part.eq_ignore_ascii_case(&kind)) {
            continue;
        }
        let slug = logical
            .get(..owner.len())
            .filter(|part| part.eq_ignore_ascii_case(&owner))
            .and_then(|_| logical.get(owner.len()..))
            .ok_or_else(|| format!("{logical}: wrong {namespace} owner"))?;
        if ext != ext_wanted || !crate::is_valid_slug(slug) {
            return Err(format!("{logical}: invalid {namespace} resource"));
        }
        entries.push((logical.as_str(), file.as_str()));
    }
    entries.sort_unstable_by_key(|entry| entry.0);
    if entries.len() > max || (api < min_api && !entries.is_empty()) {
        return Err(format!("{namespace} declarations require API {min_api} or later and at most {max} entries"));
    }
    Ok(entries)
}

fn read_declaration(root: &Path, file: &str, max: usize) -> std::result::Result<String, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(root.join(file))
        .map_err(|e| format!("{file}: {e}"))?
        .take((max + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{file}: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("{file}: {e}"))
}

fn has_owned_file(manifest: &LayerManifest, root: &Path, logical: &str, extension: &str) -> bool {
    manifest.resources.iter().any(|resource| {
        resource.logical.eq_ignore_ascii_case(logical)
            && resource.ext == extension
            && root.join(&resource.file).is_file()
    })
}

fn read_decorations(
    root: &Path,
    id: &str,
    api: u32,
    manifest: &LayerManifest,
) -> std::result::Result<Vec<RoomDecoration>, String> {
    let declarations = declarations(manifest, "decor", "toml", id, api, 2, MAX_DECORATIONS)?;
    let mut result = Vec::with_capacity(declarations.len());
    for (logical, file) in declarations {
        let slug = &logical["decor/".len() + id.len() + 1..];
        let text = read_declaration(root, file, MAX_DECORATION_BYTES)?;
        let decor = parse_decoration(id, slug, &text).map_err(|e| format!("{file}: {e}"))?;
        let mut companions = vec![format!("models/{}", decor.model)];
        if let Some(cycle) = &decor.animation {
            companions.extend(cycle.variants.iter().map(|variant| format!("anims/{}", variant.clip)));
        }
        for companion in companions {
            if !has_owned_file(manifest, root, &companion, "glb") {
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
    let declarations = declarations(manifest, "sound-events", "toml", id, api, 2, MAX_SOUND_EVENTS)?;
    let mut result = Vec::with_capacity(declarations.len());
    let mut selectors = BTreeSet::new();
    for (logical, file) in declarations {
        let slug = &logical["sound-events/".len() + id.len() + 1..];
        let text = read_declaration(root, file, MAX_SOUND_EVENT_BYTES)?;
        let binding = parse_sound_event(id, slug, &text).map_err(|e| format!("{file}: {e}"))?;
        if !selectors.insert(binding.selector.clone()) {
            return Err(format!("{file}: duplicate selector"));
        }
        let sound = format!("sounds/{}", binding.member);
        if !has_owned_file(manifest, root, &sound, "opus") {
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

/// The rule files of the layer `id`, in the lexicographic order of their names; `None` for a layer without any.
fn read_rules(
    root: &Path,
    id: &str,
    api: u32,
    manifest: &LayerManifest,
) -> std::result::Result<Option<ModRules>, String> {
    let declarations = declarations(manifest, "rules", "luau", id, api, RULES_MANIFEST_API, MAX_RULE_FILES)?;
    if declarations.is_empty() {
        return Ok(None);
    }
    let mut files = Vec::with_capacity(declarations.len());
    for (logical, file) in declarations {
        let slug = &logical["rules/".len() + id.len() + 1..];
        let source = read_declaration(root, file, MAX_RULE_FILE_BYTES)?;
        if source.len() > MAX_RULE_FILE_BYTES {
            return Err(format!("{file}: a rule file exceeds {MAX_RULE_FILE_BYTES} bytes"));
        }
        files.push(RuleFile { name: format!("{id}/{slug}.luau"), source });
    }
    Ok(Some(ModRules { id: id.to_owned(), api, files }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(logical: &str, file: &str, ext: &str) -> ManifestResource {
        ManifestResource { logical: logical.into(), file: file.into(), ext: ext.into() }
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
                resource("Decor/A/lamp", "lamp.toml", "toml"),
                resource("Models/openosaka-mod/a/decor/lamp", "model.glb", "glb"),
            ],
            cursors: Vec::new(),
        };
        assert!(read_decorations(&scratch, "a", 1, &manifest).is_err());
        assert!(read_decorations(&scratch, "a", 2, &manifest).is_err());
        manifest.resources.push(resource("anims/openosaka-mod/a/decor/lamp/bob", "bob.glb", "glb"));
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
            resources: vec![resource("Sound-Events/A/start", "event.toml", "toml")],
            cursors: Vec::new(),
        };
        assert!(read_sound_events(&scratch, "a", 1, &manifest, &[]).is_err());
        assert!(read_sound_events(&scratch, "a", 2, &manifest, &[]).is_err());
        manifest.resources.push(resource("sounds/openosaka-mod/a/tap", "tap.opus", "opus"));
        let bindings = read_sound_events(&scratch, "a", 2, &manifest, &[]).expect("valid event");
        assert_eq!(bindings[0].member, "openosaka-mod/a/tap");
        manifest.resources.push(resource("sound-events/a/duplicate", "event.toml", "toml"));
        assert!(read_sound_events(&scratch, "a", 2, &manifest, &[]).is_err());
    }
}
