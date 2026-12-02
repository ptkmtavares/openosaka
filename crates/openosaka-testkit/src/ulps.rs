//! Comparison of `f32` results in units in the last place, for the tests that check the arithmetic against words the
//! original produced.
//!
//! The original computes a reciprocal and a reciprocal square root from the `RCPSS`/`RSQRTSS` estimate and a Newton
//! step; `openosaka_core::math` divides exactly, which is the same on every CPU (the estimate's bits are not). The two
//! differ in the last bit of a result, and in the last few bits of a result that chains several of them.

use std::fmt::Display;

/// The largest distance, in units in the last place, that a result computed with the exact reciprocal may have from the
/// word the original produced with its estimate. Source: the captured setter, walk, additive-root and particle words
/// differ by one or two units; the TV root, which applies the setter capture twice, by four.
pub const ORIGINAL_ULPS: u32 = 4;

/// Position of `value` on the line of all `f32` values from `-inf` to `inf`, one step per representable value; both
/// zeros are the same point.
fn line_position(value: f32) -> u32 {
    let magnitude = value.to_bits() & 0x7fff_ffff;
    if value.is_sign_negative() { 0x8000_0000 - magnitude } else { 0x8000_0000 + magnitude }
}

/// How many representable `f32` values apart `a` and `b` are; `None` when either is a NaN.
pub(crate) fn ulps_apart(a: f32, b: f32) -> Option<u32> {
    if a.is_nan() || b.is_nan() {
        return None;
    }
    Some(line_position(a).abs_diff(line_position(b)))
}

/// Whether `actual` is within [`ORIGINAL_ULPS`] of `expected`; equal NaNs and equal infinities count as close.
pub fn close_to_original(actual: f32, expected: f32) -> bool {
    if actual.is_infinite() || expected.is_infinite() {
        return actual == expected;
    }
    if actual.is_nan() || expected.is_nan() {
        return actual.to_bits() == expected.to_bits();
    }
    ulps_apart(actual, expected).is_some_and(|distance| distance <= ORIGINAL_ULPS)
}

/// How many units in the last place of 1.0 (or of the larger magnitude it is compared at) an entry that is a sum of
/// products may be from the original's: the original's reciprocal estimate leaves an absolute error at the scale of the
/// operands, which is many units of a small result. Source: the captured camera targets, wait-band outputs and
/// view/projection matrices differ by up to eight units of 1.0 (about 1e-6).
pub(crate) const UNIT_SCALE_ULPS: u32 = 16;

/// Whether `actual` is within [`ORIGINAL_ULPS`] of `expected`, or within [`UNIT_SCALE_ULPS`] units in the last place of
/// `scale` (at least 1.0) of it.
pub fn close_at_scale(actual: f32, expected: f32, scale: f32) -> bool {
    if !scale.is_finite() || !actual.is_finite() || !expected.is_finite() {
        return close_to_original(actual, expected);
    }
    let slack = UNIT_SCALE_ULPS as f32 * f32::EPSILON * scale.max(1.0);
    close_to_original(actual, expected) || (actual - expected).abs() <= slack
}

/// [`close_at_scale`] at the magnitude of `expected` itself.
pub fn close_at_unit_scale(actual: f32, expected: f32) -> bool {
    close_at_scale(actual, expected, expected.abs())
}

/// Whether every word of `actual` is within [`ORIGINAL_ULPS`] of the word of `expected` at the same place. The words
/// are the bits of `f32` values, as the captures hold them.
pub fn words_close_to_original(actual: &[u32], expected: &[u32]) -> bool {
    actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(a, e)| close_to_original(f32::from_bits(*a), f32::from_bits(*e)))
}

/// Asserts [`words_close_to_original`], printing both sets of words in hex and `context` on failure.
pub fn assert_words_close_to_original(actual: &[u32], expected: &[u32], context: impl Display) {
    assert!(
        words_close_to_original(actual, expected),
        "{context}: {actual:08x?} is more than {ORIGINAL_ULPS} ulps from {expected:08x?}"
    );
}

/// How the words of a comparison group into matrices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Independent values, each compared at its own magnitude.
    Scalars,
    /// Consecutive row-major 4x4 matrices (16 words each).
    Matrix4,
    /// Consecutive 3x4 skin matrices (12 words each).
    Skin3x4,
}

impl Layout {
    /// Words per matrix; `None` for independent values.
    const fn block(self) -> Option<usize> {
        match self {
            Self::Scalars => None,
            Self::Matrix4 => Some(16),
            Self::Skin3x4 => Some(12),
        }
    }
}

/// Whether every word of `actual` is [`close_at_unit_scale`] to the word of `expected` at the same place. The words
/// of a matrix layout are compared at the scale of the largest magnitude of their matrix: the translation entries are
/// sums of products of large values, and leave an error far above the units of the unit-size rotation entries. The
/// lengths must be equal, and a multiple of the matrix size for a matrix layout.
pub fn words_close_at_unit_scale(actual: &[u32], expected: &[u32], layout: Layout) -> bool {
    if actual.len() != expected.len() {
        return false;
    }
    let Some(block) = layout.block() else {
        return actual.iter().zip(expected).all(|(a, e)| close_at_unit_scale(f32::from_bits(*a), f32::from_bits(*e)));
    };
    expected.len().is_multiple_of(block)
        && actual.chunks(block).zip(expected.chunks(block)).all(|(actual, expected)| {
            let scale = expected.iter().map(|word| f32::from_bits(*word).abs()).fold(0.0, f32::max);
            actual.iter().zip(expected).all(|(a, e)| close_at_scale(f32::from_bits(*a), f32::from_bits(*e), scale))
        })
}

