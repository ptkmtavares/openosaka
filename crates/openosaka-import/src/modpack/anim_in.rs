//! Mod animations: a GLB animation with the standard `translation`/`rotation`/`scale` channels becomes the
//! format the runtime reads, `OPENOSAKA_scalar_tracks`: one `(duration, delta, base)` curve per TRS component (0-8) of each
//! channel of each animated node, by node name (the runtime binds it to whatever model resolves that name).
//!
//! It is an approximation, not an exact conversion. The runtime holds a rotation as three Euler scalars in radians,
//! composed `Rz * Ry * Rx` (`crate::model::rotation`) and each interpolated linearly, while glTF slerps a quaternion.
//! Rotation keys are therefore turned into Euler angles on one continuous branch (no jump across +-pi, nor through the
//! `(a + pi, pi - b, c + pi)` twin), and an interval is split at the instant of its worst error until the angle
//! between the original slerp and the reconstructed rotation is within [`TARGET_DEG`] (0.04 degrees, inside the 0.05-degree promise).
//! Translation and scale are linear in both worlds, so their keys are copied; `STEP` becomes a hold plus a ramp of 1/1000
//! of the step that ends on the next key.
//!
//! The input is a mod's file: indices and offsets are validated before use, and every number is checked finite before
//! it reaches a curve.

use openosaka_content::model::glb::{
    AccessorRequest, AccessorType, ChunkPolicy, ComponentType, parse_glb_chunks_with, read_accessor_elements,
};
use openosaka_core::bytes::ByteReader;
use serde_json::{Value, json};

use super::reject;
use crate::Result;
use crate::anim::{
    EXTENSION, FRAMES_PER_SECOND, PATH_COMPONENTS, PLAIN_NODE_TARGET, QUATERNION_WIDTH, ROTATION_FIRST, TRS_COMPONENTS,
    angle_deg, slerp,
};
use crate::model::{Bin, F32_BYTES, FLOAT, GLB_CHUNK_ALIGN, glb, num, rotation};

/// First scale component in the TRS list (scale covers 6..9).
const SCALE_FIRST: usize = 6;

/// Worst rotation error the subdivision aims for, in degrees of the rotation that takes the reconstruction to the
/// original (the angle of the relative rotation, twice the angle `angle_deg` measures between the quaternions as
/// 4-vectors): under the 0.05 promise, so the error between two probes stays inside it as well.
const TARGET_DEG: f64 = 0.04;
/// Instants checked inside each interval.
const PROBES: u32 = 32;
/// Output segments one component may have, counted after `STEP` ramps and the holds before the first and after the last
/// key (rotation included; the Euler subdivision shares it). More is refused.
pub(super) const MAX_SEGMENTS: usize = 16384;
/// Keys per accessor (a mod file is at most 256 MiB; this bounds the work spent on it).
const MAX_KEYS: usize = 1 << 20;
/// Keys over all the channels of one file (channels may share accessors, so this is not bounded by the file size).
const MAX_TOTAL_KEYS: usize = 4 << 20;
/// A `STEP` jump takes this fraction of the step it ends.
const STEP_JUMP: f32 = 1.0 / 1000.0;
/// Below this, `cos(beta)` is too small to tell `alpha` from `gamma` (gimbal lock): keep the previous key's split.
const POLE: f64 = 1e-5;
const COMPONENTS: [&str; 9] = ["tx", "ty", "tz", "rx", "ry", "rz", "sx", "sy", "sz"];
/// Curve `mode` written on every track: the only mode `openosaka-content` accepts; it rejects any other.
const CURVE_MODE: u32 = 0;
/// Most ULP steps when nudging a segment duration so `start + duration` lands on the key time; stops early once it lands.
const DURATION_NUDGE_STEPS: u32 = 4;

