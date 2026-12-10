//! HGA `Sound` cues through the production `Simulation` and the registry's objects: how the walker gates them, how a
//! carried item's cue follows its hand, how a binding moves its child. The comparisons with the original's captured
//! cue traces are in `fidelity::sound_cues`.
use crate::support::sim::{Progression, tables};
use crate::support::sound::{World, run, with_scene, with_world, world};
use openosaka_sim::{
    AudioEvent,
    action::{Command, Params},
    actor::{ActorState, ChainPose},
    controller::{Controller, Objects, Predicate},
    items::from_save,
    scheduler::INTERVAL_MS,
    sound::SoundGraph,
};

/// Presentation cadence never changes events or state: draining every callback, every 7 or once yields the same
/// cue order and the same per-update simulation fingerprints.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn cues_and_state_are_independent_of_drain_frequency() {
    let (every, a) = run(9, None, false, 3000, 1);
    let (seven, b) = run(9, None, false, 3000, 7);
    let (once, c) = run(9, None, false, 3000, 0);
    assert!(!every.is_empty(), "the run produced cues to compare");
    let keys = |cues: &[(usize, String)]| cues.iter().map(|(_, key)| key.clone()).collect::<Vec<_>>();
    assert_eq!(keys(&every), keys(&seven));
    assert_eq!(keys(&every), keys(&once));
    assert_eq!(a, b);
    assert_eq!(a, c);
}

/// Queues `name` then two successor `stand`s (the retire hook runs when a successor is selected, `00402403`) and
/// updates until the queue is drained and the controller is idle, calling `watch` after every update.
fn play(w: &mut World<'_>, name: &'static str, mut watch: impl FnMut(&Objects<'_>, &ActorState<'_>, &Controller)) {
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    for action in [name, "stand", "stand"] {
        let params = if action == "stand" { Params::words(&["1t"]) } else { Params::NONE };
        assert!(w.controller.push(&Command { name: action.into(), params }, &w.objects), "{action}");
    }
    for _ in 0..20_000 {
        w.controller.update(INTERVAL_MS, &mut w.objects, &mut w.actor, &mut predicate).unwrap();
        watch(&w.objects, &w.actor, &w.controller);
        if w.controller.queue_is_empty() && w.controller.state() == openosaka_sim::controller::ControllerMode::Idle {
            return;
        }
    }
    panic!("{name} never finished");
}

fn parent_of(pose: &ChainPose<'_>, node: &str) -> Option<String> {
    let parent = pose.parent(pose.index_of(node)?)?;
    Some(pose.transforms()[parent].name().to_owned())
}

