//! HGA group -> GLB animation (spec §6.2, amended): every control becomes an exact `OPENOSAKA_scalar_tracks` entry
//! (source `(duration, delta, base)` triples, by target name, independent of any model); the standard glTF
//! `translation`/`rotation`/`scale` channels are an error-bounded *preview* for Blender and other tools.
use std::collections::{BTreeMap, HashMap};

use crate::original::hga::{Hga, HgaControl, HgaCurve};
use openosaka_core::curve::CachedCurve;
use serde_json::{Value, json};

use crate::model::{Bin, FLOAT, GLB_CHUNK_ALIGN, glb, num, rotation};
use crate::source::cached_curve;
use crate::{ImportError, Result};

/// Name of the glTF extension carrying the exact curves (listed in `extensionsUsed` only).
pub(crate) const EXTENSION: &str = "OPENOSAKA_scalar_tracks";
/// Converts between glTF seconds and the runtime's 60 Hz animation frames. Source: `openosaka_sim::scheduler::INTERVAL_MS`.
pub(crate) const FRAMES_PER_SECOND: f32 = 60.0;
/// Bound on adjacent-second nudges when preserving distinct frame values. Source: IEEE 754 binary32 rounding.
const MAX_TIME_NUDGES: usize = 4;
/// Maximum roundtrip displacement of a preview key in source frames, measured in binary32 ULPs.
/// Source: IEEE 754 binary32 rounding.
const MAX_PREVIEW_FRAME_ULPS: usize = 2;
/// Rotation preview: maximum angle between the glTF slerp and the exact `qz*qy*qx` at an interval midpoint.
const ROTATION_TOLERANCE_DEG: f64 = 0.05;
/// A jump between the outgoing and incoming value at a segment boundary beyond this angle splits the key.
const ROTATION_SPLIT_DEG: f64 = 0.001;
/// Midpoint insertions along one branch before the preview gives up.
const MAX_DEPTH: u32 = 12;
/// Euler-angle change (rad) per interval above which a rotation interval is split regardless of the probes.
// The 0.05 deg bound is verified by the corpus test (`sampled_rotation_error_is_bounded`), not proven.
const MAX_SWING: f32 = 0.5;
/// Plain-node `target_type` (4): the runtime checks it against the node's record tag; `modpack/anim_in.rs` writes it on every track.
pub(crate) const PLAIN_NODE_TARGET: u32 = 4;
/// Skin-joint `target_type` (11): the runtime refuses a track whose type mismatches the joint's record tag.
pub(crate) const SKIN_JOINT_TARGET: u32 = 11;
/// Texture `target_type` (3), used by `target_kind` with the texture component range.
const TEXTURE_TARGET: u32 = 3;
/// Material `target_type` (1), used by `target_kind` with component 20.
const MATERIAL_TARGET: u32 = 1;
/// Components per node track: translation (0-2), rotation (3-5) and scale (6-8).
pub(crate) const TRS_COMPONENTS: u32 = 9;
/// Below this angle (rad) `slerp` uses linear weights instead of dividing by `sin(theta)`, which is near zero.
const SLERP_LINEAR_THETA: f64 = 1e-9;
/// Relative tolerance: two quaternion components closer than this, scaled by magnitude, are the same key value.
const DIFFERS_REL_EPS: f32 = 1e-6;
/// Components of a quaternion, the `width` of a rotation path (`[x, y, z, w]`).
pub(crate) const QUATERNION_WIDTH: usize = 4;
/// First Euler rotation component in the TRS list (rotation covers 3..6).
pub(crate) const ROTATION_FIRST: usize = 3;
/// Components a translation, rotation or scale path drives: x, y and z.
pub(crate) const PATH_COMPONENTS: usize = 3;

const GLTF_PATHS: [(&str, usize, usize); 3] = [("translation", 0, 3), ("rotation", 3, 4), ("scale", 6, 3)];

fn core(error: impl std::fmt::Display) -> ImportError {
    ImportError::Format(error.to_string())
}

/// Node/texture/material kind of an accepted `(target_type, component)` pair (`CachedClip::resolve` and the scene's
/// texture/transparency channels); `None` for any other pair.
fn target_kind(target_type: u32, component: u32) -> Option<&'static str> {
    match (target_type, component) {
        (PLAIN_NODE_TARGET | SKIN_JOINT_TARGET, 0..=8 | 13) => Some("node"),
        (TEXTURE_TARGET, 14..=19) => Some("texture"),
        (MATERIAL_TARGET, 20) => Some("material"),
        _ => None,
    }
}

