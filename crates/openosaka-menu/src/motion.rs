//! CSS easing and caller-owned animation lifetimes.

use crate::tokens::{Ease, Timing};
use egui::Id;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Evaluates a CSS cubic Bézier easing at the given input fraction.
pub(crate) fn cubic_bezier(p: Ease, t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x == 0.0 || x == 1.0 {
        return x;
    }
    let sample = |a: f32, b: f32, u: f32| ((1.0 - 3.0 * b + 3.0 * a) * u + (3.0 * b - 6.0 * a)) * u * u + 3.0 * a * u;
    let derivative =
        |a: f32, b: f32, u: f32| (3.0 * (1.0 - 3.0 * b + 3.0 * a) * u + 2.0 * (3.0 * b - 6.0 * a)) * u + 3.0 * a;
    let mut u = x;
    for _ in 0..8 {
        let error = sample(p[0], p[2], u) - x;
        if error.abs() < 1e-6 {
            return sample(p[1], p[3], u);
        }
        let slope = derivative(p[0], p[2], u);
        if slope.abs() < 1e-6 {
            break;
        }
        let next = u - error / slope;
        if !(0.0..=1.0).contains(&next) {
            break;
        }
        u = next;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        u = (lo + hi) * 0.5;
        if sample(p[0], p[2], u) < x {
            lo = u;
        } else {
            hi = u;
        }
    }
    sample(p[1], p[3], u)
}

struct Tween {
    start: Instant,
    duration: Duration,
    ease: Ease,
}
/// Active tweens; callers start them only when their corresponding event arrives.
#[derive(Default)]
pub(crate) struct Tweens {
    map: HashMap<Id, Tween>,
}
impl Tweens {
    /// Replaces a tween under this stable element id.
    pub(crate) fn start(&mut self, id: Id, timing: Timing, now: Instant) {
        self.map
            .insert(id, Tween { start: now, duration: Duration::from_millis(u64::from(timing.ms)), ease: timing.ease });
    }
    /// Returns eased progress, removing the entry once finished.
    pub(crate) fn value(&mut self, id: Id, now: Instant) -> Option<f32> {
        let tween = self.map.get(&id)?;
        let elapsed = now.saturating_duration_since(tween.start);
        if elapsed >= tween.duration {
            self.map.remove(&id);
            return None;
        }
        Some(cubic_bezier(tween.ease, elapsed.as_secs_f32() / tween.duration.as_secs_f32()))
    }
    /// Removes finished entries and reports whether any tween remains.
    pub(crate) fn running(&mut self, now: Instant) -> bool {
        self.map.retain(|_, tween| now.saturating_duration_since(tween.start) < tween.duration);
        !self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn css_easing_endpoints_and_samples() {
        let ease = [0.25, 0.1, 0.25, 1.0];
        assert_eq!(cubic_bezier(ease, 0.0), 0.0);
        assert_eq!(cubic_bezier(ease, 1.0), 1.0);
        assert!((cubic_bezier(ease, 0.5) - 0.8024).abs() < 0.0002);
        let mut previous = 0.0;
        for i in 0..=100 {
            let value = cubic_bezier(ease, i as f32 / 100.0);
            assert!(value >= previous);
            previous = value;
        }
    }
}
