//! Precomputed HGA scalar curves with segment lookup and extrapolation.

use std::borrow::Cow;

use crate::CoreError;

/// One precomputed HGA segment and its cumulative source start time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CachedSegment {
    /// Cumulative start time of the segment, summed from earlier durations.
    pub start: f32,
    /// Length of the segment in source time.
    pub duration: f32,
    /// Value change across the segment.
    pub delta: f32,
    /// Value at the start of the segment.
    pub base: f32,
}

#[derive(Debug, Clone, PartialEq)]
enum Segments {
    Single(CachedSegment),
    Many(Box<[CachedSegment]>),
}

/// Immutable, precomputed HGA scalar curve. The name is for diagnostics only: borrowed from a clip that outlives the
/// curve, or owned when the clip is dropped after construction.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedCurve<'a> {
    name: Cow<'a, str>,
    segments: Segments,
}

impl<'a> CachedCurve<'a> {
    /// Builds a precomputed curve from `(duration, delta, base)` triples in source f32 arithmetic.
    pub fn from_segments(
        name: impl Into<Cow<'a, str>>,
        source_segments: impl IntoIterator<Item = (f32, f32, f32)>,
    ) -> Result<Self, CoreError> {
        let name = name.into();
        let mut iter = source_segments.into_iter();
        let Some((duration, delta, base)) = iter.next() else {
            return Err(CoreError::EmptyCurve { name: name.into_owned() });
        };
        let first = CachedSegment { start: 0.0, duration, delta, base };
        let Some((second_duration, second_delta, second_base)) = iter.next() else {
            return Ok(Self { name, segments: Segments::Single(first) });
        };
        let (lower, _) = iter.size_hint();
        let mut segments = Vec::with_capacity(lower + 2);
        let mut start = first.start + first.duration;
        segments.push(first);
        segments.push(CachedSegment { start, duration: second_duration, delta: second_delta, base: second_base });
        start += second_duration;
        for (duration, delta, base) in iter {
            segments.push(CachedSegment { start, duration, delta, base });
            start += duration;
        }
        Ok(Self { name, segments: Segments::Many(segments.into_boxed_slice()) })
    }

    /// Name the curve was built with, for diagnostics.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Read-only precomputed segments for independent source-comparand checks.
    pub fn segments(&self) -> &[CachedSegment] {
        match &self.segments {
            Segments::Single(segment) => std::slice::from_ref(segment),
            Segments::Many(segments) => segments,
        }
    }

    /// Samples the inclusive segment boundary and extrapolates from the final segment.
    pub fn sample(&self, query: f32) -> f32 {
        let segment = match &self.segments {
            Segments::Single(segment) => *segment,
            Segments::Many(segments) => {
                // Last segment whose start <= query; NaN and queries before segments[1] select segment 0.
                let selected = segments[1..].partition_point(|segment| query >= segment.start);
                segments[selected]
            }
        };
        let elapsed = query - segment.start;
        let fraction = elapsed / segment.duration;
        let change = fraction * segment.delta;
        change + segment.base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_segment_curve_samples_constant_and_extrapolates() {
        let curve = CachedCurve::from_segments("constant", [(2.0, 0.0, 5.0)]).unwrap();
        assert_eq!(curve.segments().len(), 1);
        assert_eq!(curve.segments()[0].start, 0.0);
        assert_eq!(curve.segments()[0].duration, 2.0);
        assert_eq!(curve.sample(0.0), 5.0);
        assert_eq!(curve.sample(1.0), 5.0);
        assert_eq!(curve.sample(3.0), 5.0);
    }

    #[test]
    fn multi_segment_curve_partitions_and_extrapolates() {
        let curve = CachedCurve::from_segments("multi", [(2.0, 4.0, 1.0), (3.0, 6.0, 10.0)]).unwrap();
        assert_eq!(curve.segments().len(), 2);
        assert_eq!(curve.segments()[0].start, 0.0);
        assert_eq!(curve.segments()[1].start, 2.0);
        assert_eq!(curve.sample(1.0), 3.0);
        assert_eq!(curve.sample(2.0), 10.0);
        assert_eq!(curve.sample(5.0), 16.0);
    }

    #[test]
    fn segment_starts_accumulate_durations() {
        let curve = CachedCurve::from_segments("three", [(2.0, 0.0, 1.0), (3.0, 0.0, 2.0), (4.0, 0.0, 3.0)]).unwrap();
        let starts: Vec<f32> = curve.segments().iter().map(|segment| segment.start).collect();
        assert_eq!(starts, [0.0, 2.0, 5.0]);
        assert_eq!(curve.sample(4.9), 2.0);
        assert_eq!(curve.sample(5.0), 3.0);
    }

    #[test]
    fn empty_segments_error() {
        let err = CachedCurve::from_segments("empty", []).unwrap_err();
        assert_eq!(err, CoreError::EmptyCurve { name: "empty".to_owned() });
    }
}