fn cues(
    graph: &SoundGraph<'static>,
    w: &World<'_>,
    items: &openosaka_sim::simulation::Items<'_>,
    actor: Option<f32>,
) -> Vec<&'static str> {
    let mut events = Vec::new();
    graph.append_fires(&w.actor.pose, items, actor, &mut events);
    events
        .into_iter()
        .map(|event| match event {
            AudioEvent::Cue(key) => key,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// Every wrapper binding is a source record: its action exists, its names resolve as HGM transforms when the
/// scene has them, and playing it through the controller leaves the child under the recorded parent. A setter
/// binding (`+78 == 0`) moves the node in the same update that selects the action; a deferred one (`+78 != 0`)
/// only after the action left the controller, when a successor is selected.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_wrapper_binding_moves_its_child_at_the_recorded_moment() {
    let mut resolved = 0;
    with_scene(|hgm, props| {
        for binding in tables().wrappers() {
            {
                let mut w = world(hgm, props);
                let (Some(parent), Some(child)) =
                    (w.actor.pose.index_of(binding.parent), w.actor.pose.index_of(binding.child))
                else {
                    continue;
                };
                resolved += 1;
                if w.actor.pose.parent(child) == Some(parent) {
                    // A Release target is the rest parent: displace the node first so the move is observable.
                    let away = w.actor.pose.roots().0[0];
                    w.actor.pose.attach(away, child).unwrap();
                }
                assert_ne!(w.actor.pose.parent(child), Some(parent), "{} starts elsewhere", binding.action);
                let mut moved_while_running = None;
                let mut moved_after = None;
                let mut ran = false;
                play(&mut w, binding.action, |objects, actor, controller| {
                    let running = controller.current().is_some_and(|index| objects.name(index) == binding.action);
                    ran |= running;
                    let moved = actor.pose.parent(child) == Some(parent);
                    if moved && moved_while_running.is_none() && moved_after.is_none() {
                        if running { moved_while_running = Some(true) } else { moved_after = Some(true) }
                    }
                });
                assert!(ran, "{} ran", binding.action);
                assert_eq!(w.actor.pose.parent(child), Some(parent), "{} final parent", binding.action);
                if binding.at_set {
                    assert_eq!(
                        (moved_while_running, moved_after),
                        (Some(true), None),
                        "{} moves in the setter",
                        binding.action
                    );
                } else {
                    assert_eq!(
                        (moved_while_running, moved_after),
                        (None, Some(true)),
                        "{} moves in the retire hook",
                        binding.action
                    );
                }
            }
        }
    });
    assert!(resolved >= 22, "the sound-owning and carried item bindings resolve ({resolved})");
}

/// The four carried sound items: Handle hangs `<item>Handling` under the recorded hand (bodyBlade/otama/teleporter R,
/// lightSaber L), Release hangs it back under `<item>Init`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn carried_items_pick_up_to_their_own_hand_and_release_back() {
    with_world(|mut w| {
        for (item, handle, release, hand) in [
            ("bodyBlade", "bodyBladeHandle01", "bodyBladeRelease00", "osakaHandlingR"),
            ("lightSaber", "lightSaberHandle00", "lightSaberRelease00", "osakaHandlingL"),
            ("otama", "otamaHandle00", "otamaRelease00", "osakaHandlingR"),
            ("teleporter", "teleporterHandle00", "teleporterRelease00", "osakaHandlingR"),
        ] {
            let node = format!("{item}Handling");
            let init = format!("{item}Init");
            assert_eq!(parent_of(&w.actor.pose, &node).as_deref(), Some(init.as_str()), "{item} at rest");
            play(&mut w, handle, |_, _, _| {});
            assert_eq!(parent_of(&w.actor.pose, &node).as_deref(), Some(hand), "{item} held");
            play(&mut w, release, |_, _, _| {});
            assert_eq!(parent_of(&w.actor.pose, &node).as_deref(), Some(init.as_str()), "{item} released");
        }
    });
}

