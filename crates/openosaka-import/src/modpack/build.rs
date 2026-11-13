//! `mod build`: converts a mod source into the layer `mods/.built/<id>` the runtime reads (`content.toml`, the
//! resources, a verbatim `mod.toml` and a `build.toml` with the hash of every source file), then checks the result
//! against what the earlier layers already provide.
//!
//! The layer is written to `mods/.built/.tmp-<id>` and renamed into place only when everything passed, so a failing
//! rebuild keeps the previous layer.

use super::anim_in::{convert_nodes, has_exact_tracks};
use super::install::{LIMITS, MANIFEST_FILE, ModSource};
use super::model_in::convert_bytes;
use super::sound_in::convert_sound_bytes;
use super::texture_in::convert_texture_bytes;
use super::{order, reject};
use crate::anim::{PLAIN_NODE_TARGET, SKIN_JOINT_TARGET};
use crate::{ContentWriter, ImportError, Result, SourceFile};
use openosaka_content::anim::decode_glb_anim;
use openosaka_content::contract::{validate_model, validate_osaka_model};
use openosaka_content::model::decode_glb_model;
use openosaka_content::patch::{MaterialPatch, apply_material_patches, apply_mesh_patch};
use openosaka_content::{BuildRecord, ContentError, ContentStore, ModelAsset, SourceHash};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What `mod build` produced for one mod.
#[derive(Debug)]
pub struct BuildReport {
    /// Mod identifier from `mod.toml`.
    pub id: String,
    /// Logical names written to the layer, sorted.
    pub resources: Vec<String>,
    /// Notes about the layers this mod was built against (ignored mods, `order.txt` lines).
    pub warnings: Vec<String>,
}

/// What `build` did: the mods that were built and, when several were attempted, the ones that were refused.
#[derive(Debug, Default)]
pub struct BuildOutcome {
    /// Built mods, in build order.
    pub reports: Vec<BuildReport>,
    /// One message per refused mod (it names the mod and the file).
    pub failures: Vec<String>,
    /// Entries of the mods directory that could not be inspected and were skipped.
    pub warnings: Vec<String>,
}

/// What a converter may need besides its own file: the content the mod is built on top of.
pub(super) struct Context<'a> {
    store: &'a ContentStore,
    nodes: OnceCell<HashMap<String, u32>>,
    /// The transform names of OSAKA as the mod will see it: the mod's own `models/OSAKA` when it brings one
    /// ([`Context::set_osaka`]), else the base's, loaded on first use.
    osaka: OnceCell<HashSet<String>>,
}

impl<'a> Context<'a> {
    fn new(store: &'a ContentStore) -> Self {
        Self { store, nodes: OnceCell::new(), osaka: OnceCell::new() }
    }

    /// Whether `names` are all transforms of OSAKA (see `model_in::OsakaJoints`).
    fn are_osaka_joints(&self, names: &[String]) -> Result<bool> {
        if self.osaka.get().is_none() {
            let model = self
                .store
                .load_model("OSAKA")
                .map_err(|e| reject(format!("could not load OSAKA to tell a garment from a skeleton: {e}")))?;
            self.set_osaka(&model);
        }
        Ok(self.osaka.get().is_some_and(|osaka| names.iter().all(|n| osaka.contains(n))))
    }

    /// The mod replaces OSAKA: its garments are checked against that skeleton. Only the first call counts.
    fn set_osaka(&self, model: &ModelAsset) {
        let _ = self.osaka.set(model.transforms.iter().map(|t| t.name.clone()).collect());
    }

    /// Record tag (11 for a skin joint, else 4) of the first catalog model with a transform of that name, the one the
    /// runtime checks a track's `target_type` against. The models are loaded on first use.
    fn record_tag(&self, name: &str) -> Option<u32> {
        let nodes = self.nodes.get_or_init(|| {
            let mut table = HashMap::new();
            for model in crate::model_names() {
                let Ok(asset) = self.store.load_model(model) else { continue };
                for transform in &asset.transforms {
                    table.entry(transform.name.clone()).or_insert(if transform.bind_tail.is_some() {
                        SKIN_JOINT_TARGET
                    } else {
                        PLAIN_NODE_TARGET
                    });
                }
            }
            table
        });
        nodes.get(name).copied()
    }

