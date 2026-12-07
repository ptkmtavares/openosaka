//! Linux: the thread's timer slack and nice value, through `prctl` and `setpriority`, declared by hand (std has
//! neither; libc is already linked by std, as in the wallpaper's `linux/sys.rs`).
//!
//! Both calls act on the calling thread only: Linux keeps the slack and the nice value per thread, and a new thread
//! inherits both from the one that spawns it.
use std::{
    cell::Cell,
    ffi::{c_int, c_ulong},
    io,
    time::Duration,
};

use super::{Hook, Level};

/// `PR_SET_TIMERSLACK` (`<linux/prctl.h>`): sets the calling thread's timer slack, in nanoseconds; `0` restores the
/// default (the slack the thread was started with, 50 us unless the parent changed it).
const PR_SET_TIMERSLACK: c_int = 29;
/// `PRIO_PROCESS` (`<sys/resource.h>`): with `who` 0, `setpriority` and `getpriority` act on the calling thread.
const PRIO_PROCESS: c_int = 0;

/// Timer slack of a thread that is shown but never waited on closely (the wallpaper): its sleeps may end this much
/// late so the kernel can fold them into a wakeup that happens anyway. An eighth of one update at the original rate
/// (16.7 ms): the pass thread's deadlines are absolute, so a late wake is made up by the next pass and never adds up.
const BACKGROUND_SLACK: Duration = Duration::from_millis(2);
/// Timer slack while nothing is shown or heard: the pass thread's sleeps are a second long (`HIDDEN_BATCH`), so a 5 %
/// longer one saves wakeups for nobody to notice; a show ends the sleep through the pause condvar, not a timer.
const HIDDEN_SLACK: Duration = Duration::from_millis(50);
/// How far a background thread's nice value rises above the one it had when it first went background (weight about
/// 335 against 1024 for a thread at 0 + 5): far enough that a foreground program wins a busy core, and near enough
/// that a pass thread that needs 4 % of a core still runs within its update. Relative, not absolute: a session that
/// runs at nice -4 must not have the wallpaper's thread lifted by 9. Only ever raised: lowering a nice value needs
/// privilege.
const BACKGROUND_NICE_STEP: c_int = 5;
/// Highest nice value (`<sys/resource.h>`: `NZERO - 1`); `setpriority` clamps to it as well.
const MAX_NICE: c_int = 19;

thread_local! {
    /// The calling thread's nice value when it first went background: the step is taken from it once, so a second
    /// [`Level::Background`] after a [`Level::Hidden`] does not raise the thread again.
    static NICE_BASE: Cell<Option<c_int>> = const { Cell::new(None) };
}

unsafe extern "C" {
    /// `int prctl(int op, ...)`: variadic in glibc, so it is declared that way.
    fn prctl(option: c_int, ...) -> c_int;
    fn setpriority(which: c_int, who: u32, prio: c_int) -> c_int;
    fn getpriority(which: c_int, who: u32) -> c_int;
}

/// What this platform does for a [`Level`].
#[derive(Clone, Copy, Debug)]
pub struct Os;

impl Hook for Os {
    /// The calling thread: its slack follows `level`; the nice value rises by [`BACKGROUND_NICE_STEP`] for
    /// [`Level::Background`] and then stays (a thread cannot lower it again without privilege, so only a thread that is
    /// background for good asks for it).
    fn set(&self, level: Level) -> io::Result<()> {
        match level {
            Level::Foreground => timer_slack(Duration::ZERO),
            Level::Background => {
                timer_slack(BACKGROUND_SLACK)?;
                raise_nice()
            }
            Level::Hidden => timer_slack(HIDDEN_SLACK),
        }
    }
}

/// Timer slack of an event-loop thread that is always background work (the wallpaper's): [`BACKGROUND_SLACK`].
pub(super) fn relax_event_loop() -> io::Result<()> {
    timer_slack(BACKGROUND_SLACK)
}

/// Restores the default timer slack of the event-loop thread: the thread is about to become the interactive frontend.
pub(super) fn restore_event_loop() -> io::Result<()> {
    timer_slack(Duration::ZERO)
}

