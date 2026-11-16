//! HGA `Sound` property cues through the production `Simulation`.
//! Expected values are NOT produced by this crate: they are cue-handle Fire calls (`458290`)
//! counted per update callback in the copied original under WineDbg (seed/clock/click controlled,
//! everything else natural game code).

use super::common::{legacy_save, model, osaka, reverse_json, store};
use openosaka_content::ModelAsset;
use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_import::original::save::{SaveFile, parse_save};
use openosaka_scene::scene::{AUTONOMOUS_GARMENT_MODELS, AUTONOMOUS_MODELS};
use openosaka_sim::{
    AudioEvent,
    action::{Command, Params},
    actor::{ActorState, ChainPose},
    controller::{Controller, Objects, Predicate},
    items::from_save,
    registry,
    scheduler::INTERVAL_MS,
    shop::ShopInput,
    simulation::{Simulation, Start},
    sound::{SOUND_CUES, SoundGraph},
    world::WorldClock,
};
use std::sync::LazyLock;

const HIT: ShopInput = ShopInput { click: Some((68, 172)), viewport: (640, 480) };

fn receipt() -> serde_json::Value {
    reverse_json("audio-gaps")
}

struct Fixture {
    save: Vec<u8>,
}

fn load() -> Fixture {
    Fixture { save: legacy_save() }
}

/// The distributed save with all 84 normal receivers owned and `ending` unowned (the original runs' save).
fn controlled_save<'a>(save: &SaveFile<'a>, unowned: &[&str]) -> SaveFile<'a> {
    let items = save
        .items
        .iter()
        .map(|item| SavedItem {
            key: item.key,
            status: u32::from(!matches!(item.key, ItemKey::Ansi(name) if name == "ending".as_bytes()
            || unowned.iter().any(|key| key.as_bytes() == name))),
        })
        .collect();
    SaveFile {
        preamble: save.preamble,
        outer_state_words: save.outer_state_words,
        actor_scalar_word: save.actor_scalar_word,
        items,
    }
}

/// The scene models whose transforms actor groups animate: the app's `props` selection.
fn props() -> Vec<&'static ModelAsset> {
    static PROPS: LazyLock<Vec<ModelAsset>> = LazyLock::new(|| {
        AUTONOMOUS_MODELS
            .iter()
            .filter(|name| **name != "OSAKA" && !AUTONOMOUS_GARMENT_MODELS.contains(name))
            .map(|name| model(name))
            .collect()
    });
    PROPS.iter().collect()
}

fn fingerprint(sim: &Simulation<'_>) -> String {
    format!(
        "{} {:08x} {:08x} {} {:?}",
        sim.updates(),
        sim.rng_state(),
        sim.world_seconds().to_bits(),
        sim.brain().actor_60,
        sim.shop()
    )
}

/// Runs `updates` callbacks. `drain_every` = 0 drains once at the end. Returns `(update, cue)` for the HGA Sound
/// cues only (`tvJingle`/`tvRegi` are direct calls) and the per-update fingerprints.
fn run(
    fixture: &Fixture,
    seed: u32,
    clock: Option<f32>,
    click_ending: bool,
    updates: usize,
    drain_every: usize,
) -> (Vec<(usize, String)>, Vec<String>) {
    let prop_refs = props();
    let base = parse_save(&fixture.save).unwrap();
    let save = controlled_save(&base, &[]);
    let start = Start {
        seed,
        clock: WorldClock { seconds: clock.unwrap_or(WorldClock::default().seconds), ..WorldClock::default() },
        hirahira: true,
        context_flag: false,
    };
    let mut sim = Simulation::new(store(), osaka(), &prop_refs, &save.progress(), start).unwrap();
    let mut cues = Vec::new();
    let mut prints = Vec::new();
    let collect = |sim: &mut Simulation<'_>, update: usize, cues: &mut Vec<(usize, String)>| {
        for &event in sim.audio_events() {
            if let AudioEvent::Cue(key) = event
                && key != "tvJingle"
                && key != "tvRegi"
            {
                cues.push((update, key.to_owned()));
            }
        }
        sim.clear_audio_events();
    };
    for update in 0..updates {
        let offer = click_ending && {
            let shop = sim.shop();
            shop.open && shop.state == 0 && shop.candidate.as_ref().is_some_and(|c| c.key == "ending")
        };
        sim.step(INTERVAL_MS, if offer { HIT } else { ShopInput::default() }).unwrap();
        prints.push(fingerprint(&sim));
        if drain_every != 0 && (update + 1) % drain_every == 0 {
            // Cues are stamped with the callback that produced them only when drained every callback.
            collect(&mut sim, update, &mut cues);
        }
    }
    collect(&mut sim, updates - 1, &mut cues);
    (cues, prints)
}