    /// The spelling the content already uses for the clip `anims/<stem>` (the base's wins, as everywhere), else the
    /// modder's. The runtime asks for a clip by that spelling and `OPENOSAKA_scalar_tracks.group` must equal it.
    fn group(&self, stem: &str) -> String {
        let wanted = format!("anims/{stem}");
        self.store
            .list_prefix("anims/")
            .into_iter()
            .find(|name| name.eq_ignore_ascii_case(&wanted))
            .and_then(|name| name.get("anims/".len()..))
            .map_or_else(|| stem.to_owned(), str::to_owned)
    }
}

/// A source file about to be converted: `<dir>/<stem>.<ext>` (a route may serve several extensions; the ones now
/// registered each have a converter of their own).
pub(super) struct Input<'a> {
    pub dir: &'static str,
    /// The path inside `dir` without the extension; case and subfolders are kept.
    pub stem: String,
    /// The extension, lowercase.
    pub ext: String,
    pub bytes: Vec<u8>,
    pub ctx: &'a Context<'a>,
    /// Reads another file of the mod, by its path from the mod's root (what a model's `.bin` and images are).
    pub files: &'a dyn Fn(&str) -> Result<Vec<u8>>,
}

/// A file of the built layer: `<logical>.<ext>`.
pub(super) struct Output {
    pub logical: String,
    pub ext: &'static str,
    pub bytes: Vec<u8>,
    /// Made from a file of another kind (the textures of a model): the same resource from the same bytes twice is one.
    pub derived: bool,
}

/// What a source file becomes: nothing (a file that only serves another one), or one or more resources.
type Converter = for<'a> fn(Input<'a>) -> Result<Vec<Output>>;

/// Input dispatch: a file `<dir>/<name>.<ext>` of a mod goes to the converter of the first route whose directory
/// and extensions match. Every converter proves its input valid with the runtime's own loaders. Converters for other
/// input formats are registered here.
struct Route {
    dir: &'static str,
    exts: &'static [&'static str],
    convert: Converter,
}

const ROUTES: &[Route] = &[
    Route { dir: "models", exts: &["glb", "gltf"], convert: model_file },
    Route { dir: "models", exts: &["toml"], convert: model_materials },
    Route { dir: "models", exts: MODEL_COMPANIONS, convert: model_companion },
    Route { dir: "anims", exts: &["glb"], convert: anim_glb },
    Route { dir: "textures", exts: TEXTURE_EXTS, convert: texture_file },
    Route { dir: "ui", exts: TEXTURE_EXTS, convert: texture_file },
    Route { dir: "sounds", exts: &["opus", "wav"], convert: sound_file },
];

/// A KTX2 is validated and copied; a PNG is decoded and encoded as one.
const TEXTURE_EXTS: &[&str] = &["ktx2", "png"];

/// What a model file reads from beside itself: a glTF's `.bin` and its images.
const MODEL_COMPANIONS: &[&str] = &["bin", "ktx2", "png"];

/// What to do with a file whose extension no route takes, by its directory.
fn conversion_hint(dir: &str) -> &'static str {
    match dir {
        "textures" | "ui" => "convert the image to PNG or KTX2",
        "sounds" => "convert the sound to WAV or Opus",
        "models" => "export the model as glTF/GLB",
        _ => "place the file under models/, anims/, textures/, ui/, or sounds/",
    }
}

/// Documentation a modder keeps at the mod root: it stays in the source hash but is never converted or listed.
fn is_documentation(rel: &str) -> bool {
    if rel.contains('/') {
        return false;
    }
    let lower = rel.to_ascii_lowercase();
    ["readme", "license", "credits"].iter().any(|prefix| lower.starts_with(prefix))
        || lower.ends_with(".md")
        || lower.ends_with(".txt")
}

fn accepted() -> String {
    let mut all = Vec::new();
    for route in ROUTES {
        for ext in route.exts {
            all.push(format!("{}/*.{ext}", route.dir));
        }
    }
    all.join(", ")
}

