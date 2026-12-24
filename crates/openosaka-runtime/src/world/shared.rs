use std::{
    collections::VecDeque,
    fmt,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use openosaka_config::{Settings, reload::Change};
use openosaka_scene::scene::{PreparedScene, Reprojection};

use super::autonomous::Autonomous;
use super::error::WorldError;
use super::lock;
use super::passes::Interaction;
use super::reload::Applied;
use crate::saves::OwnedItems;

/// One published frame: the prepared scene of an engine pass's last callback with what a frontend needs to present it.
pub struct Frame<'s> {
    /// Draw data of the last callback of the engine pass.
    pub scene: PreparedScene<'s, 's>,
    /// What the simulation state means for the pointer.
    pub interaction: Interaction,
    /// Update count of the last callback of this engine pass (the presented state).
    pub updates: u64,
    /// State line at `updates` when a capture is requested; empty otherwise.
    pub state: String,
    /// Publication time in microseconds on the pass thread's clock (modern pacing; `0` otherwise): the presenter
    /// spreads the move from the previous frame over the time between the two.
    pub real_us: u64,
    /// The state jumped since the previous frame (pose reset, room gate, camera override): never blend into it.
    pub cut: bool,
    /// The frame published just before this one that the presenter never took (the mailbox keeps the newest two):
    /// with `publish_span` set, the real state at most [`MAX_BLEND_TICKS`] ticks earlier, to blend from.
    pub previous: Option<PreviousFrame<'s>>,
    /// The canvas in pixels the scene is projected for. A presenter draws the frame into a content rectangle of this
    /// canvas, so a frame and its presenter agree even when a canvas change reaches them in a different order.
    pub canvas: (u32, u32),
}

/// A canvas change for a frame that is already out of the mailbox: its new projection and canvas.
#[derive(Debug)]
pub struct CanvasMove {
    reprojection: Reprojection,
    canvas: (u32, u32),
}

impl CanvasMove {
    pub(super) const fn new(reprojection: Reprojection, canvas: (u32, u32)) -> Self {
        Self { reprojection, canvas }
    }

    /// Projects `frame` for the new canvas and records it as the frame's own.
    pub fn apply(&self, frame: &mut Frame<'_>) {
        frame.scene.reproject(&self.reprojection);
        frame.canvas = self.canvas;
    }
}

/// What the presenter blends from: a published scene and when/at which update it was published.
pub struct PreviousFrame<'s> {
    /// Draw data of the earlier frame.
    pub scene: PreparedScene<'s, 's>,
    /// Publication time of the earlier frame, microseconds on the pass thread's clock.
    pub real_us: u64,
    /// Update count of the earlier frame.
    pub updates: u64,
    /// Canvas the earlier scene is projected for: a blend never crosses a canvas change.
    pub canvas: (u32, u32),
}

/// Largest span, in game updates, a presented blend may cover. Two skin palettes mixed independently miss the
/// arc their bones follow by about the square of the turn between them, so a wider gap deforms the body: a pass
/// publishes at least this often and the presenter never blends across more.
pub const MAX_BLEND_TICKS: u64 = 2;

/// Verified menu actions applied by the world owner (`menu` setters `0045a500..0045a750`, helper `457fa0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    /// `CameraMode` setter `0045a700`: Automatic camera enabled.
    Camera(bool),
    /// `HirahiraMode` setter `0045a750`: off re-runs `changeCloth` at once.
    Hirahira(bool),
    /// `SoundMode` setter `0045a6c0` (`SetEnabled`): off stops every voice.
    Sound(bool),
    /// A menu sound cue (`open`, `cancel`, `kettei`), audible while the game is paused.
    Cue(&'static str),
    /// Feedback from the OpenOsaka interface, mixed separately from the game's own cues.
    InterfaceCue(&'static str),
    /// `WindowConfig` setter: rebuilds the canvas viewport (projection aspect, UI viewport, shop roots).
    Resolution(u8),
    /// `WindowMode` 0 (`Window&Clip`) on/off: the square clipped canvas of the current `WindowConfig`.
    Clip(bool),
}

/// Values the menu shows, read at a pause boundary: yen and the completion percent as the game prints it
/// (`0044da30` ratio times 100, two decimals), and the time of the game day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuValues {
    /// Yen balance.
    pub balance: u32,
    /// Completion percent, `0.0..=100.0`.
    pub progress: f32,
    /// Seconds of the game day, `0.0..` [`DAY_SECONDS`](openosaka_sim::original::DAY_SECONDS).
    pub day_seconds: f32,
}

