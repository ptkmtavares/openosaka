//! `mod clip dump|compile`: a clip as a JSON file of keys per node, texture and material that a person edits, and back
//! into the `OPENOSAKA_scalar_tracks` GLB a mod puts in `anims/`.
//!
//! ```json
//! { "period": 120, "base": "osakaStand01@0",
//!   "nodes": { "head": { "rx": [[0, 0], [30, 18], [120, 0]], "ry": -5 } },
//!   "textures": { "osaka_face": { "face": [[0, 1], [30, 1], [30, 3], [120, 3]] } } }
//! ```
//!
//! A value is a number held for the whole period, or `[frame, value]` keys: linear between them, held before the first
//! and after the last, and two keys on one frame make the value jump there. Rotations are written in degrees. `base`
//! holds every other value the named clip has at that frame.

use super::anim_in::{Track, exact_glb, keyed_segments};
use super::build::Context;
use super::install::{LIMITS, ModSource};
use super::{lint, places_in, reject, rules_in};
use crate::Result;
use crate::anim::{PLAIN_NODE_TARGET, ROTATION_FIRST, SKIN_JOINT_TARGET};
use openosaka_content::anim::{ClipGroup, ScalarTrack, TargetKind, decode_glb_anim};
use openosaka_content::model::glb::parse_glb_chunks;
use openosaka_content::{ContentStore, MANIFEST_FILE};
use openosaka_core::curve::CachedCurve;
use openosaka_rules::Resolution;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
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

/// Target type code of a texture control. Source: HGA control target type.
const TEXTURE_TARGET: u32 = 3;
/// Target type code of a material control. Source: HGA control target type.
const MATERIAL_TARGET: u32 = 1;
/// How far apart two values may be, relative to their size, and still be the same key: the rounding of `base + delta`.
const SAME_VALUE: f32 = 1e-6;

/// The file's section of each kind of target.
const SECTIONS: [(TargetKind, &str, &str); 3] = [
    (TargetKind::Node, "nodes", "node"),
    (TargetKind::Texture, "textures", "texture"),
    (TargetKind::Material, "materials", "material"),
];

/// What [`dump_clip`] wrote.
#[derive(Debug)]
pub struct DumpedClip {
    /// The clip, spelled as the content spells it.
    pub clip: String,
    /// Its length in frames at 60 Hz.
    pub period: f32,
    /// Targets the file lists.
    pub targets: usize,
}

/// What [`compile_clip`] wrote.
#[derive(Debug)]
pub struct CompiledClip {
    /// The clip name, the stem of the output file.
    pub clip: String,
    /// Its length in frames at 60 Hz.
    pub period: f32,
    /// Curves in the file.
    pub tracks: usize,
    /// Targets no model has, and why the names the clip's own mod adds could not be read.
    pub warnings: Vec<String>,
}

/// The mod project a clip written to `out` belongs to: the folder with a manifest whose `anims/` holds it.
fn project_of(out: &Path) -> Option<&Path> {
    let anims = out.parent().filter(|dir| dir.file_name().is_some_and(|name| name == "anims"))?;
    let project = anims.parent().map(|dir| if dir.as_os_str().is_empty() { Path::new(".") } else { dir })?;
    project.join(MANIFEST_FILE).is_file().then_some(project)
}

/// The nodes a mod project adds to the content.
#[derive(Default)]
pub(super) struct ProjectNodes {
    /// The elements of its props and the nodes of its models.
    names: HashSet<String>,
    /// Those that are joints of a skin, which a track drives with another tag than a plain node.
    joints: HashSet<String>,
}