/// Exact value of curve `c` at `t` as seen from the segment that *ends* at `t` (the left limit); equals
/// `sample(t)` wherever the curve is continuous.
fn left_limit(c: &CachedCurve<'_>, t: f32) -> f32 {
    let exact = c.sample(t);
    let segments = c.segments();
    let before = segments.partition_point(|s| s.start < t);
    let Some(s) = before.checked_sub(1).map(|i| segments[i]) else { return exact };
    let value = (t - s.start) / s.duration * s.delta + s.base;
    if value.is_finite() { value } else { exact }
}

/// The nine TRS scalars of one node: driven curves, otherwise the rest value.
struct Drive<'c, 'a> {
    curves: [Option<&'c CachedCurve<'a>>; 9],
    rest: Option<[f32; 9]>,
}

impl Drive<'_, '_> {
    fn comp(&self, i: usize, t: f32, outgoing: bool) -> f32 {
        match self.curves[i] {
            Some(c) if outgoing => left_limit(c, t),
            Some(c) => c.sample(t),
            None => self.rest.map_or(0.0, |rest| rest[i]),
        }
    }

    /// Value of one glTF path at `t` (`[x, y, z, w]`; `w` unused for translation/scale).
    fn value(&self, first: usize, width: usize, t: f32, outgoing: bool) -> [f32; 4] {
        let mut v = [0.0; 4];
        if width == QUATERNION_WIDTH {
            v = rotation(self.comp(3, t, outgoing), self.comp(4, t, outgoing), self.comp(5, t, outgoing));
        } else {
            for (k, slot) in v.iter_mut().take(3).enumerate() {
                *slot = self.comp(first + k, t, outgoing);
            }
        }
        v
    }
}

/// Angle in degrees between two unit quaternions (shortest way round).
pub(crate) fn angle_deg(a: [f32; 4], b: [f32; 4]) -> f64 {
    let (a, b) = (a.map(f64::from), b.map(f64::from));
    let dot: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let s = if dot < 0.0 { -1.0 } else { 1.0 };
    let norm = |f: &dyn Fn(f64, f64) -> f64| a.iter().zip(&b).map(|(x, y)| f(*x, s * *y).powi(2)).sum::<f64>().sqrt();
    2.0 * norm(&|x, y| x - y).atan2(norm(&|x, y| x + y)).to_degrees()
}

/// Slerp of two unit quaternions at `u` (hemisphere-aligned, as glTF consumers do).
pub(crate) fn slerp(a: [f32; 4], b: [f32; 4], u: f64) -> [f32; 4] {
    let (a, b) = (a.map(f64::from), b.map(f64::from));
    let mut dot: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let s = if dot < 0.0 { -1.0 } else { 1.0 };
    dot = (dot * s).min(1.0);
    let theta = dot.acos();
    let (wa, wb) = if theta < SLERP_LINEAR_THETA {
        (1.0 - u, u)
    } else {
        (((1.0 - u) * theta).sin() / theta.sin(), (u * theta).sin() / theta.sin())
    };
    [0, 1, 2, 3].map(|i| (a[i] * wa + s * b[i] * wb) as f32)
}

fn differs(width: usize, out: [f32; 4], incoming: [f32; 4]) -> bool {
    if width == QUATERNION_WIDTH {
        angle_deg(out, incoming) > ROTATION_SPLIT_DEG
    } else {
        out.iter()
            .zip(&incoming)
            .take(3)
            .any(|(a, b)| (a - b).abs() > DIFFERS_REL_EPS * 1.0f32.max(a.abs()).max(b.abs()))
    }
}