/// Converts a glTF animation into a GLB carrying `OPENOSAKA_scalar_tracks` (the format `group_to_glb` writes, without the
/// preview). `group` is the clip name the runtime asks for. Only the components of the channels the file has get a
/// track (translation 0-2, rotation 3-5, scale 6-8): nothing is pinned to a rest, the target model keeps its own values
/// for the others, so `rest` is not needed and is ignored (the parameter stays for the contract).
///
/// Every track gets `target_type` 4. The runtime checks it against the record tag of the target node (4 plain, 11 skin
/// joint) and refuses a mismatch, so a clip that drives joints needs the tags of the models it is played on: `mod
/// build` uses the internal variant that takes them from the base models.
pub fn convert_animation(group: &str, glb: &[u8], _rest: &dyn Fn(&str) -> Option<[f32; 9]>) -> Result<Vec<u8>> {
    convert_nodes(group, glb, &|_| Ok(None))
}

/// Whether the GLB already carries `OPENOSAKA_scalar_tracks` (then it is kept as is and validated, not converted).
pub(super) fn has_exact_tracks(bytes: &[u8]) -> Result<bool> {
    let gltf = Gltf::parse(bytes)?;
    Ok(gltf.json.get("extensions").and_then(|e| e.get(EXTENSION)).is_some())
}

pub(super) fn convert_nodes(
    group: &str,
    bytes: &[u8],
    target_type: &dyn Fn(&str) -> Result<Option<u32>>,
) -> Result<Vec<u8>> {
    if group.is_empty() {
        return Err(reject("animation group name (the file name) is empty"));
    }
    let gltf = Gltf::parse(bytes)?;
    let (clips, period) = read_clip(&gltf)?;

    let mut tracks = Vec::with_capacity(clips.len() * TRS_COMPONENTS as usize);
    for clip in &clips {
        let tag = target_type(&clip.name)?.unwrap_or(PLAIN_NODE_TARGET);
        for (component, segments) in node_components(clip, period)? {
            tracks.push(Track {
                kind: "node",
                curve: format!("{}.{}", clip.name, COMPONENTS.get(component).copied().unwrap_or("?")),
                target: clip.name.clone(),
                target_type: tag,
                component: component as u32,
                segments,
            });
        }
    }
    exact_glb(group, period, "openosaka-import (mod animation)", &tracks)
}

/// One scalar curve of a clip to write.
pub(super) struct Track {
    /// The kind of the target: `node`, `texture` or `material`.
    pub(super) kind: &'static str,
    pub(super) target: String,
    pub(super) target_type: u32,
    pub(super) component: u32,
    pub(super) curve: String,
    /// `(duration, delta, base)` segments in frames.
    pub(super) segments: Vec<[f32; 3]>,
}

/// A GLB that carries `tracks` as `OPENOSAKA_scalar_tracks`; `generator` names what wrote it.
pub(super) fn exact_glb(group: &str, period: f32, generator: &str, tracks: &[Track]) -> Result<Vec<u8>> {
    let mut bin = Bin::default();
    let mut written = Vec::with_capacity(tracks.len());
    for track in tracks {
        let data: Vec<u8> = track.segments.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let view = bin.view(&data, None, None);
        let accessor = bin.accessor(
            json!({ "bufferView": view, "componentType": FLOAT, "count": track.segments.len(), "type": "VEC3" }),
        );
        let target: serde_json::Map<String, Value> =
            [(track.kind.to_owned(), Value::from(track.target.as_str()))].into_iter().collect();
        written.push(json!({
            "target": target,
            "target_type": track.target_type,
            "component": track.component,
            "curve": track.curve,
            "mode": CURVE_MODE,
            "segments": accessor,
        }));
    }

    let ext = Value::Object(
        [(EXTENSION.to_string(), json!({ "group": group, "period": num(group, period)?, "tracks": written }))]
            .into_iter()
            .collect(),
    );
    let mut root = json!({
        "asset": { "version": "2.0", "generator": generator },
        "extensionsUsed": [EXTENSION],
        "extensions": ext,
    });
    while !bin.data.len().is_multiple_of(GLB_CHUNK_ALIGN) {
        bin.data.push(0);
    }
    root["buffers"] = json!([{ "byteLength": bin.data.len() }]);
    root["bufferViews"] = Value::Array(bin.views);
    root["accessors"] = Value::Array(bin.accessors);
    glb(&root, &bin.data)
}

// ------------------------------------------------------------------------------------------------- reading

pub(super) fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    ByteReader::new(bytes.get(at..)?).u32_le()
}

