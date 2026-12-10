//! Ending scene behavior from synthetic inputs: the end-roll cursor count and the first Init update.

use openosaka_sim::{
    Rng,
    ending::{EndingScene, Phase},
    scheduler::INTERVAL_MS,
};

use crate::support::tables;

#[test]
fn end_roll_length_is_the_f32_cursor_count() {
    let mut rng = Rng::new(0x1234_5678);
    let mut scene = EndingScene::new(&tables(), 8_600.0);
    let mut audio = Vec::new();
    for _ in 0..10_000 {
        scene.update(INTERVAL_MS, &mut rng, &mut audio);
        if scene.phase() == Some(Phase::FadeIn) {
            assert_eq!(scene.counter(), 7705, "end-roll updates before fade-in");
            return;
        }
    }
    panic!("end roll did not reach fade-in");
}

#[test]
fn first_init_update_draws_the_smoke_respawns() {
    // Init's first update respawns all 64 particles: 11 draws each, the first discarded.
    let mut rng = Rng::new(0x1234_5678);
    let mut scene = EndingScene::new(&tables(), 8_600.0);
    scene.update(INTERVAL_MS, &mut rng, &mut Vec::new());
    assert_eq!(scene.presented_smoke().len(), 64);
    let mut expected = 0x1234_5678_u32;
    for _ in 0..64 * 11 {
        expected = expected.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
    }
    assert_eq!(rng.state(), expected);
    assert_eq!(scene.phase(), Some(Phase::Init));
}