/// Why [`Shared::send_command`] refused a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandQueueError {
    /// The finite queue is full.
    Full,
    /// The pass thread panicked while holding the queue.
    Poisoned,
}

impl fmt::Display for CommandQueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full => "menu command queue is full",
            Self::Poisoned => "menu command queue poisoned",
        })
    }
}

impl std::error::Error for CommandQueueError {}

/// Messages from the pass thread to the event loop.
#[derive(Debug)]
pub enum Wake {
    /// A pass published a frame, or ran for a hidden presenter or a capture; present the newest frame. A shown
    /// presenter hears nothing of a pass that built none.
    Pass,
    /// The pass thread applied a pause request.
    PauseApplied {
        /// Id [`Shared::request_pause`] returned for it.
        request: u64,
        /// The pause state now in force.
        paused: bool,
    },
    /// A queued menu command was applied by the pass thread; `error` is its visible failure.
    CommandApplied {
        /// Id [`Shared::send_command`] returned for it.
        id: u64,
        /// The visible failure; `None` when the command applied.
        error: Option<String>,
    },
    /// Live settings accepted by the world, for frontends to reflect without writing the file.
    SettingsApplied(Applied),
    /// The pass thread stopped with this error.
    Failed(String),
}

/// State shared by the event loop and the pass thread: the mailbox of published frames (the newest, and the one it
/// replaced as its [`Frame::previous`]: the presenter skips stale frames but can still blend from the last), the
/// presented count and the stop flags.
///
/// The control lock is taken in one of two ways. The pass thread's own paths (`apply_pause`) report a
/// poisoned lock as [`WorldError::Poisoned`], [`Shared::send_command`] and [`Shared::menu_values`] report it to the
/// event loop, and the paths that only wake or stop the thread (`wake_pass`, `idle`, `wait_for_stop`, `finish`) take the
/// guard anyway: a panic elsewhere must never keep the pass thread from being woken or stopped.
pub struct Shared<'s> {
    slot: Mutex<Option<Frame<'s>>>,
    /// Frames the frontend presented so far; the frontend increments it and the pass thread reports it.
    pub presented: AtomicU64,
    /// Set by [`Shared::finish`]: the pass thread leaves its loop.
    pub stop: AtomicBool,
    /// Game speed multiplier in thousandths (modern pacing only); `1000` = original rate.
    speed_milli: AtomicU32,
    /// An audio device failed to open after a file edit, so the next save may retry it.
    pub(super) retry_sound: AtomicBool,
    /// Target publication span for interpolation (`0` = no interpolation bound).
    pub(super) publish_span: AtomicU32,
    /// The frontend ended with an error: the pass thread skips the shutdown save.
    pub(super) fatal: AtomicBool,
    /// Microseconds on the pass clock of the next presentation: see [`Shared::set_present_due_us`].
    present_due_us: AtomicU64,
    /// Microseconds between two frames the presenter shows at most (its frame cap): see [`Shared::set_present_interval`].
    /// `0` = no cap.
    present_interval_us: AtomicU64,
    /// The presenter asks for silence: see [`Shared::set_muted`].
    muted: AtomicBool,
    /// The pass thread sleeps in [`Shared::idle`] as a hidden-presentation sleep: a presenter that shows again must wake it.
    hidden_waiting: AtomicBool,
    /// What the event loop and the pass thread hand each other: pause requests, menu commands and the menu values.
    control: Mutex<PauseControl>,
    /// Signalled when `control` changes or the stop flag is set.
    changed: Condvar,
    /// The newest reprojection not yet applied to a frame: see [`Shared::take_reprojection`].
    reprojection: Mutex<Option<CanvasMove>>,
}

/// The control state both threads read and write under [`Shared::control`].
struct PauseControl {
    /// The pause state the newest request asked for.
    desired: bool,
    /// The pause state the pass thread applied last; `None` before the first request is applied.
    applied: Option<bool>,
    /// Id of the newest pause request (wrapping: ids only need to differ from the one before).
    request: u64,
    /// Id of the newest request the pass thread applied; a pending request is one that differs from `request`.
    applied_request: Option<u64>,
    /// Inputs waiting for the pass thread, in arrival order.
    commands: VecDeque<ControlCommand>,
    /// Id of the newest command (wrapping like `request`).
    next_command: u64,
    /// The menu values as of the last pause or command the pass thread applied.
    values: Option<MenuValues>,
    /// The items of the save that plays as of the last pause the pass thread applied.
    items: Option<OwnedItems>,
    /// The progression of the save that plays, encoded as of the last pause the pass thread applied.
    image: Option<Vec<u8>>,
}

