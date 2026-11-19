//! The controller when nothing is selected: the deferred action waits for its successor, and an unregistered name is
//! not queued.
use openosaka_sim::action::{Command, Params};
use openosaka_sim::actor::{ActorState, ChainPose, ClipAction, GroupTracks};
use openosaka_sim::controller::{Controller, Objects, Predicate};

use crate::support::synthetic;

#[test]
fn an_empty_selection_preserves_deferred_action_until_a_successor_runs() {
    let (store, model) = (synthetic::world_store(), synthetic::osaka_model());
    let rest = ChainPose::rest(&model).unwrap();
    let clip = store.load_anim("osakaStand01").unwrap();
    let tracks = GroupTracks::new(&clip, &rest).unwrap();
    let stored = rest.clone().construct(&tracks);
    let mut objects = Objects::new(vec![("stand", Box::new(ClipAction::new(tracks, stored, false)))]);
    let mut actor = ActorState::cold_start(rest);
    let mut controller = Controller::default();
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    assert!(controller.push(&Command { name: "stand", params: Params::words(&["1t"]) }, &objects));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (None, Some(0)));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (None, Some(0)));
    assert!(controller.push(&Command { name: "stand", params: Params::words(&["10000t"]) }, &objects));
    controller.update(16.66, &mut objects, &mut actor, &mut predicate).unwrap();
    assert_eq!((controller.current(), controller.deferred()), (Some(0), None));
}

/// `00401b60`: `blend` bypasses the registry; any other unregistered name is not queued.
#[test]
fn insertion_rejects_unregistered_names_but_queues_blend() {
    let objects = Objects::new(Vec::new());
    let mut controller = Controller::default();
    assert!(!controller.push(&Command { name: "monkey", params: Params::words(&["10000t"]) }, &objects));
    assert!(controller.queue_is_empty());
    assert!(controller.push(&Command { name: "blend", params: Params::words(&["0", "30"]) }, &objects));
    assert_eq!(controller.queue_names().collect::<Vec<_>>(), ["blend"]);
}