pub(super) fn index(value: Option<&Value>) -> Option<usize> {
    value.and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok())
}

pub(super) struct Gltf<'a> {
    pub(super) json: Value,
    pub(super) bin: &'a [u8],
}

impl<'a> Gltf<'a> {
    pub(super) fn parse(bytes: &'a [u8]) -> Result<Self> {
        let (json, bin) = parse_glb_chunks_with("animation", bytes, ChunkPolicy::IgnoreExtra)
            .map_err(|e| reject(format!("not a valid GLB: {e}")))?;
        if !json.is_object() {
            return Err(reject("not a valid GLB: JSON must be an object"));
        }
        Ok(Self { json, bin })
    }

    pub(super) fn array(&self, key: &str) -> &[Value] {
        self.json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
    }

    /// Floats of an accessor (`SCALAR`, `VEC3` or `VEC4` of FLOAT, `count * components` values), through its view's stride.
    fn accessor(&self, accessor: usize, kind: AccessorType, label: &str) -> Result<Vec<f32>> {
        let here = format!("{label}: accessor {accessor}");
        let width = kind.components();
        let found = self.array("accessors").get(accessor).ok_or_else(|| reject(format!("{here} does not exist")))?;
        if found.get("sparse").is_some() {
            return Err(reject(format!(
                "{here} is sparse (`sparse`), which is unsupported; export keys without a sparse accessor"
            )));
        }
        if found.get("type").and_then(Value::as_str) != Some(kind.name()) {
            return Err(reject(format!("{here} must be {}", kind.name())));
        }
        if found.get("componentType").and_then(Value::as_u64) != Some(u64::from(FLOAT)) {
            return Err(reject(format!(
                "{here}: only FLOAT componentType (5126) is supported; normalized integers are not"
            )));
        }
        let count = index(found.get("count"))
            .filter(|n| (1..=MAX_KEYS).contains(n))
            .ok_or_else(|| reject(format!("{here}: invalid `count` (must be 1 to {MAX_KEYS})")))?;
        let view = index(found.get("bufferView"))
            .and_then(|i| self.array("bufferViews").get(i))
            .ok_or_else(|| reject(format!("{here} has no valid bufferView")))?;
        if view.get("buffer").is_some_and(|b| b.as_u64() != Some(0)) {
            return Err(reject(format!("{here}: only buffer 0 (the BIN chunk) is supported")));
        }
        if view.get("byteOffset").is_some_and(|v| index(Some(v)).is_none())
            || found.get("byteOffset").is_some_and(|v| index(Some(v)).is_none())
        {
            return Err(reject(format!("{here}: invalid byteOffset")));
        }
        if view.get("byteStride").is_some_and(|v| index(Some(v)).is_none_or(|s| s < width * F32_BYTES)) {
            return Err(reject(format!("{here}: invalid byteStride")));
        }

        let elements = read_accessor_elements(
            label,
            &self.json,
            self.bin,
            accessor,
            AccessorRequest::new(kind, ComponentType::Float),
        )
        .map_err(|e| reject(e.to_string()))?;
        let mut values = Vec::with_capacity(count * width);
        for i in 0..count {
            let element = elements.get(i).ok_or_else(|| reject(format!("{here} extends past the BIN chunk")))?;
            for k in 0..width {
                let value = le32(element, k * F32_BYTES)
                    .map(f32::from_bits)
                    .ok_or_else(|| reject(format!("{here} extends past the BIN chunk")))?;
                if !value.is_finite() {
                    return Err(reject(format!("{here}: non-finite value at key {i}")));
                }
                values.push(value);
            }
        }
        Ok(values)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Path {
    Translation,
    Rotation,
    Scale,
}

/// Keys of one channel: `values` holds 3 floats per key (4 for a rotation, unit and hemisphere-aligned).
struct Channel {
    times: Vec<f32>,
    values: Vec<f32>,
    step: bool,
}

/// The channels of one animated node.
struct NodeClip {
    name: String,
    node: usize,
    translation: Option<Channel>,
    rotation: Option<Channel>,
    scale: Option<Channel>,
}

fn unit(q: [f32; 4]) -> Option<[f32; 4]> {
    let norm = q.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
    (norm.is_finite() && norm > 1e-6).then(|| q.map(|v| (f64::from(v) / norm) as f32))
}

/// The animated nodes in first-use order, and the period (the largest input time).
fn read_clip(gltf: &Gltf<'_>) -> Result<(Vec<NodeClip>, f32)> {
    let animation = match gltf.array("animations") {
        [one] => one,
        [] => return Err(reject("GLB has no animations (or `OPENOSAKA_scalar_tracks`)")),
        many => return Err(reject(format!("GLB has {} animations; use one file per animation", many.len()))),
    };
    let channels = animation.get("channels").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    if channels.is_empty() {
        return Err(reject("animation has no channels"));
    }
    let samplers = animation.get("samplers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let nodes = gltf.array("nodes");

    let mut clips: Vec<NodeClip> = Vec::new();
    let mut period = 0.0f32;
    let mut total_keys = 0usize;
    for (i, channel) in channels.iter().enumerate() {
        let (target, keys) = read_channel(gltf, nodes, samplers, channel, i, &mut total_keys)?;
        assemble_channel(&mut clips, &mut period, target, keys)?;
    }
    if !(period > 0.0 && period.is_finite()) {
        return Err(reject("animation duration is zero: no key is after t=0"));
    }
    Ok((clips, period))
}

struct ChannelTarget<'a> {
    name: &'a str,
    node: usize,
    path: Path,
    path_name: &'a str,
}

fn read_channel<'a>(
    gltf: &Gltf<'_>,
    nodes: &'a [Value],
    samplers: &[Value],
    channel: &'a Value,
    channel_index: usize,
    total_keys: &mut usize,
) -> Result<(ChannelTarget<'a>, Channel)> {
    let here = format!("channel {channel_index}");
    let target = channel.get("target");
    let path_name = target
        .and_then(|t| t.get("path"))
        .and_then(Value::as_str)
        .ok_or_else(|| reject(format!("{here}: target has no `path`")))?;
    let path = match path_name {
        "translation" => Path::Translation,
        "rotation" => Path::Rotation,
        "scale" => Path::Scale,
        "weights" => return Err(reject(format!("{here}: `weights` channel (morph targets) is unsupported"))),
        other => {
            return Err(reject(format!(
                "{here}: path `{other}` is unsupported (only translation, rotation, and scale are supported)"
            )));
        }
    };
    let node_index = index(target.and_then(|t| t.get("node")))
        .ok_or_else(|| reject(format!("{here}: target has no node (`target.node`)")))?;
    let node = nodes.get(node_index).ok_or_else(|| reject(format!("{here}: node {node_index} does not exist")))?;
    let name = node
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| reject(format!("{here}: node {node_index} has no name (animations bind by node name)")))?;
    let sampler = index(channel.get("sampler"))
        .and_then(|s| samplers.get(s))
        .ok_or_else(|| reject(format!("{here}: sampler does not exist")))?;
    let step = match sampler.get("interpolation").and_then(Value::as_str).unwrap_or("LINEAR") {
        "LINEAR" => false,
        "STEP" => true,
        "CUBICSPLINE" => {
            return Err(reject(format!("{here}: `CUBICSPLINE` interpolation is unsupported; use LINEAR or STEP")));
        }
        other => return Err(reject(format!("{here}: unknown interpolation `{other}`"))),
    };
    let keys = read_channel_keys(gltf, sampler, path, step, &here, total_keys)?;
    Ok((ChannelTarget { name, node: node_index, path, path_name }, keys))
}