/// The nodes the mod project in `project` adds to the content. Its clips can drive them before the mod is installed.
fn project_nodes(content_dir: &Path, mods_dir: &Path, project: &Path) -> Result<ProjectNodes> {
    let mut source = ModSource::open(project, LIMITS)?;
    let (manifest, _) = source.manifest()?;
    let (opened, _) = open(content_dir, mods_dir)?;
    // An installed version of the mod is left out: beside the project's rules it would declare everything twice.
    let others = opened
        .without_mods(&[(manifest.id.as_str(), "its project is read instead")])
        .map_err(|e| reject(e.to_string()))?;
    let resolution = openosaka_rules::resolve(&others).map_err(|e| reject(e.to_string()))?;
    let store = resolution.content(&others);
    let files = source.files().to_vec();
    let ProjectNodes { mut names, mut joints } = ProjectNodes::default();
    let places = places_in::read(&files, &mut source)?;
    if let Some(rules) = rules_in::check(rules_in::unread(&manifest, places), &files, &mut source, store, store)? {
        names.extend(rules.tables().catalog.props.iter().map(|prop| prop.element.clone()));
    }
    for rel in &files {
        let Some((_, extension)) = rel.strip_prefix("models/").and_then(|name| name.rsplit_once('.')) else { continue };
        let json: Value = if extension.eq_ignore_ascii_case("glb") {
            parse_glb_chunks(rel, &source.read(rel)?).map_err(|e| reject(e.to_string()))?.0
        } else if extension.eq_ignore_ascii_case("gltf") {
            serde_json::from_slice(&source.read(rel)?).map_err(|e| reject(format!("{rel}: {e}")))?
        } else {
            continue;
        };
        let nodes = json["nodes"].as_array().into_iter().flatten();
        names.extend(nodes.filter_map(|node| node["name"].as_str()).map(str::to_owned));
        let skins = json["skins"].as_array().into_iter().flatten();
        let skinned = skins.flat_map(|skin| skin["joints"].as_array().into_iter().flatten());
        let named = skinned.filter_map(|joint| json["nodes"][usize::try_from(joint.as_u64()?).ok()?]["name"].as_str());
        joints.extend(named.map(str::to_owned));
    }
    Ok(ProjectNodes { names, joints })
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

/// Writes the clip `name` of the content the game plays (the base and the applied mods) to `file`, which must not
/// exist.
///
/// # Errors
///
/// The content does not open or has no such clip, the clip drives a value a clip file cannot name, or `file` cannot be
/// created.
pub fn dump_clip(content_dir: &Path, mods_dir: &Path, name: &str, file: &Path) -> Result<DumpedClip> {
    let (opened, resolution) = open(content_dir, mods_dir)?;
    let clip = load(resolution.content(&opened), name)?;
    let (text, targets) = write_clip(&clip)?;
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(file);
    written
        .and_then(|mut out| out.write_all(text.as_bytes()))
        .map_err(|e| reject(format!("{}: {e}", file.display())))?;
    Ok(DumpedClip { clip: clip.name, period: clip.period, targets })
}

/// The `[frame, value]` keys of a track, in the file's units.
fn keys(track: &ScalarTrack) -> Vec<(f32, f32)> {
    let degrees = track.target_kind == TargetKind::Node && is_rotation(track.component);
    let unit = |value: f32| if degrees { f64::from(value).to_degrees() as f32 } else { value };
    let mut keys: Vec<(f32, f32)> = Vec::with_capacity(track.segments.len() + 1);
    let mut start = 0.0f32;
    for segment in &track.segments {
        let end = start + segment.duration;
        let from = unit(segment.base);
        let to = unit(segment.base + segment.delta);
        if !keys.last().is_some_and(|&(at, value)| at == start && same(value, from)) {
            push_key(&mut keys, (start, from));
        }
        push_key(&mut keys, (end, to));
        start = end;
    }
    keys
}

/// Appends a key, dropping the one before it when the two around it already say its value.
fn push_key(keys: &mut Vec<(f32, f32)>, key: (f32, f32)) {
    if let [.., before, last] = keys.as_slice()
        && same(before.1, last.1)
        && same(last.1, key.1)
    {
        keys.pop();
    }
    keys.push(key);
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= SAME_VALUE * a.abs().max(1.0)
}

fn is_rotation(component: u32) -> bool {
    (ROTATION_FIRST as u32..ROTATION_FIRST as u32 + 3).contains(&component)
}

/// The clip file of `clip` and how many targets it lists, one component per line.
fn write_clip(clip: &ClipGroup) -> Result<(String, usize)> {
    let mut text = format!("{{\n  \"period\": {}", clip.period);
    let mut targets = 0;
    for (kind, section, _) in SECTIONS {
        // Targets in the clip's order, each with its components in the order of `COMPONENTS`.
        let mut names: Vec<&str> = Vec::new();
        let mut curves: BTreeMap<(&str, usize), Vec<(f32, f32)>> = BTreeMap::new();
        for track in clip.tracks.iter().filter(|track| track.target_kind == kind) {
            let Some(slot) = COMPONENTS.iter().position(|&(k, _, n)| k == kind && n == track.component) else {
                return Err(reject(format!(
                    "clip `{}` drives component {} of `{}`, which a clip file cannot name",
                    clip.name, track.component, track.target
                )));
            };
            if !names.contains(&track.target.as_str()) {
                names.push(&track.target);
            }
            curves.insert((&track.target, slot), keys(track));
        }
        if names.is_empty() {
            continue;
        }
        targets += names.len();
        let _ = write!(text, ",\n  \"{section}\": {{");
        for (n, name) in names.iter().enumerate() {
            let comma = if n == 0 { "" } else { "," };
            let _ = write!(text, "{comma}\n    {}: {{", Value::from(*name));
            let own = curves.range((*name, 0)..=(*name, COMPONENTS.len()));
            for (c, (&(_, slot), keys)) in own.enumerate() {
                let comma = if c == 0 { "" } else { "," };
                let _ = write!(text, "{comma}\n      \"{}\": ", COMPONENTS[slot].1);
                write_value(&mut text, keys);
            }
            text.push_str("\n    }");
        }
        text.push_str("\n  }");
    }
    text.push_str("\n}\n");
    Ok((text, targets))
}

fn write_value(text: &mut String, keys: &[(f32, f32)]) {
    if let Some(&(_, first)) = keys.first()
        && keys.iter().all(|&(_, value)| same(value, first))
    {
        let _ = write!(text, "{first}");
        return;
    }
    text.push('[');
    for (i, (frame, value)) in keys.iter().enumerate() {
        let comma = if i == 0 { "" } else { ", " };
        let _ = write!(text, "{comma}[{frame}, {value}]");
    }
    text.push(']');
}

/// Compiles the clip file `file` into `out`, a GLB whose stem is the clip name. An earlier compiled clip at `out` is
/// overwritten; any other file there is left alone and refused.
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
    let mut unread = None;
    let mut added = ProjectNodes::default();
    if let Some(project) = project_of(out) {
        match project_nodes(content_dir, mods_dir, project) {
            Ok(names) => added = names,
            Err(e) => unread = Some(format!("{}: the names this mod adds are unknown: {e}", project.display())),
        }
    }
    let mut compiled = compile_bytes(content_dir, mods_dir, &source, group, &added)
        .map_err(|e| reject(format!("{}: {e}", file.display())))?;
    compiled.warnings.extend(unread);
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| shown(e, parent))?;
    }
    std::fs::write(out, &compiled.bytes).map_err(|e| shown(e, out))?;
    Ok(CompiledClip {
        clip: group.to_owned(),
        period: compiled.period,
        tracks: compiled.tracks,
        warnings: compiled.warnings,
    })
}