enum ControlCommand {
    Menu(u64, MenuCommand),
    Settings(Applied),
}

/// Largest number of unapplied menu commands; the menu sends at most one per click.
const MAX_COMMANDS: usize = 8;
/// [`Shared::speed_milli`] value of the original game speed.
pub(super) const ORIGINAL_SPEED_MILLI: u32 = openosaka_config::MILLI;

impl<'s> Shared<'s> {
    /// An empty mailbox; the pass thread starts paused when `initially_paused`.
    pub fn new(initially_paused: bool) -> Self {
        Self {
            slot: Mutex::new(None),
            presented: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            speed_milli: AtomicU32::new(ORIGINAL_SPEED_MILLI),
            retry_sound: AtomicBool::new(false),
            publish_span: AtomicU32::new(0),
            fatal: AtomicBool::new(false),
            present_due_us: AtomicU64::new(0),
            present_interval_us: AtomicU64::new(0),
            muted: AtomicBool::new(false),
            hidden_waiting: AtomicBool::new(false),
            control: Mutex::new(PauseControl {
                desired: initially_paused,
                applied: None,
                request: 0,
                applied_request: None,
                commands: VecDeque::new(),
                next_command: 0,
                values: None,
                items: None,
                image: None,
            }),
            changed: Condvar::new(),
            reprojection: Mutex::new(None),
        }
    }

