//! A loop that rises to its volume as it starts and sinks to nothing as it is turned off.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rodio::{ChannelCount, SampleRate, Source};

/// A source whose level follows a switch: toward full while it is on, toward nothing while it is off, where it ends.
/// It counts the frames it gives, so a held player holds the change too.
pub(crate) struct Fading<S> {
    source: S,
    on: Arc<AtomicBool>,
    /// The frames given toward full, up to `length`.
    level: u32,
    /// The frames from nothing to full, at least one.
    length: u32,
    /// The samples left of the current frame, which share one level.
    rest_of_frame: u16,
}

impl<S: Source> Fading<S> {
    /// `source` from silence, with the switch that is on until its caller turns it off.
    pub(crate) fn new(source: S, time: Duration) -> (Self, Arc<AtomicBool>) {
        let frames = time.as_secs_f64() * f64::from(source.sample_rate().get());
        let on = Arc::new(AtomicBool::new(true));
        (Self { source, on: Arc::clone(&on), level: 0, length: (frames as u32).max(1), rest_of_frame: 0 }, on)
    }
}

impl<S: Source> Iterator for Fading<S> {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.rest_of_frame == 0 {
            self.rest_of_frame = self.source.channels().get();
            self.level = if self.on.load(Ordering::Relaxed) {
                (self.level + 1).min(self.length)
            } else {
                self.level.saturating_sub(1)
            };
            if self.level == 0 {
                return None;
            }
        }
        self.rest_of_frame -= 1;
        let sample = self.source.next()?;
        Some(if self.level == self.length { sample } else { sample * (self.level as f32 / self.length as f32) })
    }
}

impl<S: Source> Source for Fading<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.source.current_span_len()
    }
    fn channels(&self) -> ChannelCount {
        self.source.channels()
    }
    fn sample_rate(&self) -> SampleRate {
        self.source.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
