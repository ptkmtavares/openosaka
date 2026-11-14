//! What the converter refuses: unsupported interpolation, sparse accessors, empty or zero-length clips, malformed
//! channels and files, and work that grows past its bounds.
use super::{Curves, Doc, chan, convert, convert_with, doc, euler_quat, rot, trans};
use crate::modpack::error;
use openosaka_content::anim::decode_glb_anim;
use openosaka_import::modpack::convert_animation;
use serde_json::{Value, json};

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
