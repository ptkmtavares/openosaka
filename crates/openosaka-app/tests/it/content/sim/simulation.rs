//! Determinism and visible state across simulation updates.
use crate::support::sim::{Progression, osaka, store, tables};
use openosaka_sim::layer::Layers;
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::{ShopInput, ShopStage};
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

#[derive(Debug, PartialEq)]
struct Snapshot {
    rng: u32,
    world_bits: u32,
    actor_bits: [u32; 3],
    controller: Option<usize>,
    shop_open: bool,
    shop_stage: ShopStage,
    displayed_money_bits: u32,
    candidate_price: Option<u32>,
    balance: u32,
    save_writer_calls: u64,
}

/// Replays a fixed update window; the flag reports whether the ending scene ran in it.
fn run(seed: u32, updates: usize) -> (Vec<Snapshot>, bool) {
    let progression = Progression::reference();
    let start = Start {
        seed,
        clock: WorldClock::of(tables()),
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };
    let mut sim = Simulation::new(tables(), store(), osaka(), &[], &progression.view(), start).unwrap();
    let mut states = Vec::with_capacity(updates);
    let mut ending_seen = false;
    for _ in 0..updates {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        ending_seen |= sim.ending().is_some();
        let instance = sim.actor().instance;
        let shop = sim.shop();
        states.push(Snapshot {
            rng: sim.rng_state(),
            world_bits: sim.world_seconds().to_bits(),
            actor_bits: [instance[0].to_bits(), instance[2].to_bits(), instance[4].to_bits()],
            controller: sim.controller().current(),
            shop_open: shop.open,
            shop_stage: shop.state,
            displayed_money_bits: shop.displayed_money.to_bits(),
            candidate_price: shop.candidate.map(|candidate| candidate.price),
            balance: sim.brain().balance.get(),
            save_writer_calls: sim.save_writer_calls(),
        });
    }
    (states, ending_seen)
}

/// Same seed and inputs → identical state through the TV shop.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn autonomous_run_is_deterministic_through_shopping() {
    let (first, first_ending) = run(1_791_478_514, 12_000);
    let (second, second_ending) = run(1_791_478_514, 12_000);
    assert_eq!(first.len(), 12_000);
    assert!(first.iter().any(|state| state.shop_open), "seed reaches the shop");
    assert!(first.windows(2).any(|pair| pair[0].shop_open && !pair[1].shop_open), "shop closes");
    assert!(first.last().unwrap().save_writer_calls > 0, "shop close records the save-writer call");
    assert!(!first_ending, "this save does not reach the ending offer");
    assert_eq!((first, first_ending), (second, second_ending));
}

/// Different seeds draw differently (rng state and the action sequence diverge), so a random seed per launch is real variety.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn different_seeds_diverge() {
    let (a, _) = run(1_791_478_514, 6_000);
    let (b, _) = run(1_791_478_515, 6_000);
    assert_ne!(a.iter().map(|s| s.controller).collect::<Vec<_>>(), b.iter().map(|s| s.controller).collect::<Vec<_>>());
}

/// The install of an alternative-1 outfit (`pajamaOrange`) hides OSAKA's own body node
/// `osaka2003E` (`004219d0`); the pose owns that gate, so it must hold the installed value after
/// updates instead of the HGM attribute, or both bodies are drawn.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn long_sleeve_install_hides_the_base_body_through_updates() {
    let progression = Progression::reference();
    let start = Start {
        seed: 5,
        clock: WorldClock::of(tables()),
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };
    let mut sim = Simulation::new(tables(), store(), osaka(), &[], &progression.view(), start).unwrap();
    assert_eq!(sim.clothing(), "pajamaOrange");
    for _ in 0..60 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    let body = sim.actor().pose.osaka().iter().find(|transform| transform.name() == "osaka2003E").unwrap();
    assert_eq!(body.render_gate(), 0.0);
}
