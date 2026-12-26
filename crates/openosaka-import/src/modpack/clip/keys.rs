//! Reading the numbers and keys of a clip file, and turning an eased passage into the linear keys the game plays.
//!
//! The game interpolates a curve linearly, so an eased passage is cut into segments that stay within a tolerance of the
//! ease at every whole frame, which is where the game samples a clip.

use crate::modpack::anim_in::MAX_SEGMENTS;
use openosaka_content::Places;
use openosaka_content::anim::TargetKind;
use serde_json::Value;

/// `(frame, value)` keys: linear between them, held outside them; two keys on one frame make the value jump.
pub(super) type Keys = Vec<(f64, f64)>;

/// Largest error of a lowered rotation, in degrees.
const ROTATION_TOLERANCE_DEG: f64 = 0.2;
/// Largest error of a lowered position of a node, in the node's own units: the rig is scaled 16.66, so 0.05 room units.
const NODE_TOLERANCE: f64 = 0.003;
/// Largest error of her place in the room, in room units.
const ROOM_TOLERANCE: f64 = 0.05;
/// Largest error of a scale, a face or visibility value, a texture coordinate and a transparency.
const SCALE_TOLERANCE: f64 = 0.002;

/// How a value travels from one key to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Ease {
    #[default]
    Linear,
    Smooth,
    In,
    Out,
    Hold,
}

impl Ease {
    pub(super) fn parse(value: &Value, here: &str) -> Result<Self, String> {
        match value.as_str() {
            Some("linear") => Ok(Self::Linear),
            Some("smooth") => Ok(Self::Smooth),
            Some("in") => Ok(Self::In),
            Some("out") => Ok(Self::Out),
            Some("hold") => Ok(Self::Hold),
            _ => Err(format!("{here}: an ease is \"linear\", \"smooth\", \"in\", \"out\" or \"hold\", not {value}")),
        }
    }

    /// The share of the way travelled after the share `u` of the time.
    pub(super) fn at(self, u: f64) -> f64 {
        match self {
            Self::Linear => u,
            Self::Smooth => u * u * (3.0 - 2.0 * u),
            Self::In => u * u,
            Self::Out => u * (2.0 - u),
            Self::Hold => f64::from(u8::from(u >= 1.0)),
        }
    }

    /// The largest second derivative of [`Ease::at`], which bounds how far a chord strays from it.
    fn bend(self) -> f64 {
        match self {
            Self::Linear | Self::Hold => 0.0,
            Self::Smooth => 6.0,
            Self::In | Self::Out => 2.0,
        }
    }
}

/// A key of a clip file: at `frame` the value is `value`, reached from the key before it along `ease`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Key<T> {
    pub(super) frame: f64,
    pub(super) value: T,
    pub(super) ease: Ease,
}

/// What reading a value of a clip file needs: the mod's places, the file's default ease and its length.
pub(super) struct Reader<'a> {
    pub(super) places: &'a Places,
    pub(super) ease: Ease,
    pub(super) period: f64,
}