/// A nonzero Sound gate fires at every visit (level triggered, no edge latch); a zero or NaN gate on the node or
/// any live ancestor ends the visit; all 18 targets resolve; placed items also pass their item element.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn walker_gates_own_ancestor_and_item_element() {
    with_world(|mut w| {
        let items = from_save(tables(), Progression::controlled(&[]).items());
        let unowned = from_save(tables(), Progression::controlled(&["conga"]).items());
        let graph = SoundGraph::new(tables(), &w.actor.pose);
        assert_eq!(graph.len(), 18);

        // At rest every target's own gate decides, except `otama`: `otamaInit` has HGM attribute 0, so the
        // unattached (placed) path is silent even though the Sound and Handling gates are open.
        assert_eq!(w.actor.pose.transforms().iter().find(|t| t.name() == "otamaInit").unwrap().render_gate(), 0.0);
        for &(name, cue) in tables().cue_nodes() {
            assert!(w.actor.pose.set_gate(name, 1.0), "{name} resolves");
            let want: Vec<&str> = if cue == "otama" { Vec::new() } else { vec![cue] };
            assert_eq!(cues(&graph, &w, &items, None), want, "{name} at rest");
            w.actor.pose.set_gate(name, 0.0);
        }
        assert!(cues(&graph, &w, &items, None).is_empty());

        // Level triggered; NaN and -0.0 follow the `fcomp` equality.
        w.actor.pose.set_gate("congaSound1", 1.0);
        assert_eq!(cues(&graph, &w, &items, None), ["conga1"]);
        assert_eq!(cues(&graph, &w, &items, None), ["conga1"]);
        w.actor.pose.set_gate("congaSound1", f32::NAN);
        assert!(cues(&graph, &w, &items, None).is_empty());
        w.actor.pose.set_gate("congaSound1", -0.0);
        assert!(cues(&graph, &w, &items, None).is_empty());
        w.actor.pose.set_gate("congaSound1", 0.5);
        assert_eq!(cues(&graph, &w, &items, None), ["conga1"]);

        // Hidden ancestor and unowned item element on the placed path; the actor gate is not on it.
        for ancestor in ["congaHandling", "congaInit", "congaRoot"] {
            w.actor.pose.set_gate(ancestor, 0.0);
            assert!(cues(&graph, &w, &items, None).is_empty(), "{ancestor} hidden");
            w.actor.pose.set_gate(ancestor, f32::NAN);
            assert!(cues(&graph, &w, &items, None).is_empty(), "{ancestor} NaN");
            w.actor.pose.set_gate(ancestor, 1.0);
            assert_eq!(cues(&graph, &w, &items, None), ["conga1"], "{ancestor} restored");
        }
        assert!(cues(&graph, &w, &unowned, None).is_empty(), "unowned conga element");
        assert_eq!(cues(&graph, &w, &items, Some(0.0)), ["conga1"], "a hidden actor does not gate a placed item");

        // Models are visited in the live `renderRootMain` child order (door, chair, tv, ..., lightSaber, ...,
        // teleporter, conga), not in model-load order.
        w.actor.pose.set_gate("congaSound1", 0.0);
        for sound in
            ["congaSound0", "tvBrokenSound", "chairSound0", "doorOutSound", "lightSaberSound", "teleporterSound0"]
        {
            w.actor.pose.set_gate(sound, 1.0);
        }
        assert_eq!(
            cues(&graph, &w, &items, None),
            ["doorOut", "chair0", "tvBroken", "lightSaber", "teleporterIn", "conga0"]
        );
    });
}

