//! The real pass thread over a real world, in real time: when it asks the OS for background work, how often it wakes for
//! a presenter capped below the update rate, what it does while nothing is shown, and how the update rate follows the
//! simulation speed and the publish span. These tests wait on the clock because their subject is the clock.

use std::{
    io,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use openosaka_runtime::background::{Background, Hook, Level};
use openosaka_runtime::{CameraPointer, Frame, MAX_BLEND_TICKS, Shared, Wake, WorldError, modern_passes, with_world};
use openosaka_testkit::Scratch;

use crate::support::{foreground, real_spec, stateless_spec};

/// The longest the world may take to build on the pass thread and publish its first frame (slow under load).
const FIRST_FRAME: Duration = Duration::from_secs(120);

/// Waits for the next frame the pass thread publishes. When it ends without one or takes longer than [`FIRST_FRAME`] the
/// pass thread is told to stop and the test fails, instead of waiting for ever.
fn next_frame<'s>(shared: &Shared<'s>, pass: &thread::ScopedJoinHandle<'_, impl Sized>) -> Frame<'s> {
    let deadline = Instant::now() + FIRST_FRAME;
    loop {
        if let Some(frame) = shared.take() {
            return frame;
        }
        if pass.is_finished() || Instant::now() > deadline {
            shared.stop.store(true, Ordering::Release);
            shared.finish(false);
            panic!("the pass thread published no frame (it ended, or {FIRST_FRAME:?} went by)");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// A platform that records every level the pass thread asks for.
#[derive(Default)]
struct Recorder(Mutex<Vec<Level>>);

impl Hook for Recorder {
    fn set(&self, level: Level) -> io::Result<()> {
        self.0.lock().unwrap().push(level);
        Ok(())
    }
}

impl Recorder {
    fn levels(&self) -> Vec<Level> {
        self.0.lock().unwrap().clone()
    }

    /// Waits until the pass thread has asked for `count` levels, for at most `within`.
    fn wait_for(&self, count: usize, within: Duration) {
        let began = Instant::now();
        while self.levels().len() < count {
            assert!(began.elapsed() < within, "after {within:?} the pass thread had asked for {:?}", self.levels());
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// What the pass thread had asked for after each stretch of a run that shows the game, hides it and shows it again.
struct Asked {
    shown: Vec<Level>,
    hidden: Vec<Level>,
    shown_again: Vec<Level>,
}

/// Runs the real pass thread resting at `floor`: shown, then hidden for longer than a hidden batch, then shown again.
fn hide_and_show(floor: Level) -> Asked {
    /// How long the game stays shown, so a pass thread that wanted to ask would have by then.
    const SHOWN_FOR: Duration = Duration::from_millis(400);
    /// How long it stays hidden: longer than a hidden batch (1 s), so a request repeated per batch would show.
    const HIDDEN_FOR: Duration = Duration::from_millis(1500);
    /// The longest a level may take to follow the presenter's word: well under what a hidden sleep would cost.
    const FOLLOWS_WITHIN: Duration = Duration::from_millis(400);

    let pointer = CameraPointer::default();
    let recorder = Recorder::default();
    let mut asked = Asked { shown: Vec::new(), hidden: Vec::new(), shown_again: Vec::new() };
    with_world::<_, WorldError>(stateless_spec(&pointer, false), |input| {
        let shared = Shared::new(false);
        let wake = |_: Wake| true;
        thread::scope(|scope| {
            let pass = scope.spawn(|| {
                let background = Background::new(&recorder, floor);
                modern_passes(input, &shared, &wake, Instant::now(), None, background)
            });
            // The world builds on the pass thread (slow under load): its first published frame ends the load.
            next_frame(&shared, &pass);
            thread::sleep(SHOWN_FOR);
            asked.shown = recorder.levels();

            shared.set_present_due_us(u64::MAX);
            recorder.wait_for(asked.shown.len() + 1, FOLLOWS_WITHIN);
            thread::sleep(HIDDEN_FOR);
            asked.hidden = recorder.levels();

            let shown_at = Instant::now();
            shared.set_present_due_us(0);
            recorder.wait_for(asked.hidden.len() + 1, FOLLOWS_WITHIN);
            println!("{floor:?} floor: the level was back {:?} after the show", shown_at.elapsed());
            thread::sleep(SHOWN_FOR);
            shared.finish(true);
            pass.join().unwrap()
        })
    })
    .unwrap();
    asked.shown_again = recorder.levels();
    asked
}

/// A window rests in the foreground and is background work only while hidden; a wallpaper is background work always
/// and hidden work while paused. Each asks once per stretch, not once per batch, and the show gives the level back.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_hidden_window_is_background_work_until_it_is_shown() {
    use Level::{Background, Foreground, Hidden};
    /// `(what the window is, its floor, asked while shown, while hidden, and after the show)`.
    type Case = (&'static str, Level, &'static [Level], &'static [Level], &'static [Level]);
    const CASES: [Case; 2] = [
        ("window", Foreground, &[], &[Hidden], &[Hidden, Foreground]),
        ("wallpaper", Background, &[Background], &[Background, Hidden], &[Background, Hidden, Background]),
    ];
    for (name, floor, shown, hidden, shown_again) in CASES {
        let asked = hide_and_show(floor);
        assert_eq!(asked.shown, shown, "{name}: while shown");
        assert_eq!(asked.hidden, hidden, "{name}: asked once for the whole hidden stretch, not once per batch");
        assert_eq!(asked.shown_again, shown_again, "{name}: and given back by the show, once");
    }
}

/// A frame cap of 30 frames a second: two updates per frame at the original rate.
const INTERVAL: Duration = Duration::from_micros(33_333);
/// How long the presenter shows frames.
const RUN: Duration = Duration::from_secs(6);
/// Updates the thread may be away from the clock over the run: the one in flight and scheduling jitter.
const SLACK: f64 = 12.0;

/// With nothing to hear and a presenter that shows 30 frames a second, the pass thread wakes about 30 times a second
/// instead of 60, the updates still follow the clock, and a frame is no older than a frame or so when it is shown.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_pass_thread_wakes_for_each_frame_of_a_30_fps_presenter_and_loses_no_update() {
    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(stateless_spec(&pointer, false), |input| {
        let shared = Shared::new(false);
        shared.set_present_interval(Some(INTERVAL));
        let clock = Instant::now();
        let passes = AtomicU64::new(0);
        let wake = |event: Wake| {
            if matches!(event, Wake::Pass) {
                passes.fetch_add(1, Ordering::SeqCst);
            }
            true
        };
        thread::scope(|scope| {
            let pass = scope.spawn(|| modern_passes(input, &shared, &wake, clock, None, foreground()));
            // The world builds on the pass thread: the first published frame is the cold one.
            next_frame(&shared, &pass);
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

/// Hidden from the first instant, the real pass thread sleeps instead of waking for every update, loses none of them,
/// and a show ends the sleep at once: the first frame after it comes within a fraction of the sleep, and its update
/// count is what the game clock says it should be.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_hidden_pass_thread_batches_loses_no_update_and_shows_at_once() {
    /// How long the game stays hidden: two batches and a fifth, so the show lands early in a sleep that, left alone,
    /// would last another 0.8 s.
    const HIDDEN_FOR: Duration = Duration::from_millis(2200);
    /// The longest the first frame after a show may take: well under what an uninterrupted sleep would cost.
    const FIRST_FRAME: Duration = Duration::from_millis(400);

    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(stateless_spec(&pointer, false), |input| {
        let shared = Shared::new(false);
        shared.set_present_due_us(u64::MAX);
        let clock = Instant::now();
        let (passes, started_us) = (AtomicU64::new(0), AtomicU64::new(0));
        let wake = |event: Wake| {
            if matches!(event, Wake::Pass) && passes.fetch_add(1, Ordering::SeqCst) == 0 {
                started_us.store(clock.elapsed().as_micros() as u64, Ordering::SeqCst);
            }
            true
        };
        thread::scope(|scope| {
            let pass = scope.spawn(|| modern_passes(input, &shared, &wake, clock, None, foreground()));
            // The world builds on the pass thread (slow under load): its first published frame is the cold one.
            next_frame(&shared, &pass);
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

/// The modern game clock runs `60 x simulation_speed` callbacks per real second, whatever the pass cadence.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn simulation_speed_scales_the_callback_rate() {
    let rate = |speed_milli: u32| {
        let pointer = CameraPointer::default();
        with_world::<_, WorldError>(stateless_spec(&pointer, false), |input| {
            let shared = Shared::new(false);
            shared.set_speed_milli(speed_milli);
            let wake = |_: Wake| true;
            thread::scope(|scope| {
                let pass = scope.spawn(|| modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
                // The world builds on the pass thread (slow under load): measure from the first game update on.
                let latest = || next_frame(&shared, &pass).updates;
                while latest() == 0 {}
                let (began, before) = (Instant::now(), latest());
                thread::sleep(Duration::from_secs(3));
                let (elapsed, after) = (began.elapsed(), latest());
                shared.stop.store(true, Ordering::Release);
                shared.finish(false);
                pass.join().unwrap()?;
                let per_second = (after - before) as f64 / elapsed.as_secs_f64();
                println!("speed {speed_milli}: {per_second:.2} updates/s");
                Ok(per_second)
            })
        })
        .unwrap()
    };
    for (milli, want) in [(500, 30.0), (1000, 60.0), (2500, 150.0)] {
        let got = rate(milli);
        assert!((got / want - 1.0).abs() < 0.03, "speed {milli}: {got} updates/s, want {want}");
    }
}

/// With a publish span, a fast run publishes a real state every `MAX_BLEND_TICKS` updates or less, a slow presenter (a
/// poll every four publications) still finds the unseen frame before each one, and the update rate stays `60 x speed`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_fast_run_publishes_frames_at_most_two_updates_apart() {
    let pointer = CameraPointer::default();
    let scratch = Scratch::new("publish-span");
    let mut spec = real_spec(&scratch, &pointer, false);
    spec.persistence = None;
    spec.visual.secondary_physics = false;
    with_world::<_, WorldError>(spec, |input| {
        let shared = Shared::new(false);
        shared.set_speed_milli(3000);
        shared.set_publish_span(MAX_BLEND_TICKS as u32);
        let wake = |_: Wake| true;
        thread::scope(|scope| {
            let pass = scope.spawn(|| modern_passes(input, &shared, &wake, Instant::now(), None, foreground()));
            let (mut pairs, mut widest, mut first) = (0u32, 0u64, None);
            let (mut last, began) = (0u64, Instant::now());
            while began.elapsed() < Duration::from_secs(4) {
                if let Some(frame) = shared.take() {
                    if first.is_none() && frame.updates > 0 {
                        first = Some((Instant::now(), frame.updates));
                    }
                    if let Some(previous) = frame.previous.as_ref() {
                        pairs += 1;
                        widest = widest.max(frame.updates - previous.updates);
                    }
                    last = frame.updates;
                }
                thread::sleep(Duration::from_millis(40));
            }
            shared.stop.store(true, Ordering::Release);
            shared.finish(false);
            pass.join().unwrap()?;
            let (at, from) = first.expect("the run published frames");
            let rate = (last - from) as f64 / at.elapsed().as_secs_f64().max(1e-9);
            println!("pairs {pairs}, widest {widest}, rate {rate:.1}/s");
            assert!(pairs > 20 && widest <= MAX_BLEND_TICKS, "pairs {pairs} widest {widest}");
            Ok(())
        })
    })
    .unwrap();
}
