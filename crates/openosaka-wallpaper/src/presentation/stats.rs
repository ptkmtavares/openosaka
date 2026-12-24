//! The line that says, about every ten seconds, how many frames are presented and updates played.

use std::{
    fmt,
    time::{Duration, Instant},
};

/// Interval between `stats` lines.
const PERIOD: Duration = Duration::from_secs(10);

/// Counts presents and simulation updates.
pub(super) struct Stats {
    started: Instant,
    presents: u64,
    updates: u64,
    window_start: Instant,
    window_presents: u64,
    window_updates: u64,
}

impl Stats {
    pub(super) fn new() -> Self {
        let now = Instant::now();
        Self { started: now, presents: 0, updates: 0, window_start: now, window_presents: 0, window_updates: 0 }
    }

    pub(super) fn present(&mut self) {
        self.presents += 1;
    }

    /// Frames presented so far, over every output.
    pub(super) fn presents(&self) -> u64 {
        self.presents
    }

    /// Latest simulation update count seen in a published frame.
    pub(super) fn updates(&mut self, updates: u64) {
        self.updates = self.updates.max(updates);
    }

    /// When the next line is due.
    pub(super) fn due(&self) -> Instant {
        self.window_start + PERIOD
    }

    /// `Some(line)` once [`due`](Self::due) is reached.
    pub(super) fn line(&mut self, now: Instant) -> Option<Line> {
        if now < self.due() {
            return None;
        }
        let seconds = now.duration_since(self.window_start).as_secs_f64();
        let line = Line {
            elapsed: now.duration_since(self.started).as_secs_f64(),
            presents_per_second: (self.presents - self.window_presents) as f64 / seconds,
            updates_per_second: (self.updates - self.window_updates) as f64 / seconds,
            presents: self.presents,
            updates: self.updates,
        };
        self.window_start = now;
        self.window_presents = self.presents;
        self.window_updates = self.updates;
        Some(line)
    }
}

/// One line of [`Stats`], written straight to the output: formatting it builds no `String`.
pub(super) struct Line {
    elapsed: f64,
    presents_per_second: f64,
    updates_per_second: f64,
    presents: u64,
    updates: u64,
}

impl fmt::Display for Line {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "stats t={:.0}s: {:.2} presents/s, {:.2} updates/s ({} presents, {} updates total)",
            self.elapsed, self.presents_per_second, self.updates_per_second, self.presents, self.updates,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_every_10s() {
        let mut stats = Stats::new();
        let t0 = stats.window_start;
        for _ in 0..300 {
            stats.present();
        }
        stats.updates(620);
        assert!(stats.line(t0 + Duration::from_secs(5)).is_none());
        let line = stats.line(t0 + Duration::from_secs(10)).unwrap().to_string();
        assert!(line.contains("30.00 presents/s") && line.contains("62.00 updates/s"), "{line}");
        assert!(stats.line(t0 + Duration::from_secs(11)).is_none());
    }
}
