use openosaka_sim::scheduler::{EnginePass, INTERVAL_MS, Limiter, ModernLimiter};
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

/// `00465df0`: sleep `ftol(interval − t1)` only when enabled and `interval > t1`; the pass then
/// runs with the re-measured elapsed, which may still be below the interval.
#[test]
fn limiter_sleeps_the_truncated_remainder_and_always_releases_the_pass() {
    let mut limiter = Limiter::new(1000);
    assert_eq!(limiter.sleep_ms(1010, INTERVAL_MS, true), Some(6), "16.666666 - 10 truncates to 6");
    assert_eq!(limiter.sleep_ms(1010, INTERVAL_MS, false), None, "WindowMode 2 never sleeps");
    assert_eq!(limiter.sleep_ms(1017, INTERVAL_MS, true), None, "t1 above the interval");
    assert_eq!(limiter.finish(1016), 16.0, "a 16 ms pass still runs");
    assert_eq!(limiter.finish(1016), 0.0);
    // The f32 mark loses integer precision above 2^24 ms (~4.66 h of timer uptime).
    let mut late = Limiter::new(16_777_217);
    assert_eq!(late.finish(16_777_233), 17.0);
}

/// `004abc70` truncates to signed 64 bits; `00465e8e` passes only EAX to Sleep.
/// Float-to-u32 saturation would turn the source Sleep(0) into a 49.7-day request.
#[test]
fn limiter_wrap_sleep_matches_the_original_low_word_conversion() {
    for mark in [4_294_967_168, u32::MAX] {
        let limiter = Limiter::new(mark);
        assert_eq!(limiter.sleep_ms(0, INTERVAL_MS, true), Some(0));
        assert_eq!(limiter.sleep_ms(0, INTERVAL_MS, false), None);
    }
    // Preserve the source's huge sleep immediately below the f32 midpoint;
    // fixing its non-modular clock policy would change gameplay.
    assert_eq!(Limiter::new(4_294_967_167).sleep_ms(0, INTERVAL_MS, true), Some(4_294_967_040));
}

/// Modern-only pacing: integer marks must not invent elapsed time at f32 ties.
#[test]
fn modern_limiter_same_timestamp_has_exact_zero_elapsed_at_precision_ties() {
    for now in [16_777_217, 16_777_219] {
        let mut limiter = ModernLimiter::new(now);
        assert_eq!(limiter.sleep_ms(now, INTERVAL_MS), Some(16));
        assert_eq!(limiter.finish(now).to_bits(), 0.0f32.to_bits());
        assert_eq!(limiter.finish(now).to_bits(), 0.0f32.to_bits());
    }
}

#[test]
fn modern_limiter_preserves_normal_whole_ms_sleep_and_elapsed_sequences() {
    let mut modern = ModernLimiter::new(1000);
    let mut original = Limiter::new(1000);
    for (before, after, sleep, elapsed) in [
        (1010, 1016, Some(6), 16.0f32),
        (1026, 1032, Some(6), 16.0),
        (1049, 1049, None, 17.0),
        (1049, 1065, Some(16), 16.0),
        (1081, 1081, Some(0), 16.0),
        (1147, 1147, None, 66.0),
        (1214, 1214, None, 67.0),
        (61214, 61214, None, 60000.0),
    ] {
        assert_eq!(modern.sleep_ms(before, INTERVAL_MS), sleep, "before={before} after={after}");
        assert_eq!(original.sleep_ms(before as u32, INTERVAL_MS, true), sleep, "before={before} after={after}");
        assert_eq!(modern.finish(after).to_bits(), elapsed.to_bits(), "before={before} after={after}");
        assert_eq!(original.finish(after as u32).to_bits(), elapsed.to_bits(), "before={before} after={after}");
    }
}