/// A clip file compiled in memory.
pub(super) struct Compiled {
    pub(super) bytes: Vec<u8>,
    period: f32,
    tracks: usize,
    warnings: Vec<String>,
}

/// The GLB of the clip file `source` under the clip name `group`, resolved against the content the game plays. `added`
/// are the node names the clip's own mod brings, which that content may not have yet.
pub(super) fn compile_bytes(
    content_dir: &Path,
    mods_dir: &Path,
    source: &Value,
    group: &str,
    added: &ProjectNodes,
) -> Result<Compiled> {
    let (opened, resolution) = open(content_dir, mods_dir)?;
    let store = resolution.content(&opened);
    let tables = openosaka_sim::Tables::of(resolution.ruleset());
    let context = Context::new(store, &tables);
    let mut warnings = Vec::new();
    let (period, tracks) = read_source(source, store, &context, added, &mut warnings).map_err(reject)?;
    let bytes = exact_glb(group, period, GENERATOR, &tracks)?;
    decode_glb_anim(group, &bytes).map_err(|e| reject(e.to_string()))?;
    Ok(Compiled { bytes, period, tracks: tracks.len(), warnings })
}

fn is_compiled(bytes: &[u8]) -> bool {
    parse_glb_chunks("clip", bytes).is_ok_and(|(json, _)| json["asset"]["generator"] == GENERATOR)
}