/// Inserts midpoint keys into `(ta, qa)..(tb, qb)` until slerp matches the exact rotation at 1/4, 1/2 and 3/4 of the
/// interval. An interval whose Euler angles swing by more than `MAX_SWING` rad is always split: slerp takes the short
/// way round, so multi-turn motion could otherwise match the exact rotation at the probes by aliasing.
fn refine(
    drive: &Drive<'_, '_>,
    (ta, qa): (f32, [f32; 4]),
    (tb, qb): (f32, [f32; 4]),
    depth: u32,
    out: &mut Vec<(f32, [f32; 4])>,
) -> Result<()> {
    let tm = ta + (tb - ta) / 2.0;
    let mut swing = 0.0f32;
    for i in 3..6 {
        swing = swing.max((drive.comp(i, tb, true) - drive.comp(i, ta, false)).abs());
    }
    let mut close = swing <= MAX_SWING;
    for u in [0.25, 0.5, 0.75] {
        if !close {
            break;
        }
        let t = ta + (tb - ta) * u as f32;
        let exact = drive.value(ROTATION_FIRST, QUATERNION_WIDTH, t, false);
        close = t <= ta
            || t >= tb
            || angle_deg(exact, slerp(qa, qb, f64::from(t - ta) / f64::from(tb - ta))) <= ROTATION_TOLERANCE_DEG;
    }
    if close {
        return Ok(());
    }
    if !(ta < tm && tm < tb) {
        return Err(ImportError::Contract(format!("rotation preview cannot subdivide interval at t={tm}")));
    }
    if depth >= MAX_DEPTH {
        return Err(ImportError::Contract(format!("rotation preview exceeds {MAX_DEPTH} subdivisions at t={tm}")));
    }
    let exact_mid = drive.value(ROTATION_FIRST, QUATERNION_WIDTH, tm, false);
    refine(drive, (ta, qa), (tm, exact_mid), depth + 1, out)?;
    out.push((tm, exact_mid));
    refine(drive, (tm, exact_mid), (tb, qb), depth + 1, out)
}

/// Keys of one glTF path: `None` when nothing in the path is driven, or when an undriven component has no rest.
/// Strictly increasing key times and their values.
type Keys = (Vec<f32>, Vec<[f32; 4]>);

fn path_keys(drive: &Drive<'_, '_>, first: usize, width: usize) -> Result<Option<Keys>> {
    let comps = PATH_COMPONENTS;
    let driven: Vec<&CachedCurve<'_>> = (first..first + comps).filter_map(|i| drive.curves[i]).collect();
    if driven.is_empty() || (driven.len() < comps && drive.rest.is_none()) {
        return Ok(None);
    }
    let mut times: Vec<f32> = Vec::new();
    for curve in driven {
        let segments = curve.segments();
        times.extend(segments.iter().map(|s| s.start));
        if let Some(last) = segments.last() {
            times.push(last.start + last.duration);
        }
    }
    times.sort_by(f32::total_cmp);
    times.dedup();
    let mut raw: Vec<(f32, [f32; 4])> = Vec::with_capacity(times.len());
    for (i, &t) in times.iter().enumerate() {
        let incoming = drive.value(first, width, t, false);
        let outgoing = drive.value(first, width, t, true);
        if i == 0 {
            raw.push((t, incoming));
        } else if i + 1 == times.len() {
            raw.push((t, outgoing));
        } else if differs(width, outgoing, incoming) {
            let after = t.next_up();
            if after >= times[i + 1] {
                return Err(ImportError::Contract(format!("discontinuity at t={t} leaves no room for a split key")));
            }
            raw.push((t, outgoing));
            raw.push((after, incoming));
        } else {
            raw.push((t, incoming));
        }
    }
    let mut keys = Vec::with_capacity(raw.len());
    for (i, &key) in raw.iter().enumerate() {
        if width == QUATERNION_WIDTH && i > 0 {
            let previous = raw[i - 1];
            let split_jump = key.0 == previous.0.next_up()
                && differs(
                    width,
                    drive.value(first, width, previous.0, false),
                    drive.value(first, width, previous.0, true),
                );
            if !split_jump {
                refine(drive, previous, key, 0, &mut keys)?;
            }
        }
        keys.push(key);
    }
    if width == QUATERNION_WIDTH {
        for i in 1..keys.len() {
            let dot: f32 = keys[i].1.iter().zip(&keys[i - 1].1).map(|(a, b)| a * b).sum();
            if dot < 0.0 {
                keys[i].1 = keys[i].1.map(|v| -v);
            }
        }
    }
    // A constant run needs only its endpoints; redundant boundaries can exceed glTF timestamp precision.
    if keys.len() > 2 {
        let mut retained = 1;
        for index in 1..keys.len() - 1 {
            if keys[retained - 1].1 == keys[index].1 && keys[index].1 == keys[index + 1].1 {
                continue;
            }
            keys[retained] = keys[index];
            retained += 1;
        }
        keys[retained] = keys[keys.len() - 1];
        keys.truncate(retained + 1);
    }
    if keys.windows(2).any(|w| w[0].0 >= w[1].0) {
        return Err(ImportError::Contract("preview key times are not strictly increasing".into()));
    }
    let times = keys.iter().map(|k| k.0).collect();
    Ok(Some((times, keys.into_iter().map(|k| k.1).collect())))
}

