//! Modern pacing: advance the fixed-step game clock independently of presentation.
//!
//! When a silent presenter is slower than the update rate, the pass thread can sleep to the update boundary
//! that supplies its next frame and batch the updates owed in between. An interpolating window normally bounds that
//! batch by its publication span; a late accelerated window catches up in short batches, with or without sound.
//!
//! A hidden or unresponsive, inaudible presenter allows batches of up to a second without preparing frames.
//! Showing again or sending a control request wakes this wait; updates already due are handled before the
//! request, and the deliberate sleep itself does not count as a stall. A normal frontend exit saves; a fatal
//! verdict does not.

use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use openosaka_sim::{scheduler::INTERVAL_MS, simulation::Simulation};

use super::autonomous::Autonomous;
use super::build::WorldInput;
use super::diagnostics::report;
use super::error::WorldError;
use super::session::{Director, DirectorError, Session};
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

/// After the loop ends (stop requested, or the frontend is gone) the world waits for the frontend's
/// [`Shared::finish`] verdict, then saves the final progression unless that end was fatal. The saves the updates ask for
/// are written by a thread of this run; those already queued are written whatever the end is.
fn run_passes<'s>(
    input: WorldInput<'s>,
    shared: &Shared<'s>,
    wake: &(dyn Fn(Wake) -> bool + Sync),
    clock: Instant,
    capture_after: Option<u64>,
    background: &Background<'_>,
) -> Result<(), WorldError> {
    let mut input = input;
    let director = input.director.take();
    let assets = input.assets;
    let mods = input.mods();
    thread::scope(|scope| {
        let mut world = input.build()?;
        let saves = world.save_on_thread(scope)?;
        shared.publish(world.initial_frame()?);
        // A frontend that is already gone ends the run before its first pass; the journal records the end either way.
        if wake(Wake::Pass) {
            match director {
                Some(director) => {
                    let mut session = Session::adopt(world, assets, mods);
                    drive_directed(&mut session, director, shared, wake, clock)?;
                    world = session.into_world();
                }
                None => drive_passes(&mut world, shared, wake, clock, capture_after, background)?,
            }
        }
        world.journal_end("quit", None);
        // Every frontend calls `Shared::finish` right after its loop returns.
        shared.wait_for_stop();
        if let Some(saves) = saves {
            world.end_save_thread(saves)?;
        }
        if shared.fatal.load(Ordering::Acquire) {
            return Ok(());
        }
        world.finish().map_err(WorldError::FinalSave)
    })
}

