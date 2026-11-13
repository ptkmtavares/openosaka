use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use openosaka_sim::{scheduler::INTERVAL_MS, simulation::Simulation};

use super::autonomous::Autonomous;
use super::build::WorldInput;
use super::diagnostics::report;
use super::shared::{Frame, ORIGINAL_SPEED_MILLI, Shared, Wake};

/// Modern pacing (a deliberate modern-presentation choice): this thread runs the limiter and engine pass on the
/// host clock. Presentation only reads the latest published frame and never delays a pass. The
/// world is built here because `Simulation` is not `Send`.
pub fn modern_passes<'s>(
    input: WorldInput<'s>,
    shared: &Shared<'s>,
    wake: &(dyn Fn(Wake) -> bool + Sync),
    clock: Instant,
    capture_after: Option<u64>,
) -> Result<(), String> {
    let result = run_passes(input, shared, wake, clock, capture_after);
    if let Err(error) = &result {
        wake(Wake::Failed(error.clone()));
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
) -> Result<(), String> {
    let mut world = input.build().map_err(|error| error.to_string())?;
    shared.publish(world.initial_frame()?);
    if !wake(Wake::Pass) {
        shared.wait_for_stop();
        return if shared.fatal.load(Ordering::Acquire) {
            Ok(())
        } else {
            world.finish().map_err(|error| format!("final save: {error}"))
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
        // A pass covers at most `publish_span` updates when a presenter interpolates (`0` = a whole batch, also
        // without the `modern-visuals` feature).
        #[cfg(feature = "modern-visuals")]
        let limit = u64::from(shared.publish_span.load(Ordering::Relaxed));
        #[cfg(not(feature = "modern-visuals"))]
        let limit = 0_u64;
        let span = if limit == 0 { batch } else { batch.min(limit) };
        let mut due = ((now / TICK_US) as u64).saturating_sub(ticks);
        if due < span {
            // Sleep to the pass deadline in short slices so stop, pause and speed changes stay responsive.
            let wait_us = ((ticks + span) as f64 * TICK_US - now) / speed;
            thread::sleep(Duration::from_secs_f64(wait_us.max(0.0) / US_PER_SECOND).min(MAX_SLEEP));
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
        let due = shared.present_due_us.load(Ordering::Relaxed);
        let prepare = capture_after.is_some()
            || due == 0
            || (real_us.saturating_add(pass_real_us) >= due && real_us <= due.saturating_add(STALE_PRESENT_US));
        world.set_prepare_presentation(prepare);
        world
            .pass(callbacks as u32, capture_after.is_some() && !pinned)
            .map_err(|error| format!("engine pass: {error}"))?;
        // Once the capture frame is published it is pinned: later passes leave it in the slot.
        if prepare && !pinned {
            pinned = capture_after.is_some_and(|after| world.presentation_updates >= after);
            let mut frame = snapshot(&mut world)?;
            frame.real_us = clock.elapsed().as_micros() as u64;
            shared.publish(frame);
        }
        report(&world.sim, clock, shared.presented.load(Ordering::Relaxed), &mut last_report);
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
    world.finish().map_err(|error| format!("final save: {error}"))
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

/// Microseconds in a millisecond.
const US_PER_MS: f64 = 1000.0;
/// Microseconds in a second.
const US_PER_SECOND: f64 = 1e6;
/// One simulation callback in game microseconds (the exact `INTERVAL_MS`).
const TICK_US: f64 = INTERVAL_MS as f64 * US_PER_MS;
/// Longest single sleep while waiting for the next pass deadline, so stop, pause and speed changes stay responsive.
const MAX_SLEEP: Duration = Duration::from_millis(16);
/// Most batches of due callbacks one pass makes up after a stall; the rest of the stall is dropped.
const MAX_CATCH_UP_BATCHES: u64 = 4;

/// The game speed multiplier the frontend asked for (`1.0` = the original rate).
fn game_speed(shared: &Shared<'_>) -> f64 {
    f64::from(shared.speed_milli()) / f64::from(ORIGINAL_SPEED_MILLI)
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
pub fn snapshot<'s>(world: &mut Autonomous<'s>) -> Result<Frame<'s>, String> {
    let scene = world.presentation.take().ok_or_else(|| "engine pass did not capture its presentation".to_owned())?;
    Ok(Frame {
        scene,
        interaction: interaction(&world.sim),
        updates: world.presentation_updates,
        state: world.presentation_state.take().unwrap_or_default(),
        real_us: 0,
        cut: std::mem::take(&mut world.cut),
        #[cfg(feature = "modern-visuals")]
        previous: None,
    })
}