/// Asserts [`words_close_at_unit_scale`], printing both sets of words in hex and `context` on failure.
pub fn assert_words_close_at_unit_scale(actual: &[u32], expected: &[u32], layout: Layout, context: impl Display) {
    assert!(
        words_close_at_unit_scale(actual, expected, layout),
        "{context}: {actual:08x?} is not within {ORIGINAL_ULPS} ulps, or {UNIT_SCALE_ULPS} ulps of 1.0, of {expected:08x?} ({layout:?})"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_counts_representable_values_across_zero_and_signs() {
        let next = |value: f32| f32::from_bits(value.to_bits() + 1);
        let table: [(f32, f32, Option<u32>); 7] = [
            (1.0, 1.0, Some(0)),
            (1.0, next(1.0), Some(1)),
            (next(next(1.0)), 1.0, Some(2)),
            (0.0, -0.0, Some(0)),
            (f32::from_bits(1), -f32::from_bits(1), Some(2)),
            (-1.0, -next(1.0), Some(1)),
            (f32::NAN, 1.0, None),
        ];
        for (a, b, expected) in table {
            assert_eq!(ulps_apart(a, b), expected, "{a:?} {b:?}");
        }
    }

    #[test]
    fn close_means_within_the_bound_and_a_nan_only_matches_itself() {
        let just_beyond = f32::from_bits(1.0f32.to_bits() + ORIGINAL_ULPS + 1);
        assert!(close_to_original(f32::from_bits(1.0f32.to_bits() + ORIGINAL_ULPS), 1.0));
        assert!(!close_to_original(just_beyond, 1.0));
        assert!(close_to_original(f32::INFINITY, f32::INFINITY));
        assert!(!close_to_original(f32::INFINITY, 1.0));
        assert!(close_to_original(f32::NAN, f32::NAN));
        assert!(!close_to_original(f32::NAN, 1.0));
        assert!(!words_close_to_original(&[1.0f32.to_bits()], &[]));
    }

    #[test]
    fn a_small_entry_may_be_off_by_a_few_units_of_one() {
        let small = 2.4e-6_f32;
        let step = UNIT_SCALE_ULPS as f32 * f32::EPSILON;
        assert!(!close_to_original(small + step, small));
        assert!(close_at_unit_scale(small + step, small));
        assert!(!close_at_unit_scale(small + 2.0 * step, small));
        for expected in [f32::INFINITY, f32::NEG_INFINITY] {
            assert!(close_at_unit_scale(expected, expected));
            assert!(!close_at_unit_scale(0.0, expected));
            assert!(!close_at_unit_scale(f32::MAX, expected));
        }
        assert!(!close_at_scale(0.0, 1.0, f32::INFINITY));
        assert!(!words_close_at_unit_scale(&[small.to_bits()], &[], Layout::Scalars));
    }

    #[test]
    fn a_matrix_is_compared_at_the_scale_of_its_largest_entry() {
        let mut expected = [0.0f32; 16];
        expected[12] = 1000.0;
        expected[13] = 11.6;
        let mut actual = expected;
        actual[13] += 0.5 * UNIT_SCALE_ULPS as f32 * f32::EPSILON * 1000.0;
        let words = |matrix: [f32; 16]| matrix.map(f32::to_bits);
        assert!(words_close_at_unit_scale(&words(actual), &words(expected), Layout::Matrix4));
        actual[13] += 2.0 * UNIT_SCALE_ULPS as f32 * f32::EPSILON * 1000.0;
        assert!(
            !words_close_at_unit_scale(&words(actual), &words(expected), Layout::Matrix4),
            "beyond the matrix's scale"
        );
        assert!(
            !words_close_at_unit_scale(&words(actual), &words(expected), Layout::Scalars),
            "scalars have no shared scale"
        );
    }

    #[test]
    fn the_layout_decides_which_words_share_a_scale() {
        // Two 4x4 matrices: the large entry of the first must not loosen the second, which is off by far more than 16
        // ulps of its own scale and far less than 16 ulps of the first's.
        let mut expected = [0.0f32; 32];
        expected[12] = 1000.0;
        expected[16 + 1] = 11.6;
        let mut actual = expected;
        actual[16 + 1] += 1.0e-4;
        let words = |values: &[f32]| values.iter().map(|value| value.to_bits()).collect::<Vec<_>>();
        assert!(!words_close_at_unit_scale(&words(&actual), &words(&expected), Layout::Matrix4));
        assert!(words_close_at_unit_scale(&words(&actual[..12]), &words(&expected[..12]), Layout::Skin3x4));
        assert!(
            !words_close_at_unit_scale(&words(&actual[..16]), &words(&expected[..16]), Layout::Skin3x4),
            "16 words are not 3x4 matrices"
        );
        assert!(words_close_at_unit_scale(&[], &[], Layout::Matrix4));
    }
}
