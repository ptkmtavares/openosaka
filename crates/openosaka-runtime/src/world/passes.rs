use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use openosaka_sim::{scheduler::INTERVAL_MS, simulation::Simulation};

use super::autonomous::Autonomous;
use super::build::WorldInput;
use super::diagnostics::report;
use super::error::WorldError;
use super::shared::{Frame, ORIGINAL_SPEED_MILLI, Shared, Wake};
use crate::background::Background;

/// Name of the thread that runs [`modern_passes`] (the frontends spawn it with this name), so a profiler or
/// `debug power --threads` tells it from the event loop that presents.
pub const PASS_THREAD: &str = "osaka-pass";

/// Modern pacing (a deliberate modern-presentation choice): this thread runs the limiter and engine pass on the
/// host clock. Presentation only reads the latest published frame and never delays a pass. The
/// world is built here because `Simulation` is not `Send`.
pub fn modern_passes<'s>(
    input: WorldInput<'s>,
    shared: &Shared<'s>,
    wake: &(dyn Fn(Wake) -> bool + Sync),
    clock: Instant,
    capture_after: Option<u64>,
    background: Background<'_>,
) -> Result<(), WorldError> {
    let result = run_passes(input, shared, wake, clock, capture_after, &background);
    if let Err(error) = &result {
        wake(Wake::Failed(error.to_string()));
    }
    result
}

/// Fresh per-launch seed: std `RandomState` (OS-seeded SipHash keys) hashed with the wall-clock nanoseconds.
pub(super) fn random_seed() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_nanos()));
    let bits = hasher.finish();
    (bits ^ (bits >> 32)) as u32
}

