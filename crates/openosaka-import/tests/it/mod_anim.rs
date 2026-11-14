//! Mod animations (`modpack::convert_animation`): a GLB with standard `translation`/`rotation`/`scale`
//! channels becomes `OPENOSAKA_scalar_tracks`. Every curve is sampled through the runtime's own evaluator
//! (`openosaka_core::curve::CachedCurve` over the decoded `ClipGroup`, rotations composed by `openosaka_core::math::local_matrix`);
//! only the glTF side (slerp of the input keys) is written here.
use crate::modpack::{Scratch, base_bytes, error, write_mod};
use openosaka_content::ContentStore;
use openosaka_content::anim::{ClipGroup, decode_glb_anim};
use openosaka_core::curve::CachedCurve;
use openosaka_core::math::local_matrix;
use openosaka_import::modpack::convert_animation;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Keys of a rotation channel: times and unit quaternions.
type Keys = (Vec<f32>, Vec<[f32; 4]>);

// ---------------------------------------------------------------------------------------------------- input GLB

#[derive(Clone)]
struct Chan {
    node: String,
    path: &'static str,
    interpolation: &'static str,
    times: Vec<f32>,
    values: Vec<f32>,
}

fn chan(node: &str, path: &'static str, times: &[f32], values: &[f32]) -> Chan {
    Chan { node: node.into(), path, interpolation: "LINEAR", times: times.into(), values: values.into() }
}

fn rot(node: &str, times: &[f32], quats: &[[f32; 4]]) -> Chan {
    chan(node, "rotation", times, &quats.concat())
}

fn trans(node: &str, times: &[f32], values: &[[f32; 3]]) -> Chan {
    chan(node, "translation", times, &values.concat())
}

struct Doc {
    json: Value,
    bin: Vec<u8>,
}

#[derive(Default)]
struct Packer {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Packer {
    fn floats(&mut self, data: &[f32], kind: &str, count: usize, bounds: Option<(f32, f32)>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        self.views.push(json!({ "buffer": 0, "byteOffset": self.bin.len(), "byteLength": data.len() * 4 }));
        for v in data {
            self.bin.extend_from_slice(&v.to_le_bytes());
        }
        let mut accessor =
            json!({ "bufferView": self.views.len() - 1, "componentType": 5126, "count": count, "type": kind });
        if let Some((lo, hi)) = bounds {
            accessor["min"] = json!([lo]);
            accessor["max"] = json!([hi]);
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }
}

fn doc(channels: &[Chan]) -> Doc {
    let mut packer = Packer::default();
    let mut names: Vec<String> = Vec::new();
    let (mut samplers, mut targets) = (Vec::new(), Vec::new());
    for c in channels {
        let node = names.iter().position(|n| *n == c.node).unwrap_or_else(|| {
            names.push(c.node.clone());
            names.len() - 1
        });
        let width = if c.path == "rotation" { 4 } else { 3 };
        let bounds = (c.times[0], c.times[c.times.len() - 1]);
        let input = packer.floats(&c.times, "SCALAR", c.times.len(), Some(bounds));
        let output = packer.floats(&c.values, if width == 4 { "VEC4" } else { "VEC3" }, c.values.len() / width, None);
        samplers.push(json!({ "input": input, "output": output, "interpolation": c.interpolation }));
        targets.push(json!({ "sampler": samplers.len() - 1, "target": { "node": node, "path": c.path } }));
    }
    let nodes: Vec<Value> = names.iter().map(|n| json!({ "name": n })).collect();
    let json = json!({
        "asset": { "version": "2.0" },
        "nodes": nodes,
        "scenes": [{ "nodes": (0..names.len()).collect::<Vec<_>>() }],
        "animations": [{ "name": "clip", "samplers": samplers, "channels": targets }],
        "buffers": [{ "byteLength": packer.bin.len() }],
        "bufferViews": packer.views,
        "accessors": packer.accessors,
    });
    Doc { json, bin: packer.bin }
}

fn pack(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(json).unwrap();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut bin = bin.to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let total = 12 + 8 + text.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    out
}

impl Doc {
    fn glb(&self) -> Vec<u8> {
        pack(&self.json, &self.bin)
    }
}

fn convert_with(doc: &Doc, rest: &dyn Fn(&str) -> Option<[f32; 9]>) -> openosaka_import::Result<Vec<u8>> {
    convert_animation("clip", &doc.glb(), rest)
}

fn convert(doc: &Doc) -> ClipGroup {
    let bytes = convert_with(doc, &|_| None).unwrap_or_else(|e| panic!("convert: {e}"));
    decode_glb_anim("clip", &bytes).unwrap_or_else(|e| panic!("decode: {e}"))
}

// ------------------------------------------------------------------------------------- runtime-side sampling

struct Curves {
    tracks: Vec<(String, usize, CachedCurve<'static>)>,
}

impl Curves {
    fn new(clip: &ClipGroup) -> Self {
        let tracks = clip
            .tracks
            .iter()
            .map(|t| {
                let curve = CachedCurve::from_segments(
                    t.curve_name.clone(),
                    t.segments.iter().map(|s| (s.duration, s.delta, s.base)),
                )
                .expect("curve");
                (t.target.clone(), t.component as usize, curve)
            })
            .collect();
        Self { tracks }
    }

    /// The nine TRS scalars of `node` at `t` (NaN for a component the clip does not drive).
    fn scalars(&self, node: &str, t: f32) -> [f32; 9] {
        let mut out = [f32::NAN; 9];
        for (target, component, curve) in &self.tracks {
            if target == node && *component < 9 {
                out[*component] = curve.sample(t).expect("sample");
            }
        }
        out
    }
}

type Mat3 = [[f64; 3]; 3];

/// Column-vector rotation matrix of the runtime's Euler scalars, through `local_matrix` (its array is the transpose of
/// the row-vector matrix, the layout glTF column-major nodes use).
fn runtime_rotation(s: &[f32; 9]) -> Mat3 {
    let m = local_matrix(&[0.0, 0.0, 0.0, s[3], s[4], s[5], 1.0, 1.0, 1.0]);
    std::array::from_fn(|r| std::array::from_fn(|c| f64::from(m[c * 4 + r])))
}

fn quat_matrix(q: [f64; 4]) -> Mat3 {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

/// Angle in degrees of the rotation taking `a` to `b` (well conditioned for tiny angles).
fn angle_deg(a: &Mat3, b: &Mat3) -> f64 {
    let d: Mat3 = std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[k][r] * b[k][c]).sum()));
    let v = [d[2][1] - d[1][2], d[0][2] - d[2][0], d[1][0] - d[0][1]];
    let sin = (v.iter().map(|x| x * x).sum::<f64>().sqrt()) / 2.0;
    let cos = (d[0][0] + d[1][1] + d[2][2] - 1.0) / 2.0;
    sin.atan2(cos).to_degrees()
}

/// glTF slerp between two keys (short way round).
fn slerp(a: [f32; 4], b: [f32; 4], u: f64) -> [f64; 4] {
    let a = a.map(f64::from);
    let mut b = b.map(f64::from);
    let mut dot: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    if dot < 0.0 {
        b = b.map(|v| -v);
        dot = -dot;
    }
    let theta = dot.min(1.0).acos();
    let (wa, wb) = if theta < 1e-9 {
        (1.0 - u, u)
    } else {
        (((1.0 - u) * theta).sin() / theta.sin(), (u * theta).sin() / theta.sin())
    };
    std::array::from_fn(|i| a[i] * wa + b[i] * wb)
}

/// The input animation's rotation at `t` (holds the first/last key outside the keys).
fn reference_rotation(times: &[f32], quats: &[[f32; 4]], t: f32) -> [f64; 4] {
    if t <= times[0] {
        return quats[0].map(f64::from);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return quats[last].map(f64::from);
    }
    let k = times.partition_point(|&k| k <= t) - 1;
    slerp(quats[k], quats[k + 1], f64::from(t - times[k]) / f64::from(times[k + 1] - times[k]))
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        (-2.0 * (1.0 - self.unit()).ln()).sqrt() * (std::f64::consts::TAU * self.unit()).cos()
    }

