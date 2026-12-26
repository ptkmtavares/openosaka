//! Clip files: a clip as a JSON file that a person edits, compiled into the `OPENOSAKA_scalar_tracks` GLB the game
//! reads, by `mod clip compile` or by `mod build` for a mod's `anims/<Clip>.json`.
//!
//! ```json
//! { "period": 120, "base": "osakaStand01@0",
//!   "poses": { "bow": { "spine1": { "rx": 30 } } },
//!   "body": [[0, "stand"], [30, "bow", "smooth"], [120, "stand", "smooth"]],
//!   "nodes": { "head": { "rx": [[0, 0], [30, 18], [120, 0]], "ry": -5 } },
//!   "textures": { "osaka_face": { "face": [[0, 1], [30, 1], [30, 3], [120, 3]] } } }
//! ```
//!
//! `nodes`, `textures` and `materials` give values: a number held for the whole period, or `[frame, value]` keys,
//! linear unless a key or the file says otherwise (`keys`), held before the first and after the last; two keys on one
//! frame make the value jump there. Rotations are written in degrees. `base` holds every other value the named clip has
//! at that frame. `poses` and `body` blend her whole body, `root` takes her through the room (`pose`), `hands` and
//! `feet` bend her limbs to reach something (`limbs`), `mouth` moves her mouth with a voice (`mouth`) and `effects`
//! plays bursts of particles (`effects`). `mod clip dump` writes a clip of the content as such a file.

mod dump;
mod effects;
mod keys;
mod limbs;
mod mouth;
mod pose;
mod rig;

pub use dump::{DumpedClip, dump_clip};

use super::anim_in::{Track, exact_glb, keyed_segments};
use super::build::{Context, is_osaka_model};
use super::install::{LIMITS, ModSource};
use super::model_in::convert_bytes;
use super::particles::Burst;
use super::sound_in::Pcm;
use super::wav_in::parse_wav;
use super::{generated, lint, places_in, reject, rules_in};
use crate::Result;
use crate::anim::{PLAIN_NODE_TARGET, ROTATION_FIRST, SKIN_JOINT_TARGET};
use keys::{Ease, Key, Keys, Reader, lower, tolerance};
use openosaka_content::anim::{ClipGroup, TargetKind, decode_glb_anim};
use openosaka_content::model::glb::parse_glb_chunks;
use openosaka_content::model::{ModelAsset, decode_glb_model};
use openosaka_content::patch::{RigPatch, apply_rig_patch};
use openosaka_content::sound::decode_opus_sound;
use openosaka_content::{ContentStore, MANIFEST_FILE, Places};
use openosaka_core::curve::CachedCurve;
use openosaka_rules::Resolution;
use rig::Rig;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;

/// What a compiled clip says wrote it; only such a file is overwritten by another compile.
const GENERATOR: &str = "openosaka mod clip compile";

/// `(kind, name, component)` of every value a clip file can drive, in the order a dump lists them. Source: the
/// component numbers of HGA controls.
const COMPONENTS: [(TargetKind, &str, u32); 17] = [
    (TargetKind::Node, "tx", 0),
    (TargetKind::Node, "ty", 1),
    (TargetKind::Node, "tz", 2),
    (TargetKind::Node, "rx", 3),
    (TargetKind::Node, "ry", 4),
    (TargetKind::Node, "rz", 5),
    (TargetKind::Node, "sx", 6),
    (TargetKind::Node, "sy", 7),
    (TargetKind::Node, "sz", 8),
    (TargetKind::Node, "visible", 13),
    (TargetKind::Texture, "face", 14),
    (TargetKind::Texture, "tu", 15),
    (TargetKind::Texture, "tv", 16),
    (TargetKind::Texture, "rw", 17),
    (TargetKind::Texture, "su", 18),
    (TargetKind::Texture, "sv", 19),
    (TargetKind::Material, "alpha", 20),
];

/// The names of components 0 to 8 of a node, which a pose gives.
const NODE_COMPONENTS: [&str; 9] = ["tx", "ty", "tz", "rx", "ry", "rz", "sx", "sy", "sz"];
/// The node that places her: the game scales it and clips move it through the room.
const ROOT: &str = "osakaRoot";
/// The texture whose frame selector is her face, and that component.
const FACE: (&str, u32) = ("osaka_face", 14);

/// Target type code of a texture control. Source: HGA control target type.
const TEXTURE_TARGET: u32 = 3;
/// Target type code of a material control. Source: HGA control target type.
const MATERIAL_TARGET: u32 = 1;

