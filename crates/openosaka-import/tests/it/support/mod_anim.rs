//! The glTF animation builder of the mod animation tests and the runtime-side reference evaluation.
use openosaka_content::anim::{ClipGroup, decode_glb_anim};
use openosaka_core::curve::CachedCurve;
use openosaka_core::math::local_matrix;
use openosaka_import::modpack::convert_animation;
use serde_json::{Value, json};

#[derive(Clone)]
pub(crate) struct Chan {
    pub(crate) node: String,
    pub(crate) path: &'static str,
    pub(crate) interpolation: &'static str,
    pub(crate) times: Vec<f32>,
    pub(crate) values: Vec<f32>,
}

pub(crate) fn chan(node: &str, path: &'static str, times: &[f32], values: &[f32]) -> Chan {
    Chan { node: node.into(), path, interpolation: "LINEAR", times: times.into(), values: values.into() }
}

pub(crate) fn rot(node: &str, times: &[f32], quats: &[[f32; 4]]) -> Chan {
    chan(node, "rotation", times, &quats.concat())
}

pub(crate) fn trans(node: &str, times: &[f32], values: &[[f32; 3]]) -> Chan {
    chan(node, "translation", times, &values.concat())
}

pub(crate) struct Doc {
    pub(crate) json: Value,
    pub(crate) bin: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Packer {
    pub(crate) bin: Vec<u8>,
    pub(crate) views: Vec<Value>,
    pub(crate) accessors: Vec<Value>,
}

impl Packer {
    pub(crate) fn floats(&mut self, data: &[f32], kind: &str, count: usize, bounds: Option<(f32, f32)>) -> usize {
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

pub(crate) fn doc(channels: &[Chan]) -> Doc {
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

pub(crate) fn pack(json: &Value, bin: &[u8]) -> Vec<u8> {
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
    pub(crate) fn glb(&self) -> Vec<u8> {
        pack(&self.json, &self.bin)
    }
}

pub(crate) fn convert_with(doc: &Doc, rest: &dyn Fn(&str) -> Option<[f32; 9]>) -> openosaka_import::Result<Vec<u8>> {
    convert_animation("clip", &doc.glb(), rest)
}

pub(crate) fn convert(doc: &Doc) -> ClipGroup {
    let bytes = convert_with(doc, &|_| None).unwrap_or_else(|e| panic!("convert: {e}"));
    decode_glb_anim("clip", &bytes).unwrap_or_else(|e| panic!("decode: {e}"))
}

pub(crate) struct Curves {
    pub(crate) tracks: Vec<(String, usize, CachedCurve<'static>)>,
}

impl Curves {
    pub(crate) fn new(clip: &ClipGroup) -> Self {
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
    pub(crate) fn scalars(&self, node: &str, t: f32) -> [f32; 9] {
        let mut out = [f32::NAN; 9];
        for (target, component, curve) in &self.tracks {
            if target == node && *component < 9 {
                out[*component] = curve.sample(t).expect("sample");
            }
        }
        out
    }
}

pub(crate) type Mat3 = [[f64; 3]; 3];

/// Column-vector rotation matrix of the runtime's Euler scalars, through `local_matrix` (its array is the transpose of
/// the row-vector matrix, the layout glTF column-major nodes use).
pub(crate) fn runtime_rotation(s: &[f32; 9]) -> Mat3 {
    let m = local_matrix(&[0.0, 0.0, 0.0, s[3], s[4], s[5], 1.0, 1.0, 1.0]);
    std::array::from_fn(|r| std::array::from_fn(|c| f64::from(m[c * 4 + r])))
}

pub(crate) fn quat_matrix(q: [f64; 4]) -> Mat3 {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

/// Angle in degrees of the rotation taking `a` to `b` (well conditioned for tiny angles).
pub(crate) fn angle_deg(a: &Mat3, b: &Mat3) -> f64 {
    let d: Mat3 = std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[k][r] * b[k][c]).sum()));
    let v = [d[2][1] - d[1][2], d[0][2] - d[2][0], d[1][0] - d[0][1]];
    let sin = (v.iter().map(|x| x * x).sum::<f64>().sqrt()) / 2.0;
    let cos = (d[0][0] + d[1][1] + d[2][2] - 1.0) / 2.0;
    sin.atan2(cos).to_degrees()
}

/// glTF slerp between two keys (short way round).
pub(crate) fn slerp(a: [f32; 4], b: [f32; 4], u: f64) -> [f64; 4] {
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
pub(crate) fn reference_rotation(times: &[f32], quats: &[[f32; 4]], t: f32) -> [f64; 4] {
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

pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub(crate) fn normal(&mut self) -> f64 {
        (-2.0 * (1.0 - self.unit()).ln()).sqrt() * (std::f64::consts::TAU * self.unit()).cos()
    }

    pub(crate) fn quat(&mut self) -> [f32; 4] {
        let q: [f64; 4] = std::array::from_fn(|_| self.normal());
        let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        q.map(|v| (v / n) as f32)
    }
}

/// Worst angle (degrees) between the input slerp and the converted clip over `samples` instants of `[0, period]`.
pub(crate) fn worst_rotation_error(
    clip: &ClipGroup,
    node: &str,
    times: &[f32],
    quats: &[[f32; 4]],
    samples: usize,
) -> f64 {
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

/// `qz * qy * qx` written out here, independently of the converter.
pub(crate) fn euler_quat(rx: f32, ry: f32, rz: f32) -> [f32; 4] {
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