/// After the loop ends (stop requested, or the frontend is gone) the world waits for the frontend's
/// [`Shared::finish`] verdict, then saves the final progression unless that end was fatal.
fn run_passes<'s>(
    input: WorldInput<'s>,
    shared: &Shared<'s>,
    wake: &(dyn Fn(Wake) -> bool + Sync),
    clock: Instant,
    capture_after: Option<u64>,
    background: &Background<'_>,
) -> Result<(), WorldError> {
    let mut world = input.build()?;
    shared.publish(world.initial_frame()?);
    if !wake(Wake::Pass) {
        shared.wait_for_stop();
        return if shared.fatal.load(Ordering::Acquire) {
            Ok(())
        } else {
            world.finish().map_err(WorldError::FinalSave)
        };
    }
    // Fixed-step game clock: game time = real time x simulation_speed, one callback per `TICK_US`, so the
    // rate is exact and independent of frame rate. A pass runs `batch = max(1, floor(speed))` or more due
    // callbacks and prepares one frame, so a high speed raises the callback rate without a frame per callback.
    let mut game = GameClock::default();
    let mut ticks = (game.us(clock.elapsed(), game_speed(shared)) / TICK_US) as u64;
    let mut pinned = false;
    let mut last_report = 0;
    // The journal starts from the original rate: a different `game.speed` is its first entry.
    let mut last_speed = 1.0;
    while !shared.stop.load(Ordering::Acquire) {
        let Some(resumed) = shared.apply_pause(&mut world, wake)? else { break };
        let speed = game_speed(shared);
        if speed != last_speed {
            last_speed = speed;
            world.journal_speed(speed);
        }
        let now = game.us(clock.elapsed(), speed);
        // Paused time is never caught up.
        if resumed {
            ticks = (now / TICK_US) as u64;
        }
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        let batch = (speed.floor() as u64).max(1);
        // A pass covers at most `publish_span` updates when a presenter interpolates (`0` = a whole batch).
        let limit = u64::from(shared.publish_span.load(Ordering::Relaxed));
        let span = if limit == 0 { batch } else { batch.min(limit) };
        let mut due = owed(ticks, now);
        // Nobody sees the game: a game with `audio.mute_when_hidden` is silenced first (`set_hidden`), so nothing is heard
        // either unless the setting is off. Then sleep out a whole batch instead of waking for every update, and let the
        // OS treat the thread as background work (`Background`: only while this holds, and given back at once when it
        // stops). The updates that come due while hidden run muted, also after a show that ended the sleep: their cues
        // are not played late.
        let hidden = capture_after.is_none() && presentation_hidden(shared, clock);
        world.set_hidden(hidden);
        let silent = hidden && !world.audible();
        background.apply(silent);
        if silent {
            let target = hidden_ticks(speed).max(span);
            if due < target {
                let wait = Duration::from_secs_f64(wait_us(ticks, target, now, speed) / US_PER_SECOND);
                shared.idle(wait, true, || game_speed(shared) == speed && presentation_hidden(shared, clock));
                // A show that ended the sleep gives the level back before the owed updates run.
                background.apply(presentation_hidden(shared, clock));
                // Whatever ended the sleep (its time, a show, a menu command, a pause), the updates that came due run
                // before anything else is applied: the order per-tick pacing would have kept.
                due = owed(ticks, game.us(clock.elapsed(), speed));
                if due == 0 {
                    continue;
                }
            }
            // Per-tick pacing drops a stall beyond `MAX_CATCH_UP_BATCHES` batches; the sleep itself is no stall.
            let callbacks = due.min(target + MAX_CATCH_UP_BATCHES * batch);
            ticks += due;
            world.set_prepare_presentation(false);
            world.pass(callbacks as u32, false).map_err(|error| WorldError::Pass(Box::new(error)))?;
            report(&world, clock, shared.presented.load(Ordering::Relaxed), &mut last_report);
            continue;
        }
        if due < span {
            // Sleep to the pass deadline in short slices so stop, pause and speed changes stay responsive.
            let wait = Duration::from_secs_f64(wait_us(ticks, span, now, speed) / US_PER_SECOND);
            thread::sleep(wait.min(MAX_SLEEP));
            continue;
        }
        // A stall (suspend, debugger) is not caught up beyond `MAX_CATCH_UP_BATCHES` batches.
        if due > MAX_CATCH_UP_BATCHES * batch {
            ticks += due - MAX_CATCH_UP_BATCHES * batch;
            due = MAX_CATCH_UP_BATCHES * batch;
        }
        let callbacks = if limit == 0 { due } else { due.min(span) };
        ticks += callbacks;
        // Build the frame only for the pass that ends at or after the presenter's due time; a presenter silent
        // for `STALE_PRESENT_US` past it is hidden. `due == 0` (window) prepares every pass.
        let real_us = clock.elapsed().as_micros() as u64;
        let pass_real_us = (callbacks as f64 * TICK_US / speed) as u64;
        let due = shared.present_due_us();
        let prepare = capture_after.is_some()
            || due == 0
            || (real_us.saturating_add(pass_real_us) >= due && real_us <= due.saturating_add(STALE_PRESENT_US));
        world.set_prepare_presentation(prepare);
        world
            .pass(callbacks as u32, capture_after.is_some() && !pinned)
            .map_err(|error| WorldError::Pass(Box::new(error)))?;
        // Once the capture frame is published it is pinned: later passes leave it in the slot.
        if prepare && !pinned {
            pinned = capture_after.is_some_and(|after| world.presentation_updates >= after);
            let mut frame = snapshot(&mut world)?;
            frame.real_us = clock.elapsed().as_micros() as u64;
            shared.publish(frame);
        }
        report(&world, clock, shared.presented.load(Ordering::Relaxed), &mut last_report);
        if !wake(Wake::Pass) {
            break;
        }
    }
    world.journal_end("quit", None);
    // Every frontend calls `Shared::finish` right after its loop returns.
    shared.wait_for_stop();
    if shared.fatal.load(Ordering::Acquire) {
        return Ok(());
    }
    world.finish().map_err(WorldError::FinalSave)
}