/// The file's section of each kind of target.
const SECTIONS: [(TargetKind, &str, &str); 3] = [
    (TargetKind::Node, "nodes", "node"),
    (TargetKind::Texture, "textures", "texture"),
    (TargetKind::Material, "materials", "material"),
];

/// Every key of a clip file.
const KEYS: [&str; 13] = [
    "period",
    "base",
    "ease",
    "poses",
    "body",
    "root",
    "hands",
    "feet",
    "mouth",
    "effects",
    "nodes",
    "textures",
    "materials",
];

/// The longest clip whose frames are walked one by one for `hands`, `feet` and `mouth`: ten minutes at 60 Hz.
const MAX_WALKED_FRAMES: f64 = 36_000.0;

/// What [`compile_clip`] wrote.
#[derive(Debug)]
pub struct CompiledClip {
    /// The clip name, the stem of the output file.
    pub clip: String,
    /// Its length in frames at 60 Hz.
    pub period: f32,
    /// Curves in the file.
    pub tracks: usize,
    /// Targets no model has, limbs that cannot reach their target, and why the names the clip's own mod adds could not
    /// be read.
    pub warnings: Vec<String>,
}

/// What a mod adds that its clips can name.
#[derive(Default)]
pub(super) struct ProjectNodes {
    /// The elements of its props, the nodes of its models and what its rig patches add.
    names: HashSet<String>,
    /// Those that are joints of a skin, which a track drives with another tag than a plain node.
    joints: HashSet<String>,
    /// Its rig patch of OSAKA.
    actor_rig: Option<RigPatch>,
}

impl ProjectNodes {
    /// Reads the models and rig patches among the `files` of a mod; `elements` are those of its props.
    pub(super) fn read(
        files: &[String],
        read: &dyn Fn(&str) -> Result<Vec<u8>>,
        elements: impl IntoIterator<Item = String>,
    ) -> Result<Self> {
        let mut nodes = Self { names: elements.into_iter().collect(), ..Self::default() };
        for rel in files {
            let Some((stem, extension)) = rel.strip_prefix("models/").and_then(|name| name.rsplit_once('.')) else {
                continue;
            };
            let json: Value = if extension.eq_ignore_ascii_case("glb") {
                parse_glb_chunks(rel, &read(rel)?).map_err(|e| reject(e.to_string()))?.0
            } else if extension.eq_ignore_ascii_case("gltf") {
                serde_json::from_slice(&read(rel)?).map_err(|e| reject(format!("{rel}: {e}")))?
            } else if extension.eq_ignore_ascii_case("toml")
                && let Some((model, "rig")) = stem.rsplit_once('.')
            {
                let text = String::from_utf8(read(rel)?).map_err(|_| reject(format!("{rel}: not UTF-8")))?;
                let rig = RigPatch::parse(&text).map_err(|e| reject(format!("{rel}: {e}")))?;
                nodes.names.extend(rig.joint_names().chain(rig.mesh_names()).map(str::to_owned));
                nodes.joints.extend(rig.joint_names().map(str::to_owned));
                if model.eq_ignore_ascii_case("OSAKA") {
                    nodes.actor_rig = Some(rig);
                }
                continue;
            } else if extension.eq_ignore_ascii_case("toml")
                && let Some((model, "particles")) = stem.rsplit_once('.')
            {
                let burst = Burst::parse(model.rsplit('/').next().unwrap_or(model), &read(rel)?);
                nodes.names.extend(burst.map_err(|e| reject(format!("{rel}: {e}")))?.node_names());
                continue;
            } else if extension.eq_ignore_ascii_case("toml") && stem.ends_with(".shapes") {
                nodes.names.extend(generated::shapes::node_names(&read(rel)?));
                continue;
            } else {
                continue;
            };
            let list = json["nodes"].as_array().into_iter().flatten();
            nodes.names.extend(list.filter_map(|node| node["name"].as_str()).map(str::to_owned));
            let skins = json["skins"].as_array().into_iter().flatten();
            let skinned = skins.flat_map(|skin| skin["joints"].as_array().into_iter().flatten());
            let named =
                skinned.filter_map(|joint| json["nodes"][usize::try_from(joint.as_u64()?).ok()?]["name"].as_str());
            nodes.joints.extend(named.map(str::to_owned));
        }
        Ok(nodes)
    }
}

/// The mod a clip belongs to, as far as compiling the clip reads it. The content it is compiled against is that of the
/// layers before the mod.
pub(super) struct Project<'a> {
    pub(super) nodes: &'a ProjectNodes,
    pub(super) places: &'a Places,
    /// Its own `models/OSAKA` when it is already converted.
    pub(super) actor: Option<&'a ModelAsset>,
    /// Its files, by their paths from the mod's root, and how to read one.
    pub(super) files: &'a [String],
    pub(super) read: &'a dyn Fn(&str) -> Result<Vec<u8>>,
}