fn read_channel_keys(
    gltf: &Gltf<'_>,
    sampler: &Value,
    path: Path,
    step: bool,
    here: &str,
    total_keys: &mut usize,
) -> Result<Channel> {
    let accessor_of =
        |key: &str| index(sampler.get(key)).ok_or_else(|| reject(format!("{here}: sampler has no `{key}`")));
    let mut times = gltf.accessor(accessor_of("input")?, AccessorType::Scalar, here)?;
    *total_keys += times.len();
    if *total_keys > MAX_TOTAL_KEYS {
        return Err(reject(format!("{here}: animation exceeds {MAX_TOTAL_KEYS} total keys")));
    }
    let width = if path == Path::Rotation { QUATERNION_WIDTH } else { PATH_COMPONENTS };
    let mut values = gltf.accessor(
        accessor_of("output")?,
        if width == QUATERNION_WIDTH { AccessorType::Vec4 } else { AccessorType::Vec3 },
        here,
    )?;
    if values.len() / width != times.len() {
        return Err(reject(format!("{here}: {} key times and {} values", times.len(), values.len() / width)));
    }
    if times.first().is_some_and(|t| *t < 0.0) {
        return Err(reject(format!("{here}: negative time")));
    }
    if times.windows(2).any(|w| w[0] >= w[1]) {
        return Err(reject(format!("{here}: key times are not strictly increasing")));
    }
    let mut previous = None;
    for time in &mut times {
        *time *= FRAMES_PER_SECOND;
        if !time.is_finite() {
            return Err(reject(format!("{here}: key time overflows when converted to frames")));
        }
        if previous.is_some_and(|p| p >= *time) {
            return Err(reject(format!("{here}: key times collapse when converted to frames")));
        }
        previous = Some(*time);
    }
    if path == Path::Rotation {
        let mut quats = Vec::with_capacity(times.len());
        for &raw in values.as_chunks::<QUATERNION_WIDTH>().0 {
            quats.push(unit(raw).ok_or_else(|| reject(format!("{here}: zero-length quaternion")))?);
        }
        // Same hemisphere as the previous key: what glTF's slerp (the short way round) interpolates.
        let mut previous: Option<[f32; 4]> = None;
        for q in &mut quats {
            if previous.is_some_and(|p| p.iter().zip(q.iter()).map(|(a, b)| a * b).sum::<f32>() < 0.0) {
                *q = q.map(|v| -v);
            }
            previous = Some(*q);
        }
        values = quats.concat();
    }
    Ok(Channel { times, values, step })
}