/// Integrates `real elapsed x speed` so changing the speed mid-run never rewinds or jumps game time.
#[derive(Default)]
struct GameClock {
    last_us: u128,
    game_us: f64,
}

impl GameClock {
    /// Game microseconds at `real` since the clock's epoch, advanced at `speed`.
    fn us(&mut self, real: Duration, speed: f64) -> f64 {
        let now = real.as_micros();
        self.game_us += (now - self.last_us) as f64 * speed;
        self.last_us = now;
        self.game_us
    }
}

/// A presenter silent this long after its due time is hidden: stop preparing frames.
const STALE_PRESENT_US: u64 = 250_000;

/// Longest sleep of the pass thread while nobody sees (and nobody hears) the game: the updates that come due in it
/// run in one pass when it ends, or sooner when the game shows again, so a hidden game wakes once a second instead of
/// once per update. A second is 60 updates at the original rate; a longer sleep would save almost nothing more (the
/// wakeups left are 1/60 of the per-update ones) and make every show catch up that much more at once.
const HIDDEN_BATCH: Duration = Duration::from_secs(1);

/// Microseconds in a millisecond.
const US_PER_MS: f64 = 1000.0;
/// Microseconds in a second.
const US_PER_SECOND: f64 = 1e6;
/// One simulation callback in game microseconds (the exact `INTERVAL_MS`).
const TICK_US: f64 = INTERVAL_MS as f64 * US_PER_MS;
/// Longest single sleep while waiting for the next pass deadline, so stop, pause and speed changes stay responsive. A
/// little more than one update at the original rate (16.7 ms): the pass thread sleeps once per update there instead of
/// twice (a 16 ms slice and then the 0.7 ms left), which halves its wakeups when the game is shown.
const MAX_SLEEP: Duration = Duration::from_millis(20);
/// Most batches of due callbacks one pass makes up after a stall; the rest of the stall is dropped.
const MAX_CATCH_UP_BATCHES: u64 = 4;

/// The game speed multiplier the frontend asked for (`1.0` = the original rate).
fn game_speed(shared: &Shared<'_>) -> f64 {
    f64::from(shared.speed_milli()) / f64::from(ORIGINAL_SPEED_MILLI)
}

/// Updates of the game clock still to run at game time `now_us`, when `done` have run (or been dropped).
fn owed(done: u64, now_us: f64) -> u64 {
    ((now_us / TICK_US) as u64).saturating_sub(done)
}

/// Real microseconds until `span` more updates are owed after `done`, at `speed`; never negative.
fn wait_us(done: u64, span: u64, now_us: f64, speed: f64) -> f64 {
    (((done + span) as f64 * TICK_US - now_us) / speed).max(0.0)
}

/// Updates that come due in one [`HIDDEN_BATCH`] at `speed`.
fn hidden_ticks(speed: f64) -> u64 {
    (HIDDEN_BATCH.as_micros() as f64 * speed / TICK_US).round() as u64
}

/// Whether nothing is shown: the presenter said so (`u64::MAX`), or it is silent past its due time by
/// [`STALE_PRESENT_US`]. A due time of `0` (the window's) means every pass is presented.
fn presentation_hidden(shared: &Shared<'_>, clock: Instant) -> bool {
    let due = shared.present_due_us();
    due == u64::MAX || (due != 0 && clock.elapsed().as_micros() as u64 > due.saturating_add(STALE_PRESENT_US))
}

/// What the frame's simulation state means for the pointer (`00459bf0`: class 3 needs the TV shop, class 0 the
/// ending scene's camera override).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interaction {
    /// The TV shop is open: a click can hit its offer.
    pub shop_open: bool,
    /// The ending scene exists: the pointer drives its camera override.
    pub ending: bool,
}

pub(super) fn interaction(sim: &Simulation<'_>) -> Interaction {
    Interaction { shop_open: sim.shop().open, ending: sim.ending().is_some() }
}