/// The route of `rel`, the name inside its directory without the extension and the extension (lowercase).
fn route(rel: &str) -> Result<(&'static Route, String, String)> {
    let hint = rel.split_once('/').map_or("", |(dir, _)| dir);
    let unknown = || {
        reject(format!(
            "{rel}: unrecognized file (accepted: {MANIFEST_FILE}, {}); {}",
            accepted(),
            conversion_hint(hint)
        ))
    };
    let (dir, rest) = rel.split_once('/').ok_or_else(unknown)?;
    let (stem, ext) = rest.rsplit_once('.').ok_or_else(unknown)?;
    if stem.is_empty() || stem.ends_with('/') || stem.rsplit('/').next().is_some_and(str::is_empty) {
        return Err(unknown());
    }
    let ext = ext.to_ascii_lowercase();
    let route =
        ROUTES.iter().find(|route| route.dir == dir && route.exts.contains(&ext.as_str())).ok_or_else(unknown)?;
    Ok((route, stem.to_owned(), ext))
}

fn content_error(e: ContentError) -> ImportError {
    ImportError::Mod(e.to_string())
}

fn ends_with_ci(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len() && text.as_bytes()[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

fn same(input: Input, ext: &'static str) -> Vec<Output> {
    vec![Output { logical: format!("{}/{}", input.dir, input.stem), ext, bytes: input.bytes, derived: false }]
}

/// `models/<M>.glb|gltf` (a whole model) or `models/<M>.meshes.glb|gltf` (a mesh patch): normalised to the
/// runtime's GLB (see `model_in`); the textures it brings become `textures/<name>` of the mod.
fn model_file(input: Input) -> Result<Vec<Output>> {
    let patch = ends_with_ci(&input.stem, ".meshes");
    if patch && input.stem.len() == ".meshes".len() {
        return Err(reject("a mesh patch must include the model name: `<MODEL>.meshes.glb`"));
    }
    let (folder, name) = input.stem.rsplit_once('/').map_or(("", input.stem.as_str()), |(folder, name)| (folder, name));
    let beside = if folder.is_empty() { format!("{}/", input.dir) } else { format!("{}/{folder}/", input.dir) };
    let read = |rel: &str| (input.files)(&format!("{beside}{rel}"));
    let converted = convert_bytes(name, &input.ext, &input.bytes, &read, &|names| input.ctx.are_osaka_joints(names))?;
    let mut outputs = vec![Output {
        logical: format!("{}/{}", input.dir, input.stem),
        ext: "glb",
        bytes: converted.glb,
        derived: false,
    }];
    outputs.extend(converted.textures.into_iter().map(|(logical, bytes)| Output {
        logical: format!("textures/{logical}"),
        ext: "ktx2",
        bytes,
        derived: true,
    }));
    Ok(outputs)
}

/// A `.bin` or image in `models/`: read by the model that names it, no resource of its own.
fn model_companion(_input: Input) -> Result<Vec<Output>> {
    Ok(Vec::new())
}

/// `models/<M>.materials.toml`: the only TOML a model directory takes.
fn model_materials(input: Input) -> Result<Vec<Output>> {
    if !ends_with_ci(&input.stem, ".materials") || input.stem.len() == ".materials".len() {
        return Err(reject("under models/, only `<MODEL>.materials.toml` is accepted among .toml files"));
    }
    let text = std::str::from_utf8(&input.bytes).map_err(|_| reject("not UTF-8"))?;
    MaterialPatch::parse(text).map_err(content_error)?;
    Ok(same(input, "toml"))
}

/// `anims/*.glb`: a file that carries `OPENOSAKA_scalar_tracks` is validated and kept; any other glTF animation (standard
/// translation/rotation/scale channels) is converted to it (see `anim_in`). The clip keeps the spelling of the name
/// the content already has, since the runtime asks for that one.
fn anim_glb(input: Input<'_>) -> Result<Vec<Output>> {
    let group = input.ctx.group(&input.stem);
    let converted = if has_exact_tracks(&input.bytes)? {
        None
    } else {
        Some(convert_nodes(&group, &input.bytes, &|name| input.ctx.record_tag(name))?)
    };
    let bytes = converted.unwrap_or(input.bytes);
    decode_glb_anim(&group, &bytes).map_err(content_error)?;
    Ok(vec![Output { logical: format!("{}/{}", input.dir, input.stem), ext: "glb", bytes, derived: false }])
}

/// `textures/*` and `ui/*`: `.ktx2` as is, PNG converted (see `texture_in`).
fn texture_file(input: Input) -> Result<Vec<Output>> {
    let logical = format!("{}/{}", input.dir, input.stem);
    let bytes = convert_texture_bytes(&logical, &input.ext, &input.bytes)?;
    Ok(vec![Output { logical, ext: "ktx2", bytes, derived: false }])
}

/// `sounds/*`: `.opus` as is, WAV converted (see `sound_in`).
fn sound_file(input: Input) -> Result<Vec<Output>> {
    let logical = format!("{}/{}", input.dir, input.stem);
    let bytes = convert_sound_bytes(&logical, &input.ext, input.bytes)?;
    Ok(vec![Output { logical, ext: "opus", bytes, derived: false }])
}

/// The mods found in a mods directory.
pub(super) struct Installed {
    /// `(id, source)` sorted by id.
    pub mods: Vec<(String, PathBuf)>,
    /// One per entry that could not be inspected (it is skipped).
    pub warnings: Vec<String>,
}

/// Everything installed in `mods_dir`: each folder `<id>` and archive `<id>.zip` (a folder wins over the archive of
/// the same id, as at runtime). Entries starting with `.` and `order.txt` are not mods; only a lowercase `.zip` is
/// an archive; an entry whose metadata cannot be read is skipped with a warning.
pub(super) fn installed(mods_dir: &Path) -> Result<Installed> {
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut warnings = Vec::new();
    let entries = match std::fs::read_dir(mods_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Installed { mods: Vec::new(), warnings }),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                warnings.push(format!("{}: unreadable entry, skipped: {e}", mods_dir.display()));
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "order.txt" {
            continue;
        }
        let path = entry.path();
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(e) => {
                warnings.push(format!("{}: skipped because it could not be read: {e}", path.display()));
                continue;
            }
        };
        if meta.is_dir() {
            found.insert(name, path);
        } else if meta.is_file()
            && let Some(id) = name.strip_suffix(".zip")
        {
            found.entry(id.to_owned()).or_insert(path);
        }
    }
    Ok(Installed { mods: found.into_iter().collect(), warnings })
}

