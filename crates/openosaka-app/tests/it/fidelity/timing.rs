//! The supplier's initial timing compared with the original's dense callback trace.
use crate::support::sim::{Progression, osaka, store, tables};
use openosaka_sim::layer::Layers;
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

/// Dense timing: the fallback chooses at update 1 (right after the constructor `stand(1t)`), and the 600 s supplier
/// gate first admits the supplier at update 300 (`conga`).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn first_decisions_follow_the_dense05_timing() {
    let progression = Progression::reference();
    let start = Start {
        seed: 1_791_478_514,
        clock: WorldClock::of(tables()),
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };
    let mut sim = Simulation::new(tables(), store(), osaka(), &[], &progression.view(), start).unwrap();
    let mut picks = Vec::new();
    let mut last = sim.brain().history.latest().map(str::to_owned);
    for update in 0..320u32 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        let latest = sim.brain().history.latest().map(str::to_owned);
        if latest != last {
            picks.push((update, latest.clone().unwrap(), sim.world_seconds()));
            last = latest;
        }
    }
    let at: Vec<_> = picks.iter().map(|(u, _, s)| (*u, *s)).collect();
    assert_eq!(at, [(1, 64804.0), (300, 65402.0)], "{picks:?}");
    assert_eq!(picks[1].1, "conga");
}
