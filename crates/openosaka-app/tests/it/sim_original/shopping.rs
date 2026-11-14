//! Item element gates of the simulation, checked against the original save and scene table.

use super::common::{legacy_save, osaka, store};
use openosaka_import::original::save::parse_save;
use openosaka_sim::{
    items,
    scheduler::INTERVAL_MS,
    shop::ShopInput,
    simulation::{Simulation, Start},
    world::WorldClock,
};

fn element_gate(sim: &Simulation<'_>, key: &str) -> bool {
    sim.items().scene_element_gates().find(|(name, _)| *name == key).unwrap().1
}

/// Distributed save (19 status-1 receivers): the `004e550c` receivers with status 1 hold their element
/// gate `[+2c]+134 == 1.0` from the save; the other 15 are dark.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn item_element_gates_follow_the_distributed_save() {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    assert_eq!(sim.items().scene_element_gates().count(), 23);
    let lit: Vec<&str> = sim.items().scene_element_gates().filter(|(_, gate)| *gate).map(|(key, _)| key).collect();
    assert_eq!(lit, ["chair", "conga", "domohornWinkle", "door", "iceCream", "kotatsu", "milk", "tv"]);
}

/// Seed 1 opens the TV shop on `houchou` (`004e550c`, price 2850, unowned) at update 6350. The accepted
/// click debits the wallet and flips only that receiver's element gate (`00422390` via `Items::activate`).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn purchase_flips_the_item_element_gate_in_the_simulation() {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    let before: Vec<(String, bool)> =
        sim.items().scene_element_gates().map(|(key, gate)| (key.to_string(), gate)).collect();
    assert!(!element_gate(&sim, "houchou"));
    let mut wallet_before = None;
    for _ in 0..7000 {
        let click = {
            let shop = sim.shop();
            shop.open && shop.state == 0 && shop.candidate.as_ref().is_some_and(|candidate| candidate.key == "houchou")
        };
        if click {
            wallet_before = Some(sim.brain().actor_60);
        }
        let input =
            if click { ShopInput { click: Some((68, 172)), viewport: (640, 480) } } else { ShopInput::default() };
        sim.step(INTERVAL_MS, input).unwrap();
        if click {
            break;
        }
    }
    let wallet_before = wallet_before.expect("seed 1 opens the shop on houchou");
    assert!(sim.items().active("houchou"), "the click purchased houchou");
    assert!(element_gate(&sim, "houchou"));
    assert_eq!(sim.brain().actor_60, wallet_before - 2850);
    let after: Vec<(&str, bool)> = sim.items().scene_element_gates().collect();
    let flipped: Vec<&str> =
        before.iter().zip(&after).filter(|&(b, a)| b.1 != a.1).map(|(b, _)| b.0.as_str()).collect();
    assert_eq!(flipped, ["houchou"]);
}

/// The scene's item table (`openosaka_scene::scene::ITEM_MODELS`) covers exactly the `004e550c` receivers
/// the simulation gates, so every element gate reaches a loaded instance root.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn item_table_covers_the_scene_element_receivers() {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let items = items::from_save(&save.items);
    let mut keys: Vec<&str> = items.scene_element_gates().map(|(key, _)| key).collect();
    let mut table: Vec<&str> = openosaka_scene::scene::ITEM_MODELS.iter().map(|&(key, _, _)| key).collect();
    keys.sort();
    table.sort();
    assert_eq!(keys, table);
    assert_eq!(keys.len(), 23);
}
