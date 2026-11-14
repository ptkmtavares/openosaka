//! The arithmetic the source camera states share: the mean of the accepted candidates, their speed, and the scalar and
//! vector movers that pull the outputs toward their targets.
use openosaka_core::math::{self, Vec3};

use super::{MAX_V0, SPEED_SCALE, TARGET_MAX, TARGET_MIN};

/// The mean of the candidates inside the source box, written to `mean`; returns how many were accepted.
pub(super) fn candidate_mean(candidates: &[Vec3], mean: &mut Vec3) -> usize {
    if candidates.is_empty() {
        return 0;
    }

    *mean = [0.0; 3];
    let mut count = 0;
    for candidate in candidates {
        if !(candidate[0] >= TARGET_MIN[0]
            && candidate[0] <= TARGET_MAX[0]
            && candidate[1] >= TARGET_MIN[1]
            && candidate[1] <= TARGET_MAX[1]
            && candidate[2] >= TARGET_MIN[2]
            && candidate[2] <= TARGET_MAX[2])
        {
            continue;
        }
        for axis in 0..3 {
            mean[axis] += candidate[axis];
        }
        count += 1;
    }

    if count > 0 {
        // 0040aac0 computes a reciprocal, multiplies each sum, then stores f32.
        let reciprocal = 1.0_f64 / count as f64;
        for component in mean {
            *component = (*component as f64 * reciprocal) as f32;
        }
    }
    count
}

/// Horizontal X/Z speed of the accepted set (`0040abb0`); zero when `dt < 1`.
pub(super) fn candidate_speed(current: Vec3, previous: Vec3, dt: f32) -> f32 {
    if !(dt >= 1.0) {
        return 0.0;
    }
    let dx = current[0] - previous[0];
    let dz = current[2] - previous[2];
    (dx * dx + dz * dz).sqrt() / dt * SPEED_SCALE
}

/// Strict `speed > maxV0` decision shared by Overlook (`0040c5e7`) and Track (`0040b410`).
pub(super) fn speed_exceeds_threshold(speed: f32) -> bool {
    speed > MAX_V0
}

/// Scalar mover `0040ad30`: moves `value` toward `target`; returns whether it moved.
#[expect(clippy::too_many_arguments, reason = "mirrors the eight parameters of the original routine")]
pub(super) fn mover1(
    value: &mut f32,
    target: f32,
    previous: f32,
    dt: f32,
    epsilon: f32,
    k3: f32,
    k2: f32,
    a4: f32,
) -> bool {
    let distance = *value - target;
    if distance.abs() < epsilon {
        return false;
    }
    let term = (previous - target) * dt * k2 + (a4 - distance.abs()) * k3;
    let sign = if distance >= 0.0 { 1.0 } else { -1.0 };
    *value += sign * dt * term;
    true
}

/// Vector mover `0040ac10`: moves `value` along its offset from `current`; returns whether it moved.
#[expect(clippy::too_many_arguments, reason = "mirrors the parameter list of the original routine")]
pub(super) fn mover3(
    value: &mut Vec3,
    current: Vec3,
    previous: Vec3,
    dt: f32,
    epsilon: f32,
    k1: f32,
    k2: f32,
    a: f32,
) -> bool {
    let offset = [value[0] - current[0], value[1] - current[1], value[2] - current[2]];
    // 4649a0 sums (x²+y²)+z² before fsqrt; the dot helper 4649f0 sums z first. Both orders are source-observed.
    let length = (((offset[0] * offset[0]) + (offset[1] * offset[1])) + offset[2] * offset[2]).sqrt();
    if length < epsilon {
        return false;
    }
    let weighted = [(previous[0] - current[0]) * dt, (previous[1] - current[1]) * dt, (previous[2] - current[2]) * dt];
    let projected = dot_source(offset, weighted) / length;
    let scale = projected * k2 + (a - length) * k1;
    // 464970 → 475b57 normalizes `offset`; epsilon is unnecessary because length >= epsilon > 0 here.
    let direction = math::normalize(offset, 0.0);
    let step = scale * dt;
    for axis in 0..3 {
        value[axis] += step * direction[axis];
    }
    true
}

/// The dot product in the source's order of additions: z, then y, then x.
fn dot_source(a: Vec3, b: Vec3) -> f32 {
    let z = a[2] * b[2];
    let y = a[1] * b[1];
    let x = a[0] * b[0];
    (z + y) + x
}