/// Converts one HGA group into a GLB: exact curves in `OPENOSAKA_scalar_tracks`, plus preview channels. `preview_rest(name)`
/// is the nine rest scalars of the first catalog model with a transform of that name.
pub fn group_to_glb(hga: &Hga<'_>, group: &str, preview_rest: &dyn Fn(&str) -> Option<[f32; 9]>) -> Result<Vec<u8>> {
    let contract = |msg: String| ImportError::Contract(format!("HGA group {group}: {msg}"));
    let found = hga.groups.iter().find(|g| g.name == group).ok_or_else(|| contract("missing".into()))?;
    let mut control_by_name: HashMap<&str, usize> = HashMap::with_capacity(hga.controls.len());
    for (i, c) in hga.controls.iter().enumerate() {
        control_by_name.entry(c.name).or_insert(i);
    }
    let mut curve_by_name: HashMap<&str, usize> = HashMap::with_capacity(hga.curves.len());
    for (i, c) in hga.curves.iter().enumerate() {
        curve_by_name.entry(c.name).or_insert(i);
    }

    let mut resolved: Vec<(&HgaControl<'_>, usize)> = Vec::with_capacity(found.control_names.len());
    let mut period: Option<f32> = None;
    let mut unsupported: Vec<String> = Vec::new();
    for name in &found.control_names {
        let control =
            &hga.controls[*control_by_name.get(name).ok_or_else(|| contract(format!("control {name} is missing")))?];
        let curve_index = *curve_by_name
            .get(control.curve)
            .ok_or_else(|| contract(format!("control {name}: curve {} is missing", control.curve)))?;
        let curve: &HgaCurve<'_> = &hga.curves[curve_index];
        if curve.segments.is_empty() {
            return Err(contract(format!("curve {} has no segments", curve.name)));
        }
        let total = curve.segments.iter().fold(0.0f32, |start, s| start + s.duration);
        match period {
            None => period = Some(total),
            Some(existing) if existing.to_bits() == total.to_bits() => {}
            Some(_) => return Err(contract(format!("curves disagree on the period (at control {name})"))),
        }
        if target_kind(control.target_type, control.component).is_none() {
            let pair = format!("(target_type {}, component {})", control.target_type, control.component);
            if !unsupported.contains(&pair) {
                unsupported.push(pair);
            }
        }
        resolved.push((control, curve_index));
    }
    if !unsupported.is_empty() {
        return Err(contract(format!("unsupported control pairs: {}", unsupported.join(", "))));
    }
    let period = period.ok_or_else(|| contract("has no controls".into()))?;

    let mut bin = Bin::default();
    let mut segment_accessors: HashMap<usize, usize> = HashMap::new();
    let mut tracks = Vec::with_capacity(resolved.len());
    let mut nodes: Vec<(&str, [Option<usize>; 9])> = Vec::new();
    for &(control, curve_index) in &resolved {
        let accessor = *segment_accessors.entry(curve_index).or_insert_with(|| {
            let segments = &hga.curves[curve_index].segments;
            let bytes: Vec<u8> =
                segments.iter().flat_map(|s| [s.duration, s.delta, s.base]).flat_map(f32::to_le_bytes).collect();
            let view = bin.view(&bytes, None, None);
            bin.accessor(json!({ "bufferView": view, "componentType": FLOAT, "count": segments.len(), "type": "VEC3" }))
        });
        let kind = target_kind(control.target_type, control.component).unwrap_or("node");
        tracks.push(json!({
            "target": Value::Object([(kind.to_string(), json!(control.target))].into_iter().collect()),
            "target_type": control.target_type,
            "component": control.component,
            "curve": control.curve,
            "mode": hga.curves[curve_index].mode,
            "segments": accessor,
        }));
        if matches!(control.target_type, PLAIN_NODE_TARGET | SKIN_JOINT_TARGET) && control.component < TRS_COMPONENTS {
            let slot = match nodes.iter().position(|(name, _)| *name == control.target) {
                Some(slot) => slot,
                None => {
                    nodes.push((control.target, [None; 9]));
                    nodes.len() - 1
                }
            };
            nodes[slot].1[control.component as usize] = Some(curve_index);
        }
    }

    let mut cached: BTreeMap<usize, CachedCurve<'_>> = BTreeMap::new();
    for (_, comps) in &nodes {
        for &index in comps.iter().flatten() {
            if let std::collections::btree_map::Entry::Vacant(slot) = cached.entry(index) {
                slot.insert(cached_curve(&hga.curves[index]).map_err(core)?);
            }
        }
    }

    let mut gl_nodes = Vec::new();
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for (name, comps) in &nodes {
        let drive = Drive { curves: comps.map(|c| c.and_then(|i| cached.get(&i))), rest: preview_rest(name) };
        // Without a rest, a node with any undriven TRS component has no preview at all.
        if drive.rest.is_none() && comps.iter().any(Option::is_none) {
            continue;
        }
        let here = format!("{group}/{name}");
        let node_index = gl_nodes.len();
        let mut any = false;
        for (path, first, width) in GLTF_PATHS {
            let Some((mut times, values)) = path_keys(&drive, first, width)? else { continue };
            let mut previous: Option<(f32, f32)> = None;
            for time in &mut times {
                let source_frame = *time;
                *time /= FRAMES_PER_SECOND;
                if let Some((last_seconds, last_frame)) = previous {
                    *time = time.max(last_seconds.next_up());
                    // Multiplication by 60 can round adjacent second values to one frame value.
                    for _ in 0..MAX_TIME_NUDGES {
                        if *time * FRAMES_PER_SECOND > last_frame {
                            break;
                        }
                        *time = time.next_up();
                    }
                    if *time * FRAMES_PER_SECOND <= last_frame {
                        return Err(contract(format!("{here}: preview times collapse when converted back to frames")));
                    }
                }
                let frame = *time * FRAMES_PER_SECOND;
                if !time.is_finite() || !frame.is_finite() {
                    return Err(contract(format!("{here}: preview times cannot be represented in seconds")));
                }
                let mut upper = source_frame;
                let mut lower = source_frame;
                for _ in 0..MAX_PREVIEW_FRAME_ULPS {
                    upper = upper.next_up();
                    lower = lower.next_down();
                }
                if frame < lower || frame > upper {
                    return Err(contract(format!(
                        "{here}: preview timing exceeds {MAX_PREVIEW_FRAME_ULPS} frame ULPs"
                    )));
                }
                previous = Some((*time, frame));
            }
            any = true;
            let time_bytes: Vec<u8> = times.iter().flat_map(|t| t.to_le_bytes()).collect();
            let value_bytes: Vec<u8> =
                values.iter().flat_map(|v| v[..width].iter().flat_map(|c| c.to_le_bytes())).collect();
            let time_view = bin.view(&time_bytes, None, None);
            let input = bin.accessor(json!({
                "bufferView": time_view, "componentType": FLOAT, "count": times.len(), "type": "SCALAR",
                "min": [num(&here, times[0])?], "max": [num(&here, times[times.len() - 1])?],
            }));
            let value_view = bin.view(&value_bytes, None, None);
            let output = bin.accessor(json!({
                "bufferView": value_view, "componentType": FLOAT, "count": values.len(),
                "type": if width == 4 { "VEC4" } else { "VEC3" },
            }));
            samplers.push(json!({ "input": input, "output": output, "interpolation": "LINEAR" }));
            channels.push(json!({ "sampler": samplers.len() - 1, "target": { "node": node_index, "path": path } }));
        }
        if any {
            let mut node = json!({ "name": name });
            if let Some(rest) = drive.rest {
                node["translation"] = json!([num(&here, rest[0])?, num(&here, rest[1])?, num(&here, rest[2])?]);
                node["rotation"] = Value::Array(
                    rotation(rest[3], rest[4], rest[5]).iter().map(|v| num(&here, *v)).collect::<Result<_>>()?,
                );
                node["scale"] = json!([num(&here, rest[6])?, num(&here, rest[7])?, num(&here, rest[8])?]);
            }
            gl_nodes.push(node);
        }
    }

    let ext = Value::Object(
        [(EXTENSION.to_string(), json!({ "group": group, "period": num(group, period)?, "tracks": tracks }))]
            .into_iter()
            .collect(),
    );
    let mut root = json!({
        "asset": { "version": "2.0", "generator": "openosaka-import" },
        "extensionsUsed": [EXTENSION],
        "extensions": ext,
    });
    if !channels.is_empty() {
        root["animations"] = json!([{ "name": group, "samplers": samplers, "channels": channels }]);
    }
    if !gl_nodes.is_empty() {
        root["scene"] = json!(0);
        root["scenes"] = json!([{ "name": group, "nodes": (0..gl_nodes.len()).collect::<Vec<_>>() }]);
        root["nodes"] = Value::Array(gl_nodes);
    }
    while !bin.data.len().is_multiple_of(GLB_CHUNK_ALIGN) {
        bin.data.push(0);
    }
    root["buffers"] = json!([{ "byteLength": bin.data.len() }]);
    root["bufferViews"] = Value::Array(bin.views);
    root["accessors"] = Value::Array(bin.accessors);
    glb(&root, &bin.data)
}
