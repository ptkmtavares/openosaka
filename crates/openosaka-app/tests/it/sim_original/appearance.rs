//! Actor appearance gates and texture writes under clothing changes and provider flags,
//! driven by the original game's save (`OPENOSAKA_ORIGINAL`).

use super::common::{legacy_save, osaka, store};
use openosaka_import::original::save::parse_save;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn startup_training_then_jazi_change_updates_gates_and_texture_writes() {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let start = Start { seed: 1_791_478_514, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();

    assert_eq!(sim.clothing(), "clothTrainingA");
    assert_eq!(gate(&sim, "osaka2003E"), 1.0);
    assert_eq!(gate(&sim, "osaka2003ENagasode"), 0.0);
    assert_eq!(texture(&sim, "osaka2003E_m0"), "osaka_armTrainingA.tga");
    assert_eq!(texture(&sim, "osaka2003E_m1"), "osaka_skinBodyTrainingA.tga");
    assert_eq!(texture(&sim, "osaka2003E_m4"), "osaka_legTrainingApsd.tga");
    assert_eq!(texture(&sim, "osaka2003E_m5"), "osaka_neckTrainingA.tga");

    assert!(sim.grant_item("jazi"));
    assert!(sim.push_command(&Command { name: "changeCloth", params: Params::words(&["jazi"]) }));
    for _ in 0..60 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        if sim.clothing() == "jazi" {
            break;
        }
    }

    assert_eq!(sim.clothing(), "jazi");
    assert_eq!(gate(&sim, "osaka2003E"), 0.0);
    assert_eq!(gate(&sim, "osaka2003ENagasode"), 1.0);
    assert_eq!(gate(&sim, "clothNagasode"), 1.0);
    assert_eq!(texture(&sim, "osaka2003E_m0"), "osaka_armTrainingA.tga");
    assert_eq!(texture(&sim, "clothNagasode_m0"), "jazi.tga");
    assert_eq!(texture(&sim, "clothNagasode_m1"), "jazi.tga");
}

/// Clicks the forced `houchou` offer until the shop closes and returns whether the close captured a progress
/// snapshot for the frontend (`take_save_request`) and whether the shutdown snapshot exists (`saved_progress`).
/// The close counts as a source writer call in both cases.
fn close_the_houchou_offer(context_flag: bool) -> (bool, bool) {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: true, context_flag };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    assert!(sim.force_offer("houchou"));
    let mut clicked = false;
    for _ in 0..500 {
        let shop = sim.shop();
        let click = !clicked
            && shop.open
            && shop.state == 0
            && shop.candidate.as_ref().is_some_and(|candidate| candidate.key == "houchou");
        if click {
            clicked = true;
        }
        let input =
            if click { ShopInput { click: Some((68, 172)), viewport: (640, 480) } } else { ShopInput::default() };
        let calls = sim.save_writer_calls();
        sim.step(INTERVAL_MS, input).unwrap();
        if sim.save_writer_calls() > calls {
            assert!(clicked, "a close without the click");
            return (sim.take_save_request().is_some(), sim.saved_progress().is_some());
        }
    }
    panic!("the shop never closed");
}

/// The actual provider flag (`0045a30b..0045a310`) suppresses the save: the close still counts as a source writer
/// call, but no snapshot exists for the frontend. The same close with the flag clear does capture one, so the
/// absence is the flag's and not a close that never reached the writer.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn actual_context_flag_true_captures_no_progress_at_a_close() {
    assert_eq!(close_the_houchou_offer(true), (false, false));
    assert_eq!(close_the_houchou_offer(false), (true, true));
}

fn gate(sim: &Simulation<'_>, node: &str) -> f32 {
    sim.appearance().node_gates().iter().find(|gate| gate.node == node).unwrap().gate
}

fn texture(sim: &Simulation<'_>, material: &str) -> &'static str {
    sim.appearance().textures().iter().find(|texture| texture.material == material).unwrap().texture
}