fn assemble_channel(
    clips: &mut Vec<NodeClip>,
    period: &mut f32,
    target: ChannelTarget<'_>,
    keys: Channel,
) -> Result<()> {
    let ChannelTarget { name, node: node_index, path, path_name } = target;
    let slot = match clips.iter().position(|c| c.name == name) {
        Some(slot) => slot,
        None => {
            clips.push(NodeClip {
                name: name.to_owned(),
                node: node_index,
                translation: None,
                rotation: None,
                scale: None,
            });
            clips.len() - 1
        }
    };
    let clip = clips.get_mut(slot).ok_or_else(|| reject("invalid internal state"))?;
    if clip.node != node_index {
        return Err(reject(format!("duplicate target: two animated nodes are named `{name}`")));
    }
    let place = match path {
        Path::Translation => &mut clip.translation,
        Path::Rotation => &mut clip.rotation,
        Path::Scale => &mut clip.scale,
    };
    if place.is_some() {
        return Err(reject(format!(
            "duplicate target: `{path_name}` channel for node `{name}` appears more than once"
        )));
    }
    if let Some(last) = keys.times.last() {
        *period = period.max(*last);
    }
    *place = Some(keys);
    Ok(())
}

// ------------------------------------------------------------------------------------------------ rotation

fn wrap(angle: f64, near: f64) -> f64 {
    angle - std::f64::consts::TAU * ((angle - near) / std::f64::consts::TAU).round()
}

