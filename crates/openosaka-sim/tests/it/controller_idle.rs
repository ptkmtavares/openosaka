use openosaka_sim::action::Command;
use openosaka_sim::actor::{ActorState, ChainPose, ClipAction, GroupTracks};
use openosaka_sim::controller::{Controller, Objects, Predicate};

use crate::common::{osaka, store};

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn an_empty_selection_preserves_deferred_action_until_a_successor_runs() {
    let rest = ChainPose::rest(osaka()).unwrap();
    let clip = store().load_anim("osakaStand01").unwrap();
    let tracks = GroupTracks::new(&clip, &rest).unwrap();
    let stored = rest.clone().construct(&tracks);
    let mut objects = Objects::new(vec![("stand", Box::new(ClipAction::new(tracks, stored, false)))]);
    let mut actor = ActorState::cold_start(rest);
    let mut controller = Controller::default();
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    assert!(controller.push(&Command { name: "stand", params: vec!["1t".to_string()] }, &objects));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (None, Some(0)));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (None, Some(0)));
    assert!(controller.push(&Command { name: "stand", params: vec!["10000t".to_string()] }, &objects));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (Some(0), None));
}

/// `00401b60`: `blend` bypasses the registry; any other unregistered name is not queued.
#[test]
fn insertion_rejects_unregistered_names_but_queues_blend() {
    let objects = Objects::new(Vec::new());
    let mut controller = Controller::default();
    assert!(!controller.push(&Command { name: "monkey", params: vec!["10000t".to_string()] }, &objects));
    assert!(controller.queue_is_empty());
    assert!(controller.push(&Command { name: "blend", params: vec!["0".to_string(), "30".to_string()] }, &objects));
    assert_eq!(controller.queue_names(), ["blend"]);
}
