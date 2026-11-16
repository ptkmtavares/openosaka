use crate::common::{model, osaka, store};
use openosaka_sim::Rng;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::controller::Controller;
use openosaka_sim::simulation::{Brain, World};
use openosaka_sim::supplier::Needs;

/// Every key the suppliers (`0044e4b0`/`0044fd80`) and fallback (`0044b970`) can return expands to
/// a non-empty command list whose names are `blend` or registered objects; a key typo makes the
/// expansion silently empty (as `resleep10`/`wakeup50` once did).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_selectable_key_expands_to_registered_commands() {
    let built = openosaka_sim::registry::build(store(), osaka(), &[]).unwrap();
    let keys = [
        "resleep",
        "wakeup",
        "sleeping",
        "sleepingmove",
        "halfsleeping",
        "osageChiyo",
        "houchou",
        "sleep",
        "eat",
        "furo",
        "japanet",
        "japanet_ed",
        "kotatsu",
        "papaMakura",
        "punchingBag",
        "bodyBlade",
        "lightSaber",
        "segway",
        "domohornWinkle",
        "bodyVac",
        "bodyVibrator",
        "teleporter",
        "otama",
        "conga",
        "senpuki",
        "milk",
        "iceCream",
        "change",
        "stand",
        "dance",
        "wash",
        "box",
        "senti",
        "chair",
        "hechyo",
        "hiji",
        "roll",
    ];
    for key in keys {
        for (sleeping, byte_5d) in [(false, false), (true, true)] {
            let actor = openosaka_sim::action::Actor {
                sleeping,
                f50: 0.0,
                byte_5d,
                latest_history: None,
                kotatsu_active: true,
                action_origins: &built.origins,
            };
            let commands = openosaka_sim::action::expand_script(key, &actor, &mut openosaka_sim::Rng::new(7)).unwrap();
            assert!(!commands.is_empty(), "{key}");
            for command in &commands {
                assert!(command.name == "blend" || built.objects.contains(command.name), "{key}: {}", command.name);
            }
        }
    }
}

/// Actor groups also animate transforms of other scene models by name: `osakaConga00` drives the
/// CONGA model's `conga` transform (the drum Osaka holds). Without the prop model the channel is
/// unresolved and the drum never moves.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn actor_groups_drive_scene_prop_transforms() {
    let conga = model("CONGA");
    let clip = store().load_anim("osakaConga00").unwrap();
    let mut pose = openosaka_sim::actor::ChainPose::rest(osaka()).unwrap().with_props(&[&conga]);
    let rest = pose.props().find(|(prop, ..)| prop.name() == "conga").unwrap().0.scalars().map(f32::to_bits);
    pose.clear_written();
    let tracks = openosaka_sim::actor::GroupTracks::new(&clip, &pose).unwrap();
    pose.apply(&tracks, 30.0, false, 1.0);
    let (drum, written, _) = pose.props().find(|(prop, ..)| prop.name() == "conga").unwrap();
    assert!(written);
    assert_ne!(drum.scalars().map(f32::to_bits), rest);
}

/// Every accessory receiver's `+3c` node exists in the OSAKA HGM, so wearing gates a real node.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn accessory_nodes_exist_in_osaka() {
    let mut pose = openosaka_sim::actor::ChainPose::rest(osaka()).unwrap();
    for (key, node) in openosaka_sim::items::ACCESSORY_NODES {
        assert!(pose.set_gate(node, 0.0), "{key}: {node}");
    }
}

/// Live wake receipt: the
/// first supplier selects `wakeup` at 11:06 with F50 < 50 once the clock is before the saved supplier time
/// (`elapsed < 0`), and the selection callback `0044bf80` adds 5000 to `+60` (live 7940 → 12940), zeroes F50 and F58,
/// clears `+5c`, `+14c` and the history, and leaves F54 alone (`+14c` 1 → 0 live).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn wakeup_selection_matches_the_live_wake_receipt() {
    let built = openosaka_sim::registry::build(store(), osaka(), &[]).unwrap();
    let objects = built.objects;
    let mut controller = Controller::default();
    assert!(controller.push(&Command { name: "stand", params: Params::words(&["1t"]) }, &objects));
    let active = |_: &str| false;
    let world = |seconds: f32| World {
        seconds,
        context_flag: false,
        active: &active,
        candidate_registry: &[],
        chiyo_mimi: None,
        action_origins: &built.origins,
    };
    let mut rng = Rng::new(0x701b_f641); // first draw 32767: passes the one-queued-command supplier guard
    let mut brain = Brain::new();
    brain.actor_60 = 7940;
    brain.sleeping = true;
    brain.byte_14c = true;
    brain.needs = Needs { f50: 40.0, f54: 1.4, f58: 21.0 };
    brain.history.append("sleeping");
    // The first preparation only saves the supplier time (40000 s); the queued command suppresses the fallback.
    brain.prepare(&world(40_000.0), &mut controller, &objects, &mut rng).unwrap();
    assert_eq!((brain.actor_60, brain.sleeping, brain.byte_14c), (7940, true, true));
    // One second earlier: `elapsed < 0` runs the supplier (hour 11: `wakeup` is its only record).
    brain.prepare(&world(39_999.0), &mut controller, &objects, &mut rng).unwrap();
    assert_eq!(brain.actor_60, 12_940);
    assert!(!brain.sleeping && !brain.byte_14c);
    assert_eq!((brain.needs.f50, brain.needs.f58), (0.0, 0.0));
    assert_eq!(brain.needs.f54, 1.4f32 + 3.0, "F54 only takes the hourly advance");
    assert_eq!(brain.history.latest(), Some("wakeup"));
    assert_eq!(brain.history.repetition("sleeping"), 1.0, "the history was cleared before `wakeup` was appended");
    assert_eq!(brain.world_flag_write, Some(true));
}