#[test]
fn modern_limiter_crosses_precision_and_wrap_boundaries_without_huge_sleep() {
    for mark in [
        (1u128 << 24) - 2,
        (1u128 << 24) + 1,
        (1u128 << 24) + 3,
        (1u128 << 32) - 129,
        (1u128 << 32) - 128,
        (1u128 << 32) - 1,
        (1u128 << 64) + 1,
    ] {
        let mut limiter = ModernLimiter::new(mark);
        assert_eq!(limiter.sleep_ms(mark + 1, INTERVAL_MS), Some(15));
        assert_eq!(limiter.finish(mark + 16).to_bits(), 16.0f32.to_bits());
        assert_eq!(limiter.sleep_ms(mark + 17, INTERVAL_MS), Some(15));
        assert_eq!(limiter.finish(mark + 32).to_bits(), 16.0f32.to_bits());
    }
    // An earlier original mark is the huge-Sleep counterexample. The same monotonic
    // calendar crosses 2^32 without reducing its sample to zero.
    let mut limiter = ModernLimiter::new(4_294_967_167);
    assert_eq!(limiter.sleep_ms(1u128 << 32, INTERVAL_MS), None);
    assert_eq!(limiter.finish(1u128 << 32), 129.0);
}

/// Exercise the real callback scheduler and its day/clip consumers, not forwarding mocks.
/// Presentation reads cursor queries at independent schedules and must not drive updates.
#[test]
fn modern_elapsed_calendars_preserve_callback_day_and_cursor_states_across_presentations() {
    use openosaka_sim::controller::Clip;

    struct Expected {
        callbacks: u32,
        accumulator: u32,
        day: u32,
        cursor: u32,
        first_day: u32,
        first_cursor: u32,
    }
    let expected = [
        Expected {
            callbacks: 3,
            accumulator: 0x4180_0003,
            day: 0x477d_2600,
            cursor: 0x403f_ffff,
            first_day: 0x477d_2200,
            first_cursor: 0x3f7f_ffff,
        },
        Expected {
            callbacks: 4,
            accumulator: 0,
            day: 0x477d_2e00,
            cursor: 0x40df_ffff,
            first_day: 0x477d_2800,
            first_cursor: 0x407f_ffff,
        },
    ];
    for epoch in [1000, (1u128 << 24) + 3, (1u128 << 32) - 1, (1u128 << 64) + 1] {
        for presentation_queries in [0, 1, 60] {
            let mut limiter = ModernLimiter::new(epoch);
            let mut pass = EnginePass::default();
            let mut day = 64800.0;
            let mut clip = Clip::with_state(1000, 0.0, 1.0);
            for (offset, want) in [66, 133].into_iter().zip(&expected) {
                let callbacks = pass.run(limiter.finish(epoch + offset), INTERVAL_MS);
                let mut first = (0, 0);
                for callback in 0..callbacks {
                    day = advance_day_seconds_pc24(day, 120.0, INTERVAL_MS);
                    assert!(clip.advance(animation_delta(INTERVAL_MS)));
                    if callback == 0 {
                        first = (day.to_bits(), clip.cursor().to_bits());
                    }
                    let cursor = clip.cursor().to_bits();
                    for _ in 0..presentation_queries {
                        assert!(clip.query_time().is_finite());
                    }
                    assert_eq!(clip.cursor().to_bits(), cursor, "epoch {epoch}, queries {presentation_queries}");
                }
                let context = format!("epoch {epoch}, queries {presentation_queries}, offset {offset}");
                assert_eq!(callbacks, want.callbacks, "callbacks: {context}");
                assert_eq!(pass.accumulator().to_bits(), want.accumulator, "accumulator: {context}");
                assert_eq!(day.to_bits(), want.day, "day: {context}");
                assert_eq!(clip.cursor().to_bits(), want.cursor, "cursor: {context}");
                assert_eq!(first.0, want.first_day, "first day: {context}");
                assert_eq!(first.1, want.first_cursor, "first cursor: {context}");
            }
        }
    }
}