/// Converts and validates one installed mod (`Some(id)`: a refusal is the `Err`) or every mod in `mods_dir` (`None`:
/// those listed in `order.txt` first, in that order, then the rest by id, so each mod is checked against the already
/// rebuilt layers below it). With several mods a failure does not stop the others: the outcome has the reports of the
/// mods that were built and the message of each one that was refused.
pub fn build(content_dir: &Path, mods_dir: &Path, id: Option<&str>) -> Result<BuildOutcome> {
    let Installed { mods: mut found, warnings } = installed(mods_dir)?;
    if let Some(id) = id {
        if !openosaka_content::is_valid_mod_id(id) {
            return Err(reject(format!("invalid mod ID: {id:?} (use `[a-z0-9][a-z0-9_-]{{0,63}}`)")));
        }
        let Some((_, path)) = found.iter().find(|(found_id, _)| found_id == id) else {
            return Err(reject(format!(
                "mod `{id}` not found: neither {} nor {}.zip",
                mods_dir.join(id).display(),
                mods_dir.join(id).display()
            )));
        };
        let report = build_path(content_dir, mods_dir, id, path)?;
        return Ok(BuildOutcome { reports: vec![report], failures: Vec::new(), warnings });
    }
    let listed = order::read(mods_dir)?;
    found.sort_by_key(|(id, _)| listed.iter().position(|listed| listed == id).unwrap_or(usize::MAX));
    let mut outcome = BuildOutcome { warnings, ..BuildOutcome::default() };
    for (id, path) in found {
        let built = if openosaka_content::is_valid_mod_id(&id) {
            build_path(content_dir, mods_dir, &id, &path)
        } else {
            Err(reject(format!("mod `{id}`: invalid folder or zip name (use `[a-z0-9][a-z0-9_-]{{0,63}}`)")))
        };
        match built {
            Ok(report) => outcome.reports.push(report),
            Err(e) => outcome.failures.push(e.to_string()),
        }
    }
    Ok(outcome)
}