    fn quat(&mut self) -> [f32; 4] {
        let q: [f64; 4] = std::array::from_fn(|_| self.normal());
        let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        q.map(|v| (v / n) as f32)
    }
}

/// Worst angle (degrees) between the input slerp and the converted clip over `samples` instants of `[0, period]`.
fn worst_rotation_error(clip: &ClipGroup, node: &str, times: &[f32], quats: &[[f32; 4]], samples: usize) -> f64 {
    let curves = Curves::new(clip);
    let mut worst = 0.0f64;
    for i in 0..samples {
        let t = clip.period * i as f32 / (samples - 1) as f32;
        let s = curves.scalars(node, t);
        assert!(s[3..6].iter().all(|v| v.is_finite()), "non-finite rotation at t={t}: {s:?}");
        let error = angle_deg(&quat_matrix(reference_rotation(times, quats, t)), &runtime_rotation(&s));
        worst = worst.max(error);
    }
    worst
}

// ------------------------------------------------------------------------------------------------------ tests

#[test]
fn rotation_error_within_005_degrees_on_random_curves() {
    let mut rng = Rng(0x05AE_2026);
    let mut worst = 0.0f64;
    let mut segments = 0usize;
    for case in 0..200 {
        let keys = 2 + (rng.next() % 7) as usize;
        let mut t = 0.0f32;
        let times: Vec<f32> = (0..keys)
            .map(|k| {
                if k > 0 {
                    t += 0.05 + rng.unit() as f32;
                }
                t
            })
            .collect();
        let quats: Vec<[f32; 4]> = (0..keys).map(|_| rng.quat()).collect();
        let clip = convert(&doc(&[rot("n", &times, &quats)]));
        let error = worst_rotation_error(&clip, "n", &times, &quats, 1000);
        assert!(error <= 0.05, "case {case}: {error} degrees over {times:?} {quats:?}");
        worst = worst.max(error);
        segments += clip.tracks.iter().map(|t| t.segments.len()).sum::<usize>();
    }
    eprintln!("worst rotation error {worst:.5} degrees, {segments} segments over 200 cases");
}

#[test]
fn euler_branch_crossing_near_pi_stays_continuous() {
    let times = [0.0f32, 1.0, 2.0, 3.0];
    // About each axis alone, crossing +-pi: the continuous Euler angle keeps growing past pi instead of wrapping.
    for axis in 0..3 {
        let angles = [2.6f32, 2.9, 3.2, 3.5];
        let quats: Vec<[f32; 4]> = angles
            .iter()
            .map(|a| {
                let mut q = [0.0, 0.0, 0.0, (a / 2.0).cos()];
                q[axis] = (a / 2.0).sin();
                q
            })
            .collect();
        let clip = convert(&doc(&[rot("n", &times, &quats)]));
        let curves = Curves::new(&clip);
        let mut previous = curves.scalars("n", 0.0);
        for i in 1..=3000 {
            let now = curves.scalars("n", i as f32 / 1000.0);
            for c in 3..6 {
                assert!(
                    (now[c] - previous[c]).abs() < 0.01,
                    "axis {axis}, component {c}: jump {} -> {} at t={}",
                    previous[c],
                    now[c],
                    i as f32 / 1000.0
                );
            }
            previous = now;
        }
        let end = curves.scalars("n", 3.0);
        let want = if axis == 1 { std::f32::consts::PI - 3.5 } else { 3.5 };
        assert!(
            (end[3 + axis] - want).abs() < 1e-4,
            "axis {axis}: {} should be {want} (about Y the angle past pi/2 is the twin (pi, pi - a, pi))",
            end[3 + axis]
        );
        assert!(worst_rotation_error(&clip, "n", &times, &quats, 1000) <= 0.05);
    }
    // A general rotation whose X angle goes through pi.
    let euler_keys = [[2.8f32, 0.3, -0.4], [3.1, 0.35, -0.3], [3.4, 0.4, -0.2], [3.7, 0.45, -0.1]];
    let quats: Vec<[f32; 4]> = euler_keys.iter().map(|e| euler_quat(e[0], e[1], e[2])).collect();
    let clip = convert(&doc(&[rot("n", &times, &quats)]));
    assert!(worst_rotation_error(&clip, "n", &times, &quats, 1000) <= 0.05);
    let curves = Curves::new(&clip);
    let mut previous = curves.scalars("n", 0.0);
    for i in 1..=3000 {
        let now = curves.scalars("n", i as f32 / 1000.0);
        assert!(
            (3..6).all(|c| (now[c] - previous[c]).abs() < 0.05),
            "jump at t={}: {previous:?} -> {now:?}",
            i as f32 / 1000.0
        );
        previous = now;
    }
}

/// `qz * qy * qx` written out here, independently of the converter.
fn euler_quat(rx: f32, ry: f32, rz: f32) -> [f32; 4] {
    let half = |a: f32, axis: usize| {
        let mut q = [0.0f64, 0.0, 0.0, f64::from(a / 2.0).cos()];
        q[axis] = f64::from(a / 2.0).sin();
        q
    };
    let mul = |a: [f64; 4], b: [f64; 4]| {
        [
            a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
            a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
            a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
            a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
        ]
    };
    mul(mul(half(rz, 2), half(ry, 1)), half(rx, 0)).map(|v| v as f32)
}

