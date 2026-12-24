//! Animation conversion against every clip of the original game.
use crate::support::anim::parse_glb;
use openosaka_core::curve::CachedCurve;
use openosaka_import::group_to_glb;
use openosaka_import::original::hga::{Hga, parse_hga};
use openosaka_import::original::hgm::parse_hgm_with_texture_imports;
use openosaka_import::source::catalog::PACKS;
use openosaka_import::source::{SourcePacks, cached_curve};
use openosaka_testkit::original;
use std::collections::HashMap;
use std::sync::LazyLock;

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

/// Period of one HGA group: `f32(last.start + last.duration)` shared by its curves (the rule the simulation applies
/// to the imported clip, `openosaka_sim::controller::group_period`). `None` if the group is missing or its curves
/// disagree.
fn group_period(hga: &Hga<'_>, group: &str) -> Option<f32> {
    let group = hga.groups.iter().find(|candidate| candidate.name == group)?;
    let mut period = None;
    for name in &group.control_names {
        let control = hga.controls.iter().find(|control| control.name == *name)?;
        let curve = hga.curves.iter().find(|curve| curve.name == control.curve)?;
        let total = curve.segments.iter().fold(0.0f32, |start, segment| start + segment.duration);
        match period {
            None => period = Some(total),
            Some(existing) if f32::to_bits(existing) == total.to_bits() => {}
            Some(_) => return None,
        }
    }
    period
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
            // Preview timestamps are f32 seconds. Scaling them can round or separate a split key by one ULP.
            let time_error_frames = times.iter().map(|t| f64::from(t.next_up() - *t)).fold(0.0, f64::max) * 120.0;
            let exact = |t: f32| -> Vec<f64> {
                let comp = |i: usize| match &comps[i] {
                    Some(c) => c.sample(t),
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
                let seconds = (f64::from(period) * f64::from(k) / 999.0 / 60.0) as f32;
                let t = seconds * 60.0;
                let got = gltf_sample(&times, &values, width, seconds);
                // At a split key the glTF value is the outgoing side; the exact curve is evaluated on both sides.
                let error = [t, t.next_down()]
                    .iter()
                    .map(|q| {
                        let want = exact(*q);
                        if width == 4 {
                            angle(got.clone().try_into().unwrap(), want.try_into().unwrap())
                        } else {
                            // Compare with the source values reachable within the timestamp-rounding window.
                            let first = if channel["target"]["path"] == "scale" { 6 } else { 0 };
                            got.iter()
                                .zip(&want)
                                .enumerate()
                                .map(|(k, (a, b))| {
                                    let scale = comps[first + k].as_ref().map_or(0.0, |c| {
                                        c.segments().iter().map(|s| s.base.abs().max(s.delta.abs())).fold(0.0, f32::max)
                                    });
                                    let mut low = *b;
                                    let mut high = *b;
                                    if let Some(curve) = &comps[first + k] {
                                        let lo = (f64::from(t) - time_error_frames) as f32;
                                        let hi = (f64::from(t) + time_error_frames) as f32;
                                        let mut include = |time| {
                                            let value = f64::from(curve.sample(time));
                                            low = low.min(value);
                                            high = high.max(value);
                                        };
                                        include(lo);
                                        include(hi);
                                        for segment in curve.segments() {
                                            for point in
                                                [segment.start.next_down(), segment.start, segment.start.next_up()]
                                            {
                                                if (lo..=hi).contains(&point) {
                                                    include(point);
                                                }
                                            }
                                        }
                                    }
                                    let noise = 2.4e-7 * (b.abs() + f64::from(scale));
                                    ((low - a).max(a - high) - noise).max(0.0)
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
