use openosaka_content::{ClipGroup, ModelAsset};
use openosaka_sim::actor::{ActorState, ChainPose, ClipAction, GroupTracks, WalkAction};
use openosaka_sim::controller::{Action, Clip};
use openosaka_sim::walk::wrap_query;
use serde_json::Value;
use std::collections::HashMap;

use crate::support::imported::{osaka, store};
use openosaka_testkit::runtime;

const BLEND_START: u64 = 492;
const BLEND_END: u64 = 504;
const FACE_SELECTOR_TARGET: &str = "osaka_face";

fn word(value: &Value) -> u32 {
    value.as_u64().expect("capture word").try_into().unwrap()
}

fn float_at(words: &[Value], index: usize) -> f32 {
    f32::from_bits(word(&words[index]))
}

fn scalar_words(words: &[Value]) -> [u32; 9] {
    core::array::from_fn(|component| word(&words[19 + 6 * component]))
}

fn named_clip<'a>(trace: &'a Value, name: &str) -> (&'a str, &'a Value) {
    trace["clips"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, clip)| clip["identities"][0]["name_output"].as_str().unwrap().starts_with(&format!("\"{name}\"")))
        .map(|(pointer, clip)| (pointer.as_str(), clip))
        .unwrap()
}

fn clip_pointer(pointer: &str) -> u64 {
    u64::from_str_radix(pointer.trim_start_matches("0x"), 16).unwrap()
}

fn curve_name<'a>(trace: &'a Value, pointer: &str) -> &'a str {
    trace["pose_curves"][pointer]["name_output"].as_str().unwrap().split('"').nth(1).unwrap()
}

fn transform_index(model: &ModelAsset, name: &str, target_type: u32) -> Option<usize> {
    model.transforms.iter().position(|transform| {
        let kind = if transform.bind_tail.is_some() { 11 } else { 4 };
        transform.name == name && kind == target_type
    })
}

fn assert_captured_outputs(
    pose: &ChainPose<'_>,
    model: &ModelAsset,
    clip: &ClipGroup,
    trace: &Value,
    outputs: &[&Value],
    group: &str,
) -> (usize, usize, usize) {
    let mut trs = 0;
    let mut gates = 0;
    let mut held = 0;
    for output in outputs {
        let curve = curve_name(trace, output["curve"].as_str().unwrap());
        // Every track of the clip is a control of its group.
        let control = clip
            .tracks
            .iter()
            .find(|track| track.curve_name == curve)
            .unwrap_or_else(|| panic!("curve {curve} is not part of {group}"));
        assert_eq!(word(&output["control_words"][12]), control.component);
        let expected = word(&output["value_after"]);
        if control.component < 9 {
            let index = transform_index(model, &control.target, control.target_type).unwrap();
            assert_eq!(
                pose.transform(index).unwrap().scalars()[control.component as usize].to_bits(),
                expected,
                "{group}/{} component {}",
                control.target,
                control.component
            );
            trs += 1;
        } else if control.component == 13 {
            let index = transform_index(model, &control.target, control.target_type).unwrap();
            assert_eq!(pose.transform(index).unwrap().render_gate().to_bits(), expected);
            gates += 1;
        } else {
            assert_eq!(control.component, 14, "unexpected animated component");
            if let Some(index) = transform_index(model, &control.target, control.target_type) {
                assert_eq!(pose.transform(index).unwrap().texture_selector().unwrap().to_bits(), expected);
            } else {
                assert_eq!(pose.held_texture_selector(&control.target).unwrap().to_bits(), expected);
            }
            held += 1;
        }
    }
    (trs, gates, held)
}

