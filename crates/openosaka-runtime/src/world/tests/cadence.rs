//! A presenter capped below the update rate: the real pass thread wakes for the frames it shows, loses no update, and
//! what it builds is on time.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use super::*;

/// A frame cap of 30 frames a second: two updates per frame at the original rate.
const INTERVAL: Duration = Duration::from_micros(33_333);
/// How long the presenter shows frames.
const RUN: Duration = Duration::from_secs(6);
/// Updates the thread may be away from the clock over the run: the one in flight and scheduling jitter.
const SLACK: f64 = 12.0;

/// With nothing to hear and a presenter that shows 30 frames a second, the pass thread wakes about 30 times a second
/// instead of 60, the updates still follow the clock, and a frame is no older than a frame or so when it is shown.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_pass_thread_wakes_for_each_frame_of_a_30_fps_presenter_and_loses_no_update() {
    let pointer = super::input::CameraPointer::default();
    let assets = real_assets();
    let mut spec = real_spec(&assets, &pointer, false);
    spec.persistence = None;
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let shared = super::shared::Shared::new(false);
        shared.set_present_interval(Some(INTERVAL));
        let clock = Instant::now();
        let passes = AtomicU64::new(0);
        let wake = |event: super::shared::Wake| {
            if matches!(event, super::shared::Wake::Pass) {
                passes.fetch_add(1, Ordering::SeqCst);
            }
            true
        };
        thread::scope(|scope| {
            let pass = scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, clock, None, foreground()));
            // The world builds on the pass thread: the first published frame is the cold one.
            while shared.take().is_none() {
                thread::sleep(Duration::from_millis(5));
            }
            let first_pass = passes.load(Ordering::SeqCst);
            let begun = clock.elapsed();
            let (mut due, mut shown) = (begun + INTERVAL, 0_u64);
            let (mut ages_us, mut first, mut last) = (Vec::new(), None, None);
            while clock.elapsed() < begun + RUN {
                shared.set_present_due_us(due.as_micros() as u64);
                if let Some(wait) = due.checked_sub(clock.elapsed()) {
                    thread::sleep(wait);
                }
                if let Some(frame) = shared.take() {
                    ages_us.push(clock.elapsed().as_micros() as u64 - frame.real_us);
                    first.get_or_insert((frame.real_us, frame.updates));
                    last = Some((frame.real_us, frame.updates));
                    shown += 1;
                }
                due += INTERVAL;
            }
            let woke = passes.load(Ordering::SeqCst) - first_pass;
            shared.finish(true);
            pass.join().unwrap()?;

            ages_us.sort_unstable();
            let median = Duration::from_micros(ages_us[ages_us.len() / 2]);
            let per_update = RUN.as_secs_f64() * 60.0;
            println!("{shown} frames shown, {woke} passes ({per_update:.0} per-update), frame age median {median:?}");
            assert!(shown >= 150, "the presenter showed {shown} frames");
            assert!((woke as f64) < 0.75 * per_update, "{woke} passes in {RUN:?}: no fewer than per-update pacing");
            assert!(median < Duration::from_millis(30), "the shown frame is {median:?} old");
            let (Some((first_real, first_updates)), Some((last_real, last_updates))) = (first, last) else {
                panic!("no frame was shown")
            };
            let tick_us = f64::from(openosaka_sim::scheduler::INTERVAL_MS) * 1000.0;
            let by_clock = (last_real - first_real) as f64 / tick_us;
            let ran = (last_updates - first_updates) as f64;
            assert!((ran - by_clock).abs() <= SLACK, "{ran} updates in {by_clock:.1} by the clock: updates were lost");
            Ok(())
        })
    })
    .unwrap();
}