/// `[rx, ry, rz]` with `rotation(rx, ry, rz) == +-q`, on the branch nearest `near` (the previous key) when there is one.
/// The angles come from the half-angle sums `q = qz * qy * qx` gives: `w+y = P cos(g-a)`, `z-x = P sin(g-a)`,
/// `w-y = Q cos(g+a)`, `z+x = Q sin(g+a)` with `P = cos b + sin b`, `Q = cos b - sin b` (halved angles), which stays
/// well conditioned next to the poles of `ry` where `atan2` of single matrix entries does not.
pub(super) fn euler(q: [f32; 4], near: Option<[f32; 3]>) -> [f32; 3] {
    let [x, y, z, w] = q.map(f64::from);
    let (p, m) = ((w + y).hypot(z - x), (w - y).hypot(z + x));
    let beta = 2.0 * (p - m).atan2(p + m);
    let near = near.map(|n| n.map(f64::from));
    let diff = if p > POLE { 2.0 * (z - x).atan2(w + y) } else { near.map_or(0.0, |n| n[2] - n[0]) };
    let sum = if m > POLE { 2.0 * (z + x).atan2(w - y) } else { near.map_or(0.0, |n| n[2] + n[0]) };
    let base = [(sum - diff) / 2.0, beta, (sum + diff) / 2.0];
    let Some(near) = near else { return base.map(|a| wrap(a, 0.0) as f32) };
    let fit = |e: [f64; 3]| {
        let e = [wrap(e[0], near[0]), wrap(e[1], near[1]), wrap(e[2], near[2])];
        (e.iter().zip(&near).map(|(a, b)| (a - b).powi(2)).sum::<f64>(), e)
    };
    let twin = [base[0] + std::f64::consts::PI, std::f64::consts::PI - base[1], base[2] + std::f64::consts::PI];
    let ((da, a), (db, b)) = (fit(base), fit(twin));
    (if db < da { b } else { a }).map(|v| v as f32)
}

/// Worst `(error in degrees, time)` of the reconstruction over `cur..top` (Euler angles interpolated linearly)
/// against the original slerp between `(t0, q0)` and `(t1, q1)`, which both lie inside.
fn worst_probe(cur: (f32, [f32; 3]), top: (f32, [f32; 3]), original: (f32, [f32; 4], f32, [f32; 4])) -> (f64, f64) {
    let (t0, q0, t1, q1) = original;
    let span = f64::from(top.0) - f64::from(cur.0);
    let mut worst = (0.0, f64::from(cur.0));
    for j in 1..PROBES {
        let s = f64::from(j) / f64::from(PROBES);
        let t = f64::from(cur.0) + s * span;
        let u = (t - f64::from(t0)) / (f64::from(t1) - f64::from(t0));
        let e: [f32; 3] =
            std::array::from_fn(|i| (f64::from(cur.1[i]) + s * (f64::from(top.1[i]) - f64::from(cur.1[i]))) as f32);
        let error = 2.0 * angle_deg(slerp(q0, q1, u), rotation(e[0], e[1], e[2]));
        if error > worst.0 {
            worst = (error, t);
        }
    }
    worst
}

/// Euler keys `(time, [rx, ry, rz])` of a rotation channel: the input keys, plus (for `LINEAR`) the keys that bring the
/// reconstruction within [`TARGET_DEG`] of the original slerp. The interval from the last emitted key to the next
/// wanted one is checked with the angles the runtime will interpolate, then split at its worst instant if it fails.
fn rotation_keys(name: &str, times: &[f32], quats: &[[f32; 4]], step: bool) -> Result<Vec<(f32, [f32; 3])>> {
    let (Some(&t_first), Some(&q_first)) = (times.first(), quats.first()) else {
        return Err(reject(format!("node `{name}`: rotation channel has no keys")));
    };
    let mut keys = vec![(t_first, euler(q_first, None))];
    for (t, q) in times.windows(2).zip(quats.windows(2)) {
        let ([t0, t1], [q0, q1]) = (t, q) else { continue };
        let (t0, t1, q0, q1) = (*t0, *t1, *q0, *q1);
        if step {
            let near = keys.last().map(|k| k.1);
            keys.push((t1, euler(q1, near)));
            continue;
        }
        let mut pending = vec![(t1, q1)];
        while let Some(&(top_t, top_q)) = pending.last() {
            let Some(&(cur_t, cur_e)) = keys.last() else { break };
            let top_e = euler(top_q, Some(cur_e));
            let (error, at) = worst_probe((cur_t, cur_e), (top_t, top_e), (t0, q0, t1, q1));
            // Within tolerance, or no instant the runtime can sample between the two keys: nothing to refine.
            let (lo, hi) = (cur_t.next_up(), top_t.next_down());
            if error <= TARGET_DEG || lo > hi {
                keys.push((top_t, top_e));
                pending.pop();
                continue;
            }
            if keys.len() + pending.len() > MAX_SEGMENTS {
                return Err(reject(format!(
                    "node `{name}`: rotation needs more than {MAX_SEGMENTS} segments to stay within {TARGET_DEG}° (near t={at:.4}); smooth or simplify the curve"
                )));
            }
            let split = (at as f32).clamp(lo, hi);
            let u = (f64::from(split) - f64::from(t0)) / (f64::from(t1) - f64::from(t0));
            pending.push((split, slerp(q0, q1, u)));
        }
    }
    Ok(keys)
}

