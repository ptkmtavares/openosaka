//! What the pass thread may change while nothing is shown: it batches the updates, and the world and the frames that
//! follow are the ones per-update passes would have made.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use super::diagnostics::{frame_digest, state_line};
use super::*;

/// Passes of one update against passes of any other size (what a hidden batch runs) leave the same world: the sim
/// state, the committed camera, the hair and cloth state and the frame the next pass presents. A hidden pass skips the
/// frame build of every pass but its last, so this is also what shows after a hidden stretch.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_batched_pass_leaves_the_world_per_update_passes_leave() {
    /// Updates between two comparisons.
    const SEGMENT: u64 = 600;
    /// Segments compared: 3000 updates, a walk, doors and several actions.
    const SEGMENTS: u64 = 5;
    /// Sizes of the batched passes of one segment (sum to [`SEGMENT`]): single updates, a second, more than a second,
    /// an odd size and a long one.
    const BATCHES: [u64; 7] = [1, 59, 60, 61, 7, 240, 172];
    assert_eq!(BATCHES.iter().sum::<u64>(), SEGMENT);

    let assets = real_assets();
    let run = |batched: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut observed = Vec::new();
            for _ in 0..SEGMENTS {
                let sizes: Vec<u64> = if batched { BATCHES.to_vec() } else { vec![1; SEGMENT as usize] };
                for (index, size) in sizes.iter().enumerate() {
                    // As the pass thread does while hidden: no frame, until the pass that ends the segment.
                    world.set_prepare_presentation(index + 1 == sizes.len());
                    world.pass(*size as u32, false)?;
                }
                observed.push((
                    world.sim.updates(),
                    state_line(&world.sim),
                    world.scene.committed_camera_words(),
                    world.scene.secondary_digest(),
                    frame_digest(world.presentation.as_ref().unwrap()),
                ));
            }
            Ok(observed)
        })
        .unwrap()
    };
    let per_update = run(false);
    assert_eq!(per_update.last().map(|segment| segment.0), Some(SEGMENT * SEGMENTS));
    assert_eq!(per_update, run(true), "a batched pass changed the world");
}

/// Hidden from the first instant, the real pass thread sleeps instead of waking for every update, loses none of them,
/// and a show ends the sleep at once: the first frame after it comes within a fraction of the sleep, and its update
/// count is what the game clock says it should be.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_hidden_pass_thread_batches_loses_no_update_and_shows_at_once() {
    /// How long the game stays hidden: two batches and a fifth, so the show lands early in a sleep that, left alone,
    /// would last another 0.8 s.
    const HIDDEN_FOR: Duration = Duration::from_millis(2200);
    /// The longest the first frame after a show may take: well under what an uninterrupted sleep would cost.
    const FIRST_FRAME: Duration = Duration::from_millis(400);
    /// Updates the thread may be behind the clock when it publishes: the one in flight and scheduling jitter.
    const SLACK: f64 = 12.0;

    let pointer = super::input::CameraPointer::default();
    let assets = real_assets();
    let mut spec = real_spec(&assets, &pointer, false);
    spec.persistence = None;
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let shared = super::shared::Shared::new(false);
        shared.set_present_due_us(u64::MAX);
        let clock = Instant::now();
        let (passes, started_us) = (AtomicU64::new(0), AtomicU64::new(0));
        let wake = |event: super::shared::Wake| {
            if matches!(event, super::shared::Wake::Pass) && passes.fetch_add(1, Ordering::SeqCst) == 0 {
                started_us.store(clock.elapsed().as_micros() as u64, Ordering::SeqCst);
            }
            true
        };
        thread::scope(|scope| {
            let pass = scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, clock, None, foreground()));
            // The world builds on the pass thread (slow under load): its first published frame is the cold one.
            while shared.take().is_none() {
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(HIDDEN_FOR);
            assert!(shared.take().is_none(), "a hidden pass thread built a frame");
            assert_eq!(passes.load(Ordering::SeqCst), 1, "a hidden pass thread woke the presenter");

            let shown = Instant::now();
            shared.set_present_due_us(0);
            let frame = loop {
                if let Some(frame) = shared.take() {
                    break frame;
                }
                assert!(shown.elapsed() < 5 * FIRST_FRAME, "no frame after the show");
                thread::sleep(Duration::from_millis(1));
            };
            let first = shown.elapsed();
            shared.finish(true);
            pass.join().unwrap()?;

            let clock_updates = (frame.real_us - started_us.load(Ordering::SeqCst)) as f64
                / (f64::from(openosaka_sim::scheduler::INTERVAL_MS) * 1000.0);
            let updates = frame.updates as f64;
            println!("first frame {first:?} after the show, update {updates} of {clock_updates:.1} by the clock");
            assert!(first < FIRST_FRAME, "the show waited for the hidden sleep: {first:?}");
            assert!(
                updates <= clock_updates + 1.0 && updates + SLACK >= clock_updates,
                "update {updates} against {clock_updates:.1} by the clock: updates were lost"
            );
            Ok(())
        })
    })
    .unwrap();
}
