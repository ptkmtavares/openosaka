use openosaka_sim::scheduler::{EnginePass, INTERVAL_MS};
use openosaka_sim::{advance_day_seconds_pc24, animation_delta};

#[test]
fn animation_conversion_preserves_original_literal_and_signed_zero() {
    assert_eq!(animation_delta(f32::from_bits(0x4185_47ae)).to_bits(), 0x3f7f_e5c9);
    assert_eq!(animation_delta(f32::from_bits(0x4185_5555)).to_bits(), 0x3f7f_ffff);
    assert_eq!(animation_delta(-0.0).to_bits(), (-0.0f32).to_bits());
}

#[test]
fn day_clock_matches_original_pc24_wrap_and_zero_boundaries() {
    for (seconds, ratio, dt_ms, expected) in [
        (0.0, 1.0, 16.66, 0x3c88_7a8e),
        (86399.0, 1.0, 2000.0, 0x3f80_0000),
        (1.0, -1.0, 2000.0, 0x47a8_bf80),
        (12345.0, 0.0, 1000.0, 0x4640_e400),
        (12345.0, 2.0, 0.0, 0x4640_e400),
        (3600.0, 60.0, 1000.0, 0x4564_c000),
    ] {
        assert_eq!(advance_day_seconds_pc24(seconds, ratio, dt_ms).to_bits(), expected, "{seconds} {ratio} {dt_ms}");
    }
    assert_eq!(advance_day_seconds_pc24(-0.0, -1.0, 0.0).to_bits(), (-0.0f32).to_bits());
}

/// `00466250`: callback 1 is unconditional, catch-up is strict (`interval < acc`), the fourth
/// callback drops the backlog and a negative remainder clamps to zero.
#[test]
fn engine_pass_catch_up_boundaries() {
    let interval = INTERVAL_MS;
    let mut pass = EnginePass::default();
    assert_eq!(pass.run(0.0, interval), 1);
    assert_eq!(pass.accumulator(), 0.0);
    assert_eq!(pass.run(2.0 * interval, interval), 1);
    assert_eq!(pass.accumulator(), interval);
    assert_eq!(pass.run(interval + 1.0, interval), 2);
    assert_eq!(pass.accumulator().to_bits(), (2.0 * interval + 1.0 - interval - interval).to_bits());
    let mut stalled = EnginePass::default();
    assert_eq!(stalled.run(1000.0, interval), 4);
    assert_eq!(stalled.accumulator(), 0.0);
}
