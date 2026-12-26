//! `mod build`: converts a mod source into the layer `mods/.built/<id>` the runtime reads (`content.toml`, the
//! resources, a verbatim `mod.toml` and a `build.toml` with the hash of every source file), then checks the result
//! against what the earlier layers already provide.
//!
//! The layer is staged in `mods/.transactions/<id>-<n>/built` and renamed into place only when everything passed,
//! so a failing rebuild keeps the previous layer.

use super::anim_in::{convert_nodes, has_exact_tracks};
use super::clip::{Project, ProjectNodes, compile};
use super::install::{LIMITS, ModSource};
use super::levels::CLIPPED_RUN;
use super::lint;
use super::merged::{ends_with_ci, validate_models};
use super::model_in::convert_bytes;
use super::sound_in::convert_sound_bytes;
use super::texture_in::convert_texture_bytes;
use super::{order, places_in, reject, rules_in, shader_in, transaction};
use crate::anim::{PLAIN_NODE_TARGET, SKIN_JOINT_TARGET};
use crate::{ContentWriter, ImportError, Result, SourceFile};
use openosaka_content::anim::decode_glb_anim;
use openosaka_content::model::decode_glb_model;
use openosaka_content::mods::{
    MAX_DECORATION_BYTES, MAX_DECORATIONS, ModManifest, parse_decoration, validate_decoration_clip,
    validate_decoration_textures, validate_rigid_model,
};
use openosaka_content::patch::{MaterialPatch, RigPatch};
use openosaka_content::{
    BUILD_API, BuildRecord, ContentError, ContentStore, MANIFEST_FILE, ModelAsset, PLACES_FILE, Places, SourceHash,
};
use openosaka_core::fs::replace_dir;
use openosaka_rules::Ruleset;
use openosaka_sim::{Tables, controller::has_inconsistent_game_clip_periods};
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

/// Record tags of one catalog model, or why it could not be loaded.
#[derive(Debug)]
struct CatalogTags<'a> {
    model: &'a str,
    tags: std::result::Result<HashMap<String, u32>, String>,
}

/// What a converter may need besides its own file: the content the mod is built on top of.
pub(super) struct Context<'a> {
    store: &'a ContentStore,
    tables: &'a Tables<'a>,
    nodes: OnceCell<Vec<CatalogTags<'a>>>,
    groups: OnceCell<Vec<&'a str>>,
    /// The transform names of OSAKA as the mod will see it: the mod's own `models/OSAKA` when it brings one
    /// ([`Context::set_osaka`]), else the base's, loaded on first use.
    osaka: OnceCell<HashSet<String>>,
    /// The joints the mod's rig patch gives OSAKA, which its garments bind besides those of [`Context::osaka`].
    rig_joints: HashSet<String>,
    /// The record tag of every node the mod's rig patches add, for the clips that drive them.
    rig_nodes: HashMap<String, u32>,
    /// What a converter found wrong in a file without refusing it, for the build's warnings.
    warnings: RefCell<Vec<String>>,
    /// The mod's places, its files and the elements of its props, which its clip files name.
    places: Places,
    files: Vec<String>,
    elements: Vec<String>,
    /// The mod's own OSAKA, converted.
    actor: OnceCell<ModelAsset>,
    /// What its models and rig patches add, read for its first clip file.
    clip_nodes: OnceCell<ProjectNodes>,
}

impl<'a> Context<'a> {
    pub(super) fn new(store: &'a ContentStore, tables: &'a Tables<'a>) -> Self {
        Self {
            store,
            tables,
            nodes: OnceCell::new(),
            groups: OnceCell::new(),
            osaka: OnceCell::new(),
            rig_joints: HashSet::new(),
            rig_nodes: HashMap::new(),
            warnings: RefCell::default(),
            places: Places::default(),
            files: Vec::new(),
            elements: Vec::new(),
            actor: OnceCell::new(),
            clip_nodes: OnceCell::new(),
        }
    }