/// Sets the calling thread's timer slack; `Duration::ZERO` restores the default.
fn timer_slack(slack: Duration) -> io::Result<()> {
    let nanos = c_ulong::try_from(slack.as_nanos()).unwrap_or(c_ulong::MAX);
    // SAFETY: `PR_SET_TIMERSLACK` takes one `unsigned long` and ignores the rest; the variadic argument is passed as
    // the `c_ulong` the kernel reads. It touches no memory of ours.
    if unsafe { prctl(PR_SET_TIMERSLACK, nanos) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Raises the calling thread's nice value to [`BACKGROUND_NICE_STEP`] above its base (the value it had the first time
/// this ran), unless it is already that high (lowering needs privilege).
fn raise_nice() -> io::Result<()> {
    // `getpriority` with `who` 0 reads the calling thread and cannot fail here; its -1 is a nice value of -1.
    // SAFETY: `getpriority` takes two integers and touches no memory of ours.
    let current = unsafe { getpriority(PRIO_PROCESS, 0) };
    let base = NICE_BASE.get().unwrap_or_else(|| {
        NICE_BASE.set(Some(current));
        current
    });
    let target = base.saturating_add(BACKGROUND_NICE_STEP).min(MAX_NICE);
    if current >= target {
        return Ok(());
    }
    // SAFETY: `setpriority` takes three integers and touches no memory of ours.
    if unsafe { setpriority(PRIO_PROCESS, 0, target) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PR_GET_TIMERSLACK` (`<linux/prctl.h>`): the calling thread's timer slack, in nanoseconds.
    const PR_GET_TIMERSLACK: c_int = 30;

    /// The calling thread's own slack.
    fn slack_ns() -> u64 {
        // SAFETY: `PR_GET_TIMERSLACK` ignores its arguments and returns the slack; it touches no memory of ours.
        let slack = unsafe { prctl(PR_GET_TIMERSLACK) };
        u64::try_from(slack).unwrap()
    }

    /// The calling thread's nice value (`getpriority` through `/proc/thread-self/stat`, field 19).
    fn nice() -> i32 {
        let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
        // The command name may hold spaces: the fields count from the closing parenthesis (state is the first).
        let after = &stat[stat.rfind(')').unwrap() + 2..];
        after.split_whitespace().nth(16).unwrap().parse().unwrap()
    }

    /// The real calls, on a thread of their own (both are per thread, so the test runner's threads are untouched).
    #[test]
    fn a_level_sets_the_calling_threads_slack_and_only_background_raises_its_nice_value() {
        std::thread::spawn(|| {
            // A thread that does not start at nice 0: the step is relative to wherever it is.
            let first = nice();
            let base = first.max((first + 2).min(12));
            // SAFETY: `setpriority` takes three integers and touches no memory of ours; raising is unprivileged.
            assert_eq!(unsafe { setpriority(PRIO_PROCESS, 0, base) }, 0);
            let raised = (base + BACKGROUND_NICE_STEP).min(MAX_NICE);
            let default = slack_ns();
            Os.set(Level::Hidden).unwrap();
            assert_eq!(slack_ns(), u64::try_from(HIDDEN_SLACK.as_nanos()).unwrap());
            assert_eq!(nice(), base, "hidden leaves the nice value alone");
            Os.set(Level::Foreground).unwrap();
            assert_eq!(slack_ns(), default, "foreground restores the thread's default slack");
            Os.set(Level::Background).unwrap();
            assert_eq!(slack_ns(), u64::try_from(BACKGROUND_SLACK.as_nanos()).unwrap());
            assert_eq!(nice(), raised, "the step is added to the thread's own nice value");
            Os.set(Level::Hidden).unwrap();
            assert_eq!(nice(), raised, "a nice value stays raised");
            Os.set(Level::Background).unwrap();
            assert_eq!(nice(), raised, "going background again does not raise it a second time");
        })
        .join()
        .unwrap();
    }
}