/// One curve of the clip being compiled, in the units the game reads.
struct Curve {
    kind: TargetKind,
    target: String,
    component: u32,
    /// The curve's name in the file.
    name: String,
    /// The record tag of the target, when it is known already.
    tag: Option<u32>,
    keys: Keys,
}

/// The curves of the clip being compiled, in the order they join the file.
#[derive(Default)]
pub(super) struct Curves(Vec<Curve>);

impl Curves {
    fn find(&self, kind: TargetKind, target: &str, component: u32) -> Option<usize> {
        self.0.iter().position(|curve| curve.component == component && curve.kind == kind && curve.target == target)
    }

    fn has(&self, kind: TargetKind, target: &str, component: u32) -> bool {
        self.find(kind, target, component).is_some()
    }

    /// The value of the curve [`Curves::find`] gave at `frame`.
    fn sample(&self, curve: usize, frame: f64) -> f64 {
        self.0.get(curve).map_or(0.0, |curve| keys::sample(&curve.keys, frame))
    }

    /// Gives the value `component` of `target` these linear keys, `(frame, value)` in the game's units (radians for
    /// rotations), replacing the ones it had.
    pub(super) fn set(&mut self, kind: TargetKind, target: &str, component: u32, keys: Vec<(f64, f64)>) {
        if let Some(curve) = self.find(kind, target, component) {
            self.0[curve].keys = keys;
            return;
        }
        let name = COMPONENTS.iter().find(|&&(k, _, n)| k == kind && n == component).map_or("value", |c| c.1);
        let name = format!("{target}.{name}");
        self.0.push(Curve { kind, target: target.to_owned(), component, name, tag: None, keys });
    }
}

/// The mod project a clip written to `out` belongs to: the folder with a manifest whose `anims/` holds it.
fn project_of(out: &Path) -> Option<&Path> {
    let anims = out.parent().filter(|dir| dir.file_name().is_some_and(|name| name == "anims"))?;
    let project = anims.parent().map(|dir| if dir.as_os_str().is_empty() { Path::new(".") } else { dir })?;
    project.join(MANIFEST_FILE).is_file().then_some(project)
}

fn open(content_dir: &Path, mods_dir: &Path) -> Result<(ContentStore, Resolution)> {
    let opened = ContentStore::open_with_mods(content_dir, mods_dir)
        .map_err(|e| reject(format!("base content at {}: {e}; run `openosaka import` first", content_dir.display())))?;
    let resolution = openosaka_rules::resolve(&opened).map_err(|e| reject(e.to_string()))?;
    Ok((opened, resolution))
}

/// The clip `name` of the content, `anims/` and case aside.
fn load(store: &ContentStore, name: &str) -> Result<ClipGroup> {
    let bare = name.strip_prefix("anims/").unwrap_or(name);
    let logical = format!("anims/{bare}");
    let Some(logical) = store.canonical_name(&logical) else {
        let candidates = store.list_prefix("anims/");
        return Err(reject(format!(
            "no clip `{bare}` in the content{}",
            lint::suggestion(&logical, candidates.into_iter())
        )));
    };
    let group = logical.strip_prefix("anims/").unwrap_or(logical);
    store.load_anim(group).map_err(|e| reject(format!("{logical}: {e}")))
}

/// One value a clip has at a frame.
struct Held {
    kind: TargetKind,
    target: String,
    component: u32,
    name: String,
    tag: u32,
    value: f64,
}

/// Every value of the clip `spec` names, `"<clip>@<frame>"`, at that frame.
fn held(store: &ContentStore, spec: &str, here: &str) -> std::result::Result<Vec<Held>, String> {
    let (name, frame) = spec
        .rsplit_once('@')
        .and_then(|(name, frame)| Some((name, frame.parse::<f32>().ok()?)))
        .ok_or_else(|| format!("{here} is \"<clip>@<frame>\", as in \"osakaStand01@0\""))?;
    let clip = load(store, name).map_err(|e| e.to_string())?;
    if !(0.0..=clip.period).contains(&frame) {
        return Err(format!("{here}: `{}` has frames 0 to {}", clip.name, clip.period));
    }
    let mut held = Vec::with_capacity(clip.tracks.len());
    for track in &clip.tracks {
        if !SECTIONS.iter().any(|(kind, ..)| *kind == track.target_kind) {
            continue;
        }
        let curve = CachedCurve::from_segments(
            track.curve_name.as_str(),
            track.segments.iter().map(|segment| (segment.duration, segment.delta, segment.base)),
        )
        .map_err(|e| e.to_string())?;
        held.push(Held {
            kind: track.target_kind,
            target: track.target.clone(),
            component: track.component,
            name: track.curve_name.clone(),
            tag: track.target_type,
            value: f64::from(curve.sample(frame)),
        });
    }
    Ok(held)
}