#[test]
fn rotation_scalars_are_radians_composed_rz_ry_rx() {
    // One key: the clip holds the rotation, and the runtime's `local_matrix` of the scalars is the input rotation.
    let (rx, ry, rz) = (0.4f32, -0.7, 1.1);
    let q = euler_quat(rx, ry, rz);
    let clip = convert(&doc(&[rot("n", &[0.0, 1.0], &[q, q])]));
    let s = Curves::new(&clip).scalars("n", 0.5);
    assert!(angle_deg(&quat_matrix(q.map(f64::from)), &runtime_rotation(&s)) < 1e-3, "{s:?}");
    for (got, want) in s[3..6].iter().zip([rx, ry, rz]) {
        assert!((got - want).abs() < 1e-5, "{s:?}");
    }
}

#[test]
fn translation_and_uniform_scale_exact_at_keys() {
    let times = [0.0f32, 0.5, 1.25, 2.0];
    let positions = [[0.0f32, 1.0, -2.0], [10.0, -4.0, 3.0], [-7.0, 8.0, 0.5], [2.0, 2.0, 2.0]];
    let scales = [[1.0f32; 3], [2.0; 3], [0.5; 3], [3.0; 3]];
    let clip = convert(&doc(&[trans("n", &times, &positions), chan("n", "scale", &times, &scales.concat())]));
    let curves = Curves::new(&clip);
    for (k, t) in times.iter().enumerate() {
        let s = curves.scalars("n", *t);
        for c in 0..3 {
            assert!(
                (s[c] - positions[k][c]).abs() <= 1e-5 * 10.0,
                "translation {c} at key {k}: {} vs {}",
                s[c],
                positions[k][c]
            );
            assert!(
                (s[6 + c] - scales[k][c]).abs() <= 1e-5 * 3.0,
                "scale {c} at key {k}: {} vs {}",
                s[6 + c],
                scales[k][c]
            );
        }
    }
    // Between keys the curve is the input's linear interpolation (<= 1e-4 of the curve range).
    for i in 0..=200 {
        let t = 2.0 * i as f32 / 200.0;
        let k = times.partition_point(|&x| x <= t).clamp(1, 3) - 1;
        let u = (t - times[k]) / (times[k + 1] - times[k]);
        let s = curves.scalars("n", t);
        for c in 0..3 {
            let want = positions[k][c] + (positions[k + 1][c] - positions[k][c]) * u;
            assert!((s[c] - want).abs() <= 1e-4 * 18.0, "translation {c} at t={t}: {} vs {want}", s[c]);
            let want = scales[k][c] + (scales[k + 1][c] - scales[k][c]) * u;
            assert!((s[6 + c] - want).abs() <= 1e-4 * 2.5, "scale {c} at t={t}: {} vs {want}", s[6 + c]);
        }
    }
}

#[test]
fn non_uniform_scale_is_converted_per_axis() {
    let times = [0.0f32, 1.0];
    let clip = convert(&doc(&[chan("n", "scale", &times, &[1.0, 2.0, 3.0, 4.0, 0.5, 6.0])]));
    let curves = Curves::new(&clip);
    let end = curves.scalars("n", 1.0);
    assert!((end[6] - 4.0).abs() < 1e-5 && (end[7] - 0.5).abs() < 1e-5 && (end[8] - 6.0).abs() < 1e-5, "{end:?}");
    let mid = curves.scalars("n", 0.5);
    assert!((mid[6] - 2.5).abs() < 1e-5 && (mid[7] - 1.25).abs() < 1e-5 && (mid[8] - 4.5).abs() < 1e-5, "{mid:?}");
}

#[test]
fn period_is_max_input_time() {
    let clip = convert(&doc(&[
        trans("a", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]),
        chan("b", "scale", &[0.5, 2.5], &[1.0, 1.0, 1.0, 2.0, 2.0, 2.0]),
    ]));
    assert_eq!(clip.period, 2.5);
    assert_eq!(clip.name, "clip");
    // Every track covers the whole period, the shorter ones holding their last value.
    for track in &clip.tracks {
        let total = track.segments.iter().fold(0.0f32, |sum, s| sum + s.duration);
        assert!((total - 2.5).abs() <= 1e-6, "{}/{}: {total}", track.target, track.component);
    }
    let curves = Curves::new(&clip);
    assert!((curves.scalars("a", 2.5)[0] - 1.0).abs() < 1e-6);
    // A channel that starts after t=0 holds its first key until then.
    assert!((curves.scalars("b", 0.0)[6] - 1.0).abs() < 1e-6 && (curves.scalars("b", 0.25)[6] - 1.0).abs() < 1e-6);
    assert!((curves.scalars("b", 1.5)[6] - 1.5).abs() < 1e-5);
}

#[test]
fn step_interpolation_has_no_overshoot() {
    let times = [0.0f32, 1.0, 2.0, 3.0];
    let values = [0.0f32, 10.0, 3.0, 3.5];
    let mut step = trans("n", &times, &values.map(|v| [v, -v, 2.0 * v]));
    step.interpolation = "STEP";
    let clip = convert(&doc(&[step]));
    let curves = Curves::new(&clip);
    for i in 0..=3000 {
        let t = i as f32 / 1000.0;
        let held = values[(times.partition_point(|&k| k <= t) - 1).min(3)];
        let s = curves.scalars("n", t);
        assert!(
            (0.0..=10.0).contains(&s[0]) && (-10.0..=0.0).contains(&s[1]) && (0.0..=20.0).contains(&s[2]),
            "overshoot at t={t}: {s:?}"
        );
        // Held except inside the short ramp that ends each step (1/1000 of the step).
        if t < times[0] + 0.998 || (t > 1.0 && t < 1.998) || (t > 2.0 && t < 2.998) {
            assert!((s[0] - held).abs() < 1e-5, "t={t}: {} should hold {held}", s[0]);
        }
    }
    for (t, v) in times.iter().zip(values) {
        assert!((curves.scalars("n", *t)[0] - v).abs() < 1e-4, "key t={t}");
    }

    // Rotation keys held the same way: never a rotation between the two keys before the jump.
    let quats = [euler_quat(0.0, 0.0, 0.0), euler_quat(1.0, 0.5, -0.5), euler_quat(-1.0, 0.2, 2.0)];
    let mut spin = rot("n", &[0.0, 1.0, 2.0], &quats);
    spin.interpolation = "STEP";
    let clip = convert(&doc(&[spin]));
    let curves = Curves::new(&clip);
    for (t, q) in [(0.5f32, 0usize), (1.5, 1), (2.0, 2)] {
        let error = angle_deg(&quat_matrix(quats[q].map(f64::from)), &runtime_rotation(&curves.scalars("n", t)));
        assert!(error < 1e-3, "t={t}: {error} degrees from key {q}");
    }
}