    /// The control lock for the pass thread's own paths: a poisoned lock is an error.
    fn control_guard(&self) -> Result<MutexGuard<'_, PauseControl>, WorldError> {
        self.control.lock().map_err(|_| WorldError::Poisoned("pause control"))
    }

    /// The control lock for the paths that wake or stop the pass thread: poison is ignored.
    fn control_unpoisoned(&self) -> MutexGuard<'_, PauseControl> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the game speed multiplier in thousandths (`0` is treated as `1`: a stopped clock is a pause, not a speed);
    /// the pass thread applies it at its next pass. A sleeping pass thread wakes to recompute its deadline at the new
    /// speed.
    pub fn set_speed_milli(&self, milli: u32) {
        self.speed_milli.store(milli.max(1), Ordering::Relaxed);
        self.wake_pass();
    }

    /// When the presenter next shows a frame, in microseconds since the pass clock: the pass thread builds a
    /// frame only for the pass that ends near it. `0` = every pass (the window default); `u64::MAX` = nothing
    /// will be presented. A pass thread that sleeps out hidden time (see `HIDDEN_BATCH` in `passes`) wakes at once to
    /// look at the new value, so showing again never waits for that sleep to end.
    pub fn set_present_due_us(&self, us: u64) {
        // Sequentially consistent with the flag the sleeper sets before it reads this value: one of the two sees the other.
        self.present_due_us.store(us, Ordering::SeqCst);
        if self.hidden_waiting.load(Ordering::SeqCst) {
            self.wake_pass();
        }
    }

    /// The presenter's frame cap: it shows a frame at most every `interval` (`None` = no cap). A pass thread with
    /// nothing to play and a cap slower than the update rate wakes once per frame the presenter shows instead of once
    /// per update (see `CADENCE_MIN_RATIO` in `passes`); the updates in between run in the same pass.
    pub fn set_present_interval(&self, interval: Option<Duration>) {
        let us = interval.map_or(0, |interval| u64::try_from(interval.as_micros()).unwrap_or(u64::MAX));
        self.present_interval_us.store(us, Ordering::Relaxed);
    }

    /// The presenter asks the pass thread to silence the game, or to let it be heard again, whether or not it is shown.
    pub fn set_muted(&self, muted: bool) {
        if self.muted.swap(muted, Ordering::AcqRel) != muted {
            self.wake_pass();
        }
    }

    pub(super) fn muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    /// The value last given to [`Shared::set_present_interval`], in microseconds.
    pub(super) fn present_interval_us(&self) -> u64 {
        self.present_interval_us.load(Ordering::Relaxed)
    }

    /// The value last given to [`Shared::set_present_due_us`].
    pub(super) fn present_due_us(&self) -> u64 {
        self.present_due_us.load(Ordering::SeqCst)
    }

    /// Wakes the pass thread if it sleeps in [`Shared::idle`]. Taking the lock orders this after the sleeper's check.
    fn wake_pass(&self) {
        let _control = self.control_unpoisoned();
        self.changed.notify_all();
    }

    /// Sleeps the pass thread for `timeout`, or until it has something to act on: the stop flag, a queued menu command,
    /// a pause request, a new speed, or `unchanged` turning false (it is evaluated under the lock; a presenter's
    /// [`Shared::set_present_due_us`] wakes the sleeper only when `hidden`). Returns early or on time: the caller
    /// looks at the clock and decides.
    pub(super) fn idle(&self, timeout: Duration, hidden: bool, unchanged: impl Fn() -> bool) {
        let control = self.control_unpoisoned();
        self.hidden_waiting.store(hidden, Ordering::SeqCst);
        drop(
            self.changed
                .wait_timeout_while(control, timeout, |control| {
                    !self.stop.load(Ordering::Acquire)
                        && control.commands.is_empty()
                        && control.applied_request == Some(control.request)
                        && unchanged()
                })
                .unwrap_or_else(PoisonError::into_inner),
        );
        self.hidden_waiting.store(false, Ordering::SeqCst);
    }

    /// Blocks until [`Shared::stop`] is set. [`Shared::finish`] sets it under the control lock and signals, so a wait that
    /// checked the flag under the same lock cannot miss it.
    pub(super) fn wait_for_stop(&self) {
        let mut control = self.control_unpoisoned();
        while !self.stop.load(Ordering::Acquire) {
            control = self.changed.wait(control).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Game speed multiplier in thousandths (`1000` = original rate).
    pub fn speed_milli(&self) -> u32 {
        self.speed_milli.load(Ordering::Relaxed)
    }

    /// The newest reprojection not applied to a mailbox frame: apply it to the frame the frontend is showing.
    pub fn take_reprojection(&self) -> Option<CanvasMove> {
        lock(&self.reprojection, "reprojection slot").take()
    }

    /// Asks the pass thread to pause or resume at its next pass boundary; returns the request id that its
    /// [`Wake::PauseApplied`] acknowledges.
    pub fn request_pause(&self, paused: bool) -> u64 {
        let mut control = lock(&self.control, "pause control");
        control.request = control.request.wrapping_add(1);
        control.desired = paused;
        let request = control.request;
        self.changed.notify_all();
        request
    }

    /// Queues one menu command for the pass thread (applied at its next pass boundary, also while paused) and
    /// returns its id; the result arrives as [`Wake::CommandApplied`]. Refuses when the finite queue is full.
    pub fn send_command(&self, command: MenuCommand) -> Result<u64, CommandQueueError> {
        let mut control = self.control.lock().map_err(|_| CommandQueueError::Poisoned)?;
        if control.commands.len() >= MAX_COMMANDS {
            return Err(CommandQueueError::Full);
        }
        control.next_command = control.next_command.wrapping_add(1);
        let id = control.next_command;
        control.commands.push_back(ControlCommand::Menu(id, command));
        self.changed.notify_all();
        Ok(id)
    }

    /// Apply changed settings on the pass thread, even while paused. Consecutive unread edits coalesce.
    pub fn send_settings(&self, settings: Settings, changes: Vec<Change>) -> Result<(), CommandQueueError> {
        if changes.is_empty() {
            return Ok(());
        }
        let mut control = self.control.lock().map_err(|_| CommandQueueError::Poisoned)?;
        if let Some(ControlCommand::Settings(pending)) = control.commands.back_mut() {
            *pending.settings = settings;
            for change in changes {
                if let Some(previous) = pending.changes.iter_mut().find(|value| value.name == change.name) {
                    previous.supersede(change);
                } else {
                    pending.changes.push(change);
                }
            }
        } else {
            // Reserve one slot for the newest file edit even when the menu queue is full.
            control.commands.push_back(ControlCommand::Settings(Applied { settings: Box::new(settings), changes }));
        }
        self.changed.notify_all();
        Ok(())
    }

    /// Balance and completion as of the pause or command last applied by the pass thread.
    pub fn menu_values(&self) -> Option<MenuValues> {
        self.control.lock().ok().and_then(|control| control.values)
    }

    /// The items the save owns as of the pause last applied by the pass thread.
    pub fn owned_items(&self) -> Option<OwnedItems> {
        self.control.lock().ok().and_then(|control| control.items.clone())
    }

    /// The progression of the save that plays as of the pause last applied by the pass thread, as a native save image:
    /// what the file will hold at the next save, which the file does not hold yet. `None` before a pause and while the
    /// simulation has nothing to save.
    pub fn progress_image(&self) -> Option<Vec<u8>> {
        self.control.lock().ok().and_then(|control| control.image.clone())
    }

    /// Applies queued menu commands and the newest pause request at a pass boundary. `Ok(Some(resumed))`: the
    /// loop may run a pass (`resumed` = a pause just ended, rebase the limiter); `Ok(None)`: the frontend is gone.
    pub(super) fn apply_pause(
        &self,
        world: &mut Autonomous<'s>,
        wake: &(dyn Fn(Wake) -> bool + Sync),
    ) -> Result<Option<bool>, WorldError> {
        let mut resumed = false;
        let mut control = self.control_guard()?;
        loop {
            if self.stop.load(Ordering::Acquire) {
                return Ok(Some(resumed));
            }
            if let Some(command) = control.commands.pop_front() {
                drop(control);
                let event = match command {
                    ControlCommand::Menu(id, command) => {
                        let result = self.apply_command(world, command);
                        self.control_guard()?.values = Some(world.menu_values());
                        Some(Wake::CommandApplied { id, error: result.err().map(|error| error.to_string()) })
                    }
                    // The frontend waits for this answer even when nothing took effect: it holds later edits and
                    // menu controls back until it arrives.
                    ControlCommand::Settings(pending) => {
                        Some(Wake::SettingsApplied(self.apply_settings(world, pending)))
                    }
                };
                if let Some(event) = event
                    && !wake(event)
                {
                    return Ok(None);
                }
                control = self.control_guard()?;
                continue;
            }
            if control.applied_request != Some(control.request) {
                let (paused, request, was_paused) = (control.desired, control.request, control.applied == Some(true));
                // The audio device, the pointer and the journal are touched without the lock: the event loop takes it
                // for every request, command and frame.
                drop(control);
                #[cfg(feature = "audio")]
                world.set_audio_paused(paused);
                world.pointer.drain();
                world.journal_paused(paused);
                let values = world.menu_values();
                let items = paused.then(|| world.owned_items());
                let image = paused.then(|| world.progress_image()).flatten();
                control = self.control_guard()?;
                resumed |= !paused && was_paused;
                control.applied = Some(paused);
                control.applied_request = Some(request);
                control.values = Some(values);
                control.items = items;
                control.image = image;
                drop(control);
                if !wake(Wake::PauseApplied { request, paused }) {
                    return Ok(None);
                }
                // Acknowledgement delivery can synchronously enqueue another request.
                // Reconcile it before allowing another pass or waiting on the Condvar.
                control = self.control_guard()?;
                continue;
            }
            if !control.desired {
                return Ok(Some(resumed));
            }
            control = self.wait_paused(control, || world.settle_audio())?;
        }
    }

    /// Applies one menu command on the pass thread and journals it. A canvas change also reprojects the shown frame,
    /// which was projected for the old canvas aspect: a frame still in the mailbox gets the reprojection at once, and
    /// one the frontend already took gets it through [`Shared::take_reprojection`].
    fn apply_command(&self, world: &mut Autonomous<'s>, command: MenuCommand) -> Result<(), WorldError> {
        world.apply_menu(command)?;
        world.journal_menu(command);
        if matches!(command, MenuCommand::Resolution(_) | MenuCommand::Clip(_)) {
            self.reproject(world)?;
        }
        Ok(())
    }

    /// Hands the frame shown, which was projected for the previous canvas, the projection of the current one.
    pub(super) fn reproject(&self, world: &mut Autonomous<'s>) -> Result<(), WorldError> {
        let to = world.canvas_move()?;
        let mut slot = lock(&self.slot, "frame mailbox");
        match slot.as_mut() {
            Some(frame) => to.apply(frame),
            None => *lock(&self.reprojection, "reprojection slot") = Some(to),
        }
        Ok(())
    }

    /// One wait of a paused pass thread. The audio engine still has a stream to pause and a device to close while the
    /// game is paused, so `settle` runs first (without the lock: it works on a device); its answer is how long from now
    /// it wants to be called again, `None` for not before a voice starts. The thread then sleeps until something wakes
    /// it (a request, a command, the stop, a speed change) or that time is up, so it wakes only when there is something to
    /// do. What arrived while `settle` ran is not slept through: the guard comes back at once.
    fn wait_paused<'a>(
        &'a self,
        control: MutexGuard<'a, PauseControl>,
        settle: impl FnOnce() -> Option<Duration>,
    ) -> Result<MutexGuard<'a, PauseControl>, WorldError> {
        drop(control);
        let due = settle();
        let control = self.control_guard()?;
        if self.stop.load(Ordering::Acquire)
            || !control.commands.is_empty()
            || control.applied_request != Some(control.request)
        {
            return Ok(control);
        }
        Ok(match due {
            Some(due) => self.changed.wait_timeout(control, due).map_err(|_| WorldError::Poisoned("pause control"))?.0,
            None => self.changed.wait(control).map_err(|_| WorldError::Poisoned("pause control"))?,
        })
    }

    /// Sets the normal update span of frames prepared for interpolation (`0` = no interpolation bound).
    /// Accelerated catch-up may publish frames farther apart; the presenter does not blend across that gap.
    pub fn set_publish_span(&self, ticks: u32) {
        self.publish_span.store(ticks, Ordering::Relaxed);
    }

    /// Stores `frame`; a frame still waiting in the mailbox becomes its `previous`. `frame.cut` already describes
    /// exactly that pair.
    pub fn publish(&self, mut frame: Frame<'s>) {
        let mut slot = lock(&self.slot, "frame mailbox");
        let dropped = slot.take().and_then(|mut old| {
            frame.previous = Some(PreviousFrame {
                scene: old.scene,
                real_us: old.real_us,
                updates: old.updates,
                canvas: old.canvas,
            });
            old.previous.take()
        });
        *slot = Some(frame);
        drop(slot);
        drop(dropped);
    }

    /// Takes the newest published frame, leaving the mailbox empty.
    pub fn take(&self) -> Option<Frame<'s>> {
        lock(&self.slot, "frame mailbox").take()
    }

    /// Called once when the frontend loop has ended: stops the pass thread, which then either saves
    /// (normal end) or skips the save (`fatal`).
    pub fn finish(&self, fatal: bool) {
        let _control = self.control_unpoisoned();
        self.fatal.store(fatal, Ordering::Release);
        self.stop.store(true, Ordering::Release);
        self.changed.notify_all();
    }
}