fn build_path(content_dir: &Path, mods_dir: &Path, id: &str, path: &Path) -> Result<BuildReport> {
    let mut source = ModSource::open(path, LIMITS).map_err(|e| in_mod(id, e))?;
    build_source(content_dir, mods_dir, id, &mut source)
}

/// Puts a mod id in front of a rejection so a build of several mods says which one failed.
fn in_mod(id: &str, error: ImportError) -> ImportError {
    match error {
        ImportError::Mod(message) => ImportError::Mod(format!("mod `{id}`: {message}")),
        other => other,
    }
}

/// Builds `mods/.built/<id>` from an opened source (`id` is the folder or archive name).
pub(super) fn build_source(
    content_dir: &Path,
    mods_dir: &Path,
    id: &str,
    source: &mut ModSource,
) -> Result<BuildReport> {
    convert(content_dir, mods_dir, id, source).map_err(|e| in_mod(id, e))
}

fn convert(content_dir: &Path, mods_dir: &Path, id: &str, source: &mut ModSource) -> Result<BuildReport> {
    let (manifest, manifest_bytes) = source.manifest()?;
    if manifest.id != id {
        return Err(reject(format!(
            "the {MANIFEST_FILE} ID (`{}`) does not match the folder or zip name (`{id}`)",
            manifest.id
        )));
    }
    let store = ContentStore::open_before(content_dir, mods_dir, id)
        .map_err(|e| reject(format!("base content at {}: {e}; run `openosaka import` first", content_dir.display())))?;

    let built_root = mods_dir.join(".built");
    std::fs::create_dir_all(&built_root)?;
    let staging = built_root.join(format!(".tmp-{id}"));
    let _ = std::fs::remove_dir_all(&staging);
    let report = write_layer(&store, id, source, &staging, &manifest_bytes).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&staging);
    })?;
    swap(&built_root, id, &staging).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&staging);
    })?;
    Ok(report)
}

