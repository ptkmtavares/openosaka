use crate::support::anim::parse_glb;
use openosaka_import::original::hga::parse_hga;
use openosaka_import::{ImportError, group_to_glb};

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
