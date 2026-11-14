use super::common::{legacy_save, osaka, store};
use openosaka_import::original::save::parse_save;
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

/// Replays a fixed update window; the flag reports whether the ending scene ran in it.
fn run(seed: u32, updates: usize) -> (Vec<[u32; 12]>, bool) {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let start = Start { seed, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    let mut states = Vec::with_capacity(updates);
    let mut ending_seen = false;
    for _ in 0..updates {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        ending_seen |= sim.ending().is_some();
        let instance = sim.actor().instance;
        let shop = sim.shop();
        states.push([
            sim.rng_state(),
            sim.world_seconds().to_bits(),
            instance[0].to_bits(),
            instance[2].to_bits(),
            instance[4].to_bits(),
            sim.controller().current().map_or(u32::MAX, |i| i as u32),
            shop.open as u32,
            shop.state as u32,
            shop.displayed_money.to_bits(),
            shop.candidate.map_or(u32::MAX, |candidate| candidate.price),
            sim.brain().actor_60,
            sim.save_writer_calls() as u32,
        ]);
    }
    (states, ending_seen)
}

/// Same seed and inputs → identical state through the TV shop.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn autonomous_run_is_deterministic_through_shopping() {
    let (first, first_ending) = run(1_791_478_514, 12_000);
    let (second, second_ending) = run(1_791_478_514, 12_000);
    assert_eq!(first.len(), 12_000);
    assert!(first.iter().any(|state| state[6] == 1), "seed reaches the shop");
    assert!(first.windows(2).any(|pair| pair[0][6] == 1 && pair[1][6] == 0), "shop closes");
    assert!(first.last().unwrap()[11] > 0, "shop close records the save-writer call");
    assert!(!first_ending, "this save does not reach the ending offer");
    assert_eq!((first, first_ending), (second, second_ending));
}

/// Different seeds draw differently (rng state and the action sequence diverge), so a random seed per launch is real variety.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn different_seeds_diverge() {
    let (a, _) = run(1_791_478_514, 6_000);
    let (b, _) = run(1_791_478_515, 6_000);
    assert_ne!(a.iter().map(|s| s[5]).collect::<Vec<_>>(), b.iter().map(|s| s[5]).collect::<Vec<_>>());
}

/// The install of an alternative-1 outfit (`pajamaOrange`) hides OSAKA's own body node
/// `osaka2003E` (`004219d0`); the pose owns that gate, so it must hold the installed value after
/// updates instead of the HGM attribute, or both bodies are drawn.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn long_sleeve_install_hides_the_base_body_through_updates() {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let start = Start { seed: 5, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    assert_eq!(sim.clothing(), "pajamaOrange");
    for _ in 0..60 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    let body = sim.actor().pose.osaka().iter().find(|transform| transform.name() == "osaka2003E").unwrap();
    assert_eq!(body.render_gate(), 0.0);
}

/// Dense timing: the fallback chooses at update 1 (right after the
/// constructor `stand(1t)`), the 600 s supplier gate (`+84` saved at the first preparation, 2 world-s per
/// 16.667 ms callback) first admits the supplier at update 300 (`conga`). Native = original, no extra wait.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn first_decisions_follow_the_dense05_timing() {
    let bytes = legacy_save();
    let save = parse_save(&bytes).unwrap();
    let start = Start { seed: 1_791_478_514, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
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