/// Runs the fixed-step clock and publishes frames until the frontend stops.
fn drive_passes<'s>(
    world: &mut Autonomous<'s>,
    shared: &Shared<'s>,
    wake: &(dyn Fn(Wake) -> bool + Sync),
    clock: Instant,
    capture_after: Option<u64>,
    background: &Background<'_>,
) -> Result<(), WorldError> {
    // Fixed-step game clock: game time = real time x simulation_speed, one callback per `TICK_US`, so the
    // rate is exact and independent of frame rate. A pass runs `batch = max(1, floor(speed))` or more due
    // callbacks and prepares one frame, so a high speed raises the callback rate without a frame per callback.
    let mut game = GameClock::default();
    let mut ticks = (game.us(clock.elapsed(), game_speed(shared)) / TICK_US) as u64;
    let mut pinned = false;
    let mut last_report = 0;
    // The presenter due time the last frame was built for (`0` = none yet): that frame is on its way, the next is not due
    // before one more interval.
    let mut served = 0;
    // The journal starts from the original rate: a different `game.speed` is its first entry.
    let mut last_speed = 1.0;
    // What the world was last told about being hidden: it is told again only when that changes.
    let mut last_hidden = None;
    while !shared.stop.load(Ordering::Acquire) {
        let Some(resumed) = shared.apply_pause(world, wake)? else { break };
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
        let batch = batch_of(speed);
        // Target span for timely interpolation; catch-up can advance farther before publishing.
        let limit = u64::from(shared.publish_span.load(Ordering::Relaxed));
        let span = if limit == 0 { batch } else { batch.min(limit) };
        let mut due = owed(ticks, now);
        // Nobody sees the game: a game with `audio.mute_when_hidden` is silenced first (`set_hidden`), so nothing is heard
        // either unless the setting is off. Then sleep out a whole batch instead of waking for every update, and let the
        // OS treat the thread as background work (`Background`: only while this holds, and given back at once when it
        // stops). The updates that come due while hidden run muted, also after a show that ended the sleep: their cues
        // are not played late.
        let capturing = capture_after.is_some();
        let hidden = !capturing && presentation_hidden(shared.present_due_us(), elapsed_us(clock));
        tell_hidden(world, &mut last_hidden, hidden);
        let muted = shared.muted();
        world.set_muted(muted);
        let silent = hidden && !world.audible();
        background.apply(silent);
        if silent {
            let target = hidden_ticks(speed).max(span);
            if due < target {
                let wait = Duration::from_secs_f64(wait_us(ticks, target, now, speed) / US_PER_SECOND);
                shared.idle(wait, true, || {
                    game_speed(shared) == speed
                        && shared.muted() == muted
                        && presentation_hidden(shared.present_due_us(), elapsed_us(clock))
                });
                // A show that ended the sleep gives the level back before the owed updates run.
                background.apply(presentation_hidden(shared.present_due_us(), elapsed_us(clock)));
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
            report(world, clock, shared.presented.load(Ordering::Relaxed), &mut last_report);
            continue;
        }
        // The presenter shows fewer frames than there are updates and nothing is heard (a cue is the one thing an update
        // may not run late): wake for the frames it shows, and run the updates owed in between in the same pass. The
        // frame is built at the update per-update pacing would build it at, so what is shown is unchanged.
        let frames =
            Frames { interval_us: shared.present_interval_us(), due_us: shared.present_due_us(), served, limit };
        let real_us = elapsed_us(clock);
        let Plan { span, target, cadenced } = if !capturing && !world.audible() {
            frames.plan(ticks, span, now, real_us, speed)
        } else {
            Plan::per_update(ticks, span)
        };
        let wait = Duration::from_secs_f64(wait_us(target, 0, now, speed) / US_PER_SECOND);
        if due < span || !wait.is_zero() {
            if cadenced {
                // A pause, a menu command, a speed change and the stop wake this sleep; its length is capped for what
                // nothing tells the thread, a presenter that stopped showing.
                shared
                    .idle(wait.min(MAX_FRAME_SLEEP), false, || game_speed(shared) == speed && shared.muted() == muted);
            } else {
                // Sleep to the pass deadline in short slices so stop, pause and speed changes stay responsive.
                thread::sleep(wait.min(MAX_SLEEP));
            }
            continue;
        }
        // A stall (suspend, debugger) is not caught up beyond `MAX_CATCH_UP_BATCHES` batches.
        if due > MAX_CATCH_UP_BATCHES * batch {
            ticks += due - MAX_CATCH_UP_BATCHES * batch;
            due = MAX_CATCH_UP_BATCHES * batch;
        }
        let callbacks = visible_callbacks(due, span, batch, limit, capturing);
        ticks += callbacks;
        let real_us = elapsed_us(clock);
        let present_due = shared.present_due_us();
        let prepare = frame_due(real_us, callbacks, speed, present_due, capturing);
        if prepare && present_due != 0 {
            served = present_due;
        }
        world.set_prepare_presentation(prepare);
        world.pass(callbacks as u32, capturing && !pinned).map_err(|error| WorldError::Pass(Box::new(error)))?;
        let publish = prepare && !pinned;
        if publish {
            pinned = publish_frame(world, shared, clock, capture_after)?;
        }
        report(world, clock, shared.presented.load(Ordering::Relaxed), &mut last_report);
        // A presenter that shows and waits for its next frame has nothing to do with a pass that built none. A hidden one
        // still hears of every pass it did not sleep through (the window looks for its restore then), and so does a
        // capture, whose pinned frame may need another redraw.
        if (publish || hidden || capturing) && !wake(Wake::Pass) {
            break;
        }
    }
    Ok(())
}

/// Tells the world that the presenter stopped or started showing the game, only when that changes (`last` is what it
/// was last told).
fn tell_hidden(world: &Autonomous<'_>, last: &mut Option<bool>, hidden: bool) {
    if *last != Some(hidden) {
        *last = Some(hidden);
        world.set_hidden(hidden);
    }
}

/// [`drive_passes`] with a [`Director`](super::session::Director): one tick of the game clock at a time through the
/// director's [`Session`], so that its calls fall exactly between updates. A directed window is there to be watched:
/// it draws every tick and never batches while hidden, though `audio.mute_when_hidden` silences it like any game.
fn drive_directed<'s>(
    session: &mut Session<'s>,
    director: Box<dyn Director>,
    shared: &Shared<'s>,
    wake: &(dyn Fn(Wake) -> bool + Sync),
    clock: Instant,
) -> Result<(), WorldError> {
    let mut game = GameClock::default();
    let mut ticks = (game.us(clock.elapsed(), game_speed(shared)) / TICK_US) as u64;
    let mut director = Some(director);
    // Ticks left before the director is called again.
    let mut wait_ticks = 0;
    let mut last_report = 0;
    let mut last_hidden = None;
    while !shared.stop.load(Ordering::Acquire) {
        let Some(resumed) = shared.apply_pause(session.world_mut(), wake)? else { break };
        let hidden = presentation_hidden(shared.present_due_us(), elapsed_us(clock));
        tell_hidden(session.world_mut(), &mut last_hidden, hidden);
        session.world_mut().set_muted(shared.muted());
        let speed = game_speed(shared);
        let now = game.us(clock.elapsed(), speed);
        // Paused time is never caught up.
        if resumed {
            ticks = (now / TICK_US) as u64;
        }
        let due = owed(ticks, now);
        if due == 0 {
            thread::sleep(Duration::from_secs_f64(wait_us(ticks, 1, now, speed) / US_PER_SECOND).min(MAX_SLEEP));
            continue;
        }
        // A stall is not caught up beyond `MAX_CATCH_UP_BATCHES` ticks.
        ticks += due.saturating_sub(MAX_CATCH_UP_BATCHES) + 1;
        if wait_ticks == 0
            && let Some(active) = &mut director
        {
            match active.direct(session).map_err(WorldError::Directed)? {
                Some(next) => wait_ticks = next.get(),
                None => director = None,
            }
        }
        wait_ticks = wait_ticks.saturating_sub(1);
        let before = session.world_mut().sim.updates();
        session.world_mut().set_prepare_presentation(true);
        session.step(1).map_err(|error| WorldError::Directed(DirectorError::new(error.to_string())))?;
        if director.is_none() {
            // Nobody reads the events any more.
            drop(session.drain_events());
        }
        // A paused or slowed session runs no update on some ticks, and there is nothing new to show.
        if session.world_mut().sim.updates() != before {
            publish_frame(session.world_mut(), shared, clock, None)?;
            report(session.world_mut(), clock, shared.presented.load(Ordering::Relaxed), &mut last_report);
            if !wake(Wake::Pass) {
                break;
            }
        }
    }
    Ok(())
}