/// Held items walk the live path: their own hand, the arm/spine chain, `koshi`, `osakaRoot` and the actor instance
/// gate, never the other hand, never the item's `Init`/`Root`/element. Placed again after Release.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn held_items_are_gated_by_their_own_hand_chain_only() {
    with_world(|mut w| {
        let items = from_save(tables(), Progression::controlled(&[]).items());
        let unowned = from_save(tables(), Progression::controlled(&["otama", "lightSaber"]).items());
        let graph = SoundGraph::new(tables(), &w.actor.pose);
        for (item, handle, release, hand, other, sound, cue) in [
            ("otama", "otamaHandle00", "otamaRelease00", "osakaHandlingR", "osakaHandlingL", "otamaSound", "otama"),
            (
                "lightSaber",
                "lightSaberHandle00",
                "lightSaberRelease00",
                "osakaHandlingL",
                "osakaHandlingR",
                "lightSaberSound",
                "lightSaber",
            ),
        ] {
            w.actor.pose.set_gate(sound, 1.0);
            play(&mut w, handle, |_, _, _| {});
            assert_eq!(cues(&graph, &w, &items, None), [cue], "{item} held");
            assert_eq!(cues(&graph, &w, &unowned, None), [cue], "{item} held: the item element is off the path");
            // Everything on the live chain silences it (0 and NaN); the other hand and the item's own
            // Init/Root do not.
            let mut chain = Vec::new();
            let mut node = w.actor.pose.index_of(&format!("{item}Handling")).unwrap();
            while let Some(parent) = w.actor.pose.parent(node) {
                chain.push(w.actor.pose.transforms()[parent].name().to_owned());
                node = parent;
            }
            assert_eq!(chain.first().map(String::as_str), Some(hand));
            for expected in [hand, "koshi", "osakaRoot", "osaka2002"] {
                assert!(chain.iter().any(|name| name == expected), "{item} chain {chain:?} has {expected}");
            }
            assert!(!chain.iter().any(|name| name == other), "{item} chain excludes the other hand");
            for name in &chain {
                for closed in [0.0, f32::NAN] {
                    let was =
                        w.actor.pose.transforms().iter().find(|t| t.name() == name.as_str()).unwrap().render_gate();
                    w.actor.pose.set_gate(name, closed);
                    assert!(cues(&graph, &w, &items, None).is_empty(), "{item}: {name} = {closed}");
                    w.actor.pose.set_gate(name, was);
                }
            }
            for off_path in [other.to_string(), format!("{item}Init"), format!("{item}Root")] {
                let was = w.actor.pose.transforms().iter().find(|t| t.name() == off_path).unwrap().render_gate();
                w.actor.pose.set_gate(&off_path, 0.0);
                assert_eq!(cues(&graph, &w, &items, None), [cue], "{item}: {off_path} is off the held path");
                w.actor.pose.set_gate(&off_path, was);
            }
            assert!(cues(&graph, &w, &items, Some(0.0)).is_empty(), "{item} held: the hidden actor silences it");
            assert_eq!(cues(&graph, &w, &items, Some(1.0)), [cue]);
            play(&mut w, release, |_, _, _| {});
            if item == "otama" {
                assert!(cues(&graph, &w, &items, None).is_empty(), "released otama walks the closed otamaInit");
            } else {
                assert_eq!(cues(&graph, &w, &items, Some(0.0)), [cue], "released: the actor gate is off its path");
            }
            w.actor.pose.set_gate(sound, 0.0);
        }
    });
}

/// A re-parent appends to the new parent's child list, so the visit order of several open cues follows the live
/// list: `bodyBlade` then `otama` held in the same hand fire in that order, and picking `bodyBlade` up again moves it
/// behind `otama`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn reparent_appends_and_cue_order_follows_the_live_child_list() {
    with_world(|mut w| {
        let items = from_save(tables(), Progression::controlled(&[]).items());
        let graph = SoundGraph::new(tables(), &w.actor.pose);
        for sound in ["bodyBladeSound", "otamaSound", "congaSound0", "congaSound3"] {
            w.actor.pose.set_gate(sound, 1.0);
        }
        play(&mut w, "bodyBladeHandle01", |_, _, _| {});
        play(&mut w, "otamaHandle00", |_, _, _| {});
        let hand = w.actor.pose.index_of("osakaHandlingR").unwrap();
        let names = |pose: &ChainPose<'_>| {
            pose.children(hand).iter().map(|&i| pose.transforms()[i].name().to_owned()).collect::<Vec<_>>()
        };
        let order = names(&w.actor.pose);
        assert_eq!(&order[order.len() - 2..], ["bodyBladeHandling", "otamaHandling"]);
        let held = cues(&graph, &w, &items, None);
        let position = |key: &str| held.iter().position(|cue| *cue == key).unwrap();
        assert!(position("bodyBlade") < position("otama"));
        assert_eq!(held.iter().filter(|cue| cue.starts_with("conga")).count(), 2, "placed cues keep firing: {held:?}");
        play(&mut w, "bodyBladeRelease00", |_, _, _| {});
        play(&mut w, "bodyBladeHandle01", |_, _, _| {});
        let order = names(&w.actor.pose);
        assert_eq!(&order[order.len() - 2..], ["otamaHandling", "bodyBladeHandling"]);
        let held = cues(&graph, &w, &items, None);
        let position = |key: &str| held.iter().position(|cue| *cue == key).unwrap();
        assert!(position("otama") < position("bodyBlade"), "{held:?}");
    });
}