impl Reader<'_> {
    /// A number, or a string naming a number of the mod's `places.toml` (`"tree.x"`). It has the precision of the
    /// `f32` the game reads.
    pub(super) fn number(&self, value: &Value, here: &str) -> Result<f64, String> {
        if let Some(number) = value.as_f64().map(|value| value as f32).filter(|value| value.is_finite()) {
            return Ok(f64::from(number));
        }
        let Some(name) = value.as_str() else {
            return Err(format!("{here}: expected a number, not {value}"));
        };
        self.places
            .number(name)
            .map(f64::from)
            .ok_or_else(|| format!("{here}: `{name}` names no number of places.toml (<place>.x, .y, .z or .heading)"))
    }

    pub(super) fn vector(&self, value: &Value, here: &str) -> Result<[f64; 3], String> {
        let Some([x, y, z]) = value.as_array().map(Vec::as_slice) else {
            return Err(format!("{here}: expected [x, y, z]"));
        };
        Ok([self.number(x, here)?, self.number(y, here)?, self.number(z, here)?])
    }

    /// A list of `[frame, value]` or `[frame, value, ease]` keys with frames from 0 to the period that do not go back.
    pub(super) fn keyed<T>(
        &self,
        value: &Value,
        here: &str,
        mut item: impl FnMut(&Value, &str) -> Result<T, String>,
    ) -> Result<Vec<Key<T>>, String> {
        let expected = || format!("{here}: expected a list of [frame, value] or [frame, value, ease] keys");
        let list = value.as_array().filter(|keys| !keys.is_empty()).ok_or_else(expected)?;
        let mut keys: Vec<Key<T>> = Vec::with_capacity(list.len());
        for key in list {
            let (frame, value, ease) = match key.as_array().map(Vec::as_slice) {
                Some([frame, value]) => (frame, value, self.ease),
                Some([frame, value, ease]) => (frame, value, Ease::parse(ease, here)?),
                _ => return Err(expected()),
            };
            let frame = self.number(frame, here)?;
            if !(0.0..=self.period).contains(&frame) {
                return Err(format!("{here}: frame {frame} is outside 0 to {}", self.period));
            }
            if keys.last().is_some_and(|last| frame < last.frame) {
                return Err(format!("{here}: frame {frame} comes before the key in front of it"));
            }
            let value = item(value, &format!("{here} at frame {frame}"))?;
            keys.push(Key { frame, value, ease });
        }
        Ok(keys)
    }

    /// The keys of one value: a number held for the whole clip, or keys of numbers.
    pub(super) fn scalar(&self, value: &Value, here: &str) -> Result<Vec<Key<f64>>, String> {
        if value.is_number() || value.is_string() {
            let value = self.number(value, here)?;
            return Ok(vec![Key { frame: 0.0, value, ease: Ease::Linear }]);
        }
        self.keyed(value, here, |value, here| self.number(value, here))
    }
}

/// How far the lowered curve of `component` of `target` may stray from its ease, in the units the game reads.
pub(super) fn tolerance(kind: TargetKind, target: &str, component: u32) -> f64 {
    match (kind, component) {
        (TargetKind::Node, 0..=2) if target == "osakaRoot" => ROOM_TOLERANCE,
        (TargetKind::Node, 0..=2) => NODE_TOLERANCE,
        (TargetKind::Node, 3..=5) => ROTATION_TOLERANCE_DEG.to_radians(),
        _ => SCALE_TOLERANCE,
    }
}

/// The linear keys of eased ones: an eased passage gets a key every few frames, few enough to stay within `tolerance`.
pub(super) fn lower(keys: &[Key<f64>], tolerance: f64) -> Keys {
    let mut out = Keys::with_capacity(keys.len());
    let Some(first) = keys.first() else { return out };
    out.push((first.frame, first.value));
    for pair in keys.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let (span, delta) = (to.frame - from.frame, to.value - from.value);
        if to.ease == Ease::Hold {
            out.push((to.frame, from.value));
        } else if to.ease != Ease::Linear && span > 0.0 && delta != 0.0 {
            // A chord over `h` of the passage is off by at most `bend * h^2 / 8` of the change.
            let step = (span * (8.0 * tolerance / (delta.abs() * to.ease.bend())).sqrt()).floor().max(1.0);
            let mut n = 1.0;
            // A curve past the limit is refused when its segments are made, so the rest of it is not worth its memory.
            while step * n < span && out.len() <= MAX_SEGMENTS + 1 {
                let after = step * n;
                out.push((from.frame + after, from.value + delta * to.ease.at(after / span)));
                n += 1.0;
            }
        }
        out.push((to.frame, to.value));
    }
    out
}

/// The value of linear keys at `frame`; after a jump, the value past it.
pub(super) fn sample(keys: &[(f64, f64)], frame: f64) -> f64 {
    let after = keys.partition_point(|&(at, _)| at <= frame);
    match (after.checked_sub(1).and_then(|i| keys.get(i)), keys.get(after)) {
        (Some(&(from, a)), Some(&(to, b))) => a + (b - a) * (frame - from) / (to - from),
        (Some(&(_, value)), None) | (None, Some(&(_, value))) => value,
        (None, None) => 0.0,
    }
}

