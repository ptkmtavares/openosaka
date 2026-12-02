//! Whether the compositor shows an output's wallpaper surface, judged from how long its frame callbacks take. A Wayland
//! client is not told that a window covers its surface; a compositor that does not show it stops answering the callbacks
//! (or answers about once a second), and one that shows it answers within a refresh. Measured on the desktop: 60 answers a
//! second while shown, 1 while covered by a full-screen or any output-sized window.

use std::time::{Duration, Instant};

/// How long an unanswered frame callback may take before the surface counts as not shown. A shown surface is answered
/// within a refresh (17 ms at 60 Hz, 100 ms on a 10 Hz output); a covered one about once a second. 400 ms separates the two
/// with room for a busy compositor, and a wrong call costs one probe (about two refreshes), not a stuck wallpaper.
pub(super) const COVERED_AFTER: Duration = Duration::from_millis(400);

/// How long a covered surface's request may stay unanswered before the wallpaper stops trusting that it is covered and
/// draws again: a compositor that never answers a surface it hides, and does not answer an empty commit of a surface it
/// shows, would otherwise leave a shown wallpaper frozen. One draw every 5 s is its price.
const GIVE_UP_AFTER: Duration = Duration::from_secs(5);

/// The state of one output's frame-callback wait.
#[derive(Debug)]
pub(super) struct Cover {
    /// When the outstanding callback was requested; `None` while none is.
    requested: Option<Instant>,
    covered: bool,
}

impl Cover {
    pub(super) fn new() -> Self {
        Self { requested: None, covered: false }
    }

    /// A callback is outstanding: never request a second one before it fires.
    pub(super) fn pending(&self) -> bool {
        self.requested.is_some()
    }

    /// Whether the last judgement was that the compositor does not show the surface.
    pub(super) fn covered(&self) -> bool {
        self.covered
    }

    /// A callback was requested (with a draw or an empty commit) at `now`.
    pub(super) fn requested(&mut self, now: Instant) {
        self.requested = Some(now);
    }

    /// The compositor answered at `now`: a late answer says covered, a prompt one says shown.
    pub(super) fn answered(&mut self, now: Instant) {
        if let Some(at) = self.requested.take() {
            self.covered = now.saturating_duration_since(at) >= COVERED_AFTER;
        }
    }

    /// The request is void (the surface was reconfigured); nothing is judged from it.
    pub(super) fn cancel(&mut self) {
        self.requested = None;
    }

    /// Applies the passage of time to an unanswered request and returns when to look again, `None` without one.
    pub(super) fn tick(&mut self, now: Instant) -> Option<Instant> {
        let at = self.requested?;
        if self.covered {
            if now.saturating_duration_since(at) < GIVE_UP_AFTER {
                return Some(at + GIVE_UP_AFTER);
            }
            // Not answered for long: draw again and judge from the next answer.
            self.covered = false;
            self.requested = Some(now);
            return Some(now + COVERED_AFTER);
        }
        if now.saturating_duration_since(at) < COVERED_AFTER {
            return Some(at + COVERED_AFTER);
        }
        self.covered = true;
        Some(at + GIVE_UP_AFTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_surface_answered_within_a_refresh_is_shown() {
        let t0 = Instant::now();
        let mut cover = Cover::new();
        for frame in 0..10u32 {
            let now = t0 + 17 * MS * frame;
            cover.requested(now);
            assert!(cover.pending());
            assert_eq!(cover.tick(now + 5 * MS), Some(now + COVERED_AFTER));
            cover.answered(now + 17 * MS);
            assert!(!cover.covered() && !cover.pending());
        }
    }

    #[test]
    fn slow_preparation_does_not_count_as_callback_latency() {
        let started = Instant::now();
        let requested = started + Duration::from_secs(1);
        let mut cover = Cover::new();
        cover.requested(requested);
        cover.answered(requested + 17 * MS);
        assert!(!cover.covered());
    }

    #[test]
    fn an_unanswered_request_means_covered_after_the_wait_and_a_late_answer_keeps_it_so() {
        let t0 = Instant::now();
        let mut cover = Cover::new();
        cover.requested(t0);
        assert_eq!(cover.tick(t0 + COVERED_AFTER - MS), Some(t0 + COVERED_AFTER));
        assert!(!cover.covered());
        assert!(cover.tick(t0 + COVERED_AFTER).is_some());
        assert!(cover.covered());
        // The compositor's once-a-second answer: still covered.
        cover.answered(t0 + 1000 * MS);
        assert!(cover.covered() && !cover.pending());
    }

    #[test]
    fn a_prompt_answer_to_the_next_probe_uncovers_it() {
        let t0 = Instant::now();
        let mut cover = Cover::new();
        cover.requested(t0);
        cover.tick(t0 + COVERED_AFTER);
        cover.answered(t0 + 1000 * MS);
        // The window went away: the probe sent at the last answer is answered within a refresh.
        cover.requested(t0 + 1000 * MS);
        cover.answered(t0 + 1017 * MS);
        assert!(!cover.covered());
    }

    #[test]
    fn a_covered_surface_that_is_never_answered_is_drawn_again_and_judged_afresh() {
        let t0 = Instant::now();
        let mut cover = Cover::new();
        cover.requested(t0);
        cover.tick(t0 + COVERED_AFTER);
        assert_eq!(cover.tick(t0 + 4900 * MS), Some(t0 + GIVE_UP_AFTER));
        assert!(cover.covered());
        let giving_up = t0 + GIVE_UP_AFTER;
        assert_eq!(cover.tick(giving_up), Some(giving_up + COVERED_AFTER));
        assert!(!cover.covered(), "a draw is allowed again");
        // The draw is answered promptly: shown. Otherwise it is covered again after the wait.
        cover.answered(giving_up + 17 * MS);
        assert!(!cover.covered());
    }

    #[test]
    fn a_cancelled_request_judges_nothing() {
        let t0 = Instant::now();
        let mut cover = Cover::new();
        cover.requested(t0);
        cover.cancel();
        assert_eq!(cover.tick(t0 + 10_000 * MS), None);
        cover.answered(t0 + 10_000 * MS);
        assert!(!cover.covered());
    }
}