/// Compiles the clip file `file` into `out`, a GLB whose stem is the clip name. An earlier compiled clip at `out` is
/// overwritten; any other file there is left alone and refused. When `out` is in a mod's `anims/`, the clip can name
/// what that mod brings.
///
/// # Errors
///
/// The content does not open, `file` is not a valid clip file, or `out` cannot be written.
pub fn compile_clip(content_dir: &Path, mods_dir: &Path, file: &Path, out: &Path) -> Result<CompiledClip> {
    let shown = |e: std::io::Error, path: &Path| reject(format!("{}: {e}", path.display()));
    let group = out
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|_| out.extension().is_some_and(|extension| extension == "glb"))
        .ok_or_else(|| reject(format!("{}: the output is a .glb file named after the clip", out.display())))?;
    match std::fs::read(out) {
        Ok(bytes) if !is_compiled(&bytes) => {
            return Err(reject(format!("{}: exists and was not written by `mod clip compile`", out.display())));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(shown(e, out)),
    }
    let text = std::fs::read_to_string(file).map_err(|e| shown(e, file))?;
    let source: Value = serde_json::from_str(&text).map_err(|e| reject(format!("{}: {e}", file.display())))?;
    let mut warnings = Vec::new();
    let compiled = match project_of(out) {
        Some(project) => compile_in_project(content_dir, mods_dir, project, &source, group, &mut warnings),
        None => compile_bytes(content_dir, mods_dir, &source, group),
    }
    .map_err(|e| reject(format!("{}: {e}", file.display())))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| shown(e, parent))?;
    }
    std::fs::write(out, &compiled.bytes).map_err(|e| shown(e, out))?;
    let unknown =
        compiled.unknown.iter().map(|target| format!("no model has a node `{target}`; its curves do nothing"));
    Ok(CompiledClip {
        clip: group.to_owned(),
        period: compiled.period,
        tracks: compiled.tracks,
        warnings: unknown.chain(compiled.notes).chain(warnings).collect(),
    })
}

/// [`compile_bytes`] for a clip of the mod project in `project`, whether that mod is installed or not: its places,
/// sounds, props, models and rig patches are read from the project. What cannot be read of the names it adds is said
/// in `warnings`.
fn compile_in_project(
    content_dir: &Path,
    mods_dir: &Path,
    project: &Path,
    source: &Value,
    group: &str,
    warnings: &mut Vec<String>,
) -> Result<Compiled> {
    let unknown = |e: crate::ImportError| format!("{}: the names this mod adds are unknown: {e}", project.display());
    let opened = match ModSource::open(project, LIMITS) {
        Ok(opened) => opened,
        Err(e) => {
            warnings.push(unknown(e));
            return compile_bytes(content_dir, mods_dir, source, group);
        }
    };
    let files = opened.files().to_vec();
    let opened = RefCell::new(opened);
    let read = |rel: &str| -> Result<Vec<u8>> {
        if !files.iter().any(|file| file == rel) {
            return Err(reject(format!("`{rel}` does not exist in the mod")));
        }
        opened.borrow_mut().read(rel)
    };
    let places = places_in::read(&files, &mut opened.borrow_mut())?;
    // An installed version of the mod is left out: beside the project's files it would declare everything twice.
    let own = || -> Result<(ContentStore, Resolution, ProjectNodes)> {
        let (manifest, _) = opened.borrow_mut().manifest()?;
        let (all, _) = open(content_dir, mods_dir)?;
        let others = all
            .without_mods(&[(manifest.id.as_str(), "its project is read instead")])
            .map_err(|e| reject(e.to_string()))?;
        let resolution = openosaka_rules::resolve(&others).map_err(|e| reject(e.to_string()))?;
        let store = resolution.content(&others);
        let mine = rules_in::unread(&manifest, places.clone());
        let rules = rules_in::check(mine, &files, &mut opened.borrow_mut(), store, store)?;
        let props = rules.iter().flat_map(|rules| &rules.tables().catalog.props);
        let nodes = ProjectNodes::read(&files, &read, props.map(|prop| prop.element.clone()))?;
        Ok((others, resolution, nodes))
    };
    let (content, resolution, nodes) = match own() {
        Ok(own) => own,
        Err(e) => {
            warnings.push(unknown(e));
            let (content, resolution) = open(content_dir, mods_dir)?;
            (content, resolution, ProjectNodes::default())
        }
    };
    let store = resolution.content(&content);
    let tables = openosaka_sim::Tables::of(resolution.ruleset());
    let context = Context::new(store, &tables);
    let project = Project { nodes: &nodes, places: &places, actor: None, files: &files, read: &read };
    compile(source, group, store, &context, Some(&project))
}