/// The fewest of the `samples` that keep every one within `tolerance` of the lines between them; frames increase.
pub(super) fn thin(samples: &[(f64, f64)], tolerance: f64) -> Keys {
    let mut out = Keys::new();
    let Some((&first, rest)) = samples.split_first() else { return out };
    out.push(first);
    // The slopes from the last kept key that pass within `tolerance` of every sample since.
    let (mut anchor, mut previous) = (first, first);
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    for &(frame, value) in rest {
        let slope = (value - anchor.1) / (frame - anchor.0);
        if slope < low || slope > high {
            out.push(previous);
            anchor = previous;
            (low, high) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        let run = frame - anchor.0;
        low = low.max((value - tolerance - anchor.1) / run);
        high = high.min((value + tolerance - anchor.1) / run);
        previous = (frame, value);
    }
    if !rest.is_empty() {
        out.push(previous);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(frame: f64, value: f64, ease: Ease) -> Key<f64> {
        Key { frame, value, ease }
    }

    /// A clip of a hundred million frames is refused for its length, not after a key for each of them.
    #[test]
    fn an_endless_eased_passage_stops_past_the_limit() {
        let keys = lower(&[key(0.0, 0.0, Ease::Linear), key(1e8, 1e30, Ease::Smooth)], 0.2);
        assert!((MAX_SEGMENTS + 2..MAX_SEGMENTS + 10).contains(&keys.len()), "{}", keys.len());
    }

    #[test]
    fn an_eased_passage_follows_its_ease_at_every_frame() {
        const CASES: [(&str, Ease); 5] = [
            ("linear", Ease::Linear),
            ("smooth", Ease::Smooth),
            ("in", Ease::In),
            ("out", Ease::Out),
            ("hold", Ease::Hold),
        ];
        for (case, ease) in CASES {
            let keys = lower(&[key(10.0, 5.0, Ease::Linear), key(70.0, 95.0, ease)], 0.2);
            assert!(keys.len() < 40, "{case}: {} keys", keys.len());
            for frame in 0..=80 {
                let u = ((f64::from(frame) - 10.0) / 60.0).clamp(0.0, 1.0);
                let want = 5.0 + 90.0 * ease.at(u);
                let got = sample(&keys, f64::from(frame));
                assert!((got - want).abs() <= 0.2 + 1e-9, "{case} at {frame}: {got} for {want}");
            }
        }
    }

    #[test]
    fn thinned_samples_stay_within_the_tolerance() {
        let samples: Keys = (0..=200).map(|f| (f64::from(f), (f64::from(f) / 20.0).sin() * 10.0)).collect();
        let keys = thin(&samples, 0.1);
        assert!(keys.len() < 60, "{} keys", keys.len());
        for &(frame, value) in &samples {
            assert!((sample(&keys, frame) - value).abs() <= 0.1 + 1e-9, "at {frame}");
        }
    }

    #[test]
    fn keys_outside_the_period_or_out_of_order_are_refused() {
        const CASES: &[(&str, &str)] = &[
            ("past the period", "[[0, 1], [11, 2]]"),
            ("before the start", "[[-1, 1]]"),
            ("going back", "[[5, 1], [4, 2]]"),
            ("four fields", "[[5, 1, \"in\", 2]]"),
            ("an unknown ease", "[[5, 1, \"bounce\"]]"),
            ("empty", "[]"),
            ("text", "\"up\""),
            ("no such place", "\"tree.x\""),
        ];
        let places = Places::default();
        let reader = Reader { places: &places, ease: Ease::Linear, period: 10.0 };
        for (case, value) in CASES {
            let value: Value = serde_json::from_str(value).unwrap();
            assert!(reader.scalar(&value, case).is_err(), "{case}");
        }
    }
}
