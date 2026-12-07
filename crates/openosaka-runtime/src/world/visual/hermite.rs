//! The cubic Hermite residual a blend decays along, and its inverse.

/// Cubic Hermite from (`offset`, `velocity_delta`) to rest over `duration_ms`, and its derivative.
pub(super) fn residual_at(offset: f32, velocity_delta: f32, elapsed_ms: f32, duration_ms: f32) -> (f32, f32) {
    let s = (elapsed_ms / duration_ms).clamp(0.0, 1.0);
    let h00 = (2.0 * s - 3.0) * s * s + 1.0;
    let h10 = ((s - 2.0) * s + 1.0) * s;
    let dh00 = 6.0 * s * (s - 1.0) / duration_ms;
    let dh10 = (3.0 * s - 4.0) * s + 1.0;
    (h00 * offset + h10 * duration_ms * velocity_delta, dh00 * offset + dh10 * velocity_delta)
}

/// The (`offset`, `velocity_delta`) whose Hermite has `value` and `derivative` at `elapsed_ms`. The 2x2 system's
/// determinant is `(1 - s)^4` with `s = elapsed_ms / duration_ms`, so the caller must keep `s` below 1 (the only caller
/// restarts a blend only before `WORLD_RESTART_WINDOW` of its duration has elapsed); at 1 the result is not finite.
pub(super) fn hermite_fit(value: f32, derivative: f32, elapsed_ms: f32, duration_ms: f32) -> (f32, f32) {
    let s = (elapsed_ms / duration_ms).clamp(0.0, 1.0);
    debug_assert!(s < 1.0, "a Hermite fit needs s < 1");
    let u = 1.0 - s;
    let (h00, h10) = (u * u * (1.0 + 2.0 * s), s * u * u);
    let (dh00, dh10) = (-6.0 * s * u / duration_ms, u * (1.0 - 3.0 * s));
    let det = u.powi(4);
    ((value * dh10 - h10 * duration_ms * derivative) / det, (h00 * derivative - dh00 * value) / det)
}
