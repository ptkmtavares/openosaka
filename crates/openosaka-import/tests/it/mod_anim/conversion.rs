//! What a converted clip says: rotation accuracy against the glTF slerp, Euler continuity, units and composition
//! order, translation and scale at and between the keys, the period, STEP holds and the tracks the file has.
use crate::support::mod_anim::{
    Curves, Doc, Rng, angle_deg, chan, convert, convert_with, doc, euler_quat, quat_matrix, rot, runtime_rotation,
    trans, worst_rotation_error,
};
use openosaka_content::anim::decode_glb_anim;
use serde_json::{Value, json};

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
            let now = curves.scalars("n", 60.0 * i as f32 / 1000.0);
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
        let end = curves.scalars("n", 180.0);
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
        let now = curves.scalars("n", 60.0 * i as f32 / 1000.0);
        assert!(
            (3..6).all(|c| (now[c] - previous[c]).abs() < 0.05),
            "jump at t={}: {previous:?} -> {now:?}",
            i as f32 / 1000.0
        );
        previous = now;
    }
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
        let s = curves.scalars("n", *t * 60.0);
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
        let s = curves.scalars("n", t * 60.0);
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
    let end = curves.scalars("n", 60.0);
    assert!((end[6] - 4.0).abs() < 1e-5 && (end[7] - 0.5).abs() < 1e-5 && (end[8] - 6.0).abs() < 1e-5, "{end:?}");
    let mid = curves.scalars("n", 30.0);
    assert!((mid[6] - 2.5).abs() < 1e-5 && (mid[7] - 1.25).abs() < 1e-5 && (mid[8] - 4.5).abs() < 1e-5, "{mid:?}");
}

#[test]
fn period_is_max_input_time() {
    let clip = convert(&doc(&[
        trans("a", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]),
        chan("b", "scale", &[0.5, 2.5], &[1.0, 1.0, 1.0, 2.0, 2.0, 2.0]),
    ]));
    assert_eq!(clip.period, 150.0);
    assert_eq!(clip.name, "clip");
    // Every track covers the whole period, the shorter ones holding their last value.
    for track in &clip.tracks {
        let total = track.segments.iter().fold(0.0f32, |sum, s| sum + s.duration);
        assert!((total - 150.0).abs() <= 1e-6, "{}/{}: {total}", track.target, track.component);
    }
    let curves = Curves::new(&clip);
    assert!((curves.scalars("a", 150.0)[0] - 1.0).abs() < 1e-6);
    // A channel that starts after t=0 holds its first key until then.
    assert!((curves.scalars("b", 0.0)[6] - 1.0).abs() < 1e-6 && (curves.scalars("b", 15.0)[6] - 1.0).abs() < 1e-6);
    assert!((curves.scalars("b", 90.0)[6] - 1.5).abs() < 1e-5);
}

#[test]
fn seconds_become_frames_without_an_action_period_limit() {
    for (seconds, frames) in [(0.5, 30.0), (1.0, 60.0), (67_108_864.0, 4_026_531_840.0)] {
        let clip = convert(&doc(&[trans("n", &[0.0, seconds], &[[0.0; 3], [1.0; 3]])]));
        assert_eq!(clip.period, frames, "{seconds} seconds");
        let curves = Curves::new(&clip);
        assert!((curves.scalars("n", frames * 0.5)[0] - 0.5).abs() < 1e-6, "{seconds} seconds");
    }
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
        let s = curves.scalars("n", t * 60.0);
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
        assert!((curves.scalars("n", *t * 60.0)[0] - v).abs() < 1e-4, "key t={t}");
    }

    // Rotation keys held the same way: never a rotation between the two keys before the jump.
    let quats = [euler_quat(0.0, 0.0, 0.0), euler_quat(1.0, 0.5, -0.5), euler_quat(-1.0, 0.2, 2.0)];
    let mut spin = rot("n", &[0.0, 1.0, 2.0], &quats);
    spin.interpolation = "STEP";
    let clip = convert(&doc(&[spin]));
    let curves = Curves::new(&clip);
    for (t, q) in [(0.5f32, 0usize), (1.5, 1), (2.0, 2)] {
        let error = angle_deg(&quat_matrix(quats[q].map(f64::from)), &runtime_rotation(&curves.scalars("n", t * 60.0)));
        assert!(error < 1e-3, "t={t}: {error} degrees from key {q}");
    }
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
    assert_eq!(clip.period, 120.0);
    // Only the components of the channels the file has, in component order, by node name: "arm" has all three paths,
    // "leg" only a rotation.
    let expected: Vec<(&str, usize)> = (0..9).map(|c| ("arm", c)).chain((3..6).map(|c| ("leg", c))).collect();
    let got: Vec<(&str, usize)> = clip.tracks.iter().map(|t| (t.target.as_str(), t.component as usize)).collect();
    assert_eq!(got, expected);
    for track in &clip.tracks {
        assert_eq!(track.target_type, 4);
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
            assert!(curves.scalars(node, 120.0 * i as f32 / 500.0).iter().all(|v| v.is_nan() || v.is_finite()));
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
