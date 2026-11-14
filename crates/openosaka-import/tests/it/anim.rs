use std::collections::HashMap;
use std::sync::LazyLock;

use openosaka_core::curve::CachedCurve;
use openosaka_import::original::hga::{Hga, parse_hga};
use openosaka_import::original::hgm::parse_hgm_with_texture_imports;
use openosaka_import::source::catalog::PACKS;
use openosaka_import::source::{SourcePacks, cached_curve, hga_group_period as group_period};
use openosaka_import::{ImportError, group_to_glb};
use openosaka_testkit::original;
use serde_json::Value;

/// Every member of the animation packs (the `animation*.bin` packs hold the item, shop, TV, screensaver and ENDROLL
/// clips: `TSU_HANTV`, `TSU_HANTVENDING`, `TVANIMATETEXTURE`, `ENDROLL`, ...).
static SOURCE: LazyLock<SourcePacks> = LazyLock::new(|| {
    let files: Vec<&str> = PACKS
        .iter()
        .filter(|p| p.file.starts_with("animation/") || p.file.starts_with("model/model"))
        .map(|p| p.file)
        .collect();
    SourcePacks::load(&original(), &files).expect("load packs")
});

static CLIPS: LazyLock<Vec<(String, Hga<'static>)>> = LazyLock::new(|| {
    PACKS
        .iter()
        .filter(|p| p.file.starts_with("animation/"))
        .flat_map(|p| p.entries.iter().map(move |e| (p.file, e.name)))
        .map(|(file, name)| {
            let hga = parse_hga(SOURCE.member(file, name).expect("member"))
                .unwrap_or_else(|e| panic!("{file}/{name}: {e:?}"));
            (format!("{file}/{name}"), hga)
        })
        .collect()
});

/// Rest scalars of every model transform, in catalog order: `name -> [(model, rest)]`.
type Owners = HashMap<String, Vec<(&'static str, [f32; 9])>>;
static OWNERS: LazyLock<Owners> = LazyLock::new(|| {
    let osaka = parse_hgm_with_texture_imports(SOURCE.model("OSAKA").expect("OSAKA").2, &[]).expect("parse OSAKA");
    let imports: Vec<&str> = osaka.textures.iter().map(|t| t.name).collect();
    let mut owners = Owners::new();
    for pack in PACKS.iter().filter(|p| p.file.starts_with("model/model")) {
        for entry in pack.entries {
            // Not every catalog model is an HGM (the screensaver member is its own format); only those parse.
            let Ok(hgm) = parse_hgm_with_texture_imports(SOURCE.model(entry.name).expect("model").2, &imports) else {
                assert_eq!(entry.name, "SCREENSAVER", "unexpected unparseable model");
                continue;
            };
            for transform in &hgm.transforms {
                owners.entry(transform.name.to_string()).or_default().push((entry.name, transform.scalars));
            }
        }
    }
    owners
});

fn rest(name: &str) -> Option<[f32; 9]> {
    OWNERS.get(name).map(|owners| owners[0].1)
}

fn glb_of(hga: &Hga<'_>, group: &str) -> Vec<u8> {
    group_to_glb(hga, group, &rest).unwrap_or_else(|e| panic!("{group}: {e}"))
}

struct Glb {
    json: Value,
    bin: Vec<u8>,
}

fn parse_glb(bytes: &[u8]) -> Glb {
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, bytes.len());
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json = serde_json::from_slice(&bytes[20..20 + json_len]).expect("JSON chunk");
    let rest = &bytes[20 + json_len..];
    let bin = if rest.is_empty() { Vec::new() } else { rest[8..].to_vec() };
    Glb { json, bin }
}