/// Writes the whole layer into `staging`; nothing outside `staging` changes.
fn write_layer(
    store: &ContentStore,
    id: &str,
    source: &mut ModSource,
    staging: &Path,
    manifest: &[u8],
) -> Result<BuildReport> {
    /// Who made a resource of the layer.
    struct Taken {
        rel: String,
        derived: bool,
        digest: blake3::Hash,
    }
    let mut writer = ContentWriter::new(staging)?;
    let ctx = Context::new(store);
    let mut sources: Vec<SourceHash> = Vec::new();
    let mut outputs: Vec<(String, &'static str)> = Vec::new();
    let mut taken: HashMap<String, Taken> = HashMap::new();
    let (files, is_zip) = (source.files().to_vec(), source.is_zip());
    let listed: HashSet<&str> = files.iter().map(String::as_str).collect();
    let source = RefCell::new(&mut *source);
    // The other files of the mod a converter may read (a model's `.bin`, images): only what the mod lists.
    let beside = |path: &str| -> Result<Vec<u8>> {
        if !listed.contains(path) {
            return Err(reject(format!("`{path}` does not exist in the mod")));
        }
        source.borrow_mut().read(path)
    };
    // A mod that replaces OSAKA is read first: its garments are told from skeletons by that body's joints. An error
    // here is left to the main loop, which reports it against the file.
    if let Some(rel) = files.iter().find(|rel| is_osaka_model(rel))
        && let Ok(bytes) = source.borrow_mut().read(rel)
        && let Ok((route, stem, ext)) = route(rel)
        && let Ok(produced) = (route.convert)(Input { dir: route.dir, stem, ext, bytes, ctx: &ctx, files: &beside })
        && let Some(model) = produced.first().and_then(|o| decode_glb_model("OSAKA", &o.bytes).ok())
    {
        ctx.set_osaka(&model);
    }
    for rel in &files {
        let bytes = source.borrow_mut().read(rel)?;
        if !is_zip {
            sources.push(SourceHash { path: rel.clone(), blake3: blake3::hash(&bytes).to_hex().to_string() });
        }
        if rel == MANIFEST_FILE || is_documentation(rel) {
            continue;
        }
        let (route, stem, ext) = route(rel)?;
        let produced = (route.convert)(Input { dir: route.dir, stem, ext, bytes, ctx: &ctx, files: &beside }).map_err(
            |e| match e {
                ImportError::Mod(message) => ImportError::Mod(format!("{rel}: {message}")),
                other => other,
            },
        )?;
        for output in produced {
            let digest = blake3::hash(&output.bytes);
            match taken.get(&output.logical.to_ascii_lowercase()) {
                Some(first) if first.derived && output.derived && first.digest == digest => continue,
                Some(first) => {
                    return Err(reject(format!(
                        "{} and {rel} produce the same resource `{}`",
                        first.rel, output.logical
                    )));
                }
                None => {}
            }
            taken.insert(
                output.logical.to_ascii_lowercase(),
                Taken { rel: rel.clone(), derived: output.derived, digest },
            );
            writer.put(&output.logical, output.ext, &output.bytes)?;
            outputs.push((output.logical, output.ext));
        }
    }
    validate_models(store, staging, &outputs)?;
    let source = source.into_inner();

    if source.is_zip() {
        let blake3 = openosaka_content::hash_file(source.path())
            .map_err(|e| reject(format!("{}: {e}", source.path().display())))?;
        sources.push(SourceHash { path: format!("{id}.zip"), blake3 });
    }
    std::fs::write(staging.join(MANIFEST_FILE), manifest)?;
    let listed = sources.iter().map(|s| SourceFile { path: s.path.clone(), blake3: s.blake3.clone() }).collect();
    writer.finish(listed, Vec::new())?;
    BuildRecord { api: super::manifest::MOD_API, importer: env!("CARGO_PKG_VERSION").to_owned(), sources }
        .write(staging)
        .map_err(|e| reject(format!("build.toml: {e}")))?;

    let mut resources: Vec<String> = outputs.into_iter().map(|(logical, _)| logical).collect();
    resources.sort();
    let mut warnings = store.warnings().to_vec();
    if resources.is_empty() {
        warnings.push(format!("mod `{id}` contains only {MANIFEST_FILE}: no resources to convert"));
    }
    Ok(BuildReport { id: id.to_owned(), resources, warnings })
}

/// Replaces `.built/<id>` by `staging`; if the second rename fails the previous layer is put back.
fn swap(built_root: &Path, id: &str, staging: &Path) -> Result<()> {
    let target = built_root.join(id);
    if target.symlink_metadata().is_err() {
        std::fs::rename(staging, &target)?;
        return Ok(());
    }
    let old = built_root.join(format!(".old-{id}"));
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(&target, &old)?;
    if let Err(e) = std::fs::rename(staging, &target) {
        let _ = std::fs::rename(&old, &target);
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// The model-level files a mod provides for one model, as logical names.
#[derive(Default)]
struct Touched {
    /// The model's name as the mod spells it.
    name: String,
    full: Option<String>,
    meshes: Option<String>,
    materials: Option<String>,
}

/// Models the mod replaces or patches, merged the way the runtime merges them (earlier layers first), and checked
/// against the model contract. Garments (models without a skeleton of their own) must only name bones that OSAKA, as
/// merged by this mod, or the garment itself has.
fn validate_models(store: &ContentStore, dir: &Path, outputs: &[(String, &'static str)]) -> Result<()> {
    let mut touched: BTreeMap<String, Touched> = BTreeMap::new();
    let mut textures: HashSet<String> = HashSet::new();
    for (logical, _) in outputs {
        if let Some(texture) = logical.strip_prefix("textures/") {
            textures.insert(texture.to_ascii_lowercase());
        }
        let Some(rest) = logical.strip_prefix("models/") else { continue };
        let (model, slot): (&str, fn(&mut Touched) -> &mut Option<String>) = if ends_with_ci(rest, ".meshes") {
            (&rest[..rest.len() - ".meshes".len()], |t| &mut t.meshes)
        } else if ends_with_ci(rest, ".materials") {
            (&rest[..rest.len() - ".materials".len()], |t| &mut t.materials)
        } else {
            (rest, |t| &mut t.full)
        };
        let entry = touched.entry(model.to_ascii_lowercase()).or_default();
        if entry.name.is_empty() {
            model.clone_into(&mut entry.name);
        }
        *slot(entry) = Some(logical.clone());
    }
    let texture_exists = |name: &str| {
        textures.contains(&name.to_ascii_lowercase()) || store.origin(&format!("textures/{name}")).is_some()
    };

    let mut osaka_bones: Option<HashSet<String>> = None;
    let mut keys: Vec<&String> = touched.keys().collect();
    keys.sort_by_key(|key| key.as_str() != "osaka");
    for key in keys {
        let spec = &touched[key];
        let model = assemble(store, dir, &texture_exists, spec)
            .map_err(|why| reject(format!("models/{}: {why}", spec.name)))?;
        if key == "osaka" {
            osaka_bones = Some(model.transforms.iter().map(|t| t.name.clone()).collect());
        }
        let own_skeleton = model.transforms.iter().any(|t| t.bind_tail.is_some());
        if own_skeleton || model.materials.iter().all(|m| m.bone_names.is_empty()) {
            continue;
        }
        if osaka_bones.is_none() {
            let osaka = store
                .load_model("OSAKA")
                .map_err(|e| reject(format!("models/{}: could not load OSAKA to check bones: {e}", spec.name)))?;
            osaka_bones = Some(osaka.transforms.iter().map(|t| t.name.clone()).collect());
        }
        let known = osaka_bones.as_ref();
        for material in &model.materials {
            let missing = material.bone_names.iter().find(|bone| {
                !known.is_some_and(|osaka| osaka.contains(bone.as_str()))
                    && !model.transforms.iter().any(|t| &t.name == *bone)
            });
            if let Some(bone) = missing {
                return Err(reject(format!(
                    "models/{}: material `{}` uses bone `{bone}`, which is absent from OSAKA and the model itself",
                    spec.name, material.name
                )));
            }
        }
    }
    Ok(())
}

/// `models/OSAKA.glb|gltf`, the whole actor (not a mesh patch), in any case and folder.
fn is_osaka_model(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.strip_prefix("models/").is_some_and(|rest| {
        let name = rest.rsplit('/').next().unwrap_or(rest);
        name == "osaka.glb" || name == "osaka.gltf"
    })
}

/// The model as the runtime would load it with this mod on top, checked against the contract.
fn assemble(
    store: &ContentStore,
    dir: &Path,
    texture_exists: &dyn Fn(&str) -> bool,
    spec: &Touched,
) -> std::result::Result<ModelAsset, String> {
    let read = |logical: &str, ext: &str| {
        std::fs::read(dir.join(format!("{logical}.{ext}"))).map_err(|e| format!("{logical}.{ext}: {e}"))
    };
    let require = |logical: &str| {
        if texture_exists(logical) {
            Ok(())
        } else {
            Err(format!("texture `textures/{logical}` is missing from the mod and all earlier layers"))
        }
    };
    let mut model = match &spec.full {
        Some(logical) => decode_glb_model(&spec.name, &read(logical, "glb")?).map_err(|e| e.to_string())?,
        None => store.load_model(&spec.name).map_err(|e| match e {
            ContentError::Missing(_) => {
                format!("the mod modifies `{}`, which is absent from base content and all earlier mods", spec.name)
            }
            other => format!("cannot load the model from earlier layers: {other}"),
        })?,
    };
    if let Some(logical) = &spec.meshes {
        let patch =
            decode_glb_model(&format!("{}.meshes", model.name), &read(logical, "glb")?).map_err(|e| e.to_string())?;
        let known = model.textures.len();
        apply_mesh_patch(&mut model, &patch).map_err(|e| e.to_string())?;
        for name in model.textures[known..].iter().filter_map(|record| record.logical.as_deref()) {
            require(name)?;
        }
    }
    if let Some(logical) = &spec.materials {
        let text = String::from_utf8(read(logical, "toml")?).map_err(|e| e.to_string())?;
        let patches = MaterialPatch::parse(&text).map_err(|e| e.to_string())?;
        for name in patches.iter().filter_map(MaterialPatch::texture_logical) {
            require(name)?;
        }
        apply_material_patches(&mut model, &patches).map_err(|e| e.to_string())?;
    }
    validate_model(&model).map_err(|e| e.to_string())?;
    if spec.name.eq_ignore_ascii_case("OSAKA") {
        validate_osaka_model(&model).map_err(|e| e.to_string())?;
    }
    Ok(model)
}