/// Whether this pass reaches the presenter's deadline while it is still visible.
fn frame_due(real_us: u64, callbacks: u64, speed: f64, present_due: u64, capturing: bool) -> bool {
    let pass_real_us = (callbacks as f64 * TICK_US / speed) as u64;
    capturing
        || present_due == 0
        || (real_us.saturating_add(pass_real_us) >= present_due
            && real_us <= present_due.saturating_add(STALE_PRESENT_US))
}

/// Publishes the prepared frame and reports whether a requested capture is pinned.
fn publish_frame<'s>(
    world: &mut Autonomous<'s>,
    shared: &Shared<'s>,
    clock: Instant,
    capture_after: Option<u64>,
) -> Result<bool, WorldError> {
    let pinned = capture_after.is_some_and(|after| world.presentation.updates >= after);
    let mut frame = snapshot(world)?;
    frame.real_us = elapsed_us(clock);
    shared.publish(frame);
    Ok(pinned)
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
/// Keep controls responsive while catching up without preparing intermediate frames nobody can see.
const MAX_VISIBLE_CATCH_UP: u64 = 32;
/// A presenter whose frames are at least this many update periods apart (at the game speed) is slower than the update
/// rate, and the pass thread wakes for its frames instead of for every update. A quarter, not just above one: a cap of
/// 60 is an interval of 16 666 or 16 667 µs against an update of 16 666.67, and must stay per-update; 48 and below
/// (a pass for every second update at least on average) is where the saved wakeups are worth the longer sleeps.
const CADENCE_MIN_RATIO: f64 = 1.25;
/// A frame period within this many updates below a whole number counts as that number: the interval is rounded to a
/// microsecond, and 30 frames a second must be two updates, not "1.99999".
const FRAME_TICKS_TOLERANCE: f64 = 1e-3;
/// Longest sleep of the pass thread waiting for the next frame a presenter shows. The sleep is woken by what the thread
/// is told (stop, pause, menu command, speed); a presenter that stops showing (due time `u64::MAX`) tells it nothing,
/// and it must notice within a fraction of the hidden-state test's `STALE_PRESENT_US` window.
const MAX_FRAME_SLEEP: Duration = Duration::from_millis(100);

/// The game speed multiplier the frontend asked for (`1.0` = the original rate).
fn game_speed(shared: &Shared<'_>) -> f64 {
    f64::from(shared.speed_milli()) / f64::from(ORIGINAL_SPEED_MILLI)
}

/// Microseconds on the pass thread's clock, which began at `clock`.
fn elapsed_us(clock: Instant) -> u64 {
    clock.elapsed().as_micros() as u64
}

/// Callbacks per pass at `speed`: its whole part, at least one.
fn batch_of(speed: f64) -> u64 {
    (speed.floor() as u64).max(1)
}

/// An accelerated window can catch up in short batches when interpolation would otherwise limit a pass; a capture keeps
/// its pacing.
fn visible_callbacks(due: u64, span: u64, batch: u64, limit: u64, capturing: bool) -> u64 {
    if limit == 0 {
        due
    } else if !capturing && batch > limit && due > span {
        due.min(batch).min(MAX_VISIBLE_CATCH_UP)
    } else {
        due.min(span)
    }
}

/// A frame time within this many updates above an update boundary counts as on it. The clocks are floats, the due time a
/// rounded microsecond and the update itself 16.666666 ms in `f32` (450 ms is 27.000001 of them), and a frame due a
/// whole number of updates after a boundary must not wait for the next one. About 17 µs, far below the timer's jitter.
const BOUNDARY_TOLERANCE: f64 = 1e-3;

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

/// The presenter's frame period in update periods at `speed`; `0.0` without a frame cap.
fn frame_ratio(interval_us: u64, speed: f64) -> f64 {
    interval_us as f64 * speed / TICK_US
}

/// Whole updates in one frame period at `speed` (see [`FRAME_TICKS_TOLERANCE`]).
fn frame_ticks(interval_us: u64, speed: f64) -> u64 {
    (frame_ratio(interval_us, speed) + FRAME_TICKS_TOLERANCE).floor() as u64
}

/// Where the next frame the presenter shows comes due, in pass-clock microseconds, given its last due time `due_us`. While
/// the frame for `due_us` is still to be built that is `due_us` itself. Once it is built (`served`), the presenter re-arms
/// a due time of one `interval_us` after it shows that frame, which is never earlier than `due_us + interval_us`; the
/// estimate is that, and later by whole intervals while the presenter has not re-armed (it is late, or stalled).
fn next_frame_us(due_us: u64, served: bool, now_us: u64, interval_us: u64) -> u64 {
    if !served {
        return due_us;
    }
    let next = due_us.saturating_add(interval_us);
    if next > now_us || interval_us == 0 {
        next
    } else {
        next.saturating_add(interval_us * ((now_us - next) / interval_us + 1))
    }
}

/// The update count a pass waits for to build the frame due at `next_us`: the first update boundary at or after one
/// update before `next_us`, which is the pass per-update pacing builds that frame at (the first whose end reaches the
/// due time). `now_game_us` and `now_real_us` are the clocks now; the caller never waits for fewer updates than it
/// would anyway.
fn frame_target(now_game_us: f64, now_real_us: u64, next_us: u64, speed: f64) -> u64 {
    let lead_us = next_us as f64 - now_real_us as f64 - TICK_US / speed;
    ((now_game_us + lead_us * speed) / TICK_US - BOUNDARY_TOLERANCE).ceil() as u64
}

/// What the presenter tells the pass thread about its frames, read once per loop.
#[derive(Clone, Copy)]
struct Frames {
    /// Its frame cap as the time between two frames (`0` = none): [`Shared::set_present_interval`].
    interval_us: u64,
    /// When it shows its next frame: [`Shared::set_present_due_us`].
    due_us: u64,
    /// The due time the last frame was built for (`0` = none yet): that frame is on its way, the next is not due before
    /// one more interval.
    served: u64,
    /// Target span for interpolation (`0` = no interpolation bound): [`Shared::set_publish_span`].
    limit: u64,
}

/// What the pass thread waits for: `span` updates per pass, the update count `target` before it runs the next pass, and
/// whether the presenter's frames set that (so the sleep is the frame's, not the update's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    /// Number of updates a pass may consume.
    span: u64,
    /// Update count to reach before running the next pass.
    target: u64,
    /// Whether presentation cadence, rather than update cadence, determines the target.
    cadenced: bool,
}