// ------------------------------------------------------------------------------------------------- segments

/// The runtime's cumulative arithmetic: segment `k` starts at the f32 sum of the durations before it.
struct Builder<'a> {
    label: &'a str,
    start: f32,
    out: Vec<[f32; 3]>,
}

impl Builder<'_> {
    /// A segment from the current start to `end`, going from `base` by `delta`. The duration is nudged so that the
    /// runtime's `start + duration` lands exactly on `end` and a key time never drifts.
    fn to(&mut self, end: f32, delta: f32, base: f32) -> Result<()> {
        let mut duration = end - self.start;
        for _ in 0..DURATION_NUDGE_STEPS {
            let reached = self.start + duration;
            if reached == end {
                break;
            }
            duration = if reached < end { duration.next_up() } else { duration.next_down() };
        }
        if !(duration > 0.0 && duration.is_finite() && delta.is_finite() && base.is_finite()) {
            return Err(reject(format!(
                "{}: adjacent keys or values are too large for f32 (near t={end})",
                self.label
            )));
        }
        if self.out.len() >= MAX_SEGMENTS {
            return Err(reject(format!(
                "{}: curve exceeds {MAX_SEGMENTS} segments (including STEP ramps and holds at the beginning and end); reduce the number of keys",
                self.label
            )));
        }
        self.out.push([duration, delta, base]);
        self.start += duration;
        Ok(())
    }

    fn hold_to(&mut self, end: f32, value: f32) -> Result<()> {
        if end > self.start { self.to(end, 0.0, value) } else { Ok(()) }
    }
}

/// Segments of one scalar over the keys `(times, values)`, covering `[0, period]`: the first value is held until the
/// first key, the last one after the last key.
fn segments(label: &str, times: &[f32], values: &[f32], step: bool, period: f32) -> Result<Vec<[f32; 3]>> {
    let (Some(&t_first), Some(&v_first)) = (times.first(), values.first()) else {
        return Err(reject(format!("{label}: channel has no keys")));
    };
    let mut builder = Builder { label, start: 0.0, out: Vec::new() };
    if t_first > 0.0 {
        builder.to(t_first, 0.0, v_first)?;
    }
    for (t, v) in times.windows(2).zip(values.windows(2)) {
        let ([t_a, t_b], [v_a, v_b]) = (t, v) else { continue };
        let (t_a, t_b, v_a, v_b) = (*t_a, *t_b, *v_a, *v_b);
        let delta = v_b - v_a;
        if !step || delta == 0.0 {
            builder.to(t_b, if step { 0.0 } else { delta }, v_a)?;
            continue;
        }
        // Hold, then the jump as a short ramp that ends on the key (never beyond the two values).
        let hold_end = (t_b - (t_b - t_a) * STEP_JUMP).min(t_b.next_down());
        if hold_end > builder.start {
            builder.to(hold_end, 0.0, v_a)?;
        }
        builder.to(t_b, delta, v_a)?;
    }
    if let (Some(&t_last), Some(&v_last)) = (times.last(), values.last())
        && t_last < period
    {
        builder.hold_to(period, v_last)?;
    }
    Ok(builder.out)
}