    /// Takes in the nodes the mod's rig patch of `model` adds.
    fn add_rig(&mut self, model: &str, rig: &RigPatch) {
        let osaka = model.eq_ignore_ascii_case("OSAKA");
        for joint in rig.joint_names() {
            if osaka {
                self.rig_joints.insert(joint.to_owned());
            }
            self.rig_nodes.insert(joint.to_owned(), SKIN_JOINT_TARGET);
        }
        for mesh in rig.mesh_names() {
            self.rig_nodes.insert(mesh.to_owned(), PLAIN_NODE_TARGET);
        }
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
        Ok(self.osaka.get().is_some_and(|osaka| names.iter().all(|n| osaka.contains(n) || self.rig_joints.contains(n))))
    }

    /// The mod replaces OSAKA: its garments are checked against that skeleton. Only the first call counts.
    fn set_osaka(&self, model: &ModelAsset) {
        let _ = self.osaka.set(model.transforms.iter().map(|t| t.name.clone()).collect());
    }

    /// Loads the record tags of the present catalog models, in the runtime's lookup order. Only a broken OSAKA fails
    /// here; any other broken model fails just the animation target it could have owned ([`Context::record_tag`]).
    fn prepare_node_tags(&self) -> Result<&[CatalogTags<'a>]> {
        if let Some(catalog) = self.nodes.get() {
            return Ok(catalog);
        }
        let available: HashSet<String> =
            self.store.list_prefix("models/").into_iter().map(str::to_ascii_lowercase).collect();
        let mut catalog = Vec::new();
        let props = self.tables.ruleset().tables().catalog.props.iter().map(|prop| prop.model.as_str());
        for model in crate::model_names().into_iter().chain(props) {
            if !available.contains(&format!("models/{model}").to_ascii_lowercase()) {
                continue;
            }
            let tags = match self.store.load_model(model) {
                Ok(asset) => {
                    let mut table = HashMap::new();
                    for transform in &asset.transforms {
                        table.entry(transform.name.clone()).or_insert(if transform.bind_tail.is_some() {
                            SKIN_JOINT_TARGET
                        } else {
                            PLAIN_NODE_TARGET
                        });
                    }
                    Ok(table)
                }
                Err(error) if model == "OSAKA" => {
                    return Err(reject(format!("could not load model `{model}` for animation targets: {error}")));
                }
                Err(error) => Err(error.to_string()),
            };
            catalog.push(CatalogTags { model, tags });
        }
        Ok(self.nodes.get_or_init(|| catalog))
    }

    /// Record tag (11 for a skin joint, else 4) of this transform: that of the node a rig patch of the mod adds, else of
    /// the first catalog model that has it, `None` when none does. A broken model is skipped, unless the name is found
    /// nowhere else: then it might have been the owner.
    pub(super) fn record_tag(&self, name: &str) -> Result<Option<u32>> {
        // A prop's element is no node of a model; a clip shows and hides the prop through it.
        if self.tables.ruleset().tables().catalog.props.iter().any(|prop| prop.element == name) {
            return Ok(Some(PLAIN_NODE_TARGET));
        }
        if let Some(&tag) = self.rig_nodes.get(name) {
            return Ok(Some(tag));
        }
        let mut broken = None;
        for entry in self.prepare_node_tags()? {
            match &entry.tags {
                Ok(table) => {
                    if let Some(tag) = table.get(name) {
                        return Ok(Some(*tag));
                    }
                }
                Err(error) => broken = broken.or(Some((entry.model, error))),
            }
        }
        match broken {
            Some((model, error)) => Err(reject(format!(
                "animation target `{name}` is in no loadable model, and model `{model}` could not be loaded: {error}"
            ))),
            None => Ok(None),
        }
    }