impl Plan {
    /// One pass per `span` updates: the pacing of a presenter that shows every update.
    fn per_update(ticks: u64, span: u64) -> Self {
        Self { span, target: ticks + span, cadenced: false }
    }
}

impl Frames {
    /// The plan for a pass thread that has run `ticks` updates and finds the game clock at `now_game_us` and the real
    /// clock at `now_real_us`, when nothing is heard. A presenter that shows a frame about as often as there are updates
    /// (or without a cap, or hidden) gets [`Plan::per_update`]. A slower one gets a pass for each frame it shows: the
    /// window, which takes the newest frame whenever it is ready (`due_us == 0`), a pass per frame's worth of updates (never
    /// more than a blend may span); a wallpaper, which says when its next frame is due, a pass at the update per-update
    /// pacing builds that frame at.
    fn plan(self, ticks: u64, span: u64, now_game_us: f64, now_real_us: u64, speed: f64) -> Plan {
        let per_update = Plan::per_update(ticks, span);
        if frame_ratio(self.interval_us, speed) < CADENCE_MIN_RATIO || self.due_us == u64::MAX {
            return per_update;
        }
        if self.due_us == 0 {
            let frame = frame_ticks(self.interval_us, speed);
            let span = span.max(if self.limit == 0 { frame } else { frame.min(self.limit) });
            return Plan { span, target: ticks + span, cadenced: true };
        }
        let next = next_frame_us(self.due_us, self.due_us == self.served, now_real_us, self.interval_us);
        let target = per_update.target.max(frame_target(now_game_us, now_real_us, next, speed));
        Plan { span, target, cadenced: true }
    }
}

