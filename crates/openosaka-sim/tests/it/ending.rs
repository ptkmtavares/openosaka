//! Ending scene behavior from synthetic inputs: the end-roll cursor count and the first Init update.

use openosaka_sim::{
    Rng,
    ending::{EndingScene, Phase},
    scheduler::INTERVAL_MS,
};

/// EndRoll updates until the clip cursor reaches its bound. Single-precision accumulation of
/// `0.06 * (dt * 1.116)` from zero reaches 8599 at update 7705 (exact arithmetic would give 7706);
/// `end_roll_length_is_the_f32_cursor_count` checks this count independently of `Clip`.
const ROLL_UPDATES: usize = 7705;

#[test]
fn end_roll_length_is_the_f32_cursor_count() {
    // Per update: `dt * animParam` (f32), then `* 0.06` (f32), added to the f32 cursor; the clip
    // finishes when the cursor reaches `trunc(8600) - 1`.
    let dt = f32::from_bits(0x4185_5555);
    let step = (dt * f32::from_bits(0x3f8e_d917)) * f32::from_bits(0x3d75_c28f);
    let bound = 8599.0_f32;
    let mut cursor = 0.0_f32;
    let mut updates = 0;
    loop {
        updates += 1;
        cursor += step;
        if cursor >= bound {
            break;
        }
    }
    assert_eq!(updates, ROLL_UPDATES);
}

#[test]
fn first_init_update_draws_the_smoke_respawns() {
    // Init's first update respawns all 64 particles: 11 draws each, the first discarded.
    let mut rng = Rng::new(0x1234_5678);
    let mut scene = EndingScene::new(8_600.0);
    scene.update(INTERVAL_MS, &mut rng, &mut Vec::new());
    assert_eq!(scene.presented_smoke().len(), 64);
    let mut expected = 0x1234_5678_u32;
    for _ in 0..64 * 11 {
        expected = expected.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
    }
    assert_eq!(rng.state(), expected);
    assert_eq!(scene.phase(), Some(Phase::Init));
}