/// A clip file compiled in memory.
pub(super) struct Compiled {
    pub(super) bytes: Vec<u8>,
    period: f32,
    tracks: usize,
    /// Nodes the clip file names that no model has.
    unknown: Vec<String>,
    /// What else is worth a warning.
    pub(super) notes: Vec<String>,
}

/// The GLB of the clip file `source` under the clip name `group`, resolved against the content the game plays, for a
/// clip that names nothing of a mod's own.
pub(super) fn compile_bytes(content_dir: &Path, mods_dir: &Path, source: &Value, group: &str) -> Result<Compiled> {
    let (opened, resolution) = open(content_dir, mods_dir)?;
    let store = resolution.content(&opened);
    let tables = openosaka_sim::Tables::of(resolution.ruleset());
    compile(source, group, store, &Context::new(store, &tables), None)
}

/// The GLB of the clip file `source` under the clip name `group`, against `store` and what `project` brings.
pub(super) fn compile(
    source: &Value,
    group: &str,
    store: &ContentStore,
    context: &Context<'_>,
    project: Option<&Project<'_>>,
) -> Result<Compiled> {
    let mut unknown = Vec::new();
    let mut notes = Vec::new();
    let (period, tracks) = assemble(source, store, context, project, &mut unknown, &mut notes).map_err(reject)?;
    let bytes = exact_glb(group, period, GENERATOR, &tracks)?;
    decode_glb_anim(group, &bytes).map_err(|e| reject(e.to_string()))?;
    Ok(Compiled { bytes, period, tracks: tracks.len(), unknown, notes })
}

fn is_compiled(bytes: &[u8]) -> bool {
    parse_glb_chunks("clip", bytes).is_ok_and(|(json, _)| json["asset"]["generator"] == GENERATOR)
}

