use openosaka_sim::{Rng, StartupTiming};

#[test]
fn rng_preserves_wrapping_and_startup_consumer_order() {
    // Qualified original instruction executions and natural startup chronology.
    for (seed, expected) in [
        (u32::MAX, &[(2_316_998, 35), (1_948_984_945, 29_739)][..]),
        (1_791_258_568, &[(1_021_472_619, 15_586), (3_176_709_250, 15_704)][..]),
        (1_791_258_924, &[(1_097_661_247, 16_748), (542_730_502, 8_281)][..]),
        (2_708_534_849, &[(0, 0), (2_531_011, 38)][..]),
        (4_028_364_353, &[(2_147_418_112, 32_767), (1_009_360_579, 15_401)][..]),
    ] {
        let mut rng = Rng::new(seed);
        for &(state, output) in expected {
            assert_eq!(rng.next_u15(), output, "seed {seed}");
            assert_eq!(rng.state(), state, "seed {seed}");
        }
    }
}

#[test]
fn startup_override_ends_after_ten_callbacks_not_presentations() {
    let mut timing = StartupTiming::new();
    for count in 1..=10 {
        let incoming = if count == 1 { 0.0 } else { 33.333332 };
        assert_eq!(timing.effective_dt_ms(incoming).to_bits(), 0x4185_47ae);
        assert_eq!(timing.updates(), count);
    }
    for incoming in [33.333332_f32, 0.0, -1.0, f32::INFINITY, f32::from_bits(0x7fc0_0042)] {
        assert_eq!(timing.effective_dt_ms(incoming).to_bits(), incoming.to_bits());
        assert_eq!(timing.updates(), 10);
    }
}