/// The period and curves a clip file describes: its own values, then what `base` holds for every other one.
fn read_source(
    source: &Value,
    store: &ContentStore,
    context: &Context<'_>,
    added: &ProjectNodes,
    warnings: &mut Vec<String>,
) -> std::result::Result<(f32, Vec<Track>), String> {
    let object = source.as_object().ok_or("a clip file is a JSON object")?;
    if let Some(key) = object.keys().find(|key| {
        !matches!(key.as_str(), "period" | "base") && !SECTIONS.iter().any(|(_, section, _)| section == key)
    }) {
        return Err(format!("unknown key `{key}` (a clip file has period, base, nodes, textures and materials)"));
    }
    let period = object
        .get("period")
        .and_then(number)
        .filter(|period| *period > 0.0)
        .ok_or("`period` is the length in frames at 60 Hz, a number above 0")?;
    let mut tracks = Vec::new();
    for (kind, section, label) in SECTIONS {
        let Some(targets) = object.get(section) else { continue };
        for (target, values) in map(targets, section)? {
            let here = format!("{section}.{target}");
            let tag = match kind {
                // The project's own skin says what its joints are, also over an older version of the mod that is installed.
                TargetKind::Node if added.joints.contains(target.as_str()) => SKIN_JOINT_TARGET,
                TargetKind::Node => match context.record_tag(target).map_err(|e| e.to_string())? {
                    Some(tag) => tag,
                    None => {
                        if !added.names.contains(target.as_str()) {
                            warnings.push(format!("no model has a node `{target}`; its curves do nothing"));
                        }
                        PLAIN_NODE_TARGET
                    }
                },
                TargetKind::Texture => TEXTURE_TARGET,
                TargetKind::Material => MATERIAL_TARGET,
            };
            for (name, value) in map(values, &here)? {
                let Some(&(_, _, component)) = COMPONENTS.iter().find(|&&(k, n, _)| k == kind && n == name) else {
                    let known: Vec<&str> = COMPONENTS.iter().filter(|(k, ..)| *k == kind).map(|(_, n, _)| *n).collect();
                    return Err(format!("{here}: unknown value `{name}` (one of {})", known.join(", ")));
                };
                let here = format!("{here}.{name}");
                let mut keys = read_keys(value, period, &here)?;
                if kind == TargetKind::Node && is_rotation(component) {
                    for key in &mut keys {
                        key.1 = f64::from(key.1).to_radians() as f32;
                    }
                }
                tracks.push(Track {
                    kind: label,
                    curve: format!("{target}.{name}"),
                    target: target.clone(),
                    target_type: tag,
                    component,
                    segments: keyed_segments(&here, &keys, period).map_err(|e| e.to_string())?,
                });
            }
        }
    }
    if let Some(base) = object.get("base") {
        hold_base(base, store, period, &mut tracks)?;
    }
    if tracks.is_empty() {
        return Err("the clip drives nothing: give nodes, textures, materials or base".into());
    }
    Ok((period, tracks))
}

/// Adds, for every value of the clip named by `base` that `tracks` lacks, that value at the given frame.
fn hold_base(
    base: &Value,
    store: &ContentStore,
    period: f32,
    tracks: &mut Vec<Track>,
) -> std::result::Result<(), String> {
    let (name, frame) = base
        .as_str()
        .and_then(|base| base.rsplit_once('@'))
        .and_then(|(name, frame)| Some((name, frame.parse::<f32>().ok()?)))
        .ok_or("`base` is \"<clip>@<frame>\", as in \"osakaStand01@0\"")?;
    let clip = load(store, name).map_err(|e| e.to_string())?;
    if !(0.0..=clip.period).contains(&frame) {
        return Err(format!("`base`: `{}` has frames 0 to {}", clip.name, clip.period));
    }
    for track in &clip.tracks {
        let Some(&(_, _, label)) = SECTIONS.iter().find(|(kind, ..)| *kind == track.target_kind) else {
            continue;
        };
        if tracks.iter().any(|own| own.kind == label && own.target == track.target && own.component == track.component)
        {
            continue;
        }
        let curve = CachedCurve::from_segments(
            track.curve_name.as_str(),
            track.segments.iter().map(|segment| (segment.duration, segment.delta, segment.base)),
        )
        .map_err(|e| e.to_string())?;
        let value = curve.sample(frame);
        tracks.push(Track {
            kind: label,
            curve: track.curve_name.clone(),
            target: track.target.clone(),
            target_type: track.target_type,
            component: track.component,
            segments: keyed_segments(&track.curve_name, &[(0.0, value)], period).map_err(|e| e.to_string())?,
        });
    }
    Ok(())
}