#[test]
fn cubicspline_rejected() {
    let times = [0.0f32, 1.0];
    let mut cubic = trans("n", &times, &[[0.0; 3], [1.0; 3]]);
    cubic.interpolation = "CUBICSPLINE";
    let message = error(convert_with(&doc(&[cubic]), &|_| None));
    assert!(message.contains("CUBICSPLINE"), "{message}");
}

#[test]
fn sparse_accessor_rejected() {
    let mut d = doc(&[trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]);
    d.json["accessors"][1]["sparse"] =
        json!({ "count": 1, "indices": { "bufferView": 0, "componentType": 5123 }, "values": { "bufferView": 0 } });
    let message = error(convert_with(&d, &|_| None));
    assert!(message.contains("sparse"), "{message}");
}

#[test]
fn zero_duration_rejected() {
    let one = doc(&[trans("n", &[0.0], &[[1.0; 3]])]);
    let message = error(convert_with(&one, &|_| None));
    assert!(message.contains("duration is zero"), "{message}");
    let all_zero = doc(&[trans("a", &[0.0], &[[1.0; 3]]), chan("b", "scale", &[0.0], &[1.0; 3])]);
    assert!(error(convert_with(&all_zero, &|_| None)).contains("duration is zero"));
    // No channels at all and no animation at all.
    let mut empty = doc(&[trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]);
    empty.json["animations"][0]["channels"] = json!([]);
    assert!(error(convert_with(&empty, &|_| None)).contains("channels"));
    empty.json.as_object_mut().unwrap().remove("animations");
    assert!(error(convert_with(&empty, &|_| None)).contains("animations"));
}

#[test]
fn unsupported_and_malformed_channels_are_rejected_with_a_message() {
    let base =
        || doc(&[trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]), rot("n", &[0.0, 1.0], &[[0.0, 0.0, 0.0, 1.0]; 2])]);
    let run = |d: &Doc| error(convert_with(d, &|_| None));

    let mut weights = base();
    weights.json["animations"][0]["channels"][0]["target"]["path"] = json!("weights");
    assert!(run(&weights).contains("weights"));

    let mut pointer = base();
    pointer.json["animations"][0]["channels"][0]["target"] = json!({ "path": "pointer" });
    assert!(run(&pointer).contains("pointer"));

    let mut missing = base();
    missing.json["animations"][0]["channels"][0]["target"]["node"] = json!(7);
    assert!(run(&missing).contains("does not exist"), "{}", run(&missing));
    let mut no_node = base();
    no_node.json["animations"][0]["channels"][0]["target"].as_object_mut().unwrap().remove("node");
    assert!(run(&no_node).contains("node"), "{}", run(&no_node));

    let mut unnamed = base();
    unnamed.json["nodes"][0].as_object_mut().unwrap().remove("name");
    assert!(run(&unnamed).contains("has no name"), "{}", run(&unnamed));

    let mut twice = base();
    let first = twice.json["animations"][0]["channels"][0].clone();
    twice.json["animations"][0]["channels"].as_array_mut().unwrap().push(first);
    assert!(run(&twice).contains("duplicate target"), "{}", run(&twice));

    let mut same_name =
        doc(&[trans("a", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]), trans("b", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]);
    same_name.json["nodes"][1]["name"] = json!("a");
    assert!(run(&same_name).contains("duplicate target"), "{}", run(&same_name));

    let mut animations = base();
    let again = animations.json["animations"][0].clone();
    animations.json["animations"].as_array_mut().unwrap().push(again);
    assert!(error(convert_with(&animations, &|_| None)).contains("animations"));

    let mut interpolation = base();
    interpolation.json["animations"][0]["samplers"][0]["interpolation"] = json!("SMOOTH");
    assert!(run(&interpolation).contains("SMOOTH"));

    for times in [[1.0f32, 1.0], [2.0, 1.0], [-1.0, 1.0]] {
        let bad = doc(&[trans("n", &times, &[[0.0; 3], [1.0; 3]])]);
        assert!(
            run(&bad).contains("strictly increasing") || run(&bad).contains("negative"),
            "{times:?}: {}",
            run(&bad)
        );
    }
    let nan = doc(&[trans("n", &[0.0, 1.0], &[[0.0; 3], [f32::NAN, 0.0, 0.0]])]);
    assert!(run(&nan).contains("non-finite"), "{}", run(&nan));
    let zero_quat = doc(&[rot("n", &[0.0, 1.0], &[[0.0, 0.0, 0.0, 1.0], [0.0; 4]])]);
    assert!(run(&zero_quat).contains("quaternion"), "{}", run(&zero_quat));

    let mut short = base();
    short.json["accessors"][1]["count"] = json!(1);
    assert!(run(&short).contains("key times"), "{}", run(&short));
}