/// Segments of one scalar over `keys` of `(frame, value)` with non-decreasing frames, covering `[0, period]`: linear
/// between keys, held before the first and after the last, and two keys on one frame make the value jump there.
pub(super) fn keyed_segments(label: &str, keys: &[(f32, f32)], period: f32) -> Result<Vec<[f32; 3]>> {
    let (Some(&(t_first, v_first)), Some(&(_, v_last))) = (keys.first(), keys.last()) else {
        return Err(reject(format!("{label}: no keys")));
    };
    let mut builder = Builder { label, start: 0.0, out: Vec::new() };
    builder.hold_to(t_first, v_first)?;
    for pair in keys.windows(2) {
        let &[(_, from), (end, to)] = pair else { continue };
        if end > builder.start {
            builder.to(end, to - from, from)?;
        }
    }
    builder.hold_to(period, v_last)?;
    Ok(builder.out)
}

fn column(values: &[f32], width: usize, k: usize) -> Vec<f32> {
    values.chunks_exact(width).filter_map(|chunk| chunk.get(k).copied()).collect()
}

/// The curves of a node: `(component, segments)` for the components of the channels the clip has (0-2 translation,
/// 3-5 rotation, 6-8 scale), nothing for the others: the runtime keeps what the target model has there.
fn node_components(clip: &NodeClip, period: f32) -> Result<Vec<(usize, Vec<[f32; 3]>)>> {
    let label = |c: usize| format!("node `{}`, {}", clip.name, COMPONENTS.get(c).copied().unwrap_or("?"));
    let mut out = Vec::new();
    for (first, channel) in [(0usize, &clip.translation), (SCALE_FIRST, &clip.scale)] {
        let Some(channel) = channel else { continue };
        for k in 0..3 {
            out.push((
                first + k,
                segments(
                    &label(first + k),
                    &channel.times,
                    &column(&channel.values, PATH_COMPONENTS, k),
                    channel.step,
                    period,
                )?,
            ));
        }
    }
    if let Some(channel) = &clip.rotation {
        let quats: Vec<[f32; 4]> = channel.values.as_chunks::<QUATERNION_WIDTH>().0.to_vec();
        let keys = rotation_keys(&clip.name, &channel.times, &quats, channel.step)?;
        let times: Vec<f32> = keys.iter().map(|k| k.0).collect();
        for k in 0..3 {
            let values: Vec<f32> = keys.iter().filter_map(|key| key.1.get(k).copied()).collect();
            out.push((
                ROTATION_FIRST + k,
                segments(&label(ROTATION_FIRST + k), &times, &values, channel.step, period)?,
            ));
        }
    }
    out.sort_by_key(|(component, _)| *component);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random unit quaternions, plus the axis-aligned and pole cases.
    fn quats() -> Vec<[f32; 4]> {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let mut all: Vec<[f32; 4]> =
            (0..2000).filter_map(|_| unit([next() as f32, next() as f32, next() as f32, next() as f32])).collect();
        let s = std::f32::consts::FRAC_1_SQRT_2;
        all.extend([
            [0.0, 0.0, 0.0, 1.0],
            [s, 0.0, 0.0, s],
            [0.0, s, 0.0, s],
            [0.0, 0.0, s, s],
            [0.0, -s, 0.0, s],
            [0.5, 0.5, 0.5, 0.5],
            [0.5, -0.5, 0.5, 0.5],
            [0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
        ]);
        all
    }

    #[test]
    fn euler_inverts_rotation_everywhere() {
        for q in quats() {
            let angles = euler(q, None);
            let back = rotation(angles[0], angles[1], angles[2]);
            assert!(angle_deg(q, back) < 1e-4, "{q:?} -> {angles:?} -> {back:?}");
            // The branch nearest a neighbour is the same rotation.
            let near = [angles[0] + 7.0, angles[1] - 0.3, angles[2] - 5.0];
            let again = euler(q, Some(near));
            assert!(angle_deg(q, rotation(again[0], again[1], again[2])) < 1e-4, "{q:?} near {near:?}");
        }
    }

    #[test]
    fn tiny_times_land_exactly_on_the_key() {
        let mut builder = Builder { label: "t", start: 0.0, out: Vec::new() };
        let keys = [0.1f32, 0.1f32.next_up(), 0.7, 3.3, 3.3f32.next_up(), 100.0];
        for key in keys {
            builder.to(key, 1.0, 0.0).unwrap();
            assert_eq!(builder.start, key);
        }
        assert!(builder.to(100.0, 0.0, 0.0).is_err(), "a repeated time has no duration");
    }
}
