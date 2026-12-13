//! The controller when nothing is selected: the deferred action waits for its successor, and an unregistered name is
//! not queued.
use openosaka_sim::action::{Command, Params};
use openosaka_sim::actor::{ActorState, ChainPose, ClipAction, GroupTracks};
use openosaka_sim::controller::{ActionWitness, Controller, Objects, Predicate};

use crate::support::synthetic;

#[test]
fn group_period_rejects_tracks_with_different_durations() {
    use openosaka_content::anim::{ClipGroup, CurveSegment, ScalarTrack, TargetKind};

    let track = |duration| ScalarTrack {
        target: "node".into(),
        target_kind: TargetKind::Node,
        target_type: 4,
        component: 0,
        curve_name: "curve".into(),
        segments: vec![CurveSegment { duration, delta: 0.0, base: 0.0 }],
    };
    let mut clip = ClipGroup { name: "group".into(), period: 10.0, tracks: vec![track(10.0), track(10.0)] };
    assert_eq!(clip.controller_period(), Some(10.0));
    clip.tracks[1].segments[0].duration = 9.0;
    assert_eq!(clip.controller_period(), None);
}

#[test]
fn an_empty_selection_preserves_deferred_action_until_a_successor_runs() {
    let (store, model) = (synthetic::world_store(), synthetic::osaka_model());
    let rest = ChainPose::rest(&model).unwrap();
    let clip = store.load_anim("osakaStand01").unwrap();
    let tracks = GroupTracks::new(&clip, &rest).unwrap();
    let stored = rest.clone().construct(&tracks).unwrap();
    let mut objects = Objects::new(vec![("stand", Box::new(ClipAction::new(tracks, stored, false)))]);
    let mut actor = ActorState::cold_start(rest);
    let mut controller = Controller::default();
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    assert!(controller.push(&Command { name: "stand".into(), params: Params::words(&["1t"]) }, &objects));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (None, Some(0)));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (None, Some(0)));
    assert!(controller.push(&Command { name: "stand".into(), params: Params::words(&["10000t"]) }, &objects));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (Some(0), None));
}

/// `00401b60`: `blend` bypasses the registry; any other unregistered name is not queued.
#[test]
fn insertion_rejects_unregistered_names_but_queues_blend() {
    let objects = Objects::new(Vec::new());
    let mut controller = Controller::default();
    assert!(!controller.push(&Command { name: "monkey".into(), params: Params::words(&["10000t"]) }, &objects));
    assert!(controller.queue_is_empty());
    assert!(controller.push(&Command { name: "blend".into(), params: Params::words(&["0", "30"]) }, &objects));
    assert_eq!(controller.queue_names().collect::<Vec<_>>(), ["blend"]);
}

/// The hidden `face` is queued without a registry lookup and is no action: it starts with the action it precedes, not
/// before, and takes no update of its own.
#[test]
fn a_face_cue_starts_with_the_action_it_precedes() {
    let (store, model) = (synthetic::world_store(), synthetic::osaka_model());
    let rest = ChainPose::rest(&model).unwrap();
    let clip = store.load_anim("osakaStand01").unwrap();
    let tracks = GroupTracks::new(&clip, &rest).unwrap();
    let stored = rest.clone().construct(&tracks).unwrap();
    let mut objects = Objects::new(vec![("stand", Box::new(ClipAction::new(tracks, stored, false)))]);
    let mut actor = ActorState::cold_start(rest);
    assert!(actor.pose.seed_texture_selector("osaka_face", 1.0));
    let shown = |actor: &ActorState<'_>| {
        actor.shown_texture_selectors().find(|(target, _)| *target == "osaka_face").map(|(_, face)| face)
    };
    let mut controller = Controller::default();
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    for command in [
        Command { name: "stand".into(), params: Params::words(&["1t"]) },
        Command { name: "face".into(), params: Params::floats(&[0.0, 4.0, 1000.0]) },
        Command { name: "stand".into(), params: Params::words(&["10000t"]) },
    ] {
        assert!(controller.push(&command, &objects));
    }
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((shown(&actor), controller.queue_len()), (Some(1.0), 2));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((shown(&actor), controller.queue_len(), controller.current()), (Some(4.0), 0, Some(0)));
}

#[test]
fn witnesses_report_repeated_dispatches_and_completion_crossings() {
    let (store, model) = (synthetic::world_store(), synthetic::osaka_model());
    let rest = ChainPose::rest(&model).unwrap();
    let clip = store.load_anim("osakaStand01").unwrap();
    let end = clip.controller_period().unwrap().trunc() - 1.0;
    let tracks = GroupTracks::new(&clip, &rest).unwrap();
    let stored = rest.clone().construct(&tracks).unwrap();
    let mut objects = Objects::new(vec![("stand", Box::new(ClipAction::new(tracks, stored, false)))]);
    let mut actor = ActorState::cold_start(rest);
    let mut controller = Controller::default();
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    let mut events = Vec::new();
    for _ in 0..2 {
        assert!(controller.push(&Command { name: "stand".into(), params: Params::words(&["1"]) }, &objects));
        controller
            .update_with_witness(
                100_000.0,
                &mut objects,
                &mut actor,
                &mut predicate,
                Some(&mut |event| {
                    events.push(event);
                }),
            )
            .unwrap();
    }
    assert_eq!(
        events,
        [
            ActionWitness::Dispatch { index: 0 },
            ActionWitness::Frame { index: 0, from: 0.0, to: end },
            ActionWitness::Dispatch { index: 0 },
            ActionWitness::Frame { index: 0, from: 0.0, to: end },
        ]
    );
}

#[test]
fn witnesses_report_zero_and_backward_cursor_advances() {
    let (store, model) = (synthetic::world_store(), synthetic::osaka_model());
    let rest = ChainPose::rest(&model).unwrap();
    let clip = store.load_anim("osakaStand01").unwrap();
    let tracks = GroupTracks::new(&clip, &rest).unwrap();
    let stored = rest.clone().construct(&tracks).unwrap();
    let mut objects = Objects::new(vec![("stand", Box::new(ClipAction::new(tracks, stored, false)))]);
    let mut actor = ActorState::cold_start(rest);
    let mut controller = Controller::default();
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    assert!(controller.push(&Command { name: "stand".into(), params: Params::words(&["infinit"]) }, &objects));
    let mut events = Vec::new();
    for dt in [100.0, 0.0, -10.0] {
        controller
            .update_with_witness(
                dt,
                &mut objects,
                &mut actor,
                &mut predicate,
                Some(&mut |event| {
                    events.push(event);
                }),
            )
            .unwrap();
    }
    let forward = openosaka_sim::animation_delta(100.0);
    let backward = forward + openosaka_sim::animation_delta(-10.0);
    assert_eq!(
        events,
        [
            ActionWitness::Dispatch { index: 0 },
            ActionWitness::Frame { index: 0, from: 0.0, to: forward },
            ActionWitness::Frame { index: 0, from: forward, to: forward },
            ActionWitness::Frame { index: 0, from: forward, to: backward },
        ]
    );
}