#[test]
fn malformed_input_is_refused_without_panicking() {
    let valid = doc(&[
        trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]),
        rot("n", &[0.0, 1.0, 2.0], &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 0.0, 0.0]]),
    ]);
    let bytes = valid.glb();
    assert!(convert_animation("clip", &bytes, &|_| None).is_ok());
    // Every truncation, and a header whose declared length is wrong.
    for len in 0..bytes.len() {
        assert!(convert_animation("clip", &bytes[..len], &|_| None).is_err(), "prefix {len}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(convert_animation("clip", &longer, &|_| None).is_err());
    let mut wrong_magic = bytes.clone();
    wrong_magic[0] = b'X';
    assert!(convert_animation("clip", &wrong_magic, &|_| None).is_err());
    assert!(convert_animation("", &bytes, &|_| None).is_err());
    // A BIN chunk length or JSON chunk length pointing past the file.
    for (offset, value) in [(12usize, u32::MAX), (12, 3), (bytes.len() - valid.bin.len() - 8, u32::MAX)] {
        let mut broken = bytes.clone();
        broken[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(convert_animation("clip", &broken, &|_| None).is_err(), "chunk length {value} at {offset}");
    }

    // Pathological accessors: each is an error or a clean conversion, never a panic.
    let edits: &[(&str, Value)] = &[
        ("/accessors/0/count", json!(0)),
        ("/accessors/0/count", json!(1u64 << 40)),
        ("/accessors/0/count", json!(-1)),
        ("/accessors/0/count", json!("2")),
        ("/accessors/0/byteOffset", json!(u64::MAX)),
        ("/accessors/0/byteOffset", json!(1)),
        ("/accessors/0/bufferView", json!(99)),
        ("/accessors/0/bufferView", json!(-1)),
        ("/accessors/0/componentType", json!(5123)),
        ("/accessors/0/type", json!("VEC3")),
        ("/accessors/1/type", json!("VEC4")),
        ("/bufferViews/0/byteLength", json!(u64::MAX)),
        ("/bufferViews/0/byteLength", json!(0)),
        ("/bufferViews/0/byteOffset", json!(u64::MAX)),
        ("/bufferViews/0/byteStride", json!(0)),
        ("/bufferViews/0/byteStride", json!(3)),
        ("/bufferViews/0/byteStride", json!(u64::MAX)),
        ("/bufferViews/0/buffer", json!(1)),
        ("/animations/0/samplers/0/input", json!(99)),
        ("/animations/0/samplers/0/output", json!(0)),
        ("/animations/0/channels/0/sampler", json!(99)),
        ("/animations/0/channels/0/target/node", json!(u64::MAX)),
        ("/animations/0/channels/0/target/path", json!(3)),
        ("/nodes/0/name", json!("")),
        ("/nodes", json!(5)),
        ("/accessors", json!({})),
        ("/bufferViews", json!(null)),
        ("/animations", json!([null])),
    ];
    for (pointer, value) in edits {
        let mut d = Doc { json: valid.json.clone(), bin: valid.bin.clone() };
        let (parent, key) = pointer.rsplit_once('/').expect("pointer");
        let parent = d.json.pointer_mut(parent).unwrap_or_else(|| panic!("pointer {pointer}"));
        match parent {
            Value::Object(map) => {
                map.insert(key.to_owned(), value.clone());
            }
            _ => panic!("pointer {pointer}: parent is not an object"),
        }
        if let Ok(out) = convert_animation("clip", &d.glb(), &|_| None) {
            let clip = decode_glb_anim("clip", &out).expect("a conversion the runtime cannot read");
            assert!(
                clip.tracks
                    .iter()
                    .flat_map(|t| &t.segments)
                    .all(|s| s.duration.is_finite() && s.delta.is_finite() && s.base.is_finite())
            );
        }
    }
    // A strided accessor is read through its stride.
    let mut strided = doc(&[trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]);
    let mut padded = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 9.0, 1.0, 1.0, 1.0, 9.0] {
        padded.extend_from_slice(&v.to_le_bytes());
    }
    strided.json["bufferViews"][1]["byteLength"] = json!(padded.len());
    strided.json["bufferViews"][1]["byteStride"] = json!(16);
    let at = strided.json["bufferViews"][1]["byteOffset"].as_u64().unwrap() as usize;
    strided.bin.truncate(at);
    strided.bin.extend_from_slice(&padded);
    strided.json["buffers"][0]["byteLength"] = json!(strided.bin.len());
    let clip = convert(&strided);
    assert!((Curves::new(&clip).scalars("n", 1.0)[0] - 1.0).abs() < 1e-6);
}

#[test]
fn roundtrip_decodes_with_decode_glb_anim_and_is_finite() {
    let mut rng = Rng(7);
    let times = [0.0f32, 0.4, 1.1, 1.3, 2.0];
    let quats: Vec<[f32; 4]> = (0..5).map(|_| rng.quat()).collect();
    let d = doc(&[
        trans("arm", &times, &[[0.0, 0.0, 0.0], [1.0, 2.0, 3.0], [-1.0, 0.0, 4.0], [0.0, 0.0, 0.0], [5.0, 5.0, 5.0]]),
        rot("arm", &times, &quats),
        chan("arm", "scale", &[0.0, 2.0], &[1.0, 1.0, 1.0, 2.0, 2.0, 2.0]),
        rot("leg", &[0.0, 1.0], &[rng.quat(), rng.quat()]),
    ]);
    let bytes = convert_with(&d, &|_| None).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let clip = decode_glb_anim("clip", &bytes).expect("the runtime's decoder reads the conversion");
    assert_eq!(clip.name, "clip");
    assert_eq!(clip.period, 2.0);
    // Only the components of the channels the file has, in component order, by node name: "arm" has all three paths,
    // "leg" only a rotation.
    let expected: Vec<(&str, usize)> = (0..9).map(|c| ("arm", c)).chain((3..6).map(|c| ("leg", c))).collect();
    let got: Vec<(&str, usize)> = clip.tracks.iter().map(|t| (t.target.as_str(), t.component as usize)).collect();
    assert_eq!(got, expected);
    for track in &clip.tracks {
        assert_eq!((track.target_type, track.mode), (4, 0));
        assert!(!track.curve_name.is_empty());
        assert!(!track.segments.is_empty());
        assert!(
            track
                .segments
                .iter()
                .all(|s| s.duration > 0.0 && s.duration.is_finite() && s.delta.is_finite() && s.base.is_finite())
        );
    }
    let curves = Curves::new(&clip);
    for i in 0..=500 {
        for node in ["arm", "leg"] {
            assert!(curves.scalars(node, 2.0 * i as f32 / 500.0).iter().all(|v| v.is_nan() || v.is_finite()));
        }
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().expect("GLB JSON chunk header")) as usize;
    let json: Value = serde_json::from_slice(&bytes[20..20 + json_len]).expect("GLB JSON chunk");
    assert_eq!(json["extensionsUsed"], json!(["OPENOSAKA_scalar_tracks"]));
    assert!(worst_rotation_error(&clip, "arm", &times, &quats, 1000) <= 0.05);
}

#[test]
fn only_the_channels_the_file_has_get_tracks_and_rest_is_never_pinned() {
    let track_components = |d: &Doc| -> Vec<(String, u32)> {
        let clip = decode_glb_anim("clip", &convert_with(d, &|_| Some([9.0; 9])).unwrap()).unwrap();
        clip.tracks.iter().map(|t| (t.target.clone(), t.component)).collect()
    };
    let arm =
        |components: &[u32]| -> Vec<(String, u32)> { components.iter().map(|c| ("arm".to_owned(), *c)).collect() };
    let q = euler_quat(0.5, 0.25, -0.75);
    assert_eq!(track_components(&doc(&[trans("arm", &[0.0, 1.0], &[[0.0; 3], [1.0, 2.0, 3.0]])])), arm(&[0, 1, 2]));
    assert_eq!(track_components(&doc(&[rot("arm", &[0.0, 2.0], &[q, q])])), arm(&[3, 4, 5]));
    assert_eq!(track_components(&doc(&[chan("arm", "scale", &[0.0, 1.0], &[1.0; 6])])), arm(&[6, 7, 8]));
    assert_eq!(
        track_components(&doc(&[
            chan("arm", "scale", &[0.0, 1.0], &[1.0; 6]),
            trans("arm", &[0.0, 1.0], &[[0.0; 3]; 2])
        ])),
        arm(&[0, 1, 2, 6, 7, 8])
    );
    // The values of the rest the caller offers, and the node's own TRS in the GLB, never reach the clip.
    let mut d = doc(&[trans("hand", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]);
    d.json["nodes"][0]["rotation"] = json!(euler_quat(-0.4, 0.9, 0.2));
    d.json["nodes"][0]["scale"] = json!([5.0, 6.0, 7.0]);
    let clip = decode_glb_anim("clip", &convert_with(&d, &|_| Some([9.0; 9])).unwrap()).unwrap();
    assert!(clip.tracks.iter().all(|t| t.component < 3));
    let s = Curves::new(&clip).scalars("hand", 0.5);
    assert!(s[3..].iter().all(|v| v.is_nan()), "{s:?}");
    // A translation channel on a node that also has a `matrix` is as good as any other: the matrix is not used.
    let mut d = doc(&[trans("hand", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]);
    d.json["nodes"][0]["matrix"] = json!([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
    assert_eq!(track_components(&d).len(), 3);
}

// ------------------------------------------------------------------------------------------ build and runtime

/// `name -> (rest scalars, record tag)` of the first catalog model with a transform of that name.
fn owners(store: &ContentStore) -> HashMap<String, ([f32; 9], u32)> {
    let mut table = HashMap::new();
    for model in openosaka_import::model_names() {
        let Ok(asset) = store.load_model(model) else { continue };
        for t in &asset.transforms {
            table.entry(t.name.clone()).or_insert((t.scalars, if t.bind_tail.is_some() { 11 } else { 4 }));
        }
    }
    table
}

fn glb_with_extension(group: &str) -> Vec<u8> {
    let json = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["OPENOSAKA_scalar_tracks"],
        "extensions": { "OPENOSAKA_scalar_tracks": { "group": group } },
    });
    pack(&json, &[])
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_converts_gltf_animations_with_the_tags_of_the_base_models_and_validates_the_rest() {
    let scratch = Scratch::new("anim-build");
    let store = scratch.store();
    let owners = owners(&store);
    let osaka = store.load_model("OSAKA").expect("OSAKA");
    let by_tag = |tag: u32| {
        osaka
            .transforms
            .iter()
            .find(|t| owners[&t.name].1 == tag)
            .unwrap_or_else(|| panic!("a tag {tag} node"))
            .name
            .clone()
    };
    let (joint, plain) = (
        by_tag(11),
        osaka
            .transforms
            .iter()
            .find(|t| owners[&t.name].1 == 4 && t.name != "osakaRoot")
            .expect("a plain node")
            .name
            .clone(),
    );
    let times = [0.0f32, 1.0, 2.0];
    let quats = [euler_quat(0.0, 0.0, 0.0), euler_quat(0.5, 0.2, 1.0), euler_quat(0.0, 0.0, 0.0)];
    let walk = doc(&[
        rot(&joint, &times, &quats),
        trans(&plain, &times, &[[0.0; 3], [1.0; 3], [0.0; 3]]),
        trans("osakaRoot", &times, &[[0.0; 3], [5.0; 3], [0.0; 3]]),
    ]);
    let fresh = doc(&[trans("someNewNode", &[0.0, 3.0], &[[0.0; 3], [1.0; 3]])]);
    let furo = base_bytes("anims/osakaFuro01.glb");
    let source = scratch.src("pack");
    write_mod(
        &source,
        "anim-mod",
        &[
            ("anims/osakawalk04.glb", &walk.glb()),
            ("anims/BrandNew.glb", &fresh.glb()),
            ("anims/osakaFuro01.glb", &furo),
        ],
    );
    scratch.add(&source).expect("add");
    let store = scratch.store();

    // The base spelling wins and is the group the runtime asks for; the tags follow the base model.
    assert_eq!(store.origin("anims/osakaWalk04"), Some("anim-mod"));
    let clip = store.load_anim("osakaWalk04").expect("converted clip loads under the base spelling");
    assert_eq!(clip.name, "osakaWalk04");
    assert_eq!(clip.period, 2.0);
    let tracks_of = |node: &str| -> Vec<(u32, u32)> {
        clip.tracks.iter().filter(|t| t.target == node).map(|t| (t.component, t.target_type)).collect()
    };
    // Only the components of the channels the file has: rotation (3-5) of the joint, translation (0-2) of the others.
    assert_eq!(tracks_of(&joint), [(3, 11), (4, 11), (5, 11)]);
    assert_eq!(tracks_of(&plain), [(0, 4), (1, 4), (2, 4)]);
    assert_eq!(tracks_of("osakaRoot"), [(0, 4), (1, 4), (2, 4)], "no scale track: the actor's instance scale stays");
    assert_eq!(store.load_anim("BrandNew").expect("new group keeps the modder's spelling").period, 3.0);
    // A file that already carries OPENOSAKA_scalar_tracks is validated and kept as is.
    assert_eq!(store.read_bytes("anims/osakaFuro01", "glb").unwrap(), furo);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn build_refuses_bad_animations_naming_the_file() {
    let broken_extension = glb_with_extension("x");
    let cubic = {
        let mut c = trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]);
        c.interpolation = "CUBICSPLINE";
        doc(&[c]).glb()
    };
    // The stem differs from the group the file declares.
    let other_group = base_bytes("anims/osakaFuro01.glb");
    for (name, bytes, wants) in [
        ("anims/x.glb", broken_extension, "tracks"),
        ("anims/cube.glb", cubic, "CUBICSPLINE"),
        ("anims/notglb.glb", b"not a glb at all".to_vec(), "GLB"),
        ("anims/osakaFuro02.glb", other_group, "osakaFuro01"),
    ] {
        let scratch = Scratch::new("anim-refused");
        let source = scratch.src("bad");
        write_mod(&source, "bad-anim", &[(name, &bytes)]);
        let message = error(scratch.add(&source));
        assert!(message.contains(name) && message.contains(wants), "{name}: {message}");
        assert!(!scratch.mods().join(".built").join("bad-anim").exists());
    }
}

/// The rotation channels of a GLB (`node name -> (times, unit quaternions)`), read the plain glTF way.
fn preview_rotations(json: &Value, bin: &[u8]) -> HashMap<String, Keys> {
    let floats = |accessor: usize| -> Vec<f32> {
        let a = &json["accessors"][accessor];
        let view = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let width = match a["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC3" => 3,
            _ => 4,
        };
        let count = a["count"].as_u64().unwrap() as usize;
        bin[start..start + count * width * 4].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    };
    let animation = &json["animations"][0];
    let mut out = HashMap::new();
    for channel in animation["channels"].as_array().unwrap() {
        if channel["target"]["path"] != "rotation" {
            continue;
        }
        let name =
            json["nodes"][channel["target"]["node"].as_u64().unwrap() as usize]["name"].as_str().unwrap().to_owned();
        let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap() as usize];
        let times = floats(sampler["input"].as_u64().unwrap() as usize);
        let quats = floats(sampler["output"].as_u64().unwrap() as usize)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|q| [q[0], q[1], q[2], q[3]])
            .collect();
        out.insert(name, (times, quats));
    }
    out
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn converted_preview_of_a_base_clip_reproduces_the_base_pose() {
    use openosaka_scene::pose::{CachedClip, PoseState};
    use openosaka_scene::scene::SceneAssets;
    const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

    let scratch = Scratch::new("anim-smoke");
    let base_store = scratch.store();
    // Every base clip that has glTF preview channels, minus its exact tracks: what a modder would export from Blender.
    let groups: Vec<String> =
        base_store.list_prefix("anims/").iter().map(|name| name.trim_start_matches("anims/").to_owned()).collect();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut previews: HashMap<String, HashMap<String, Keys>> = HashMap::new();
    for group in &groups {
        let original = base_bytes(&format!("anims/{group}.glb"));
        let json_len = u32::from_le_bytes(original[12..16].try_into().unwrap()) as usize;
        let mut json: Value = serde_json::from_slice(&original[20..20 + json_len]).unwrap();
        let Some(bin) = original.get(20 + json_len + 8..) else { continue };
        if json.get("animations").is_none() {
            continue;
        }
        json.as_object_mut().unwrap().remove("extensions");
        json.as_object_mut().unwrap().remove("extensionsUsed");
        previews.insert(group.clone(), preview_rotations(&json, bin));
        files.push((format!("anims/{group}.glb"), pack(&json, bin)));
    }
    assert!(files.len() > 20, "{} clips with a preview", files.len());
    let source = scratch.src("preview");
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    write_mod(&source, "preview", &refs);
    scratch.add(&source).expect("`mod build` converts every preview");
    let mod_store = scratch.store();

    let assets = SceneAssets::resolve(&base_store, &["OSAKA"]).expect("scene assets");
    let osaka = assets.assets.iter().position(|a| a.name == "OSAKA").expect("OSAKA asset");
    let model = &assets.assets[osaka].model;
    let (mut clips, mut compared) = (0usize, 0usize);
    let (mut worst_rotation, mut worst_other, mut worst_preview) =
        ((0.0f64, String::new()), (0.0f32, String::new()), (0.0f64, String::new()));
    let first = owners(&base_store);
    let mut skipped = 0usize;
    for (name, _) in &files {
        let group = name.trim_start_matches("anims/").trim_end_matches(".glb");
        assert_eq!(mod_store.origin(&format!("anims/{group}")), Some("preview"));
        let base_clip = base_store.load_anim(group).expect("base clip");
        let new_clip = mod_store.load_anim(group).expect("converted clip");
        assert!(
            (new_clip.period - base_clip.period).abs() <= 1e-5 * base_clip.period,
            "{group}: period {} vs {}",
            new_clip.period,
            base_clip.period
        );
        let mut animated: Vec<&str> = new_clip.tracks.iter().map(|t| t.target.as_str()).collect();
        animated.sort_unstable();
        animated.dedup();

        let mut base_pose = PoseState::from_scene_assets(&assets, IDENTITY, openosaka_core::OSAKA_ROOT_SCALE).unwrap();
        let mut new_pose = PoseState::from_scene_assets(&assets, IDENTITY, openosaka_core::OSAKA_ROOT_SCALE).unwrap();
        let base_cached = CachedClip::new_supported(&base_clip, &base_pose, osaka).unwrap();
        let new_cached = CachedClip::new_supported(&new_clip, &new_pose, osaka).unwrap();
        clips += 1;
        for i in 0..=300 {
            let t = base_clip.period * i as f32 / 300.0;
            base_cached.apply_supported_group(&mut base_pose, group, t).unwrap();
            new_cached.apply_supported_group(&mut new_pose, group, t).unwrap();
            for name in &animated {
                let Some(index) = model.transforms.iter().position(|tr| tr.name == *name) else { continue };
                // The conversion binds a node name to the rest of the first catalog model that has it; a node whose
                // rest differs in OSAKA is out of scope here (it is the documented binding, not an error).
                if first.get(*name).map(|o| o.0) != Some(model.transforms[index].scalars) {
                    skipped += 1;
                    continue;
                }
                let a = base_pose.local_scalars(base_pose.node_for_transform(osaka, index).unwrap()).unwrap();
                let b = new_pose.local_scalars(new_pose.node_for_transform(osaka, index).unwrap()).unwrap();
                if let Some((times, quats)) = previews[group].get(*name) {
                    let error = angle_deg(&quat_matrix(reference_rotation(times, quats, t)), &runtime_rotation(&b));
                    if error > worst_preview.0 {
                        worst_preview = (error, format!("{group}/{name} t={t}"));
                    }
                }
                let error = angle_deg(&runtime_rotation(&a), &runtime_rotation(&b));
                if error > worst_rotation.0 {
                    worst_rotation = (error, format!("{group}/{name} t={t}"));
                }
                for c in [0, 1, 2, 6, 7, 8] {
                    let other = (a[c] - b[c]).abs() / (1.0 + a[c].abs());
                    if other > worst_other.0 {
                        worst_other = (other, format!("{group}/{name} c{c} t={t}: {} vs {}", a[c], b[c]));
                    }
                }
                compared += 1;
            }
        }
    }
    assert!(compared > 0, "no node compared");
    eprintln!(
        "{clips} clips, {compared} node poses ({skipped} skipped); vs the preview input: worst rotation {:.5} degrees at {}; vs the base pose: worst rotation {:.5} degrees at {}, worst translation/scale {:e} at {}",
        worst_preview.0, worst_preview.1, worst_rotation.0, worst_rotation.1, worst_other.0, worst_other.1
    );
    // Against what it was given, the conversion keeps its 0.05 degrees.
    assert!(worst_preview.0 <= 0.05, "{} degrees at {}", worst_preview.0, worst_preview.1);
    // Against the base's exact pose it adds to the preview's own error (its tolerance is 0.05 degrees between the
    // quaternions as 4-vectors, i.e. up to 0.1 degrees of rotation).
    assert!(worst_rotation.0 <= 0.15, "{} degrees at {}", worst_rotation.0, worst_rotation.1);
    assert!(worst_other.0 <= 1e-4, "{} at {}", worst_other.0, worst_other.1);
}

#[test]
fn curves_through_the_gimbal_pole_stay_within_tolerance() {
    // `ry` sweeps through +-pi/2, where the Euler angles of a rotation are not unique.
    let half_pi = std::f32::consts::FRAC_PI_2;
    let times = [0.0f32, 1.0, 2.0, 3.0];
    let sweeps: [[[f32; 3]; 4]; 3] = [
        [[0.3, 1.2, -0.2], [0.3, half_pi, -0.2], [0.5, 1.9, 0.1], [0.5, 1.3, 0.4]],
        [[-0.4, -1.2, 0.6], [0.2, -half_pi, 0.9], [0.7, -1.9, 1.4], [0.1, -1.0, 2.0]],
        [[0.0, half_pi - 1e-4, 0.0], [1.0, half_pi, 0.0], [2.0, half_pi + 1e-4, 1.0], [0.0, half_pi, 0.0]],
    ];
    for (i, keys) in sweeps.iter().enumerate() {
        let quats: Vec<[f32; 4]> = keys.iter().map(|e| euler_quat(e[0], e[1], e[2])).collect();
        let clip = convert(&doc(&[rot("n", &times, &quats)]));
        let worst = worst_rotation_error(&clip, "n", &times, &quats, 3000);
        assert!(worst <= 0.05, "sweep {i}: {worst} degrees");
    }
}

#[test]
fn work_is_bounded_even_when_channels_share_accessors() {
    let keys = 1usize << 20;
    let times: Vec<f32> = (0..keys).map(|i| i as f32).collect();
    let mut d = doc(&[chan("a", "translation", &times, &vec![0.0; keys * 3])]);
    // Four more channels read the same two accessors: five million keys from a file the size of one channel.
    for k in 0..4 {
        let nodes = d.json["nodes"].as_array_mut().unwrap();
        nodes.push(json!({ "name": format!("n{k}") }));
        let node = nodes.len() - 1;
        d.json["animations"][0]["channels"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "sampler": 0, "target": { "node": node, "path": "translation" } }));
    }
    let message = error(convert_with(&d, &|_| None));
    assert!(message.contains("total keys"), "{message}");
}