impl Glb {
    /// Floats of an accessor, `components` per element.
    fn floats(&self, accessor: usize) -> (Vec<f32>, usize) {
        let a = &self.json["accessors"][accessor];
        let components = match a["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC3" => 3,
            "VEC4" => 4,
            other => panic!("accessor type {other}"),
        };
        assert_eq!(a["componentType"], 5126);
        let view = &self.json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let count = a["count"].as_u64().unwrap() as usize;
        let values = self.bin[start..start + count * components * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        (values, components)
    }

    fn animation(&self) -> &Value {
        &self.json["animations"][0]
    }

    fn tracks(&self) -> &[Value] {
        self.json["extensions"]["OPENOSAKA_scalar_tracks"]["tracks"].as_array().unwrap()
    }
}

fn all_groups() -> impl Iterator<Item = (&'static str, &'static Hga<'static>, &'static str)> {
    CLIPS.iter().flat_map(|(name, hga)| hga.groups.iter().map(move |g| (name.as_str(), hga, g.name)))
}

/// Source triples of the control's curve, as flat bits.
fn source_bits(hga: &Hga<'_>, control_name: &str) -> (usize, Vec<u32>) {
    let control = hga.controls.iter().find(|c| c.name == control_name).unwrap();
    let curve = hga.curves.iter().find(|c| c.name == control.curve).unwrap();
    let bits = curve.segments.iter().flat_map(|s| [s.duration, s.delta, s.base]).map(f32::to_bits).collect();
    (control.component as usize, bits)
}

fn check_tracks(components: impl Fn(usize) -> bool) -> usize {
    let mut checked = 0;
    for (clip, hga, group) in all_groups() {
        let glb = parse_glb(&glb_of(hga, group));
        let g = hga.groups.iter().find(|g| g.name == group).unwrap();
        let tracks = glb.tracks();
        assert_eq!(tracks.len(), g.control_names.len(), "{clip}/{group}");
        for (track, control_name) in tracks.iter().zip(&g.control_names) {
            let (component, expected) = source_bits(hga, control_name);
            let control = hga.controls.iter().find(|c| c.name == *control_name).unwrap();
            assert_eq!(track["component"], component);
            assert_eq!(track["target_type"], control.target_type);
            assert_eq!(track["curve"], control.curve);
            assert_eq!(track["mode"], 0);
            let kind = track["target"].as_object().unwrap().iter().next().unwrap();
            assert_eq!(kind.1, control.target);
            if !components(component) {
                continue;
            }
            let (values, width) = glb.floats(track["segments"].as_u64().unwrap() as usize);
            assert_eq!(width, 3);
            let bits: Vec<u32> = values.iter().map(|v| v.to_bits()).collect();
            assert_eq!(bits, expected, "{clip}/{group}/{control_name}");
            checked += 1;
        }
    }
    checked
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn trs_tracks_are_verbatim_and_model_independent() {
    assert!(check_tracks(|c| c < 9) > 0);
    for (clip, hga, group) in all_groups() {
        let bytes = glb_of(hga, group);
        openosaka_content::anim::decode_glb_anim(group, &bytes)
            .unwrap_or_else(|e| panic!("{clip}/{group}: the runtime's decoder rejects the GLB: {e}"));
        let json = parse_glb(&bytes).json;
        for key in ["meshes", "skins", "materials", "images"] {
            assert!(json.get(key).is_none(), "{clip}/{group} references {key}");
        }
        assert_eq!(json["extensionsUsed"], serde_json::json!(["OPENOSAKA_scalar_tracks"]));
        assert!(json.get("extensionsRequired").is_none());
        assert_eq!(json["extensions"]["OPENOSAKA_scalar_tracks"]["group"], group);
        if let Some(animations) = json.get("animations") {
            assert_eq!(animations[0]["name"], group);
            assert!(!animations[0]["channels"].as_array().unwrap().is_empty());
            assert!(!animations[0]["samplers"].as_array().unwrap().is_empty());
        } else {
            assert!(json.get("scenes").is_none() && json.get("nodes").is_none() && json.get("scene").is_none());
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn scalar_tracks_are_verbatim() {
    assert!(check_tracks(|c| c >= 13) > 0);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn shared_and_missing_targets_do_not_fail() {
    // Shared: a driven node owned by two models with different rest; the preview uses the first owner.
    let mut shared = 0;
    let mut missing = 0;
    let (mut nopreview, mut targets) = (0, 0);
    for (clip, hga, group) in all_groups() {
        let glb = parse_glb(&glb_of(hga, group));
        let g = hga.groups.iter().find(|g| g.name == group).unwrap();
        for name in &g.control_names {
            let control = hga.controls.iter().find(|c| c.name == *name).unwrap();
            if !(matches!(control.target_type, 4 | 11) && control.component < 9) {
                continue;
            }
            match OWNERS.get(control.target) {
                None => missing += 1,
                Some(owners) => {
                    if owners.len() > 1 && owners.iter().any(|o| o.1 != owners[0].1) {
                        shared += 1;
                        let node =
                            glb.json["nodes"].as_array().and_then(|n| n.iter().find(|n| n["name"] == control.target));
                        if let Some(node) = node {
                            let t: Vec<f64> =
                                node["translation"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
                            let first: Vec<f64> = owners[0].1[..3].iter().map(|v| f64::from(*v)).collect();
                            assert_eq!(t, first, "{clip}/{group}/{}", control.target);
                        }
                    }
                }
            }
        }
        let mut seen: Vec<&str> = Vec::new();
        for name in &g.control_names {
            let c = hga.controls.iter().find(|c| c.name == *name).unwrap();
            if matches!(c.target_type, 4 | 11) && c.component < 9 && !seen.contains(&c.target) {
                seen.push(c.target);
                targets += 1;
                let driven = g
                    .control_names
                    .iter()
                    .map(|n| hga.controls.iter().find(|k| k.name == *n).unwrap())
                    .filter(|k| k.target == c.target && matches!(k.target_type, 4 | 11) && k.component < 9)
                    .map(|k| k.component)
                    .collect::<std::collections::BTreeSet<_>>();
                let expected = rest(c.target).is_some() || driven.len() == 9;
                let has = glb.json["nodes"].as_array().is_some_and(|n| n.iter().any(|n| n["name"] == c.target));
                assert_eq!(has, expected, "{clip}/{group}/{}", c.target);
                if !has {
                    nopreview += 1;
                }
            }
        }
        // No owner at all: still imports, exact tracks intact, preview only for fully driven paths.
        let bare = parse_glb(&group_to_glb(hga, group, &|_| None).unwrap_or_else(|e| panic!("{clip}/{group}: {e}")));
        assert_eq!(bare.tracks().len(), g.control_names.len());
        for channel in bare.animation()["channels"].as_array().map_or(&[][..], Vec::as_slice) {
            let node = channel["target"]["node"].as_u64().unwrap() as usize;
            assert!(bare.json["nodes"][node].get("translation").is_none());
        }
    }
    eprintln!("targets without preview (no rest, not fully driven): {nopreview} of {targets}");
    eprintln!("shared-owner TRS controls: {shared}, controls with no owning model: {missing}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn periods_match_group_period() {
    let mut n = 0;
    for (clip, hga, group) in all_groups() {
        let glb = parse_glb(&glb_of(hga, group));
        let expected = group_period(hga, group).unwrap_or_else(|| panic!("{clip}/{group}: no period"));
        let got = glb.json["extensions"]["OPENOSAKA_scalar_tracks"]["period"].as_f64().unwrap() as f32;
        assert_eq!(got.to_bits(), expected.to_bits(), "{clip}/{group}");
        n += 1;
    }
    eprintln!("groups: {n}");
}

fn quat(rx: f32, ry: f32, rz: f32) -> [f64; 4] {
    let axis = |a: f32, i: usize| {
        let (s, c) = (f64::from(a) / 2.0).sin_cos();
        let mut q = [0.0, 0.0, 0.0, c];
        q[i] = s;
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
    mul(mul(axis(rz, 2), axis(ry, 1)), axis(rx, 0))
}

fn angle(a: [f64; 4], b: [f64; 4]) -> f64 {
    let dot: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let s = if dot < 0.0 { -1.0 } else { 1.0 };
    let d: f64 = a.iter().zip(&b).map(|(x, y)| (x - s * y).powi(2)).sum::<f64>().sqrt();
    let p: f64 = a.iter().zip(&b).map(|(x, y)| (x + s * y).powi(2)).sum::<f64>().sqrt();
    (2.0 * d.atan2(p)).to_degrees()
}

/// glTF LINEAR sampling: lerp, or slerp for rotations.
fn gltf_sample(times: &[f32], values: &[f32], width: usize, t: f32) -> Vec<f64> {
    let at = |i: usize| values[i * width..(i + 1) * width].iter().map(|v| f64::from(*v)).collect::<Vec<_>>();
    let next = times.partition_point(|x| *x <= t);
    if next == 0 {
        return at(0);
    }
    if next == times.len() {
        return at(times.len() - 1);
    }
    let (a, mut b) = (at(next - 1), at(next));
    let u = f64::from(t - times[next - 1]) / f64::from(times[next] - times[next - 1]);
    if width == 4 {
        let mut dot: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
        assert!(dot >= 0.0, "hemisphere continuity");
        dot = dot.min(1.0);
        let theta = dot.acos();
        b = if theta < 1e-9 {
            a.iter().zip(&b).map(|(x, y)| x + (y - x) * u).collect()
        } else {
            let (wa, wb) = (((1.0 - u) * theta).sin() / theta.sin(), (u * theta).sin() / theta.sin());
            a.iter().zip(&b).map(|(x, y)| x * wa + y * wb).collect()
        };
        b
    } else {
        a.iter().zip(&b).map(|(x, y)| x + (y - x) * u).collect()
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn sampled_rotation_error_is_bounded() {
    let (mut worst_rot, mut worst_vec, mut channels) = (0.0f64, 0.0f64, 0usize);
    for (clip, hga, group) in all_groups() {
        let glb = parse_glb(&glb_of(hga, group));
        let g = hga.groups.iter().find(|g| g.name == group).unwrap();
        let period = group_period(hga, group).unwrap();
        // node name -> component -> curve (last control wins, as when the clip is applied)
        let mut drive: HashMap<&str, [Option<CachedCurve<'_>>; 9]> = HashMap::new();
        for name in &g.control_names {
            let c = hga.controls.iter().find(|c| c.name == *name).unwrap();
            if matches!(c.target_type, 4 | 11) && c.component < 9 {
                let curve = hga.curves.iter().find(|k| k.name == c.curve).unwrap();
                drive.entry(c.target).or_default()[c.component as usize] = Some(cached_curve(curve).unwrap());
            }
        }
        let samplers = glb.animation()["samplers"].as_array().map_or(&[][..], Vec::as_slice);
        for channel in glb.animation()["channels"].as_array().map_or(&[][..], Vec::as_slice) {
            let node = &glb.json["nodes"][channel["target"]["node"].as_u64().unwrap() as usize];
            let name = node["name"].as_str().unwrap();
            let comps = &drive[name];
            let sampler = &samplers[channel["sampler"].as_u64().unwrap() as usize];
            let (times, _) = glb.floats(sampler["input"].as_u64().unwrap() as usize);
            let (values, width) = glb.floats(sampler["output"].as_u64().unwrap() as usize);
            assert!(times.windows(2).all(|w| w[0] < w[1]), "{clip}/{group}/{name}: times");
            let rest = rest(name);
            let exact = |t: f32| -> Vec<f64> {
                let comp = |i: usize| match &comps[i] {
                    Some(c) => c.sample(t).unwrap(),
                    None => rest.unwrap()[i],
                };
                match channel["target"]["path"].as_str().unwrap() {
                    "translation" => (0..3).map(|i| f64::from(comp(i))).collect(),
                    "scale" => (6..9).map(|i| f64::from(comp(i))).collect(),
                    _ => quat(comp(3), comp(4), comp(5)).to_vec(),
                }
            };
            channels += 1;
            for k in 0..1000 {
                let t = (f64::from(period) * f64::from(k) / 999.0) as f32;
                let got = gltf_sample(&times, &values, width, t);
                // At a split key the glTF value is the outgoing side; the exact curve is evaluated on both sides.
                let error = [t, t.next_down()]
                    .iter()
                    .map(|q| {
                        let want = exact(*q);
                        if width == 4 {
                            angle(got.clone().try_into().unwrap(), want.try_into().unwrap())
                        } else {
                            // 1e-5 absolute plus f32 evaluation noise of the source curve itself: one ulp of the
                            // largest magnitude (value, base, delta) its segments work with.
                            let first = if channel["target"]["path"] == "scale" { 6 } else { 0 };
                            got.iter()
                                .zip(&want)
                                .enumerate()
                                .map(|(k, (a, b))| {
                                    let scale = comps[first + k].as_ref().map_or(0.0, |c| {
                                        c.segments().iter().map(|s| s.base.abs().max(s.delta.abs())).fold(0.0, f32::max)
                                    });
                                    let noise = 2.4e-7 * (b.abs() + f64::from(scale));
                                    ((a - b).abs() - noise).max(0.0)
                                })
                                .fold(0.0, f64::max)
                        }
                    })
                    .fold(f64::INFINITY, f64::min);
                if width == 4 {
                    worst_rot = worst_rot.max(error);
                    assert!(error <= 0.05, "{clip}/{group}/{name} t={t}: rotation error {error} deg");
                } else {
                    worst_vec = worst_vec.max(error);
                    assert!(
                        error <= 1e-5,
                        "{clip}/{group}/{name} t={t}: error {error} got {got:?} want {:?}",
                        exact(t)
                    );
                }
            }
        }
    }
    eprintln!("channels: {channels}, max rotation error {worst_rot} deg, max translation/scale error {worst_vec}");
}

fn string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn record(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = tag.to_le_bytes().to_vec();
    out.extend_from_slice(&(payload.len() as u32 + 8).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn synthetic(
    curves: &[(&str, &[[f32; 3]])],
    controls: &[(&str, &str, &str, u32)],
    groups: &[(&str, &[&str])],
) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, segments) in curves {
        let mut p = Vec::new();
        string(&mut p, name);
        p.extend_from_slice(&0u32.to_le_bytes());
        p.extend_from_slice(&(segments.len() as u32).to_le_bytes());
        for s in *segments {
            for v in s {
                p.extend_from_slice(&v.to_le_bytes());
            }
        }
        out.extend(record(8, &p));
    }
    for (name, curve, target, component) in controls {
        let mut p = Vec::new();
        string(&mut p, name);
        string(&mut p, curve);
        string(&mut p, target);
        p.extend_from_slice(&4u32.to_le_bytes());
        p.extend_from_slice(&component.to_le_bytes());
        out.extend(record(7, &p));
    }
    for (name, members) in groups {
        let mut p = Vec::new();
        string(&mut p, name);
        p.extend_from_slice(&(members.len() as u32).to_le_bytes());
        for m in *members {
            string(&mut p, m);
        }
        out.extend(record(9, &p));
    }
    out
}

#[test]
fn discontinuous_curve_gets_split_key() {
    // x: 0 -> 1 over [0,1], then jumps to 5 and rises to 6 over [1,2].
    let bytes = synthetic(&[("cx", &[[1.0, 1.0, 0.0], [1.0, 1.0, 5.0]])], &[("c", "cx", "N", 0)], &[("g", &["c"])]);
    let hga = parse_hga(&bytes).unwrap();
    let rest = |_: &str| Some([0.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let glb = parse_glb(&group_to_glb(&hga, "g", &rest).unwrap());
    let channels = glb.animation()["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0]["target"]["path"], "translation");
    let sampler = &glb.animation()["samplers"][0];
    let (times, _) = glb.floats(sampler["input"].as_u64().unwrap() as usize);
    let (values, width) = glb.floats(sampler["output"].as_u64().unwrap() as usize);
    assert_eq!(times, [0.0, 1.0, 1.0f32.next_up(), 2.0]);
    let x: Vec<f32> = values.chunks(width).map(|v| v[0]).collect();
    assert_eq!(x, [0.0, 1.0, 5.0, 6.0]);
    assert!(values.chunks(width).all(|v| v[1] == 2.0 && v[2] == 3.0));
    assert_eq!(glb.json["extensions"]["OPENOSAKA_scalar_tracks"]["period"], 2.0);
}

#[test]
fn unsupported_pair_and_inconsistent_period_are_contract_errors() {
    let bytes = synthetic(
        &[("a", &[[1.0, 1.0, 0.0]]), ("b", &[[2.0, 1.0, 0.0]])],
        &[("c1", "a", "N", 0), ("c2", "b", "N", 1), ("bad", "a", "N", 12)],
        &[("odd", &["c1", "c2"]), ("pair", &["bad"])],
    );
    let hga = parse_hga(&bytes).unwrap();
    for group in ["odd", "pair"] {
        let error = group_to_glb(&hga, group, &|_| None).unwrap_err();
        assert!(matches!(&error, ImportError::Contract(m) if m.contains(group)), "{error}");
    }
    let error = group_to_glb(&hga, "pair", &|_| None).unwrap_err().to_string();
    assert!(error.contains("component 12"), "{error}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn exact_tracks_do_not_depend_on_the_owning_model() {
    // No transform name is shared by two catalog models in this corpus, so a differing owner is simulated: the exact
    // tracks (and the period) must be identical whatever rest the preview uses.
    assert!(OWNERS.values().all(|o| o.len() == 1));
    let shifted = |name: &str| rest(name).map(|r| r.map(|v| v + 1.0));
    for (clip, hga, group) in all_groups() {
        let a = parse_glb(&glb_of(hga, group));
        let b = parse_glb(&group_to_glb(hga, group, &shifted).unwrap_or_else(|e| panic!("{clip}/{group}: {e}")));
        assert_eq!(a.json["extensions"], b.json["extensions"], "{clip}/{group}");
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn texture_only_group_has_no_animations_but_root_tracks() {
    let (clip, hga) = CLIPS.iter().find(|(n, _)| n.ends_with("TVANIMATETEXTURE")).expect("TVANIMATETEXTURE");
    let mut seen = 0;
    for g in &hga.groups {
        let only_texture =
            g.control_names.iter().all(|n| hga.controls.iter().find(|c| c.name == *n).unwrap().target_type == 3);
        if !only_texture {
            continue;
        }
        let glb = parse_glb(&glb_of(hga, g.name));
        assert!(glb.json.get("animations").is_none(), "{clip}/{}", g.name);
        assert!(glb.json.get("scenes").is_none() && glb.json.get("nodes").is_none());
        assert_eq!(glb.tracks().len(), g.control_names.len());
        seen += 1;
    }
    assert!(seen > 0, "no texture-only group in TVANIMATETEXTURE");
}

#[test]
fn half_driven_node_without_rest_gets_no_preview() {
    let bytes = synthetic(
        &[("cx", &[[1.0, 1.0, 0.0]]), ("cy", &[[1.0, 1.0, 0.0]])],
        &[("cx", "cx", "N", 0), ("cy", "cy", "N", 1)],
        &[("g", &["cx", "cy"])],
    );
    let hga = parse_hga(&bytes).unwrap();
    let glb = parse_glb(&group_to_glb(&hga, "g", &|_| None).unwrap());
    assert!(
        glb.json.get("animations").is_none() && glb.json.get("nodes").is_none() && glb.json.get("scenes").is_none()
    );
    assert_eq!(glb.tracks().len(), 2);
}