/// Declared first in a frontend's `thread::scope` closure: if the loop panics, the unwind marks the end
/// fatal (no save) before the scope joins the pass thread, which would otherwise wait for `finish` forever.
pub struct FinishOnUnwind<'a, 's>(pub &'a Shared<'s>);

impl Drop for FinishOnUnwind<'_, '_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.finish(true);
        }
    }
}

/// Joins the pass thread after the frontend loop returned and combines both outcomes: a frontend error
/// (including a pass failure announced through [`Wake::Failed`]) wins and skips the shutdown save; otherwise
/// the pass thread's own result, including a failed shutdown save, is returned. Panics propagate.
pub fn end_passes<E: From<WorldError>>(
    shared: &Shared<'_>,
    pass: thread::ScopedJoinHandle<'_, Result<(), WorldError>>,
    frontend: Result<(), E>,
) -> Result<(), E> {
    shared.finish(frontend.is_err());
    let passed = pass.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    frontend?;
    passed.map_err(E::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    /// A sleep nothing may end by itself within the test.
    const LONG: Duration = Duration::from_secs(30);
    /// What ends a sleep must do it far sooner than [`LONG`], even on a loaded machine.
    const PROMPT: Duration = Duration::from_secs(10);
    /// How long the sleep of a test that nothing ends lasts.
    const LATER: Duration = Duration::from_millis(100);

    /// Waits until the sleeper has entered its wait (it sets `entered` under the control lock, so the act that follows
    /// cannot slip in before the sleep begins). Polls with a deadline; never sleeps a fixed time.
    fn until_entered(entered: &AtomicBool) {
        let started = Instant::now();
        while !entered.load(Ordering::Acquire) {
            assert!(started.elapsed() < PROMPT, "the sleeper never began to wait");
            thread::yield_now();
        }
    }

    /// A mailbox in the state the pass thread sleeps in: the initial pause state applied, nothing queued.
    fn ready() -> Shared<'static> {
        let shared = Shared::new(false);
        let mut control = lock(&shared.control, "pause control");
        control.applied = Some(false);
        control.applied_request = Some(control.request);
        drop(control);
        shared
    }

    /// How long the pass thread's `idle(timeout, hidden, unchanged)` lasted while `act` ran on another thread once the
    /// sleeper had begun to wait.
    fn slept(
        shared: &Shared<'_>,
        timeout: Duration,
        hidden: bool,
        unchanged: impl Fn() -> bool,
        act: impl FnOnce() + Send,
    ) -> Duration {
        let entered = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                until_entered(&entered);
                act();
            });
            let started = Instant::now();
            shared.idle(timeout, hidden, || {
                entered.store(true, Ordering::Release);
                unchanged()
            });
            started.elapsed()
        })
    }

    #[test]
    fn showing_again_wakes_a_hidden_sleep_at_once() {
        let shared = ready();
        shared.set_present_due_us(u64::MAX);
        let asleep =
            slept(&shared, LONG, true, || shared.present_due_us() == u64::MAX, || shared.set_present_due_us(0));
        assert!(asleep < PROMPT, "a show did not wake the sleep: {asleep:?}");
    }

    #[test]
    fn a_due_time_that_still_hides_does_not_end_a_hidden_sleep() {
        let shared = ready();
        shared.set_present_due_us(u64::MAX);
        let timeout = 3 * LATER;
        let asleep = slept(
            &shared,
            timeout,
            true,
            || shared.present_due_us() == u64::MAX,
            || {
                shared.set_present_due_us(u64::MAX);
            },
        );
        assert!(asleep >= timeout, "the sleep ended early: {asleep:?}");
    }

    #[test]
    fn a_visible_sleep_ignores_the_presenter() {
        let shared = ready();
        let timeout = 3 * LATER;
        let asleep = slept(&shared, timeout, false, || true, || shared.set_present_due_us(7));
        assert!(asleep >= timeout, "the sleep ended early: {asleep:?}");
    }

    #[test]
    fn stop_a_pause_a_command_and_a_new_speed_end_a_sleep() {
        type Act = fn(&Shared<'_>);
        let acts: [(&str, Act); 4] = [
            ("stop", |shared| shared.finish(false)),
            ("pause", |shared| {
                shared.request_pause(true);
            }),
            ("command", |shared| {
                let _ = shared.send_command(MenuCommand::Camera(true));
            }),
            ("speed", |shared| shared.set_speed_milli(2000)),
        ];
        for hidden in [false, true] {
            for (name, act) in acts {
                let shared = ready();
                let speed = shared.speed_milli();
                let asleep = slept(&shared, LONG, hidden, || shared.speed_milli() == speed, || act(&shared));
                assert!(asleep < PROMPT, "{name} did not end the sleep (hidden {hidden}): {asleep:?}");
            }
        }
    }

    /// How long a paused pass thread's `wait_paused` lasted: `settle` is what the audio engine would answer, and `act`
    /// runs on another thread once `settle` has begun.
    fn waited(shared: &Shared<'_>, settle: impl FnOnce() -> Option<Duration>, act: impl FnOnce() + Send) -> Duration {
        let entered = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                until_entered(&entered);
                act();
            });
            let started = Instant::now();
            let control = lock(&shared.control, "pause control");
            let settle = || {
                entered.store(true, Ordering::Release);
                settle()
            };
            drop(shared.wait_paused(control, settle).expect("the lock is not poisoned"));
            started.elapsed()
        })
    }

    #[test]
    fn a_paused_wait_returns_when_the_engine_requests_a_timeout() {
        let shared = ready();
        let calls = std::cell::Cell::new(0);
        let started = Instant::now();
        let control = lock(&shared.control, "pause control");
        drop(
            shared
                .wait_paused(control, || {
                    calls.set(calls.get() + 1);
                    Some(3 * LATER)
                })
                .expect("the lock is not poisoned"),
        );
        // Condvar waits may return spuriously or just before the deadline; the caller rechecks the state.
        assert!(started.elapsed() < PROMPT, "the timed wait did not return");
        assert_eq!(calls.get(), 1, "the engine is asked once per wait");
    }

    #[test]
    fn a_paused_wait_with_nothing_due_sleeps_until_something_wakes_it() {
        let shared = ready();
        let acted = AtomicBool::new(false);
        let waited = waited(
            &shared,
            || None,
            || {
                acted.store(true, Ordering::Release);
                shared.request_pause(true);
            },
        );
        assert!(acted.load(Ordering::Acquire), "the wait ended before anything woke it: {waited:?}");
        assert!(waited < PROMPT, "{waited:?}");
    }

    #[test]
    fn a_request_that_arrives_while_the_engine_settles_is_not_slept_through() {
        let shared = ready();
        let waited = waited(
            &shared,
            || {
                shared.request_pause(true);
                Some(LONG)
            },
            || {},
        );
        assert!(waited < PROMPT, "the wait came back at once: {waited:?}");
    }

    /// A world over the ending run's profile, the pass thread's pause protocol applied to it.
    fn with_ending_world<R>(
        name: &str,
        run: impl FnOnce(&mut crate::world::Autonomous<'_>) -> Result<R, WorldError>,
    ) -> R {
        let scratch = openosaka_testkit::Scratch::new(name);
        let pointer = crate::world::CameraPointer::default();
        let spec = crate::world::tests::ending_spec(
            &pointer,
            crate::world::tests::seeded(scratch.dir(), &crate::world::tests::ending_image()),
        );
        crate::world::with_world::<_, WorldError>(spec, |input| run(&mut input.build()?)).unwrap()
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn cold_frame_and_acknowledged_pause_do_not_advance_the_world() {
        use crate::world::diagnostics::state_line;
        with_ending_world("cold-frame", |world| {
            let before = state_line(&world.sim);
            let frame = world.initial_frame()?;
            assert_eq!(frame.updates, 0);
            assert!(!frame.scene.draws.is_empty());
            assert_eq!(state_line(&world.sim), before);
            let shared = Shared::new(true);
            let seen = std::sync::Mutex::new(Vec::new());
            let wake = |event| {
                if let Wake::PauseApplied { request, paused } = event {
                    seen.lock().unwrap().push((request, paused));
                    if paused {
                        shared.request_pause(false);
                    }
                }
                true
            };
            assert_eq!(shared.apply_pause(world, &wake)?, Some(true));
            assert_eq!(*seen.lock().unwrap(), vec![(0, true), (1, false)]);
            assert_eq!(state_line(&world.sim), before);
            world.pass(1, false)?;
            shared.request_pause(true);
            let finish = |event| {
                if matches!(event, Wake::PauseApplied { paused: true, .. }) {
                    shared.finish(true);
                }
                true
            };
            assert_eq!(shared.apply_pause(world, &finish)?, Some(false));
            assert!(shared.fatal.load(Ordering::Acquire));
            Ok(())
        });
    }

    /// A paused pass thread still applies queued menu commands, answers each with its own result (a headless world has
    /// no audio engine, so Sound fails visibly), publishes the balance and completion, and advances nothing.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn paused_worker_applies_menu_commands_and_reports_values() {
        use crate::world::diagnostics::state_line;
        with_ending_world("paused-worker", |world| {
            let before = state_line(&world.sim);
            let shared = Shared::new(true);
            let camera = shared.send_command(MenuCommand::Camera(false)).unwrap();
            let sound = shared.send_command(MenuCommand::Sound(true)).unwrap();
            let seen = std::sync::Mutex::new(Vec::new());
            let wake = |event| {
                match event {
                    Wake::CommandApplied { id, error } => seen.lock().unwrap().push((id, error.is_some())),
                    Wake::PauseApplied { paused: true, .. } => shared.finish(false),
                    _ => {}
                }
                true
            };
            assert_eq!(shared.apply_pause(world, &wake)?, Some(false));
            assert_eq!(*seen.lock().unwrap(), vec![(camera, false), (sound, true)]);
            let values = shared.menu_values().expect("values are published at the pause boundary");
            assert_eq!(values.balance, world.sim.balance());
            assert!((0.0..=100.0).contains(&values.progress), "{}", values.progress);
            assert!(
                (0.0..openosaka_sim::original::DAY_SECONDS).contains(&values.day_seconds),
                "{}",
                values.day_seconds
            );
            assert_eq!(shared.owned_items(), Some(world.owned_items()), "the items are published with the pause");
            assert_eq!(shared.progress_image(), world.progress_image(), "the progression is published with the pause");
            assert_eq!(state_line(&world.sim), before);
            Ok(())
        });
    }
}
