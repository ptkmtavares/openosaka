//! The reactions of mods: those that wait for her to be free, and those that run at once.
use openosaka_content::mods::{ModRules, RuleFile};
use openosaka_rules::Ruleset;
use openosaka_sim::Tables;
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::{Poked, Simulation};

use crate::synthetic_world::World;

/// A reaction waits for the queue to drain, runs once for an event, drops when its `when` is false, and stays in the
/// routine image while it waits.
#[test]
fn a_reaction_is_queued_when_the_queue_drains_and_survives_a_routine_image() {
    let source = r#"data:extend {
        { type = "script", name = "hats:proud", run = function(a) a.emit("face", 0, 4, 500); a.emit("stand", "30t") end },
        { type = "script", name = "hats:never", run = function(a) a.emit("stand", "30t") end },
        { type = "reaction", name = "hats:refused", trigger = "item-worn", item = "greenCap", script = "hats:never",
          when = function(f) return f.money == 0 end },
        { type = "reaction", name = "hats:worn", trigger = "item-worn", item = "greenCap", script = "hats:proud" },
    }"#;
    let mods = [ModRules {
        id: "hats".to_owned(),
        files: vec![RuleFile { name: "hats/react.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let step = |sim: &mut Simulation<'_>| sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    let state = |sim: &Simulation<'_>| {
        let (running, waiting) = sim.reaction_state();
        (running.map(str::to_owned), waiting.map(str::to_owned).collect::<Vec<_>>())
    };

    let mut sim = world.simulation(3);
    step(&mut sim);
    sim.wear_accessory("greenCap");
    step(&mut sim);
    assert_eq!(
        state(&sim),
        (None, vec!["hats:refused".to_owned(), "hats:worn".to_owned()]),
        "both wait until the next update"
    );
    let image = sim.routine_image().unwrap();
    let mut restored = world.simulation(3);
    restored.wear_accessory("greenCap");
    restored.restore_routine(&image).unwrap();
    assert_eq!(state(&restored), state(&sim));

    for sim in [&mut sim, &mut restored] {
        let ran = (0..2000).any(|_| {
            step(sim);
            state(sim).0.is_some()
        });
        assert!(ran, "the queue drains");
        assert_eq!(state(sim), (Some("hats:worn".to_owned()), Vec::new()), "the refused one is dropped");
        assert_eq!(sim.latest_script(), Some("hats:proud"));
    }
    assert_eq!((sim.rng_state(), sim.updates()), (restored.rng_state(), restored.updates()));
}

/// A reaction declared `at_once` runs in the update after its event, while a script of many actions is still queued: the
/// counter changes then, the action it asks for waits, and its `when` can refuse it.
#[test]
fn a_reaction_at_once_does_not_wait_for_the_queue() {
    let source = r#"data:extend {
        { type = "counter", name = "book:seen", max = 9 },
        { type = "script", name = "book:busy", run = function(a) for _ = 1, 9 do a.emit("stand", "300t") end end },
        { type = "script", name = "book:look", run = function(a) a.count("book:seen", 1); a.emit("stand", "31t") end },
        { type = "reaction", name = "book:busy", trigger = "poke", node = "bed", script = "book:busy" },
        { type = "reaction", name = "book:look", trigger = "poke", node = "book", script = "book:look",
          at_once = true, when = function(f) return f.count("book:seen") == 0 end },
    }"#;
    let mods = [ModRules {
        id: "book".to_owned(),
        files: vec![RuleFile { name: "book/react.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let mut sim = world.simulation(3);
    let click = |sim: &mut Simulation<'_>, node: &str| {
        sim.poke(Poked::Node(node.to_owned()));
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    };
    let step = |sim: &mut Simulation<'_>| {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    };
    let seen = |sim: &Simulation<'_>| sim.counters().value("book:seen", sim.date());

    click(&mut sim, "bed");
    let started = (0..2000).any(|_| {
        step(&mut sim);
        sim.latest_script() == Some("book:busy")
    });
    assert!(started);
    let queued = sim.controller().queue_len();
    assert!(queued > 5, "she is busy: {queued}");
    click(&mut sim, "book");
    assert_eq!((seen(&sim), sim.reaction_state().1.count()), (Some(0), 1), "it happens at the end of the update");
    step(&mut sim);
    assert_eq!((seen(&sim), sim.reaction_state().1.count()), (Some(1), 0));
    assert_eq!(sim.controller().queue_len(), queued + 1, "its action waits behind the others");
    assert_eq!(sim.latest_script(), Some("book:busy"), "she did not pick it");
    click(&mut sim, "book");
    step(&mut sim);
    assert_eq!((seen(&sim), sim.reaction_state().1.count()), (Some(1), 0), "a false `when` drops it");
}
