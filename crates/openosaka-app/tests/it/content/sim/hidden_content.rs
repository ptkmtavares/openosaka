//! `game.hidden_content` through the production simulation on the imported content.

use crate::support::sim::{Progression, osaka, store};
use openosaka_sim::action::{Command, Params};
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

fn simulation(hidden_content: bool, progression: &Progression) -> Simulation<'static> {
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: true, context_flag: false, hidden_content };
    let mut sim = Simulation::new(store(), osaka(), &[], &progression.view(), start).unwrap();
    sim.set_scripted_only(true);
    sim
}

/// The pack's sit-down and sit are registered only with the setting, so the original's registry is untouched.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_desk_sit_clips_exist_only_with_hidden_content() {
    for hidden_content in [false, true] {
        let mut sim = simulation(hidden_content, &Progression::controlled(&[]));
        for name in ["sitDown00", "sit00"] {
            let accepted = sim.push_command(&Command { name, params: Params::NONE });
            assert_eq!(accepted, hidden_content, "{name} with hidden_content {hidden_content}");
        }
    }
}