/// The period and tracks a clip file describes. Its own values come first; `root` and `body` add to what those leave;
/// `base` holds every value still missing; `mouth` sets the face; `feet` and `hands` then bend the limbs of the result.
fn assemble(
    source: &Value,
    store: &ContentStore,
    context: &Context<'_>,
    project: Option<&Project<'_>>,
    unknown: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> std::result::Result<(f32, Vec<Track>), String> {
    let object = source.as_object().ok_or("a clip file is a JSON object")?;
    if let Some(key) = object.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(format!("unknown key `{key}` (a clip file has {})", KEYS.join(", ")));
    }
    let no_places = Places::default();
    let places = project.map_or(&no_places, |project| project.places);
    let mut reader = Reader { places, ease: Ease::Linear, period: 0.0 };
    reader.period = object
        .get("period")
        .and_then(|period| reader.number(period, "period").ok())
        .filter(|period| *period > 0.0)
        .ok_or("`period` is the length in frames at 60 Hz, a number above 0")?;
    if let Some(ease) = object.get("ease") {
        reader.ease = Ease::parse(ease, "ease")?;
    }
    let mut curves = Curves::default();
    for (kind, section, _) in SECTIONS {
        let Some(targets) = object.get(section) else { continue };
        for (target, values) in map(targets, section)? {
            let here = format!("{section}.{target}");
            let tag = target_tag(kind, target, context, project, unknown)?;
            for (name, value) in map(values, &here)? {
                let Some(&(_, _, component)) = COMPONENTS.iter().find(|&&(k, n, _)| k == kind && n == name) else {
                    let known: Vec<&str> = COMPONENTS.iter().filter(|(k, ..)| *k == kind).map(|(_, n, _)| *n).collect();
                    return Err(format!("{here}: unknown value `{name}` (one of {})", known.join(", ")));
                };
                let mut keys: Vec<Key<f64>> = reader.scalar(value, &format!("{here}.{name}"))?;
                if kind == TargetKind::Node && is_rotation(component) {
                    for key in &mut keys {
                        key.value = f64::from(key.value.to_radians() as f32);
                    }
                }
                curves.0.push(Curve {
                    kind,
                    target: target.clone(),
                    component,
                    name: format!("{target}.{name}"),
                    tag: Some(tag),
                    keys: lower(&keys, tolerance(kind, target, component)),
                });
            }
        }
    }

    let feet = object.get("feet").map(limbs::Feet::parse).transpose()?;
    if feet.is_some()
        && let Some(curve) = curves.0.iter().find(|curve| {
            curve.kind == TargetKind::Node
                && is_rotation(curve.component)
                && limbs::leg_joints().any(|joint| joint == curve.target)
        })
    {
        return Err(format!("nodes.{}: `feet` turns this joint; leave one of the two out", curve.name));
    }
    let base = match object.get("base") {
        Some(base) => {
            let spec = base.as_str().ok_or("`base` is \"<clip>@<frame>\", as in \"osakaStand01@0\"")?;
            Some(held(store, spec, "`base`")?)
        }
        None => None,
    };
    if base.is_none()
        && let Some(key) = ["body", "hands", "feet"].into_iter().find(|key| object.contains_key(*key))
    {
        return Err(format!("`{key}` starts from a pose: give `base`, such as \"osakaStand01@0\""));
    }
    if ["hands", "feet", "mouth"].iter().any(|key| object.contains_key(*key)) && reader.period > MAX_WALKED_FRAMES {
        return Err(format!("`hands`, `feet` and `mouth` take a period of at most {MAX_WALKED_FRAMES} frames"));
    }

    if let Some(root) = object.get("root") {
        pose::root(&reader, root, &mut curves)?;
    }
    let mut actor = None;
    if let Some(body) = object.get("body") {
        let stand = pose::frame_pose(base.as_deref().unwrap_or_default());
        let mut rest = |node: &str| {
            let rig = actor_rig(&mut actor, store, project)?;
            let untouched = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            Ok(rig.find(node).map_or(untouched, |node| *rig.rest(node)))
        };
        pose::body(&reader, store, body, object.get("poses"), &stand, &mut rest, &mut curves)?;
    }
    for value in base.into_iter().flatten() {
        if !curves.has(value.kind, &value.target, value.component) {
            curves.0.push(Curve {
                kind: value.kind,
                target: value.target,
                component: value.component,
                name: value.name,
                tag: Some(value.tag),
                keys: vec![(0.0, value.value)],
            });
        }
    }
    if let Some(mouth) = object.get("mouth") {
        let (face, component) = FACE;
        if object.get("textures").is_some_and(|textures| !textures[face]["face"].is_null()) {
            return Err(format!("textures.{face}.face and `mouth` both set her face; leave one of the two out"));
        }
        let keys = mouth::keys(&reader, mouth, &mut |name| sound(store, project, name), notes)?;
        curves.set(TargetKind::Texture, face, component, keys);
    }
    // Curves generated by a part of the file join above this line, through `Curves::set`: `limbs` poses her from what is
    // in place and replaces only the angles of the limbs it solves.
    let hands = object.get("hands");
    if hands.is_some() || feet.is_some() {
        let rig = actor_rig(&mut actor, store, project)?;
        limbs::solve(&reader, rig, hands, feet, object.contains_key("root"), &mut curves, notes)?;
    }
    let mut tracks = match object.get("effects") {
        Some(effects) => effects::tracks(&reader, effects, project)?,
        None => Vec::new(),
    };
    if curves.0.is_empty() && tracks.is_empty() {
        return Err("the clip drives nothing: give nodes, textures, materials, base or effects".into());
    }
    let driven = |curve: &&Curve| tracks.iter().any(|track| track.kind == "node" && track.target == curve.target);
    if let Some(curve) = curves.0.iter().filter(|curve| curve.kind == TargetKind::Node).find(driven) {
        return Err(format!("nodes.{}: `effects` moves this node; leave one of the two out", curve.name));
    }

    let period = reader.period as f32;
    tracks.reserve(curves.0.len());
    for curve in curves.0 {
        let Some(&(_, section, label)) = SECTIONS.iter().find(|(kind, ..)| *kind == curve.kind) else { continue };
        let tag = match curve.tag {
            Some(tag) => tag,
            None => target_tag(curve.kind, &curve.target, context, project, unknown)?,
        };
        let keys: Vec<(f32, f32)> = curve.keys.iter().map(|&(frame, value)| (frame as f32, value as f32)).collect();
        let segments =
            keyed_segments(&format!("{section}.{}", curve.name), &keys, period).map_err(|e| e.to_string())?;
        tracks.push(Track {
            kind: label,
            curve: curve.name,
            target: curve.target,
            target_type: tag,
            component: curve.component,
            segments,
        });
    }
    unknown.sort();
    unknown.dedup();
    Ok((period, tracks))
}

