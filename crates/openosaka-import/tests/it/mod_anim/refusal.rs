//! What the converter refuses: unsupported interpolation, sparse accessors, empty or zero-length clips, malformed
//! channels and files, and work that grows past its bounds.
use crate::hostile::{check, cuts, damaged, damages, edge32, edit_cases, edited, peak_bytes, within_ceiling};
use crate::support::mod_anim::{Curves, Doc, chan, convert, convert_with, doc, euler_quat, rot, trans};
use crate::support::modpack::error;
use openosaka_content::anim::decode_glb_anim;
use openosaka_import::modpack::convert_animation;
use proptest::prelude::{TestCaseError, any, prop, prop_assert, prop_assume};
use serde_json::{Value, json};

/// The converter refuses `doc` with a message naming `needle`.
fn check_refused(case: &str, doc: &Doc, needle: &str) {
    let message = error(convert_with(doc, &|_| None));
    assert!(message.contains(needle), "{case}: {needle:?} is not named in {message}");
}

#[test]
fn unsupported_and_empty_animations_are_refused() {
    let line = [[0.0; 3], [1.0; 3]];
    let mut cubic = trans("n", &[0.0, 1.0], &line);
    cubic.interpolation = "CUBICSPLINE";
    let mut sparse = doc(&[trans("n", &[0.0, 1.0], &line)]);
    sparse.json["accessors"][1]["sparse"] =
        json!({ "count": 1, "indices": { "bufferView": 0, "componentType": 5123 }, "values": { "bufferView": 0 } });
    let mut no_channels = doc(&[trans("n", &[0.0, 1.0], &line)]);
    no_channels.json["animations"][0]["channels"] = json!([]);
    let mut no_animations = doc(&[trans("n", &[0.0, 1.0], &line)]);
    no_animations.json.as_object_mut().unwrap().remove("animations");
    let cases = [
        ("cubic spline", doc(&[cubic]), "CUBICSPLINE"),
        ("sparse accessor", sparse, "sparse"),
        ("one key", doc(&[trans("n", &[0.0], &[[1.0; 3]])]), "duration is zero"),
        (
            "every channel one key",
            doc(&[trans("a", &[0.0], &[[1.0; 3]]), chan("b", "scale", &[0.0], &[1.0; 3])]),
            "duration is zero",
        ),
        ("no channels", no_channels, "channels"),
        ("no animations", no_animations, "animations"),
    ];
    for (case, doc, needle) in &cases {
        check_refused(case, doc, needle);
    }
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
fn frame_conversion_rejects_overflow_and_collapsed_keys() {
    let first = f32::from_bits(1.5f32.to_bits() + 8);
    let cases = [("overflow", [0.0, f32::MAX], "overflows"), ("collapsed keys", [first, first.next_up()], "collapse")];
    for (case, times, needle) in cases {
        check_refused(case, &doc(&[trans("n", &times, &[[0.0; 3], [1.0; 3]])]), needle);
    }
}

/// The valid animations the hostile ones are made from: two channels of one node, and scale and rotation channels on two.
fn seeds() -> Vec<Doc> {
    let seeds = vec![
        doc(&[
            trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]]),
            rot("n", &[0.0, 1.0, 2.0], &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 0.0, 0.0]]),
        ]),
        doc(&[
            trans("a", &[0.0, 0.5, 1.0, 1.5], &[[0.0; 3], [1.0; 3], [2.0; 3], [3.0; 3]]),
            chan("a", "scale", &[0.0, 1.0], &[1.0, 1.0, 1.0, 2.0, 2.0, 2.0]),
            rot("b", &[0.0, 1.0], &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]]),
        ]),
    ];
    for (index, seed) in seeds.iter().enumerate() {
        convert_animation("clip", &seed.glb(), &|_| None).unwrap_or_else(|e| panic!("seed {index} is valid: {e}"));
    }
    seeds
}

/// Converts `bytes`: refused, or a clip the runtime reads whose every segment is finite, within the allocation ceiling.
fn refused_or_finite(bytes: &[u8]) -> Result<(), TestCaseError> {
    let (result, peak) = peak_bytes(|| convert_animation("clip", bytes, &|_| None));
    within_ceiling(peak)?;
    if let Ok(converted) = result {
        let clip = decode_glb_anim("clip", &converted).expect("a conversion the runtime cannot read");
        let finite = clip
            .tracks
            .iter()
            .flat_map(|t| &t.segments)
            .all(|s| s.duration.is_finite() && s.delta.is_finite() && s.base.is_finite());
        prop_assert!(finite, "a converted clip has a segment that is not finite");
    }
    Ok(())
}

#[test]
fn a_cut_or_extended_animation_is_refused() {
    let seeds: Vec<Vec<u8>> = seeds().iter().map(Doc::glb).collect();
    check(1_000, cuts(&seeds), |(seed, len)| {
        prop_assert!(convert_animation("clip", &seeds[seed][..len], &|_| None).is_err(), "prefix {len}");
        Ok(())
    });
    check(256, (0..seeds.len(), prop::collection::vec(any::<u8>(), 1..16)), |(seed, extra)| {
        let extended = [seeds[seed].as_slice(), &extra].concat();
        prop_assert!(convert_animation("clip", &extended, &|_| None).is_err(), "{} extra bytes", extra.len());
        Ok(())
    });
}

#[test]
fn a_container_header_that_lies_is_refused() {
    // The magic, the file length and the length of each chunk: any other value is a broken file.
    let seeds: Vec<Vec<u8>> = seeds().iter().map(Doc::glb).collect();
    let fields: Vec<Vec<usize>> = seeds
        .iter()
        .map(|bytes| {
            let json_len = u32::from_le_bytes(bytes[12..16].try_into().expect("four bytes")) as usize;
            vec![0, 8, 12, 12 + 8 + json_len]
        })
        .collect();
    let lie = (0..seeds.len(), 0..4usize, edge32());
    check(1_000, lie, |(seed, field, value)| {
        let at = fields[seed][field];
        let mut broken = seeds[seed].clone();
        let truth = u32::from_le_bytes(broken[at..at + 4].try_into().expect("four bytes"));
        prop_assume!(value != truth);
        broken[at..at + 4].copy_from_slice(&value.to_le_bytes());
        prop_assert!(convert_animation("clip", &broken, &|_| None).is_err(), "{value} at {at} instead of {truth}");
        Ok(())
    });
}

#[test]
fn a_damaged_animation_file_is_refused_or_converted_to_finite_clips() {
    let seeds: Vec<Vec<u8>> = seeds().iter().map(Doc::glb).collect();
    check(2_000, damages(&seeds), |case| refused_or_finite(&damaged(&seeds, &case)));
}

#[test]
fn an_animation_with_edited_gltf_values_is_refused_or_converted_to_finite_clips() {
    let docs = seeds();
    let jsons: Vec<Value> = docs.iter().map(|d| d.json.clone()).collect();
    check(4_000, edit_cases(&jsons), |case| {
        let edited = Doc { json: edited(&jsons, &case), bin: docs[case.0].bin.clone() };
        refused_or_finite(&edited.glb())
    });
}

#[test]
fn an_empty_clip_name_is_refused() {
    let valid = doc(&[trans("n", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]);
    assert!(convert_animation("", &valid.glb(), &|_| None).is_err());
}

#[test]
fn a_strided_accessor_is_read_through_its_stride() {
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
    assert!((Curves::new(&clip).scalars("n", 60.0)[0] - 1.0).abs() < 1e-6);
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