fn expected(receipt: &serde_json::Value, name: &str) -> (u32, Option<f32>, bool, usize, Vec<(usize, String)>) {
    let trace = &receipt["original_traces"][name];
    let events = trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row[0].as_u64().unwrap() as usize, row[1].as_str().unwrap().to_owned()))
        .collect();
    (
        trace["seed"].as_u64().unwrap() as u32,
        trace["clock"].as_f64().map(|c| c as f32),
        trace["click_ending"].as_bool().unwrap(),
        trace["compared_updates"].as_u64().unwrap() as usize,
        events,
    )
}

/// Every original trace: same ordered (update, cue) list, e.g. conga0 on two consecutive callbacks for the
/// three-unit first pulse, tvBroken once per pulse, conga/chair/door/furo/teleporter/lightSaber/bodyBlade.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT), the original game (OPENOSAKA_ORIGINAL) and local fixtures (OPENOSAKA_REVERSE)"]
fn every_original_cue_trace_is_reproduced_exactly() {
    let receipt = receipt();
    let fixture = load();
    let names: Vec<_> = receipt["original_traces"].as_object().unwrap().keys().cloned().collect();
    assert!(names.len() >= 8, "receipt carries the controlled original traces");
    for name in names {
        let (seed, clock, click, updates, want) = expected(&receipt, &name);
        let (got, _) = run(&fixture, seed, clock, click, updates, 1);
        assert_eq!(got, want, "{name}");
    }
}

/// Presentation cadence never changes events or state: draining every callback, every 7 or once yields the same
/// cue order and the same per-update simulation fingerprints.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn cues_and_state_are_independent_of_drain_frequency() {
    let fixture = load();
    let (every, a) = run(&fixture, 9, None, false, 3000, 1);
    let (seven, b) = run(&fixture, 9, None, false, 3000, 7);
    let (once, c) = run(&fixture, 9, None, false, 3000, 0);
    assert_eq!(every.len(), 96);
    let keys = |cues: &[(usize, String)]| cues.iter().map(|(_, key)| key.clone()).collect::<Vec<_>>();
    assert_eq!(keys(&every), keys(&seven));
    assert_eq!(keys(&every), keys(&once));
    assert_eq!(a, b);
    assert_eq!(a, c);
}

/// Production consumer: the registry's objects driven by the real controller (`Controller::update`) on one pose.
struct World<'a> {
    objects: Objects<'a>,
    actor: ActorState<'a>,
    controller: Controller,
}

fn world<'a>(hgm: &'a ModelAsset, props: &[&'a ModelAsset]) -> World<'a> {
    let built = registry::build(store(), hgm, props).unwrap();
    World {
        objects: built.objects,
        actor: ActorState::cold_start(built.construction_pose),
        controller: Controller::default(),
    }
}

/// Queues `name` then two successor `stand`s (the retire hook runs when a successor is selected, `00402403`) and
/// updates until the queue is drained and the controller is idle, calling `watch` after every update.
fn play(w: &mut World<'_>, name: &'static str, mut watch: impl FnMut(&Objects<'_>, &ActorState<'_>, &Controller)) {
    let mut predicate = |_: &ActorState<'_>, _: &str, _: &Command| Predicate::Dispatch;
    for action in [name, "stand", "stand"] {
        let params = if action == "stand" { Params::words(&["1t"]) } else { Params::NONE };
        assert!(w.controller.push(&Command { name: action, params }, &w.objects), "{action}");
    }
    for _ in 0..20_000 {
        w.controller.update(16.66, &mut w.objects, &mut w.actor, &mut predicate).unwrap();
        watch(&w.objects, &w.actor, &w.controller);
        if w.controller.queue_is_empty() && w.controller.state() == 0 {
            return;
        }
    }
    panic!("{name} never finished");
}

fn parent_of(pose: &ChainPose<'_>, node: &str) -> Option<String> {
    let parent = pose.parent(pose.index_of(node)?)?;
    Some(pose.transforms()[parent].name().to_owned())
}

fn with_scene<R>(body: impl for<'a> FnOnce(&'a Fixture, &'a ModelAsset, &[&'a ModelAsset]) -> R) -> R {
    let fixture = load();
    body(&fixture, osaka(), &props())
}

fn with_world<R>(body: impl for<'a> FnOnce(&'a Fixture, World<'a>) -> R) -> R {
    with_scene(|fixture, hgm, props| body(fixture, world(hgm, props)))
}

