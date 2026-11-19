//! Binary32 constants shared by the original simulation routines.

/// Converts callback milliseconds into animation time. Source: `00505300`.
pub const ANIMATION_DELTA_SCALE: f32 = 0.06;
/// Normalizes a 15-bit RNG draw. Source: original selection reciprocal word `38000100`.
pub const RNG_SCALE: f32 = 0.00003051851;
/// Day-clock wrap period in seconds. Source: `0045b5f0`–`0045b630`.
pub const DAY_SECONDS: f32 = 86_400.0;
/// Half turn used by the angular blend, not the nearest binary32 π. Source: `004e3628`.
#[expect(clippy::approx_constant, reason = "the original angular blend uses a distinct binary32 word")]
pub const PI: f32 = 3.141592;
/// Full turn used by the angular blend, not the nearest binary32 2π. Source: `004e3624`.
pub const TAU: f32 = 6.283184;