fn map<'a>(value: &'a Value, here: &str) -> std::result::Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(|| format!("{here}: expected an object"))
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|value| value as f32).filter(|value| value.is_finite())
}

/// A number, or `[frame, value]` keys with frames from 0 to `period` that do not go back.
fn read_keys(value: &Value, period: f32, here: &str) -> std::result::Result<Vec<(f32, f32)>, String> {
    let expected = || format!("{here}: expected a number or a list of [frame, value] keys");
    if let Some(value) = number(value) {
        return Ok(vec![(0.0, value)]);
    }
    let mut keys: Vec<(f32, f32)> = Vec::new();
    for key in value.as_array().filter(|keys| !keys.is_empty()).ok_or_else(expected)? {
        let [frame, value] = key.as_array().map(Vec::as_slice).unwrap_or_default() else {
            return Err(expected());
        };
        let (frame, value) = number(frame).zip(number(value)).ok_or_else(expected)?;
        if !(0.0..=period).contains(&frame) {
            return Err(format!("{here}: frame {frame} is outside 0 to {period}"));
        }
        if keys.last().is_some_and(|&(last, _)| frame < last) {
            return Err(format!("{here}: frame {frame} comes before the key in front of it"));
        }
        keys.push((frame, value));
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::anim::CurveSegment;

    fn track(component: u32, segments: &[[f32; 3]]) -> ScalarTrack {
        ScalarTrack {
            target: "head".into(),
            target_kind: TargetKind::Node,
            target_type: PLAIN_NODE_TARGET,
            component,
            curve_name: format!("head.{component}"),
            segments: segments.iter().map(|&[duration, delta, base]| CurveSegment { duration, delta, base }).collect(),
        }
    }

    fn sample(segments: &[[f32; 3]], frame: f32) -> f32 {
        CachedCurve::from_segments("t", segments.iter().map(|&[duration, delta, base]| (duration, delta, base)))
            .unwrap()
            .sample(frame)
    }

    #[test]
    fn a_dumped_curve_compiles_back_to_the_values_it_had() {
        // A rise, a jump, a hold and a fall; rotations go through degrees.
        let segments = [[30.0, 0.5, -0.25], [30.0, 0.0, 1.5], [40.0, -1.5, 1.5]];
        let clip =
            ClipGroup { name: "nod".into(), period: 100.0, tracks: vec![track(3, &segments), track(1, &segments)] };
        let (text, targets) = write_clip(&clip).unwrap();
        assert_eq!(targets, 1);
        let file: Value = serde_json::from_str(&text).unwrap();
        for (name, rotation) in [("rx", true), ("ty", false)] {
            let mut keys = read_keys(&file["nodes"]["head"][name], 100.0, name).unwrap();
            if rotation {
                for key in &mut keys {
                    key.1 = f64::from(key.1).to_radians() as f32;
                }
            }
            let back = keyed_segments(name, &keys, 100.0).unwrap();
            for frame in 0..=100 {
                let (was, is) = (sample(&segments, frame as f32), sample(&back, frame as f32));
                assert!((was - is).abs() < 1e-6, "{name} at {frame}: {was} became {is}\n{text}");
            }
        }
    }

    #[test]
    fn a_value_that_holds_still_is_written_as_one_number() {
        let clip = ClipGroup {
            name: "still".into(),
            period: 9.0,
            tracks: vec![track(0, &[[4.0, 0.0, 2.0], [5.0, 0.0, 2.0]])],
        };
        let file: Value = serde_json::from_str(&write_clip(&clip).unwrap().0).unwrap();
        assert_eq!(file["nodes"]["head"]["tx"], 2.0);
    }

    #[test]
    fn keys_outside_the_period_or_out_of_order_are_refused() {
        const CASES: &[(&str, &str)] = &[
            ("past the period", "[[0, 1], [11, 2]]"),
            ("before the start", "[[-1, 1]]"),
            ("going back", "[[5, 1], [4, 2]]"),
            ("not a pair", "[[5, 1, 2]]"),
            ("empty", "[]"),
            ("text", "\"up\""),
        ];
        for (case, value) in CASES {
            let value: Value = serde_json::from_str(value).unwrap();
            assert!(read_keys(&value, 10.0, case).is_err(), "{case}");
        }
    }
}
