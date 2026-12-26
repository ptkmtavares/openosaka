//! What an action of a mod adds to its clip: the events of its frames and the way she faces as it starts.
use openosaka_content::mods::{ModRules, RuleFile};
use openosaka_rules::Ruleset;
use openosaka_sim::Tables;
use openosaka_sim::predicate::actor_position;
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::Simulation;
use std::f32::consts::{FRAC_PI_2, PI};

use crate::synthetic_world::World;

fn ruleset(source: &str) -> Ruleset {
    let file = RuleFile { name: "tako/actions.luau".to_owned(), source: source.to_owned() };
    let rules = ModRules { id: "tako".to_owned(), files: vec![file], ..ModRules::default() };
    Ruleset::with_mods(&[rules]).expect("the mod's rules load")
}

fn step(sim: &mut Simulation<'_>, updates: u32) {
    for _ in 0..updates {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
}

/// The events of an action happen on its frames, once in each repetition, and another action with the same clip has none.
#[test]
fn the_events_of_an_action_follow_the_action_and_not_its_clip() {
    let ruleset = ruleset(
        r#"data:extend {
        { type = "counter", name = "tako:beats", max = 99 },
        { type = "counter", name = "tako:way", max = 2 },
        { type = "action", name = "tako:beat", kind = "clip", group = "osakaStand01", zero_root = false,
          events = { { frame = 2, run = function(a) a.count("tako:beats", 1) end },
                     { frame = 1, run = function(a) a.count("tako:beats", 10) a.another("tako:way", 2) end },
                     -- What an event of the same frame counted is there to read.
                     { frame = 1, run = function(a)
                       local last = a.count("tako:way")
                       assert(last ~= 0 and a.another("tako:way", 2) ~= last)
                     end } } },
        { type = "action", name = "tako:plain", kind = "clip", group = "osakaStand01", zero_root = false },
        { type = "script", name = "tako:three", run = function(a) a.emit("tako:beat", 3) a.emit("tako:plain", 99) end },
        { type = "script", name = "tako:none", run = function(a) a.emit("tako:plain", 99) end },
    }"#,
    );
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    for (script, expected) in [("tako:three", 33), ("tako:none", 0)] {
        let mut sim = world.simulation(3);
        assert!(sim.run_script(script, true).unwrap());
        step(&mut sim, 240);
        let beats = sim.counters().value("tako:beats", openosaka_sim::Date::FIXED);
        assert_eq!(beats, Some(expected), "{script}");
    }
}

/// `heading` and `toward` turn her on her spot as a clip starts; without them she keeps the way she faces.
#[test]
fn a_clip_can_say_which_way_she_faces() {
    let ruleset = ruleset(
        r#"data:extend {
        { type = "action", name = "tako:pose", kind = "clip", group = "osakaStand01", zero_root = false },
        { type = "script", name = "tako:side", run = function(a) a.emit("tako:pose", 99, "heading", 90) end },
        { type = "script", name = "tako:back", run = function(a) a.emit("tako:pose", 99, "heading", -180) end },
        { type = "script", name = "tako:point", run = function(a) a.emit("tako:pose", 99, "toward", 5000, 200) end },
    }"#,
    );
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    for (script, yaw) in [("tako:side", FRAC_PI_2), ("tako:back", PI), ("tako:point", FRAC_PI_2)] {
        let mut sim = world.simulation(3);
        step(&mut sim, 1);
        let before = actor_position(sim.actor());
        assert!(sim.run_script(script, true).unwrap());
        step(&mut sim, 4);
        let (after, heading) = (actor_position(sim.actor()), sim.actor().instance[4]);
        assert!((heading.abs() - yaw).abs() < 0.01, "{script}: {heading}");
        assert!(before.iter().zip(after).all(|(a, b)| (a - b).abs() < 0.01), "{script}: {before:?} -> {after:?}");
    }
}