fn cues(
    graph: &SoundGraph,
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn every_wrapper_binding_moves_its_child_at_the_recorded_moment() {
    let mut resolved = 0;
    with_scene(|_, hgm, props| {
        for binding in registry::WRAPPERS {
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
                    w.actor.pose.attach(away, child);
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn carried_items_pick_up_to_their_own_hand_and_release_back() {
    with_world(|_, mut w| {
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn walker_gates_own_ancestor_and_item_element() {
    with_world(|fixture, mut w| {
        let base = parse_save(&fixture.save).unwrap();
        let items = from_save(&controlled_save(&base, &[]).items);
        let unowned = from_save(&controlled_save(&base, &["conga"]).items);
        let graph = SoundGraph::new(&w.actor.pose);
        assert_eq!(graph.len(), 18);

        // At rest every target's own gate decides, except `otama`: `otamaInit` has HGM attribute 0, so the
        // unattached (placed) path is silent even though the Sound and Handling gates are open.
        assert_eq!(w.actor.pose.transforms().iter().find(|t| t.name() == "otamaInit").unwrap().render_gate(), 0.0);
        for (name, cue) in SOUND_CUES {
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn held_items_are_gated_by_their_own_hand_chain_only() {
    with_world(|fixture, mut w| {
        let base = parse_save(&fixture.save).unwrap();
        let items = from_save(&controlled_save(&base, &[]).items);
        let unowned = from_save(&controlled_save(&base, &["otama", "lightSaber"]).items);
        let graph = SoundGraph::new(&w.actor.pose);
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn reparent_appends_and_cue_order_follows_the_live_child_list() {
    with_world(|fixture, mut w| {
        let base = parse_save(&fixture.save).unwrap();
        let items = from_save(&controlled_save(&base, &[]).items);
        let graph = SoundGraph::new(&w.actor.pose);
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

/// The binding table and the constructed pose are the live original's startup records (`wrapper_lifecycle` in the
/// receipt): every `00403e90` call's action, parent/child nodes and argument 7, and the rest-state ancestor chain
/// (names and gate floats) of each child that exists in the loaded scene.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT), the original game (OPENOSAKA_ORIGINAL) and local fixtures (OPENOSAKA_REVERSE)"]
fn bindings_and_rest_tree_match_the_live_startup_records() {
    let receipt = receipt();
    let records = receipt["wrapper_lifecycle"]["ctor_records"].as_array().unwrap();
    assert_eq!(records.len(), registry::WRAPPERS.len());
    with_world(|_, w| {
        for record in records {
            let action = record["action"].as_str().unwrap();
            let binding = registry::WRAPPERS.iter().find(|binding| binding.action == action).unwrap();
            assert_eq!(binding.parent, record["parent_node"].as_str().unwrap(), "{action} parent");
            assert_eq!(binding.child, record["child_node"].as_str().unwrap(), "{action} child");
            assert_eq!(binding.at_set, record["arg7_flag"].as_u64().unwrap() == 0, "{action} arg7");
            let Some(mut node) = w.actor.pose.index_of(binding.child) else { continue };
            // Native ancestors (models only; the instance elements and render roots are not transforms) must be
            // the leading part of the live chain, with equal gate floats.
            let live = record["child_rest_chain"].as_array().unwrap();
            let mut native = vec![node];
            while let Some(parent) = w.actor.pose.parent(node) {
                native.push(parent);
                node = parent;
            }
            assert!(native.len() <= live.len(), "{action}");
            for (index, &pose_index) in native.iter().enumerate() {
                let transform = &w.actor.pose.transforms()[pose_index];
                assert_eq!(transform.name(), live[index][0].as_str().unwrap(), "{action} ancestor {index}");
                let gate = u32::from_str_radix(live[index][1].as_str().unwrap(), 16).unwrap();
                assert_eq!(transform.render_gate().to_bits(), gate, "{action} {} gate", transform.name());
            }
        }
    });
}

/// The hook zeroes the child's translation and rotation (components 0..5, `+4c+18*c`) at its own boundary: inside
/// `set` for argument 7 = 0, inside the retire hook otherwise, with the scale kept and the TRS marked written. The
/// controller's later clip query may write the node again (live `trs-seed68` words before/after the hook, receipt
/// `child_trs_zeroing`), so the boundary is driven directly: set, clip updates (which animate the node), retire.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn wrapper_hook_zeroes_child_trs_at_its_boundary() {
    let mut animated_before_hook = 0;
    with_scene(|_, hgm, props| {
        for binding in registry::WRAPPERS {
            let mut w = world(hgm, props);
            let (Some(parent), Some(child)) =
                (w.actor.pose.index_of(binding.parent), w.actor.pose.index_of(binding.child))
            else {
                continue;
            };
            let object = (0..registry::ENTRIES.len()).find(|&i| w.objects.name(i) == binding.action).unwrap();
            let scale = w.actor.pose.transforms()[child].scalars()[6..].to_vec();
            if w.actor.pose.parent(child) == Some(parent) {
                // A Release target is already the rest parent (AddChild is idempotent there): displace the node
                // first so that the hook's move is observable.
                let away = w.actor.pose.roots().0[0];
                w.actor.pose.attach(away, child);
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
                w.objects.get_mut(object).update(16.66, false, 1.0, &mut w.actor);
                w.objects.get_mut(object).finish(false, &mut w.actor);
            }
            let before_retire = state(&w.actor);
            w.objects.get_mut(object).retire(&mut w.actor);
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