/// The record tag a track of this target is written with; a node no model has is added to `unknown`.
fn target_tag(
    kind: TargetKind,
    target: &str,
    context: &Context<'_>,
    project: Option<&Project<'_>>,
    unknown: &mut Vec<String>,
) -> std::result::Result<u32, String> {
    Ok(match kind {
        // The project's own skin says what its joints are, also over an older version of the mod that is installed.
        TargetKind::Node if project.is_some_and(|project| project.nodes.joints.contains(target)) => SKIN_JOINT_TARGET,
        TargetKind::Node => match context.record_tag(target).map_err(|e| e.to_string())? {
            Some(tag) => tag,
            None => {
                if !project.is_some_and(|project| project.nodes.names.contains(target)) {
                    unknown.push(target.to_owned());
                }
                PLAIN_NODE_TARGET
            }
        },
        TargetKind::Texture => TEXTURE_TARGET,
        TargetKind::Material => MATERIAL_TARGET,
    })
}

fn is_rotation(component: u32) -> bool {
    (ROTATION_FIRST as u32..ROTATION_FIRST as u32 + 3).contains(&component)
}

/// The skeleton of OSAKA as the mod sees it: its own model or the content's, with its rig patch. Read once into `slot`.
fn actor_rig<'a>(
    slot: &'a mut Option<Rig>,
    store: &ContentStore,
    project: Option<&Project<'_>>,
) -> std::result::Result<&'a Rig, String> {
    if let Some(rig) = slot {
        return Ok(rig);
    }
    let content = || store.load_model("OSAKA").map_err(|e| format!("the model OSAKA: {e}"));
    let mut model = match project {
        Some(project) => match (project.actor, project.files.iter().find(|file| is_osaka_model(file))) {
            (Some(model), _) => Cow::Borrowed(model),
            (None, Some(rel)) => Cow::Owned(own_actor(project, rel).map_err(|e| format!("{rel}: {e}"))?),
            (None, None) => Cow::Owned(content()?),
        },
        None => Cow::Owned(content()?),
    };
    if let Some(patch) = project.and_then(|project| project.nodes.actor_rig.as_ref()) {
        apply_rig_patch(model.to_mut(), patch).map_err(|e| format!("models/OSAKA.rig.toml: {e}"))?;
    }
    Ok(slot.insert(Rig::new(&model)))
}

/// The mod's own `models/OSAKA` at `rel`, converted as `mod build` converts it.
fn own_actor(project: &Project<'_>, rel: &str) -> Result<ModelAsset> {
    let (folder, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension).to_ascii_lowercase();
    let beside = |name: &str| (project.read)(&format!("{folder}/{name}"));
    let converted = convert_bytes("OSAKA", &extension, &(project.read)(rel)?, &beside, &|_| Ok(false))?;
    decode_glb_model("OSAKA", &converted.glb).map_err(|e| reject(e.to_string()))
}

/// The samples of the sound `name`, a path under `sounds/` without extension: the mod's own WAV or Opus, else the
/// content's.
fn sound(store: &ContentStore, project: Option<&Project<'_>>, name: &str) -> std::result::Result<Pcm, String> {
    let name = name.strip_prefix("sounds/").unwrap_or(name);
    let own = project.and_then(|project| {
        project.files.iter().find_map(|rel| {
            let (stem, extension) = rel.strip_prefix("sounds/")?.rsplit_once('.')?;
            let extension = extension.to_ascii_lowercase();
            (stem == name && matches!(extension.as_str(), "wav" | "opus")).then_some((project, rel, extension))
        })
    });
    let member = match own {
        Some((project, rel, extension)) => {
            let bytes = (project.read)(rel).map_err(|e| e.to_string())?;
            if extension == "wav" {
                return parse_wav(&bytes).map_err(|e| format!("{rel}: {e}"));
            }
            decode_opus_sound(name, &bytes).map_err(|e| format!("{rel}: {e}"))?
        }
        None => store.load_sound(name).map_err(|e| format!("no sound `{name}` in the mod or in the content: {e}"))?,
    };
    Ok(Pcm { channels: member.channels, rate: member.sample_rate, samples: member.samples })
}