fn assert_same_pose(left: &ChainPose<'_>, right: &ChainPose<'_>) {
    assert_eq!(left.transforms().len(), right.transforms().len());
    for (index, (left, right)) in left.transforms().iter().zip(right.transforms()).enumerate() {
        assert_eq!(left.name(), right.name(), "transform {index}");
        assert_eq!(left.scalars().map(f32::to_bits), right.scalars().map(f32::to_bits), "transform {index} TRS");
        assert_eq!(left.render_gate().to_bits(), right.render_gate().to_bits(), "transform {index} gate");
        assert_eq!(
            left.texture_selector().map(f32::to_bits),
            right.texture_selector().map(f32::to_bits),
            "transform {index} type14"
        );
    }
    assert_eq!(
        left.held_texture_selector(FACE_SELECTOR_TARGET).map(f32::to_bits),
        right.held_texture_selector(FACE_SELECTOR_TARGET).map(f32::to_bits)
    );
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn walk_to_teijin_blend_matches_full_property_capture() {
    let model = osaka();
    let walk_clip = store().load_anim("osakaWalk04").unwrap();
    let teijin_clip = store().load_anim("osakaTeijin00").unwrap();
    let rest = ChainPose::rest(model).unwrap();
    assert_eq!(rest.transforms().len(), model.transforms.len());
    for (index, source_transform) in model.transforms.iter().enumerate() {
        let pose = rest.transform(index).unwrap();
        let mut expected_scalars = source_transform.scalars;
        if source_transform.name == "osakaRoot" {
            expected_scalars[6..9].fill(f32::from_bits(0x4185_47ae));
        }
        assert_eq!(pose.name(), source_transform.name);
        assert_eq!(pose.scalars().map(f32::to_bits), expected_scalars.map(f32::to_bits));
        assert_eq!(pose.render_gate().to_bits(), (source_transform.attribute as i32 as f32).to_bits());
        assert_eq!(pose.texture_selector(), None);
    }

    let capture = runtime().join("blend-pose-trace-20261006-01/observations.json");
    let trace: Value = serde_json::from_slice(&std::fs::read(capture).unwrap()).unwrap();

    let mut actor = ActorState::cold_start(rest.clone());
    let instance_key = format!("0x{:x}", trace["instance_root_node"].as_u64().unwrap());
    let instance_words = trace["nodes"][instance_key.as_str()]["words"].as_array().unwrap();
    actor.instance = scalar_words(instance_words).map(f32::from_bits);
    let (walk_ptr, walk_boundary) = named_clip(&trace, "walk");
    let (teijin_ptr, teijin_boundary) = named_clip(&trace, "teijin00");
    let walk_words = walk_boundary["words"].as_array().unwrap();
    let teijin_words = teijin_boundary["words"].as_array().unwrap();

    let walk_tracks_object = GroupTracks::new(&walk_clip, &rest).unwrap();
    let walk_stored = rest.clone().construct(&walk_tracks_object).unwrap();
    let mut walk = WalkAction::new(walk_tracks_object, walk_stored, float_at(walk_words, 35));
    walk.walk.clip = Clip::with_state(word(&walk_words[23]) as i32, float_at(walk_words, 22), float_at(walk_words, 24));
    walk.walk.position = [float_at(walk_words, 25), float_at(walk_words, 26), float_at(walk_words, 27)];
    walk.walk.yaw = float_at(walk_words, 28);
    walk.walk.stopped = word(&walk_words[30]) & 0xff != 0;

    let teijin_tracks_object = GroupTracks::new(&teijin_clip, &rest).unwrap();
    let teijin_stored = rest.clone().construct(&teijin_tracks_object).unwrap();
    let mut teijin = ClipAction::new(teijin_tracks_object, teijin_stored, false);
    teijin.clip =
        Clip::with_state(word(&teijin_words[23]) as i32, float_at(teijin_words, 22), float_at(teijin_words, 24));
    teijin.position = [float_at(teijin_words, 25), float_at(teijin_words, 26), float_at(teijin_words, 27)];
    teijin.yaw = float_at(teijin_words, 28);

    let first_held = trace["pose_curve_calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| word(&event["control_words"][12]) == 14)
        .unwrap();
    let first_held_curve = curve_name(&trace, first_held["curve"].as_str().unwrap());
    let first_held_control = walk_clip.tracks.iter().find(|track| track.curve_name == first_held_curve).unwrap();
    assert_eq!(first_held_control.target, FACE_SELECTOR_TARGET);
    assert!(
        actor.pose.seed_texture_selector(&first_held_control.target, f32::from_bits(word(&first_held["value_before"])))
    );

    let walk_tracks = GroupTracks::new(&walk_clip, &rest).unwrap();
    let teijin_tracks = GroupTracks::new(&teijin_clip, &rest).unwrap();
    let mut query_clips = HashMap::new();
    for query in trace["query_calls"].as_array().unwrap() {
        query_clips.insert(word(&query["sequence"]) as u64, query["clip"].as_u64().unwrap());
    }
    let mut outputs_by_query: HashMap<(u64, u64), Vec<&Value>> = HashMap::new();
    let mut output_count = 0;
    for output in trace["pose_curve_calls"].as_array().unwrap() {
        let callback = output["engine_call"].as_u64().unwrap();
        if !(BLEND_START..=BLEND_END + 2).contains(&callback) {
            continue;
        }
        let query = output["query_sequence"].as_u64().unwrap();
        let clip = *query_clips.get(&query).unwrap();
        outputs_by_query.entry((callback, clip)).or_default().push(output);
        output_count += 1;
    }
    let walk_pointer = clip_pointer(walk_ptr);
    let teijin_pointer = clip_pointer(teijin_ptr);
    // The independently recorded capture must cover the full blend and its two trailing callbacks.
    assert_eq!(output_count, 5012, "captured controller curve outputs");
    let controller_start = trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["ip"] == "0x402220" && event["engine_call"].as_u64() == Some(BLEND_START))
        .unwrap();
    let owner = controller_start["owner_words"].as_array().unwrap();
    let mut progress = float_at(owner, 16);
    let bound = float_at(owner, 15);
    let dt_event = trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["ip"] == "0x402170" && event["engine_call"].as_u64() == Some(BLEND_START))
        .unwrap();
    let dt_ms = f32::from_bits(word(&dt_event["arguments"][1]));
    let dt_animation = openosaka_sim::animation_delta(dt_ms);

    let mut matched = (0, 0, 0);
    for callback in BLEND_START..=BLEND_END {
        walk.prepare(true, &mut actor);
        teijin.prepare(true, &mut actor);
        actor.pose.begin_blend();
        let ratio = progress / bound;
        let outgoing_weight = 1.0 - ratio;
        let mut expected_pose = actor.pose.clone();
        walk.update(0.0, true, outgoing_weight, &mut actor).unwrap();
        expected_pose
            .apply(&walk_tracks, wrap_query(walk.walk.clip.query_time(), walk_tracks.period()), true, outgoing_weight)
            .unwrap();
        let outgoing = outputs_by_query.get(&(callback, walk_pointer)).unwrap();
        let counts = assert_captured_outputs(&expected_pose, model, &walk_clip, &trace, outgoing, "osakaWalk04");
        matched.0 += counts.0;
        matched.1 += counts.1;
        matched.2 += counts.2;
        expected_pose.zero_root();
        assert_same_pose(&actor.pose, &expected_pose);

        let mut expected_pose = actor.pose.clone();
        teijin.update(0.0, true, ratio, &mut actor).unwrap();
        expected_pose
            .apply(&teijin_tracks, wrap_query(teijin.clip.query_time(), teijin_tracks.period()), true, ratio)
            .unwrap();
        let incoming = outputs_by_query.get(&(callback, teijin_pointer)).unwrap();
        let counts = assert_captured_outputs(&expected_pose, model, &teijin_clip, &trace, incoming, "osakaTeijin00");
        matched.0 += counts.0;
        matched.1 += counts.1;
        matched.2 += counts.2;
        expected_pose.zero_root();
        assert_same_pose(&actor.pose, &expected_pose);

        actor.pose.end_blend();
        expected_pose.end_blend();
        assert_same_pose(&actor.pose, &expected_pose);
        teijin.finish(true, &mut actor);
        walk.finish(true, &mut actor);
        progress += dt_animation;
    }

    for callback in BLEND_END + 1..=BLEND_END + 2 {
        teijin.prepare(false, &mut actor);
        let mut expected_pose = actor.pose.clone();
        teijin.update(dt_animation, false, 1.0, &mut actor).unwrap();
        expected_pose
            .apply(&teijin_tracks, wrap_query(teijin.clip.query_time(), teijin_tracks.period()), false, 1.0)
            .unwrap();
        let incoming = outputs_by_query.get(&(callback, teijin_pointer)).unwrap();
        let counts = assert_captured_outputs(&expected_pose, model, &teijin_clip, &trace, incoming, "osakaTeijin00");
        matched.0 += counts.0;
        matched.1 += counts.1;
        matched.2 += counts.2;
        assert_same_pose(&actor.pose, &expected_pose);
        teijin.finish(false, &mut actor);
    }
    assert_eq!(matched, (4928, 56, 28), "captured transform, texture and other component outputs");
    assert_eq!(matched.0 + matched.1 + matched.2, output_count);
}