const CAP: usize = 16384;

/// Longest track of the clip `d` converts to, or the refusal.
fn longest_track(d: &Doc) -> openosaka_import::Result<usize> {
    let bytes = convert_with(d, &|_| None)?;
    let clip = decode_glb_anim("clip", &bytes).expect("decodes");
    Ok(clip.tracks.iter().map(|t| t.segments.len()).max().unwrap_or(0))
}

fn integer_times(first: usize, keys: usize) -> Vec<f32> {
    (first..first + keys).map(|i| i as f32).collect()
}

#[test]
fn segment_cap_is_a_total_per_component_for_every_channel_kind() {
    // LINEAR rotation: a tiny turn about Z per key is exactly linear in Euler angles, so no subdivision, `keys - 1` segments.
    let spin = |keys: usize| {
        let quats: Vec<[f32; 4]> = (0..keys).map(|i| euler_quat(0.0, 0.0, i as f32 * 1e-5)).collect();
        doc(&[rot("n", &integer_times(0, keys), &quats)])
    };
    assert_eq!(longest_track(&spin(CAP + 1)).expect("at the cap"), CAP);
    let message = error(longest_track(&spin(CAP + 2)));
    assert!(message.contains("16384") && message.contains("segments"), "{message}");

    // STEP translation: each change is a hold plus a ramp, two segments per step.
    let steps = |keys: usize| {
        let values: Vec<[f32; 3]> = (0..keys).map(|i| [(i % 2) as f32, 0.0, 0.0]).collect();
        let mut c = trans("n", &integer_times(0, keys), &values);
        c.interpolation = "STEP";
        doc(&[c])
    };
    assert_eq!(longest_track(&steps(CAP / 2 + 1)).expect("at the cap"), CAP);
    let message = error(longest_track(&steps(CAP / 2 + 2)));
    assert!(message.contains("16384") && message.contains("STEP"), "{message}");

    // LINEAR scale (the same budget as the others), counting the hold before a first key that is after t=0 ...
    let late = |keys: usize| doc(&[chan("n", "scale", &integer_times(1, keys), &vec![1.0; keys * 3])]);
    assert_eq!(longest_track(&late(CAP)).expect("at the cap"), CAP);
    assert!(error(longest_track(&late(CAP + 1))).contains("16384"));
    // ... and the hold after the last key when another channel makes the clip longer.
    let early = |keys: usize| {
        doc(&[
            chan("n", "scale", &integer_times(0, keys), &vec![1.0; keys * 3]),
            trans("m", &[0.0, (keys + 1) as f32], &[[0.0; 3], [1.0; 3]]),
        ])
    };
    assert_eq!(longest_track(&early(CAP)).expect("at the cap"), CAP);
    assert!(error(longest_track(&early(CAP + 1))).contains("16384"));
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn clips_leave_the_components_they_do_not_have_untouched_in_the_scene() {
    use openosaka_scene::pose::{CachedClip, PoseState};
    use openosaka_scene::scene::SceneAssets;
    const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

    let scratch = Scratch::new("anim-untouched");
    let store = scratch.store();
    let assets = SceneAssets::resolve(&store, &["OSAKA"]).expect("scene assets");
    let osaka = assets.assets.iter().position(|a| a.name == "OSAKA").expect("OSAKA asset");
    let index = assets.assets[osaka].model.transforms.iter().position(|t| t.name == "osakaRoot").expect("osakaRoot");

    let translation = decode_glb_anim(
        "clip",
        &convert_with(&doc(&[trans("osakaRoot", &[0.0, 1.0], &[[0.0; 3], [10.0, 20.0, 30.0]])]), &|_| None).unwrap(),
    )
    .unwrap();
    let q = euler_quat(0.3, -0.2, 0.9);
    let rotation =
        decode_glb_anim("clip", &convert_with(&doc(&[rot("osakaRoot", &[0.0, 1.0], &[q, q])]), &|_| None).unwrap())
            .unwrap();
    for (clip, driven, what) in [(&translation, 0..3, "translation"), (&rotation, 3..6, "rotation")] {
        // Both ways the scene binds a clip: strict and supported.
        for supported in [false, true] {
            let mut pose = PoseState::from_scene_assets(&assets, IDENTITY, openosaka_core::OSAKA_ROOT_SCALE).unwrap();
            let node = pose.node_for_transform(osaka, index).unwrap();
            let before = pose.local_scalars(node).unwrap();
            assert_eq!(&before[6..], &openosaka_core::OSAKA_ROOT_SCALE, "the actor's instance scale");
            let cached = if supported {
                CachedClip::new_supported(clip, &pose, osaka)
            } else {
                CachedClip::new(clip, &pose, osaka)
            }
            .unwrap();
            if supported {
                cached.apply_supported_group(&mut pose, "clip", 0.5).unwrap();
            } else {
                cached.apply_group(&mut pose, "clip", 0.5).unwrap();
            }
            let after = pose.local_scalars(node).unwrap();
            for c in 0..9 {
                if driven.contains(&c) {
                    assert_ne!(after[c].to_bits(), before[c].to_bits(), "{what}: component {c} should move");
                } else {
                    assert_eq!(
                        after[c].to_bits(),
                        before[c].to_bits(),
                        "{what}: component {c} must stay as the target has it"
                    );
                }
            }
        }
    }
}