fn map<'a>(value: &'a Value, here: &str) -> std::result::Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(|| format!("{here}: expected an object"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ContentWriter;
    use openosaka_rules::Ruleset;
    use openosaka_sim::Tables;

    fn turn(component: u32, name: &str, keys: &[(f32, f32)], period: f32) -> Track {
        Track {
            kind: "node",
            curve: format!("head.{name}"),
            target: "head".into(),
            target_type: PLAIN_NODE_TARGET,
            component,
            segments: keyed_segments(name, keys, period).unwrap(),
        }
    }

    /// Compiles `source` against a content of one clip, `stand`, with her head turned 170 degrees and tilted 1 radian.
    fn compiled(source: &str) -> Vec<u8> {
        let scratch = openosaka_testkit::Scratch::new("mod-clip-compile");
        let stand = [
            turn(3, "rx", &[(0.0, 0.0)], 1.0),
            turn(4, "ry", &[(0.0, 170f32.to_radians())], 1.0),
            turn(5, "rz", &[(0.0, 1.0)], 1.0),
        ];
        let mut writer = ContentWriter::new(&scratch.as_ref().join("base")).unwrap();
        writer.put("anims/stand", "glb", &exact_glb("stand", 1.0, GENERATOR, &stand).unwrap()).unwrap();
        writer.finish(Vec::new(), Vec::new()).unwrap();
        let store = ContentStore::open(scratch.as_ref()).unwrap();
        let tables = Tables::of(Ruleset::builtin());
        let source = serde_json::from_str(source).unwrap();
        compile(&source, "nod", &store, &Context::new(&store, &tables), None).unwrap().bytes
    }

    #[test]
    fn a_file_of_plain_keys_compiles_to_one_linear_curve_per_value_in_file_order() {
        let bytes = compiled(
            r#"{ "period": 10, "base": "stand@0",
                 "nodes": { "head": { "rx": [[0, 0], [10, -12.7]], "ry": -5 } },
                 "textures": { "osaka_face": { "face": [[0, 1], [5, 1], [5, 3]] } } }"#,
        );
        let radians = |degrees: f32| f64::from(degrees).to_radians() as f32;
        let mut face = turn(14, "face", &[(0.0, 1.0), (5.0, 1.0), (5.0, 3.0)], 10.0);
        (face.kind, face.target, face.target_type) = ("texture", "osaka_face".into(), TEXTURE_TARGET);
        face.curve = "osaka_face.face".into();
        let expected = [
            turn(3, "rx", &[(0.0, 0.0), (10.0, radians(-12.7))], 10.0),
            turn(4, "ry", &[(0.0, radians(-5.0))], 10.0),
            face,
            turn(5, "rz", &[(0.0, 1.0)], 10.0),
        ];
        assert_eq!(bytes, exact_glb("nod", 10.0, GENERATOR, &expected).unwrap());
    }

    #[test]
    fn a_body_blends_the_shorter_way_round() {
        // From 170 degrees to -170 is 20 degrees past half a turn, not 340 back through zero.
        let bytes = compiled(
            r#"{ "period": 20, "base": "stand@0",
                 "poses": { "turned": { "head": { "ry": -170 } } },
                 "body": [[0, "stand"], [10, "turned"], [20, "stand", "smooth"]] }"#,
        );
        let clip = decode_glb_anim("nod", &bytes).unwrap();
        let track = clip.tracks.iter().find(|track| track.component == 4).unwrap();
        let curve = CachedCurve::from_segments("ry", track.segments.iter().map(|s| (s.duration, s.delta, s.base)));
        let curve = curve.unwrap();
        for (frame, degrees) in [(0.0, 170.0), (5.0, 180.0), (10.0, 190.0), (15.0, 180.0), (20.0, 170.0)] {
            let got = curve.sample(frame).to_degrees();
            assert!((got - degrees).abs() < 0.3, "at {frame}: {got} degrees");
        }
    }

    #[test]
    fn a_number_of_a_file_can_name_a_place() {
        let mut unknown = Vec::new();
        let scratch = openosaka_testkit::Scratch::new("mod-clip-place");
        ContentWriter::new(&scratch.as_ref().join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
        let store = ContentStore::open(scratch.as_ref()).unwrap();
        let tables = Tables::of(Ruleset::builtin());
        let context = Context::new(&store, &tables);
        let places = Places::parse("[tree]\nposition = [-35, 0, 19]\nheading = 90").unwrap();
        let nodes = ProjectNodes::default();
        let read = |_: &str| Err(reject("no files"));
        let project = Project { nodes: &nodes, places: &places, actor: None, files: &[], read: &read };
        let source = serde_json::json!({ "period": "tree.heading",
            "root": [[0, "tree"], ["tree.heading", { "x": "tree.z" }]] });
        let (period, tracks) =
            assemble(&source, &store, &context, Some(&project), &mut unknown, &mut Vec::new()).unwrap();
        assert_eq!(period, 90.0);
        let x = tracks.iter().find(|track| track.component == 0).unwrap();
        let [first] = x.segments.as_slice() else { panic!("one segment") };
        assert_eq!((first[2], first[1]), (-35.0, 54.0));
    }
}
