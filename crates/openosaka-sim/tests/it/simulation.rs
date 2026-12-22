//! The simulation's selections on a synthetic store: the keys the suppliers can return and the wake-up callback.
use openosaka_sim::Rng;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::controller::Controller;
use openosaka_sim::layer::Layers;
use openosaka_sim::simulation::{Brain, World};
use openosaka_sim::supplier::{History, Needs};

use crate::support::synthetic;

/// Every key the suppliers and fallback can return expands to registered commands.
#[test]
fn every_selectable_key_expands_to_registered_commands() {
    let (store, model) = (synthetic::world_store(), synthetic::osaka_model());
    let built =
        openosaka_sim::registry::build(&crate::support::tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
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
        for (sleeping, in_nightwear) in [(false, false), (true, true)] {
            let history = History::default();
            let mut facts = openosaka_sim::choice::Facts::at_rest(&history);
            facts.sleeping = sleeping;
            facts.in_nightwear = in_nightwear;
            facts.active = &|key| key == "kotatsu";
            let actor =
                openosaka_sim::action::Actor { facts, rules: crate::support::rules(), action_origins: &built.origins };
            let commands = openosaka_sim::action::expand_script(key, &actor, &mut openosaka_sim::Rng::new(7)).unwrap();
            assert!(!commands.is_empty(), "{key}");
            for command in &commands {
                assert!(command.name == "blend" || built.objects.contains(&command.name), "{key}: {}", command.name);
            }
        }
    }
}

/// Live wake receipt: the first supplier selects `wakeup` at 11:06 with F50 < 50 once the clock is before the saved supplier time
/// (`elapsed < 0`), and the selection callback `0044bf80` adds 5000 to `+60` (live 7940 → 12940), zeroes F50 and F58,
/// clears `+5c`, `+14c` and the history, and leaves F54 alone (`+14c` 1 → 0 live).
#[test]
fn wakeup_selection_matches_the_live_wake_receipt() {
    let (store, model) = (synthetic::world_store(), synthetic::osaka_model());
    let built =
        openosaka_sim::registry::build(&crate::support::tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let objects = built.objects;
    let mut controller = Controller::default();
    assert!(controller.push(&Command { name: "stand".into(), params: Params::words(&["1t"]) }, &objects));
    let active = |_: &str| false;
    let world = |seconds: f32| World {
        seconds,
        date: openosaka_sim::Date::FIXED,
        context_flag: false,
        layers: Layers::ORIGINAL,
        rules: crate::support::rules(),
        active: &active,
        candidate_registry: &[],
        chiyo_mimi: None,
        action_origins: &built.origins,
        worn: &active,
        clothing: "clothDefault",
    };
    let mut rng = Rng::new(0x701b_f641); // first draw 32767: passes the one-queued-command supplier guard
    let mut brain = Brain::new();
    brain.balance = openosaka_sim::Money::new(7940);
    brain.sleeping = true;
    brain.offers_suppressed = true;
    brain.needs = Needs { sleepiness: 40.0, hunger: 1.4, restlessness: 21.0 };
    brain.history.append("sleeping");
    // The first preparation only saves the supplier time (40000 s); the queued command suppresses the fallback.
    brain.prepare(&world(40_000.0), &mut controller, &objects, &mut rng).unwrap();
    assert_eq!((brain.balance.get(), brain.sleeping, brain.offers_suppressed), (7940, true, true));
    // One second earlier: `elapsed < 0` runs the supplier (hour 11: `wakeup` is its only record).
    brain.prepare(&world(39_999.0), &mut controller, &objects, &mut rng).unwrap();
    assert_eq!(brain.balance.get(), 12_940);
    assert!(!brain.sleeping && !brain.offers_suppressed);
    assert_eq!((brain.needs.sleepiness, brain.needs.restlessness), (0.0, 0.0));
    assert_eq!(brain.needs.hunger, 1.4f32 + 3.0, "F54 only takes the hourly advance");
    assert_eq!(brain.history.latest(), Some("wakeup"));
    assert_eq!(brain.history.repetition("sleeping"), 1.0, "the history was cleared before `wakeup` was appended");
    assert_eq!(brain.world_flag_write, Some(true));
}