/// Whether nothing is shown at `now_us` on the pass clock: the presenter said so (`due_us` is `u64::MAX`), or it is
/// silent past its due time by [`STALE_PRESENT_US`]. A due time of `0` (the window's) means every pass is presented.
fn presentation_hidden(due_us: u64, now_us: u64) -> bool {
    due_us == u64::MAX || (due_us != 0 && now_us > due_us.saturating_add(STALE_PRESENT_US))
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

/// The scene and state the last callback of the engine pass presented.
pub fn snapshot<'s>(world: &mut Autonomous<'s>) -> Result<Frame<'s>, WorldError> {
    let scene =
        world.presentation.frame.take().ok_or(WorldError::Contract("engine pass did not capture its presentation"))?;
    Ok(Frame {
        scene,
        interaction: interaction(&world.sim),
        updates: world.presentation.updates,
        state: world.presentation.state.take().unwrap_or_default(),
        real_us: 0,
        cut: std::mem::take(&mut world.cut),
        previous: None,
        canvas: world.overlays.viewport,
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
            let span = batch_of(speed);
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
    fn an_accelerated_window_catches_up_without_unbounded_control_delay() {
        assert_eq!(visible_callbacks(100, 2, 100, 2, false), 32);
        assert_eq!(visible_callbacks(10, 2, 100, 2, false), 10);
        assert_eq!(visible_callbacks(100, 2, 100, 2, true), 2, "capture keeps its pacing");
        assert_eq!(visible_callbacks(2, 2, 100, 2, false), 2, "a window on time keeps interpolation");
        assert_eq!(visible_callbacks(100, 1, 1, 2, false), 1, "normal speed keeps its pacing");
        assert_eq!(visible_callbacks(100, 100, 100, 0, false), 100, "non-interpolating passes are unchanged");
    }

    #[test]
    fn a_presenter_is_hidden_when_it_says_so_or_falls_silent_past_its_due_time() {
        // The pass clock stands at 10 s.
        let now = 10_000_000;
        assert!(!presentation_hidden(0, now), "a due time of 0 presents every pass");
        assert!(presentation_hidden(u64::MAX, now), "the presenter said nothing is shown");
        assert!(!presentation_hidden(10_100_000, now), "due in the future");
        assert!(!presentation_hidden(9_900_000, now), "100 ms late is a hiccup, not hidden");
        assert!(presentation_hidden(9_000_000, now), "a second past its due time and silent");
    }

    #[test]
    fn the_next_frame_is_the_due_time_until_it_is_built_and_then_one_interval_later_or_further_when_late() {
        assert_eq!(next_frame_us(1_000, false, 5_000, 50), 1_000, "not built yet");
        assert_eq!(next_frame_us(1_000, true, 1_010, 50), 1_050, "built, and the next is still ahead");
        assert_eq!(next_frame_us(100, true, 260, 50), 300, "late by whole intervals: 150, 200, 250 are past");
        assert_eq!(next_frame_us(100, true, 260, 0), 100, "no cap, no interval to add");
    }

    #[test]
    fn a_frame_is_built_at_the_update_that_ends_at_its_due_time() {
        assert_eq!(frame_target(0.0, 0, 50_000, 1.0), 2);
        assert_eq!(frame_target(0.0, 0, 50_000, 2.0), 5, "twice the speed, twice the updates in the same real time");
    }

    #[test]
    fn a_pass_prepares_a_frame_when_it_reaches_the_due_time_while_the_presenter_is_not_stale() {
        let due = 1_000_000;
        assert!(frame_due(5, 1, 1.0, due, true), "a capture prepares every frame");
        assert!(frame_due(5, 1, 1.0, 0, false), "a due time of 0 presents every pass");
        assert!(frame_due(990_000, 1, 1.0, due, false), "the pass ends after the due time");
        assert!(!frame_due(900_000, 1, 1.0, due, false), "the pass ends before the due time");
        assert!(!frame_due(due + STALE_PRESENT_US + 1, 1, 1.0, due, false), "the presenter is silent");
    }

    #[test]
    fn the_game_clock_never_rewinds_when_the_speed_changes() {
        let mut clock = GameClock::default();
        assert_eq!(clock.us(Duration::from_millis(10), 1.0), 10_000.0);
        assert_eq!(clock.us(Duration::from_millis(20), 2.0), 30_000.0);
        assert_eq!(clock.us(Duration::from_millis(20), 0.5), 30_000.0, "no real time passed");
        assert_eq!(clock.us(Duration::from_millis(30), 0.5), 35_000.0);
    }

    /// What a presenter that shows a frame every `interval_us` saw of one pass thread: the update count of each frame it
    /// showed, and how often the thread woke (every sleep ends in a wake, which runs the pass).
    struct Watched {
        shown: Vec<u64>,
        wakes: u32,
    }

    /// Real time in whole microseconds for `seconds`, at game speed `speed`: a presenter that shows the newest frame at its
    /// due time and re-arms one interval later, against a pass thread that follows [`Frames::plan`] (`cadence`) or
    /// per-update pacing, with the loop's own rules for what it prepares.
    fn watch(cadence: bool, interval_us: u64, speed: f64, seconds: u64) -> Watched {
        let span = (speed.floor() as u64).max(1);
        let (mut ticks, mut served, mut published) = (0_u64, 0_u64, 0_u64);
        let (mut real_us, mut due_us) = (0_u64, 3 * interval_us);
        let mut watched = Watched { shown: Vec::new(), wakes: 0 };
        let present = |watched: &mut Watched, due_us: &mut u64, published: u64, until: u64| {
            while *due_us <= until {
                watched.shown.push(published);
                *due_us += interval_us;
            }
        };
        while real_us < seconds * 1_000_000 {
            present(&mut watched, &mut due_us, published, real_us);
            let now = real_us as f64 * speed;
            let frames = Frames { interval_us, due_us, served, limit: 0 };
            let plan =
                if cadence { frames.plan(ticks, span, now, real_us, speed) } else { Plan::per_update(ticks, span) };
            let wait_us = wait_us(plan.target, 0, now, speed);
            if owed(ticks, now) < plan.span || wait_us > 0.0 {
                watched.wakes += 1;
                let slice = if plan.cadenced { MAX_FRAME_SLEEP } else { MAX_SLEEP };
                real_us += (wait_us.min(slice.as_micros() as f64).ceil() as u64).max(1);
                continue;
            }
            let callbacks = owed(ticks, now);
            ticks += callbacks;
            if real_us + (callbacks as f64 * TICK_US / speed) as u64 >= due_us {
                served = due_us;
                published = ticks;
            }
            real_us += 1;
        }
        watched
    }

    /// A presenter capped below the update rate gets the frames per-update pacing gives it, from a pass thread that wakes
    /// about once per frame instead of once per update. The default cap (60) and a cap about the update rate change
    /// nothing.
    #[test]
    fn a_pass_thread_wakes_for_the_frames_a_slower_presenter_shows_and_they_are_the_same_frames() {
        for (fps, speed) in [(30_u64, 1.0), (24, 1.0), (15, 1.0), (30, 2.0), (10, 0.5)] {
            let interval = 1_000_000 / fps;
            let (paced, cadenced) = (watch(false, interval, speed, 60), watch(true, interval, speed, 60));
            assert!(paced.shown.len() >= (60 * fps - 5) as usize, "{fps} fps: {} frames", paced.shown.len());
            // The frames are the ones per-update pacing shows: the cadence's is never more than one update older (the plan's
            // bound; rounding a due time to a microsecond puts the odd one that far apart). Above the original rate a
            // per-update pass is a batch of `floor(speed)` updates, which the cadence's pass does not line up with, so every
            // frame may differ there.
            let tolerance = speed.ceil() as u64;
            let (frames, differing) =
                (cadenced.shown.len().min(paced.shown.len()), cadenced.shown.iter().zip(&paced.shown));
            let older = differing.clone().position(|(a, b)| a + tolerance < *b);
            assert_eq!(
                older.map(|at| (at, cadenced.shown[at], paced.shown[at])),
                None,
                "{fps} fps at speed {speed}: the cadence showed an older frame than per-update pacing (index, cadence, per-update)"
            );
            let changed = differing.filter(|(a, b)| a != b).count();
            assert!(
                speed != 1.0 || changed * 50 <= frames,
                "{fps} fps at speed {speed}: {changed} of {frames} frames differ"
            );
            assert!(
                cadenced.shown.len().abs_diff(paced.shown.len()) <= 1,
                "{fps} fps at speed {speed}: {} frames against {}: one may fall at the end of the run",
                cadenced.shown.len(),
                paced.shown.len()
            );
            let per_frame = f64::from(cadenced.wakes) / paced.shown.len() as f64;
            assert!(per_frame <= 1.5, "{fps} fps at speed {speed}: {per_frame:.2} wakes per frame");
            assert!(
                f64::from(cadenced.wakes) < 0.75 * f64::from(paced.wakes),
                "{fps} fps at speed {speed}: {} wakes against {} per-update",
                cadenced.wakes,
                paced.wakes
            );
        }
    }

    #[test]
    fn the_default_cap_and_an_uncapped_or_hidden_presenter_keep_per_update_pacing() {
        let per_update = Plan::per_update(10, 1);
        for interval_us in [0, 16_666, 16_667, 20_000] {
            let frames = Frames { interval_us, due_us: 500_000, served: 0, limit: 0 };
            assert_eq!(frames.plan(10, 1, 10.0 * TICK_US, 170_000, 1.0), per_update, "interval {interval_us}");
        }
        let hidden = Frames { interval_us: 33_333, due_us: u64::MAX, served: 0, limit: 0 };
        assert_eq!(hidden.plan(10, 1, 10.0 * TICK_US, 170_000, 1.0), per_update);
        // Half the update rate is cadenced, and the plan never asks for fewer updates than per-update pacing.
        let slow = Frames { interval_us: 33_333, due_us: 500_000, served: 0, limit: 0 };
        assert!(slow.plan(10, 1, 10.0 * TICK_US, 170_000, 1.0).target > per_update.target);
    }

    #[test]
    fn a_window_with_a_cap_below_the_update_rate_passes_once_per_frame_within_what_a_blend_may_span() {
        let window = |limit| Frames { interval_us: 33_333, due_us: 0, served: 0, limit };
        assert_eq!(window(0).plan(10, 1, 0.0, 0, 1.0).span, 2, "30 frames a second is two updates");
        assert_eq!(window(2).plan(10, 1, 0.0, 0, 1.0).span, 2);
        let slow = Frames { interval_us: 100_000, due_us: 0, served: 0, limit: 2 };
        assert_eq!(slow.plan(10, 1, 0.0, 0, 1.0).span, 2, "six updates a frame still publish within a blend");
        assert_eq!(slow.plan(10, 3, 0.0, 0, 3.0).span, 3, "a batch is never shortened");
    }

    /// A directed window nobody sees is as silent as any game: a cue raised while it is hidden is dropped.
    #[cfg(feature = "audio")]
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_hidden_directed_window_is_silent() {
        use std::{num::NonZeroU32, sync::mpsc};

        use openosaka_audio::{Audio, VoicePolicy};
        use openosaka_testkit::Scratch;

        use crate::world::input::CameraPointer;
        use crate::world::shared::MenuCommand;
        use crate::world::tests::{content, real_spec};
        use crate::world::with_world;

        /// Raises one cue on its first call and reports how many voices play.
        struct Cue(mpsc::Sender<usize>);

        impl Director for Cue {
            fn direct(&mut self, session: &mut Session<'_>) -> Result<Option<NonZeroU32>, DirectorError> {
                let world = session.world_mut();
                world.apply_menu(MenuCommand::Cue("kettei")).map_err(|error| DirectorError::new(error.to_string()))?;
                let playing = world.audio.engine.as_ref().map_or(0, Audio::playing);
                self.0.send(playing).map_err(|error| DirectorError::new(error.to_string()))?;
                Ok(None)
            }
        }

        let members = openosaka_audio::load_content_members(content()).expect("the content has its sound members");
        let engine = Audio::open_virtual(100, VoicePolicy::ReplacePrimary, members).expect("a virtual engine opens");
        let scratch = Scratch::new("audio-directed");
        let pointer = CameraPointer::default();
        with_world::<_, WorldError>(real_spec(&scratch, &pointer, false), |input| {
            let (assets, mods) = (input.assets, input.mods());
            let mut world = input.build()?;
            world.audio.engine = Some(engine);
            world.audio.mute_when_hidden = true;
            let mut session = Session::adopt(world, assets, mods);
            let shared = Shared::new(false);
            shared.set_present_due_us(u64::MAX);
            let (send, heard) = mpsc::channel();
            // The first published frame ends the run.
            let wake = |event| !matches!(event, Wake::Pass);
            drive_directed(&mut session, Box::new(Cue(send)), &shared, &wake, Instant::now())?;
            assert_eq!(heard.try_recv(), Ok(0), "the cue of a hidden window played");
            Ok(())
        })
        .expect("the run completes");
    }
}
