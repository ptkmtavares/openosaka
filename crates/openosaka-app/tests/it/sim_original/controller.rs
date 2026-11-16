use openosaka_content::save::ItemKey;
use openosaka_import::original::save::parse_save;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::actor::ActorState;
use openosaka_sim::controller::Controller;
use openosaka_sim::registry;
use openosaka_sim::simulation::{Brain, World};
use openosaka_sim::supplier::hour_of_day;
use openosaka_sim::{Rng, StartupTiming, advance_day_seconds_pc24};

use super::common::{legacy_save, osaka, store};

/// Commands inserted by the original's root preparation (update, name, tokens).
const INSERTED: [(usize, &str, &[&str]); 15] = [
    (0, "stand", &["1t"]),
    (1, "blend", &["0.000000", "30.000000"]),
    (1, "walk", &["171.614731", "197.511215"]),
    (1, "blend", &["0.000000", "15.000000"]),
    (1, "teijin00", &["0.000000"]),
    (1, "stand", &["5000t"]),
    (300, "blend", &["0.000000", "30.000000"]),
    (300, "walk", &["287.253021", "-155.566132"]),
    (300, "blend", &["0.000000", "15.000000"]),
    (300, "congaOn00", &[]),
    (300, "conga00", &[]),
    (300, "conga05", &["10.000000"]),
    (300, "conga06", &[]),
    (300, "conga03", &[]),
    (300, "congaOff00", &[]),
];

/// Updates of the cold-start run.
const UPDATES: usize = 600;

/// End-to-end native run from a cold start over the original's first 600 actor updates: construction state, cold-start
/// pose, raw-save item activation, native world clock, root preparation (fallback script at update 1, supplier `conga`
/// at update 300 after 600 world seconds), command predicate, clip/walk/conga objects, chain-pose blends and root
/// motion. No captured state after construction is supplied.
///
/// The brain queues what the original's root preparation queued, at the same updates, and the controller performs it:
/// the actions it makes current follow the queue order, and a running action never has more progress than its bound.
/// (The per-update bits of the walk, the root and the blends are the subject of `openosaka-sim`'s `walk_arrival`,
/// `root`, `predicate` and `timing` tests, which compare them with captures of the original.)
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn the_cold_start_performs_what_the_original_root_preparation_queues_in_order() {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let active = |key: &str| {
        save.items
            .iter()
            .rev()
            .find(|item| matches!(item.key, ItemKey::Ansi(name) if name == key.as_bytes()))
            .is_some_and(|item| item.status == 1)
    };
    // All 177 registry objects in construction order on one running pose; the final pose is the
    // cold-start pose and each object's stored `+18` origin feeds `0044c840`.
    let built = registry::build(store(), osaka(), &[]).unwrap();
    let mut objects = built.objects;
    let origins = built.origins;
    let mut actor = ActorState::cold_start(built.construction_pose);
    let mut controller = Controller::default();
    assert!(controller.push(&Command { name: "stand", params: Params::words(&["1t"]) }, &objects));
    let mut rng = Rng::new(1_791_478_514);
    rng.next_u15(); // startup clothing draw (crates/openosaka-sim/tests/clothing.rs)
    let mut brain = Brain::new();
    let mut timing = StartupTiming::new();
    let mut seconds = f32::from_bits(0x477d_2000);
    let mut inserted = Vec::new();
    let mut performed: Vec<String> = Vec::new();
    let mut predicate = |state: &ActorState<'_>, context: &str, command: &Command| {
        openosaka_sim::predicate::command_predicate(state, context, command, active("kotatsu"))
    };
    for update in 0..UPDATES {
        let dt = timing.effective_dt_ms(f32::from_bits(0x4185_5555));
        seconds = advance_day_seconds_pc24(seconds, f32::from_bits(0x42f0_0000), dt);
        // The registry picker (H >= 21) and sleeping ledger are not reachable in this window.
        assert!(hour_of_day(seconds) < 21 && !brain.sleeping);
        let world = World {
            seconds,
            context_flag: false,
            active: &active,
            candidate_registry: &[],
            chiyo_mimi: None,
            action_origins: &origins,
        };
        let before = controller.queue_names().len();
        brain.prepare(&world, &mut controller, &objects, &mut rng).unwrap();
        let queued = controller.queue_names();
        inserted.extend(queued[before..].iter().map(|name| (update, name.to_string())));
        controller.update(dt, &mut objects, &mut actor, &mut predicate).unwrap();
        let Some(index) = controller.current() else { continue };
        assert!(
            controller.progress() <= controller.bound(),
            "update {update}: {} is {} into a bound of {}",
            objects.name(index),
            controller.progress(),
            controller.bound()
        );
        if performed.last().map(String::as_str) != Some(objects.name(index)) {
            performed.push(objects.name(index).to_owned());
        }
    }
    let expected: Vec<(usize, String)> = INSERTED.iter().skip(1).map(|(u, n, _)| (*u, n.to_string())).collect();
    assert_eq!(inserted, expected);
    // What ran ran in the order it was queued: `performed` is a subsequence of the inserted names.
    let queued: Vec<&str> = INSERTED.iter().map(|(_, name, _)| *name).collect();
    let mut remaining = queued.iter();
    for name in &performed {
        assert!(
            remaining.any(|queued| queued == name),
            "{name} ran out of order: performed {performed:?}, queued {queued:?}"
        );
    }
    assert!(performed.len() > 1, "the actor did more than one thing in {UPDATES} updates: {performed:?}");
}