/// The hook zeroes the child's translation and rotation (components 0..5, `+4c+18*c`) at its own boundary: inside
/// `set` for argument 7 = 0, inside the retire hook otherwise, with the scale kept and the TRS marked written. The
/// controller's later clip query may write the node again (live `trs-seed68` words before/after the hook, receipt
/// `child_trs_zeroing`), so the boundary is driven directly: set, clip updates (which animate the node), retire.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn wrapper_hook_zeroes_child_trs_at_its_boundary() {
    let mut animated_before_hook = 0;
    with_scene(|hgm, props| {
        for binding in tables().wrappers() {
            let mut w = world(hgm, props);
            let (Some(parent), Some(child)) =
                (w.actor.pose.index_of(binding.parent), w.actor.pose.index_of(binding.child))
            else {
                continue;
            };
            let object = (0..tables().base_entries().len()).find(|&i| w.objects.name(i) == binding.action).unwrap();
            let scale = w.actor.pose.transforms()[child].scalars()[6..].to_vec();
            if w.actor.pose.parent(child) == Some(parent) {
                // A Release target is already the rest parent (AddChild is idempotent there): displace the node
                // first so that the hook's move is observable.
                let away = w.actor.pose.roots().0[0];
                w.actor.pose.attach(away, child).unwrap();
            }
            w.actor.pose.take_reparented();
            let parent_before = w.actor.pose.parent(child);
            assert_ne!(parent_before, Some(parent), "{} starts away from its target", binding.action);
            let state = |actor: &ActorState<'_>| {
                let transform = &actor.pose.transforms()[child];
                (
                    actor.pose.parent(child) == Some(parent),
                    transform.scalars()[..6].to_vec(),
                    actor.pose.written()[child],
                )
            };
            w.objects.get_mut(object).set(&Params::NONE, &mut w.actor).unwrap();
            let after_set = state(&w.actor);
            // The move the scene mirrors is published exactly when the node moves (flag0: setter, flag1: retire hook).
            let moved = vec![(binding.parent, binding.child)];
            assert_eq!(
                w.actor.pose.take_reparented(),
                if binding.at_set { moved.clone() } else { vec![] },
                "{} setter publication",
                binding.action
            );
            // Clip updates animate the node (and may move nothing else).
            for _ in 0..30 {
                w.objects.get_mut(object).prepare(false, &mut w.actor);
                w.objects.get_mut(object).update(INTERVAL_MS, false, 1.0, &mut w.actor).unwrap();
                w.objects.get_mut(object).finish(false, &mut w.actor);
            }
            let before_retire = state(&w.actor);
            w.objects.get_mut(object).retire(&mut w.actor).unwrap();
            let after_retire = state(&w.actor);
            assert_eq!(
                w.actor.pose.take_reparented(),
                if binding.at_set { vec![] } else { moved },
                "{} retire publication",
                binding.action
            );
            let hook = if binding.at_set { after_set.clone() } else { after_retire.clone() };
            assert!(hook.0, "{} moved at its hook", binding.action);
            assert_eq!(hook.1, [0.0; 6], "{} TRS zeroed at the hook", binding.action);
            assert!(hook.2, "{} TRS written", binding.action);
            assert_eq!(w.actor.pose.transforms()[child].scalars()[6..], scale[..], "{} scale kept", binding.action);
            if binding.at_set {
                assert_eq!(after_retire, before_retire, "{} retire is a no-op for argument 7 = 0", binding.action);
            } else {
                assert!(!after_set.0 && !before_retire.0, "{} does not move before its retire hook", binding.action);
                assert_eq!(w.actor.pose.parent(child), Some(parent), "{} moved by the retire hook", binding.action);
                animated_before_hook += usize::from(before_retire.1.iter().any(|&value| value != 0.0));
            }
        }
    });
    assert!(
        animated_before_hook > 0,
        "some retire-hook child is animated nonzero before the hook, so the reset is observable"
    );
}
