//! The frame cap's schedule, shared by the window and the wallpaper: presents on a nominal time grid, so the rate of a
//! cap holds whatever the time one present takes. The cap itself (`frame.max_fps`, `wallpaper.fps`, lowered by
//! `frame.battery_fps`) is decided by [`power::frame_cap`](crate::power::frame_cap).
use std::time::{Duration, Instant};

/// The time between two presents at a cap of `fps` frames per second; `0` is no cap (`None`).
pub fn interval(fps: u32) -> Option<Duration> {
    (fps != 0).then(|| Duration::from_secs_f64(1.0 / f64::from(fps)))
}

/// Early-arrival tolerance: a callback this close before the deadline presents now, so jitter
/// does not push a 30 FPS cap on a 60 Hz output to 20 FPS.
const SLACK: Duration = Duration::from_millis(2);

/// Presentation cap on a nominal time grid (`due` advances by the interval, not by the actual
/// present time, so frame-callback or timer jitter does not accumulate, and a renderer that takes a while to draw
/// still presents at the cap as long as it keeps up). The window has one; the Linux wallpaper one per output, the
/// Windows one for all its windows together.
#[derive(Debug)]
pub struct Pacer {
    interval: Option<Duration>,
    due: Option<Instant>,
}

impl Pacer {
    /// A schedule at `interval` between presents (`None` = no cap).
    pub fn new(interval: Option<Duration>) -> Self {
        Self { interval, due: None }
    }

    /// `None`: present now. `Some(t)`: not before `t` (use as the wait deadline).
    pub fn wait_until(&self, now: Instant) -> Option<Instant> {
        let due = self.due?;
        (now + SLACK < due).then(|| due - SLACK)
    }

    /// Changes the cap. Lifting it forgets the grid: it is the rate of the cap that was left.
    pub fn set_interval(&mut self, interval: Option<Duration>) {
        self.interval = interval;
        if interval.is_none() {
            self.due = None;
        }
    }

    /// The cap in force, as the time between two presents.
    pub fn interval(&self) -> Option<Duration> {
        self.interval
    }

    /// The nominal time of the next present (`None` before the first, or without a cap).
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Records a present at `now`: the next one is due one interval after this one's slot on the grid. A present that
    /// is more than an interval late starts the grid again from `now`, with no burst to catch up. Presents that
    /// arrive faster than the cap (a window resize presents on every size) cannot push the grid more than an
    /// interval (plus the early-arrival tolerance) past `now`: a grid that ran ahead would hold back the presents
    /// that follow for as long as it ran ahead.
    pub fn presented(&mut self, now: Instant) {
        let Some(interval) = self.interval else { return };
        let next = self.due.map_or(now + interval, |due| due + interval);
        self.due = Some(if next + interval <= now { now + interval } else { next.min(now + interval + SLACK) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_cap() {
        assert_eq!(interval(0), None);
        assert_eq!(interval(30), Some(Duration::from_secs_f64(1.0 / 30.0)));
        let mut pacer = Pacer::new(interval(30));
        let t = Instant::now();
        assert_eq!(pacer.wait_until(t), None);
        pacer.presented(t);
        // Callbacks at 60 Hz: the 2nd (16.7 ms) is skipped, the 3rd (33.2 ms, jittered early) presents.
        assert!(pacer.wait_until(t + Duration::from_micros(16_700)).is_some());
        assert_eq!(pacer.wait_until(t + Duration::from_micros(33_200)), None);
        pacer.presented(t + Duration::from_micros(33_200));
        // The grid stays nominal: next due is t + 66.7 ms, not 33.2 + 33.3.
        assert_eq!(pacer.wait_until(t + Duration::from_micros(66_700)), None);
        assert!(pacer.wait_until(t + Duration::from_micros(50_000)).is_some());
        // Far behind: resumes from now, no catch-up burst.
        let late = t + Duration::from_secs(5);
        pacer.presented(late);
        assert!(pacer.wait_until(late + Duration::from_millis(5)).is_some());
        assert_eq!(Pacer::new(None).wait_until(t), None);
    }

    #[test]
    fn a_pacer_follows_a_cap_that_changes_and_forgets_the_grid_when_it_is_lifted() {
        let t = Instant::now();
        let mut pacer = Pacer::new(interval(60));
        pacer.presented(t);
        pacer.set_interval(interval(30));
        assert_eq!(pacer.interval(), interval(30));
        pacer.presented(t + Duration::from_micros(16_700));
        assert!(pacer.wait_until(t + Duration::from_micros(30_000)).is_some(), "30 fps from here on");
        pacer.set_interval(None);
        assert_eq!((pacer.interval(), pacer.due()), (None, None), "lifted: nothing is due");
        assert_eq!(pacer.wait_until(t + Duration::from_micros(30_000)), None, "present now");
    }

    /// Presents that are not held to the cap (every size of a window resize) must not run the grid ahead: the first
    /// present after the burst would otherwise wait for as many intervals as the burst had presents.
    #[test]
    fn a_burst_of_presents_faster_than_the_cap_does_not_hold_back_the_next_one() {
        let t0 = Instant::now();
        let mut pacer = Pacer::new(interval(60));
        let mut now = t0;
        for _ in 0..400 {
            pacer.presented(now);
            now += Duration::from_millis(3);
        }
        let wait = pacer.wait_until(now).map(|due| due.saturating_duration_since(now));
        assert!(wait.is_none_or(|wait| wait <= Duration::from_millis(17)), "next present waits {wait:?}");
    }

    /// A renderer that takes 19 ms to draw, under a cap of 30 frames a second, presents at 30 a second: the schedule
    /// counts from the grid, not from the end of the previous present (which would give 1 / (19 + 33) ms = 19 a second).
    #[test]
    fn a_slow_draw_does_not_lower_the_rate_of_the_cap() {
        let t0 = Instant::now();
        let draw = Duration::from_millis(19);
        let mut pacer = Pacer::new(interval(30));
        let mut now = t0;
        let mut presents = 0_u32;
        while now < t0 + Duration::from_secs(10) {
            match pacer.wait_until(now) {
                Some(until) => now = until,
                None => {
                    now += draw;
                    pacer.presented(now);
                    presents += 1;
                }
            }
        }
        assert!((298..=302).contains(&presents), "{presents} presents in 10 s at a cap of 30");
    }
}