    /// The spelling the content already uses for the clip `anims/<stem>` (the base's wins, as everywhere), else the
    /// modder's. The runtime asks for a clip by that spelling and `OPENOSAKA_scalar_tracks.group` must equal it.
    fn group(&self, stem: &str) -> String {
        let wanted = format!("anims/{stem}");
        self.groups
            .get_or_init(|| self.store.list_prefix("anims/"))
            .iter()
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
    Route { dir: "models", exts: &["toml"], convert: model_toml },
    Route { dir: "models", exts: MODEL_COMPANIONS, convert: model_companion },
    Route { dir: "decor", exts: &["toml"], convert: decoration_file },
    Route { dir: rules_in::DIR, exts: &["luau"], convert: rule_file },
    Route { dir: "anims", exts: &["glb"], convert: anim_glb },
    Route { dir: "anims", exts: &["json"], convert: anim_json },
    Route { dir: "textures", exts: TEXTURE_EXTS, convert: texture_file },
    Route { dir: "ui", exts: TEXTURE_EXTS, convert: texture_file },
    Route { dir: "sounds", exts: &["opus", "wav"], convert: sound_file },
    Route { dir: shader_in::DIR, exts: &["wgsl"], convert: shader_file },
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
        "rules" => "rules are Luau text: `rules/<name>.luau`",
        shader_in::DIR => "shaders are WGSL text: `shaders/<mod>--<slug>.wgsl`",
        _ => "place the file under models/, anims/, textures/, ui/, sounds/, rules/ or shaders/",
    }
}

/// Documentation a modder keeps at the mod root, and the clip files compiled into `anims/`: part of the source hash,
/// never converted or listed.
fn is_documentation(rel: &str) -> bool {
    if rel.contains('/') {
        return false;
    }
    let lower = rel.to_ascii_lowercase();
    ["readme", "license", "credits"].iter().any(|prefix| lower.starts_with(prefix))
        || lower.ends_with(".md")
        || lower.ends_with(".txt")
        || lower.ends_with(".clip.json")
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
            "{rel}: unrecognized file (accepted: {MANIFEST_FILE}, {PLACES_FILE}, {}); {}",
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

pub(super) fn content_error(e: ContentError) -> ImportError {
    ImportError::Mod(e.to_string())
}

/// Matches a derived source path while accepting any ASCII case for its extension.
fn source_extension(path: &str, stem: &str, extension: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(actual, ext)| actual == stem && ext.eq_ignore_ascii_case(extension))
}

fn same(input: Input, ext: &'static str) -> Vec<Output> {
    vec![Output { logical: format!("{}/{}", input.dir, input.stem), ext, bytes: input.bytes, derived: false }]
}
fn decoration_file(input: Input) -> Result<Vec<Output>> {
    Ok(same(input, "toml"))
}

fn rule_file(input: Input) -> Result<Vec<Output>> {
    Ok(same(input, "luau"))
}

fn shader_file(mut input: Input) -> Result<Vec<Output>> {
    let text = String::from_utf8(std::mem::take(&mut input.bytes)).map_err(|_| reject("not UTF-8"))?;
    input.bytes = places_in::into_shader(text, &input.ctx.places).into_bytes();
    shader_in::check_text(&input.stem, &input.bytes)?;
    Ok(same(input, "wgsl"))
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
    if ends_with_ci(&input.stem, ".rig") {
        return Err(reject("a rig patch is TOML: `<MODEL>.rig.toml`"));
    }
    let read = |rel: &str| (input.files)(&format!("{beside}{rel}"));
    let model_name = if input.stem.starts_with("openosaka-mod/") { input.stem.as_str() } else { name };
    let converted =
        convert_bytes(model_name, &input.ext, &input.bytes, &read, &|names| input.ctx.are_osaka_joints(names))?;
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

/// `models/<M>.materials.toml` and `models/<M>.rig.toml`: the only TOML a model directory takes.
fn model_toml(input: Input) -> Result<Vec<Output>> {
    let of_a_model = |suffix: &str| ends_with_ci(&input.stem, suffix) && input.stem.len() > suffix.len();
    let text = std::str::from_utf8(&input.bytes).map_err(|_| reject("not UTF-8"));
    if of_a_model(".materials") {
        MaterialPatch::parse(text?).map_err(content_error)?;
    } else if of_a_model(".rig") {
        RigPatch::parse(text?).map_err(content_error)?;
    } else {
        return Err(reject(
            "under models/, only `<MODEL>.materials.toml` and `<MODEL>.rig.toml` are accepted among .toml files",
        ));
    }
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
        input.ctx.prepare_node_tags()?;
        Some(convert_nodes(&group, &input.bytes, &|name| input.ctx.record_tag(name))?)
    };
    let bytes = converted.unwrap_or(input.bytes);
    clip_output(input.ctx, input.dir, &input.stem, &group, bytes)
}

