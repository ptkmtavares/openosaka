//! `game.hidden_content` through the production simulation on the imported content.

use crate::support::sim::{Progression, osaka, store, tables};
use openosaka_sim::action::{Command, Params};
use openosaka_sim::layer::Layers;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

fn simulation(hidden_content: bool, progression: &Progression) -> Simulation<'static> {
    let layers = Layers::with_openosaka(hidden_content);
    let start = Start {
        seed: 1,
        clock: WorldClock::of(tables()),
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers,
    };
    let mut sim = Simulation::new(tables(), store(), osaka(), &[], &progression.view(), start).unwrap();
    sim.set_scripted_only(true);
    sim
}

/// The pack's kotatsu crawl is registered only with the setting, so the original's registry is untouched.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_hidden_clip_exists_only_with_hidden_content() {
    for hidden_content in [false, true] {
        let mut sim = simulation(hidden_content, &Progression::controlled(&[]));
        let accepted = sim.push_command(&Command { name: "kotatsu10".into(), params: Params::NONE });
        assert_eq!(accepted, hidden_content, "kotatsu10 with hidden_content {hidden_content}");
    }
}