/// The first-callback scene and simulation state captured for the current engine pass.
pub fn snapshot<'s>(world: &mut Autonomous<'s>) -> Result<Frame<'s>, WorldError> {
    let scene =
        world.presentation.take().ok_or(WorldError::Contract("engine pass did not capture its presentation"))?;
    Ok(Frame {
        scene,
        interaction: interaction(&world.sim),
        updates: world.presentation_updates,
        state: world.presentation_state.take().unwrap_or_default(),
        real_us: 0,
        cut: std::mem::take(&mut world.cut),
        previous: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real time in 1 ms steps, long enough for many batches: a pass thread that wakes for every update and one that
    /// sleeps out [`HIDDEN_BATCH`] and then runs everything owed. At each wake of the second it has run exactly the
    /// updates the game clock says are due, and the first is never ahead of it or behind by more than the update
    /// in flight, so no update is lost or invented; it wakes about once per second instead of once per update.
    #[test]
    fn a_hidden_batch_runs_every_update_that_per_update_pacing_runs() {
        const STEPS_MS: u64 = 125_000;
        for speed in [0.25_f64, 1.0, 2.5, 7.0, 30.0] {
            let span = (speed.floor() as u64).max(1);
            let target = hidden_ticks(speed).max(span);
            let (mut paced, mut hidden) = (0_u64, 0_u64);
            let (mut paced_wakes, mut hidden_wakes) = (0_u32, 0_u32);
            for ms in 1..=STEPS_MS {
                let now = ms as f64 * 1000.0 * speed;
                if owed(paced, now) >= span {
                    paced += owed(paced, now);
                    paced_wakes += 1;
                }
                if owed(hidden, now) >= target {
                    hidden += owed(hidden, now);
                    hidden_wakes += 1;
                    assert_eq!(hidden, (now / TICK_US) as u64, "speed {speed}: the batch ran what the clock owed");
                    assert!(
                        paced <= hidden && hidden - paced <= span + speed.ceil() as u64,
                        "speed {speed}: {paced} per-update against {hidden} batched"
                    );
                }
            }
            assert!(hidden_wakes >= 100, "speed {speed}: {hidden_wakes} batches in 125 s");
            assert!(
                hidden_wakes * 2 <= paced_wakes,
                "speed {speed}: {hidden_wakes} batch wakes, {paced_wakes} per-update"
            );
        }
    }

    #[test]
    fn a_batch_is_one_second_of_updates() {
        assert_eq!(hidden_ticks(1.0), 60);
        assert_eq!(hidden_ticks(2.5), 150);
        assert_eq!(hidden_ticks(0.001), 0, "the loop never waits for less than one pass");
    }

    #[test]
    fn the_wait_is_the_real_time_to_the_deadline_and_never_negative() {
        assert!((wait_us(0, 1, 0.0, 1.0) - TICK_US).abs() < 1e-6);
        assert!((wait_us(0, 1, 0.0, 2.0) - TICK_US / 2.0).abs() < 1e-6, "twice the speed, half the real time");
        assert!((wait_us(10, 60, 5.0 * TICK_US, 1.0) - 65.0 * TICK_US).abs() < 1e-3);
        assert_eq!(wait_us(0, 1, 1e9, 1.0), 0.0, "overdue");
    }

    #[test]
    fn a_presenter_is_hidden_when_it_says_so_or_falls_silent_past_its_due_time() {
        let shared = Shared::new(false);
        // The pass clock began 10 s ago.
        let clock = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        let hidden = |due_us| {
            shared.set_present_due_us(due_us);
            presentation_hidden(&shared, clock)
        };
        assert!(!hidden(0), "a due time of 0 presents every pass");
        assert!(hidden(u64::MAX), "the presenter said nothing is shown");
        assert!(!hidden(10_100_000), "due in the future");
        assert!(!hidden(9_900_000), "100 ms late is a hiccup, not hidden");
        assert!(hidden(9_000_000), "a second past its due time and silent");
    }
}
