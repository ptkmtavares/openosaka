//! `game.hidden_content` through the production simulation on the imported content.

use crate::support::sim::{Progression, osaka, store};
use openosaka_sim::AudioEvent;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

/// Updates that cover `senpukiOn00` (1200), `senpuki00` and `senpuki01` (900 each).
const FAN_UPDATES: usize = 3000;

fn simulation(hidden_content: bool, progression: &Progression) -> Simulation<'static> {
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: true, context_flag: false, hidden_content };
    let mut sim = Simulation::new(store(), osaka(), &[], &progression.view(), start).unwrap();
    sim.set_scripted_only(true);
    sim
}

/// How many times the wind chime rang while the fan script ran.
fn rings(hidden_content: bool, furin: bool) -> usize {
    let progression = Progression::controlled(&[]).with_status("furin", u32::from(furin));
    let mut sim = simulation(hidden_content, &progression);
    for name in ["senpukiOn00", "senpuki00", "senpuki01"] {
        assert!(sim.push_command(&Command { name, params: Params::NONE }), "{name} is rejected");
    }
    let mut rings = 0;
    for _ in 0..FAN_UPDATES {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        rings += sim.audio_events().iter().filter(|event| **event == AudioEvent::Cue("chime")).count();
        sim.clear_audio_events();
    }
    rings
}

/// The wind chime needs the setting, `furin` and the fan; the original never fires it.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_wind_chime_rings_while_the_fan_runs() {
    for (hidden_content, furin, rings_expected) in
        [(true, true, true), (true, false, false), (false, true, false), (false, false, false)]
    {
        let rings = rings(hidden_content, furin);
        assert_eq!(rings > 0, rings_expected, "hidden_content {hidden_content}, furin {furin}: {rings} rings");
    }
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
