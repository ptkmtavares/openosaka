//! Telling the OS when the game is background work, so it schedules it on efficient cores, at low frequencies and with
//! coalesced timers: nothing about what is simulated, shown or heard changes.
//!
//! - A **visible window** is foreground work and asks for nothing.
//! - A **hidden window** (nothing shown and nothing audible, the state the pass thread already batches updates in)
//!   asks for [`Level::Hidden`] and gives it back the moment it is shown.
//! - The **wallpaper** is background by nature: its floor is [`Level::Background`], and it goes to [`Level::Hidden`]
//!   while paused or covered.
//!
//! A [`Background`] belongs to one thread and calls its [`Hook`] only when the level changes. The platform's hook is
//! [`Os`]: Linux sets the calling thread's timer slack and nice value, Windows sets EcoQoS for the process, other
//! systems do nothing. A failing call is reported once as a `warning:` line and the game continues.
//!
//! Linux gives the wallpaper a larger nice value as well as timer slack; a window only changes slack because
//! raising its nice value could not be undone without privilege. Windows ignores fine timer resolution only
//! in the hidden level, so a visible window can still pace updates below the system timer tick.
use std::{cell::Cell, io};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows as platform;

/// How much the OS may treat a thread's work as background work, from the least to the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The OS defaults: someone is looking at this (a visible window).
    Foreground,
    /// Shown, but nobody waits on it closely (the wallpaper).
    Background,
    /// Nothing is shown and nothing is heard: sleeps may be long and late, the work may run slowly.
    Hidden,
}

/// What a platform does to put the calling thread (Linux) or process (Windows) at a [`Level`].
pub trait Hook: Sync {
    /// Applies `level`. [`Level::Foreground`] undoes whatever the other levels did, as far as the platform allows.
    fn set(&self, level: Level) -> io::Result<()>;
}

/// The hook of the operating system this was built for.
#[cfg(any(target_os = "linux", windows))]
pub use platform::Os;

/// The hook of the operating system this was built for: macOS and the others keep the defaults (the wallpaper does
/// not run there; the window keeps its own policy).
#[cfg(not(any(target_os = "linux", windows)))]
#[derive(Clone, Copy, Debug)]
pub struct Os;

#[cfg(not(any(target_os = "linux", windows)))]
impl Hook for Os {
    fn set(&self, _: Level) -> io::Result<()> {
        Ok(())
    }
}

/// Timer slack for the event-loop thread of a frontend that is background work for its whole life (the wallpaper):
/// call it from that thread before it spawns others, which inherit it. Windows has nothing per thread, the process-wide
/// state of the pass thread covers it. A failure is returned for the frontend to report.
#[cfg(any(target_os = "linux", windows))]
pub fn relax_event_loop() -> io::Result<()> {
    platform::relax_event_loop()
}

/// Timer slack for the event-loop thread of a frontend that is background work for its whole life (the wallpaper):
/// nothing on this system.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn relax_event_loop() -> io::Result<()> {
    Ok(())
}

/// Restores the event-loop thread's default timer slack before it replaces itself with the interactive frontend.
#[cfg(target_os = "linux")]
pub fn restore_event_loop() -> io::Result<()> {
    platform::restore_event_loop()
}

/// The level policy of one thread: the floor it stays at, raised to [`Level::Hidden`] while nothing is shown or heard.
pub struct Background<'a> {
    hook: &'a dyn Hook,
    floor: Level,
    /// The level the hook was last asked for: the thread starts at [`Level::Foreground`], the OS default.
    level: Cell<Level>,
    /// A failure was reported already.
    reported: Cell<bool>,
}

impl Background<'static> {
    /// The operating system's hook, resting at `floor` ([`Level::Foreground`] for a window, [`Level::Background`] for
    /// the wallpaper).
    pub fn os(floor: Level) -> Self {
        Self::new(&Os, floor)
    }
}

impl<'a> Background<'a> {
    /// `hook` resting at `floor`.
    pub fn new(hook: &'a dyn Hook, floor: Level) -> Self {
        Self { hook, floor, level: Cell::new(Level::Foreground), reported: Cell::new(false) }
    }

    /// Puts the thread at the floor, or at [`Level::Hidden`] when `hidden`, and calls the hook only if that is not the
    /// level it is at. A failed call counts as made (it is not retried at every pass) and is reported once.
    pub fn apply(&self, hidden: bool) {
        let level = if hidden { Level::Hidden } else { self.floor };
        if self.level.replace(level) == level {
            return;
        }
        if let Err(error) = self.hook.set(level)
            && !self.reported.replace(true)
        {
            crate::warning!("tools", "cannot set the game's scheduling level to {level:?}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{io, sync::Mutex};

    use super::*;

    /// A platform that records what it was asked for and fails on request.
    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<Level>>,
        fail: bool,
    }

    impl Hook for Fake {
        fn set(&self, level: Level) -> io::Result<()> {
            self.calls.lock().unwrap().push(level);
            if self.fail { Err(io::Error::other("refused")) } else { Ok(()) }
        }
    }

    impl Fake {
        fn calls(&self) -> Vec<Level> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[test]
    fn a_window_asks_only_while_hidden_and_gives_the_level_back_when_shown() {
        let fake = Fake::default();
        let window = Background::new(&fake, Level::Foreground);
        for _ in 0..3 {
            window.apply(false);
        }
        assert_eq!(fake.calls(), [], "a visible window is foreground work");
        for _ in 0..3 {
            window.apply(true);
        }
        assert_eq!(fake.calls(), [Level::Hidden], "hidden is asked once, not at every pass");
        window.apply(false);
        window.apply(false);
        assert_eq!(fake.calls(), [Level::Hidden, Level::Foreground]);
        window.apply(true);
        assert_eq!(fake.calls(), [Level::Hidden, Level::Foreground, Level::Hidden], "hidden again");
    }

    #[test]
    fn a_wallpaper_is_background_from_its_first_pass_and_hidden_while_paused() {
        let fake = Fake::default();
        let wallpaper = Background::new(&fake, Level::Background);
        wallpaper.apply(false);
        wallpaper.apply(false);
        assert_eq!(fake.calls(), [Level::Background]);
        wallpaper.apply(true);
        wallpaper.apply(false);
        assert_eq!(
            fake.calls(),
            [Level::Background, Level::Hidden, Level::Background],
            "it never goes back to the foreground"
        );
    }

    #[test]
    fn a_refused_level_is_not_asked_again_at_every_pass() {
        let fake = Fake { fail: true, ..Fake::default() };
        let window = Background::new(&fake, Level::Foreground);
        for _ in 0..5 {
            window.apply(true);
        }
        assert_eq!(fake.calls(), [Level::Hidden]);
        window.apply(false);
        assert_eq!(fake.calls(), [Level::Hidden, Level::Foreground], "the way back is still tried");
    }
}