/// `anims/<Clip>.json`: a clip file compiled as `mod clip compile` compiles it, with the mod's own places, sounds,
/// props and models (see `clip`).
fn anim_json(input: Input<'_>) -> Result<Vec<Output>> {
    let ctx = input.ctx;
    let group = ctx.group(&input.stem);
    let source = serde_json::from_slice(&input.bytes).map_err(|e| reject(e.to_string()))?;
    let nodes = match ctx.clip_nodes.get() {
        Some(nodes) => nodes,
        None => {
            let nodes = ProjectNodes::read(&ctx.files, input.files, ctx.elements.iter().cloned())?;
            ctx.clip_nodes.get_or_init(|| nodes)
        }
    };
    let project = Project { nodes, places: &ctx.places, actor: ctx.actor.get(), files: &ctx.files, read: input.files };
    let compiled = compile(&source, &group, ctx.store, ctx, Some(&project))?;
    let shown = |note| format!("`anims/{}.json`: {note}", input.stem);
    ctx.warnings.borrow_mut().extend(compiled.notes.iter().map(shown));
    clip_output(ctx, input.dir, &input.stem, &group, compiled.bytes)
}

/// The resource of a clip in the game's format, checked with the runtime's loader.
fn clip_output(ctx: &Context<'_>, dir: &str, stem: &str, group: &str, bytes: Vec<u8>) -> Result<Vec<Output>> {
    let clip = decode_glb_anim(group, &bytes).map_err(content_error)?;
    if has_inconsistent_game_clip_periods(ctx.tables, &clip) {
        return Err(reject(format!("anims/{group}: scalar tracks have inconsistent frame periods")));
    }
    Ok(vec![Output { logical: format!("{dir}/{stem}"), ext: "glb", bytes, derived: false }])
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
    let converted = convert_sound_bytes(&logical, &input.ext, input.bytes)?;
    if converted.clipped > CLIPPED_RUN {
        input.ctx.warnings.borrow_mut().push(format!(
            "`{logical}`: clips: the source stays flat at full scale for {} samples; lower its level and export it again",
            converted.clipped
        ));
    }
    Ok(vec![Output { logical, ext: "opus", bytes: converted.opus, derived: false }])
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
        if name.starts_with('.') || name == openosaka_content::ORDER_FILE {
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
    let _lock = transaction::lock(mods_dir)?;
    let Installed { mods: mut found, warnings } = installed(mods_dir)?;
    let listed = order::read(mods_dir)?;
    if let Some(id) = id {
        if !openosaka_content::is_valid_slug(id) {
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
    found.sort_by_key(|(id, _)| listed.iter().position(|listed| listed == id).unwrap_or(usize::MAX));
    let mut outcome = BuildOutcome { warnings, ..BuildOutcome::default() };
    for (id, path) in found {
        let built = if openosaka_content::is_valid_slug(&id) {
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
pub(super) fn in_mod(id: &str, error: ImportError) -> ImportError {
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
    let transaction = transaction::allocate(mods_dir, ".transactions", id)?;
    let staging = transaction.join("built");
    let result = (|| {
        let mut report = convert_to(content_dir, mods_dir, id, source, &staging)?;
        let dest = transaction::check_built(mods_dir, id, true)?;
        let previous = transaction.join("previous-built");
        if let Some(error) = replace_dir(&staging, &dest, &previous)?.leftover_backup {
            report.warnings.push(format!("could not remove previous layer {}: {error}", previous.display()));
        }
        Ok(report)
    })()
    .map_err(|e| in_mod(id, e));
    if !transaction.join("previous-built").exists() {
        let _ = std::fs::remove_dir_all(&transaction);
    }
    result
}

pub(super) fn convert_to(
    content_dir: &Path,
    mods_dir: &Path,
    id: &str,
    source: &mut ModSource,
    staging: &Path,
) -> Result<BuildReport> {
    let (manifest, manifest_bytes) = source.manifest()?;
    if manifest.id != id {
        return Err(reject(format!("the {MANIFEST_FILE} ID (`{}`) does not match `{id}`", manifest.id)));
    }
    let opened = ContentStore::open_before(content_dir, mods_dir, id)
        .map_err(|e| reject(format!("base content at {}: {e}; run `openosaka import` first", content_dir.display())))?;
    let resolution = openosaka_rules::resolve(&opened).map_err(|error| reject(error.to_string()))?;
    let store = resolution.content(&opened);
    manifest.check_requirements(store.mods()).map_err(|e| reject(e.to_string()))?;
    // The declarations of a mod are checked against the built-in tables: the types of the plain tables are not open to
    // mods, so no earlier layer can have changed them.
    let tables = Tables::of(Ruleset::builtin());
    write_layer(store, &opened, &tables, (&manifest, &manifest_bytes), source, staging)
}

/// `error` naming the file it is about.
fn in_file(rel: &str, error: ImportError) -> ImportError {
    match error {
        ImportError::Mod(message) => ImportError::Mod(format!("{rel}: {message}")),
        other => other,
    }
}

/// Writes the whole layer into `staging`; nothing outside `staging` changes.
fn write_layer(
    store: &ContentStore,
    opened: &ContentStore,
    tables: &Tables<'_>,
    (info, manifest): (&ModManifest, &[u8]),
    source: &mut ModSource,
    staging: &Path,
) -> Result<BuildReport> {
    let id = info.id.as_str();
    /// Who made a resource of the layer.
    struct Taken {
        rel: String,
        derived: bool,
        digest: blake3::Hash,
    }
    let mut writer = ContentWriter::new(staging)?;
    let (mut files, is_zip) = (source.files().to_vec(), source.is_zip());
    let mut ctx = Context::new(store, tables);
    ctx.places = places_in::read(&files, source)?;
    let mut sources: Vec<SourceHash> = Vec::new();
    let mut outputs: Vec<(String, &'static str)> = Vec::new();
    let mut taken: HashMap<String, Taken> = HashMap::new();
    let listed: HashSet<String> = files.iter().cloned().collect();
    let mut decorations = BTreeMap::new();
    // The declarations of the decorations as the layer holds them.
    let mut placed = HashMap::new();
    let mut model_paths = HashSet::new();
    let mut clip_models = HashMap::new();
    for rel in files.iter().filter(|rel| rel.starts_with("decor/")) {
        let slug = rel
            .strip_prefix("decor/")
            .and_then(|s| s.rsplit_once('.'))
            .filter(|(slug, ext)| !slug.contains('/') && ext.eq_ignore_ascii_case("toml"))
            .map(|(slug, _)| slug)
            .ok_or_else(|| reject(format!("{rel}: expected decor/<slug>.toml")))?;
        if decorations.len() >= MAX_DECORATIONS {
            return Err(reject(format!("{rel}: a pack may contain at most {MAX_DECORATIONS} decorations")));
        }
        let bytes = source.read(rel)?;
        if bytes.len() > MAX_DECORATION_BYTES {
            return Err(reject(format!("{rel}: declaration exceeds {MAX_DECORATION_BYTES} bytes")));
        }
        let text = String::from_utf8(bytes).map_err(|_| reject(format!("{rel}: not UTF-8")))?;
        let text = places_in::into_decoration(text, &ctx.places).map_err(|e| in_file(rel, e))?;
        let decor = parse_decoration(id, slug, &text).map_err(|e| reject(format!("{rel}: {e}")))?;
        let model_stem = format!("models/{}", decor.model);
        let models: Vec<_> = files
            .iter()
            .filter(|path| source_extension(path, &model_stem, "glb") || source_extension(path, &model_stem, "gltf"))
            .collect();
        if models.len() != 1 {
            return Err(reject(format!("{rel}: expected exactly one companion model {model_stem}.glb or .gltf")));
        }
        model_paths.insert(models[0].clone());
        if let Some(cycle) = &decor.animation {
            for variant in &cycle.variants {
                let stem = format!("anims/{}", variant.clip);
                let clips: Vec<_> = files.iter().filter(|path| source_extension(path, &stem, "glb")).collect();
                if clips.len() != 1 {
                    return Err(reject(format!(
                        "{rel}: expected exactly one animation {stem}.glb for {}",
                        decor.model
                    )));
                }
                clip_models.insert(clips[0].clone(), decor.model.clone());
            }
        }
        decorations.insert(slug.to_owned(), decor);
        placed.insert(slug.to_owned(), text.into_bytes());
    }
    for rel in &files {
        for prefix in ["models/openosaka-mod/", "anims/openosaka-mod/", "textures/openosaka-mod/"] {
            if rel.to_ascii_lowercase().starts_with(prefix) {
                let owned = decorations.values().any(|decor| {
                    model_paths.contains(rel)
                        || clip_models.contains_key(rel)
                        || (prefix == "textures/openosaka-mod/"
                            && rel.starts_with(&format!("textures/{}/", decor.model)))
                        || (prefix == "models/openosaka-mod/"
                            && decor
                                .model
                                .rsplit_once('/')
                                .is_some_and(|(parent, _)| rel.starts_with(&format!("models/{parent}/")))
                            && rel.rsplit_once('.').is_some_and(|(_, ext)| {
                                MODEL_COMPANIONS.iter().any(|candidate| ext.eq_ignore_ascii_case(candidate))
                            }))
                });
                if !owned {
                    return Err(reject(format!("{rel}: private resource has no matching decoration in this pack")));
                }
            }
        }
    }
    shader_in::check_names(id, &files)?;
    let ruleset = rules_in::check(rules_in::unread(info, ctx.places.clone()), &files, source, store, opened)?;
    // The nodes a rig patch adds are known before a model or a clip that names them is converted. A patch that does not
    // read is left to the main loop, which reports it against the file.
    for rel in &files {
        if let Some(model) = rig_patch_model(rel)
            && let Ok(bytes) = source.read(rel)
            && let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(rig) = RigPatch::parse(text)
        {
            ctx.add_rig(model, &rig);
        }
    }
    ctx.files.clone_from(&files);
    let props = ruleset.iter().flat_map(|rules| &rules.tables().catalog.props);
    ctx.elements = props.map(|prop| prop.element.clone()).collect();
    // Decoration clips read their companion model back from staging, so convert those models first.
    files.sort_by_key(|rel| usize::from(rel.starts_with("anims/openosaka-mod/")));
    let source = RefCell::new(&mut *source);
    // The other files of the mod a converter may read (a model's `.bin`, images): only what the mod lists.
    let beside = |path: &str| -> Result<Vec<u8>> {
        if !listed.contains(path) {
            return Err(reject(format!("`{path}` does not exist in the mod")));
        }
        source.borrow_mut().read(path)
    };
    // A mod that replaces OSAKA is read first: its garments are told from skeletons by that body's joints. An error
    // here is left to the main loop, which reports it against the file. Converting it encodes its textures, so the
    // loop takes this conversion instead of making it again.
    let mut osaka = None;
    if let Some(rel) = files.iter().find(|rel| is_osaka_model(rel))
        && let Ok(bytes) = source.borrow_mut().read(rel)
        && let Ok((route, stem, ext)) = route(rel)
        && let read = blake3::hash(&bytes)
        && let Ok(produced) = (route.convert)(Input { dir: route.dir, stem, ext, bytes, ctx: &ctx, files: &beside })
    {
        if let Some(model) = produced.first().and_then(|o| decode_glb_model("OSAKA", &o.bytes).ok()) {
            ctx.set_osaka(&model);
            let _ = ctx.actor.set(model);
        }
        osaka = Some((rel, read, produced));
    }
    for rel in &files {
        let bytes = source.borrow_mut().read(rel)?;
        if !is_zip {
            sources.push(SourceHash { path: rel.clone(), blake3: blake3::hash(&bytes).to_hex().to_string() });
        }
        if rel == MANIFEST_FILE || is_documentation(rel) {
            continue;
        }
        if rel == PLACES_FILE {
            let logical = format!("places/{id}");
            writer.put(&logical, "toml", &bytes)?;
            outputs.push((logical, "toml"));
            continue;
        }
        let (route, stem, ext) = route(rel)?;
        // A file written again since the early read is converted again: the layer must match the hash recorded for it.
        let produced = if let Some((.., produced)) =
            osaka.take_if(|(converted, read, _)| *converted == rel && *read == blake3::hash(&bytes))
        {
            produced
        } else if let Some(model_name) = clip_models.get(rel) {
            let model_path = staging.join(format!("models/{model_name}.glb"));
            let model_bytes =
                std::fs::read(&model_path).map_err(|e| reject(format!("{rel}: companion {model_name}: {e}")))?;
            let model = decode_glb_model(model_name, &model_bytes).map_err(content_error)?;
            let group = stem.clone();
            let converted = if has_exact_tracks(&bytes)? {
                bytes
            } else {
                convert_nodes(&group, &bytes, &|name| {
                    Ok(model
                        .transforms
                        .iter()
                        .find(|t| t.name == name)
                        .map(|t| if t.bind_tail.is_some() { SKIN_JOINT_TARGET } else { PLAIN_NODE_TARGET }))
                })?
            };
            let clip = decode_glb_anim(&group, &converted).map_err(content_error)?;
            validate_decoration_clip(&model, &clip).map_err(|e| reject(format!("{rel}: target {model_name}: {e}")))?;
            vec![Output { logical: format!("anims/{group}"), ext: "glb", bytes: converted, derived: false }]
        } else if route.dir == rules_in::DIR {
            vec![Output { logical: format!("{}/{id}/{stem}", route.dir), ext: "luau", bytes, derived: false }]
        } else if route.dir == "decor" {
            let bytes = placed.remove(&stem).unwrap_or(bytes);
            vec![Output { logical: format!("{}/{id}/{stem}", route.dir), ext: "toml", bytes, derived: false }]
        } else {
            (route.convert)(Input { dir: route.dir, stem, ext, bytes, ctx: &ctx, files: &beside })
                .map_err(|e| in_file(rel, e))?
        };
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
    let models = validate_models(store, staging, &outputs)?;
    // A mod without rules can still replace a model the built-in rules name.
    let effective = ruleset.as_ref().unwrap_or_else(|| Ruleset::builtin());
    let assets = rules_in::Staged::new(id, store, effective, &models, &outputs, staging, &decorations);
    if let Some(ruleset) = &ruleset {
        for timed in ruleset.timed_frames() {
            let logical = format!("anims/{}", timed.clip);
            if outputs.iter().any(|(name, _)| name.eq_ignore_ascii_case(&logical)) && !timed.fits(&assets) {
                return Err(reject(format!("rules: {}", timed.problem())));
            }
        }
    }
    if let Some(missing) = effective.missing_assets(&assets).into_iter().find(|missing| missing.owner == id) {
        return Err(reject(format!("rules: {}", missing.what)));
    }
    for (slug, decor) in &decorations {
        let file = staging.join(format!("models/{}.glb", decor.model));
        let model = decode_glb_model(&decor.model, &std::fs::read(&file)?).map_err(content_error)?;
        validate_rigid_model(&model).map_err(|e| reject(format!("decor/{slug}.toml: {}: {e}", file.display())))?;
        validate_decoration_textures(&model, &|texture| {
            taken.contains_key(&format!("textures/{texture}").to_ascii_lowercase())
        })
        .map_err(|e| reject(format!("decor/{slug}.toml: {}: {e}", file.display())))?;
    }
    let converter_warnings = ctx.warnings.take();
    let source = source.into_inner();

    if source.is_zip() {
        let blake3 = openosaka_content::hash_file(source.path())
            .map_err(|e| reject(format!("{}: {e}", source.path().display())))?;
        sources.push(SourceHash { path: format!("{id}.zip"), blake3 });
    }
    sources.sort_by(|a, b| a.path.cmp(&b.path));
    std::fs::write(staging.join(MANIFEST_FILE), manifest)?;
    let listed = sources.iter().map(|s| SourceFile { path: s.path.clone(), blake3: s.blake3.clone() }).collect();
    writer.finish(listed, Vec::new())?;
    let mut own: Vec<String> = converter_warnings.into_iter().map(|warning| format!("mod `{id}`: {warning}")).collect();
    own.extend(lint::warnings(&lint::Layer {
        id,
        store,
        ruleset: ruleset.as_ref().unwrap_or_else(|| Ruleset::builtin()),
        staging,
        outputs: &outputs,
        models: &models,
        decorations: &decorations,
    }));
    if outputs.is_empty() {
        own.push(format!("mod `{id}` contains only {MANIFEST_FILE}: no resources to convert"));
    }
    // The record keeps what concerns this mod; the store's warnings are about the whole set installed.
    let importer = env!("CARGO_PKG_VERSION").to_owned();
    BuildRecord { api: BUILD_API, importer, sources, warnings: own.clone() }
        .write(staging)
        .map_err(|e| reject(format!("build.toml: {e}")))?;
    let mut warnings = store.warnings().to_vec();
    warnings.append(&mut own);
    let mut resources: Vec<String> = outputs.into_iter().map(|(logical, _)| logical).collect();
    resources.sort();
    Ok(BuildReport { id: id.to_owned(), resources, warnings })
}

/// `<M>` when `rel` is `models/<M>.rig.toml`.
fn rig_patch_model(rel: &str) -> Option<&str> {
    let (stem, ext) = rel.strip_prefix("models/")?.rsplit_once('.')?;
    let model = stem.len().checked_sub(".rig".len()).filter(|&at| at > 0)?;
    (ext.eq_ignore_ascii_case("toml") && ends_with_ci(stem, ".rig")).then(|| &stem[..model])
}

/// `models/OSAKA.glb|gltf`, the whole actor (not a mesh patch), in any case and folder.
pub(super) fn is_osaka_model(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.strip_prefix("models/").is_some_and(|rest| {
        let name = rest.rsplit('/').next().unwrap_or(rest);
        name == "osaka.glb" || name == "osaka.gltf"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_catalog_model_is_not_silently_skipped_for_animation_targets() {
        let scratch = openosaka_testkit::Scratch::new("mod-animation-model-error");
        let mut writer = ContentWriter::new(&scratch.as_ref().join("base")).unwrap();
        writer.put("models/OSAKA", "glb", b"invalid model").unwrap();
        writer.finish(Vec::new(), Vec::new()).unwrap();
        let store = ContentStore::open(scratch.as_ref()).unwrap();
        let tables = Tables::of(Ruleset::builtin());
        let error = Context::new(&store, &tables).prepare_node_tags().unwrap_err();
        assert!(error.to_string().contains("OSAKA"));
    }
}
