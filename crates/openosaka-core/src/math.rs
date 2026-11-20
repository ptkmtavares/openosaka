//! Portable SDK vector and matrix math with explicit binary32 operation ordering.

/// Three-component `f32` vector.
pub type Vec3 = [f32; 3];
/// 4x4 `f32` matrix, row-major: points are row vectors and the translation sits in elements 12..=14.
pub type Mat4 = [f32; 16];

/// Identity matrix.
pub fn identity() -> Mat4 {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
}

/// Matrix product `a * b`, row-major like the rest of the module.
pub fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut result = [0.0; 16];
    for row in 0..4 {
        for column in 0..4 {
            let t0 = a[row * 4] * b[column];
            let t1 = a[row * 4 + 1] * b[4 + column];
            let t2 = a[row * 4 + 2] * b[8 + column];
            let t3 = a[row * 4 + 3] * b[12 + column];
            result[row * 4 + column] = ((t0 + t1) + t2) + t3;
        }
    }
    result
}

/// Node-local transform from `[tx, ty, tz, rx, ry, rz, sx, sy, sz]`: translation, Euler angles in radians, then scale.
pub fn local_matrix(values: &[f32; 9]) -> Mat4 {
    let [tx, ty, tz, rx, ry, rz, xx, yy, zz] = *values;
    let sx = (-(rx as f64)).sin() as f32;
    let sy = (-(ry as f64)).sin() as f32;
    let sz = (-(rz as f64)).sin() as f32;
    let cx = (-(rx as f64)).cos();
    let cy = (-(ry as f64)).cos();
    let cz = (-(rz as f64)).cos();

    let cz_x = (cz * xx as f64) as f32;
    let sz_x = (sz as f64 * xx as f64) as f32;
    let cz_sy = (cz * sy as f64) as f32;
    let cz_sy_sx = (cz_sy as f64 * sx as f64) as f32;
    let sz_cx = (sz as f64 * cx) as f32;
    let cz_cx = (cz * cx) as f32;
    let sz_sy = (sz as f64 * sy as f64) as f32;
    let sz_sy_sx = (sz_sy as f64 * sx as f64) as f32;
    let cy_y = (cy * yy as f64) as f32;
    let sz_sx = (sz as f64 * sx as f64) as f32;
    let cz_sy_cx = (cz_sy as f64 * cx) as f32;
    let sz_sy_cx = (sz_sy as f64 * cx) as f32;
    let cz_sx = (cz * sx as f64) as f32;
    let cy_cx = (cy * cx) as f32;

    let m0 = (cz_x as f64 * cy) as f32;
    let m1 = -((sz_x as f64 * cy) as f32);
    let m2 = (sy as f64 * xx as f64) as f32;
    let m4 = (((cz_sy_sx + sz_cx) as f64) * yy as f64) as f32;
    let m5 = (((cz_cx - sz_sy_sx) as f64) * yy as f64) as f32;
    let m6 = -((cy_y as f64 * sx as f64) as f32);
    let m8 = (((sz_sx - cz_sy_cx) as f64) * zz as f64) as f32;
    let m9 = (((sz_sy_cx + cz_sx) as f64) * zz as f64) as f32;
    let m10 = (cy_cx as f64 * zz as f64) as f32;

    [m0, m1, m2, 0.0, m4, m5, m6, 0.0, m8, m9, m10, 0.0, tx, ty, tz, 1.0]
}

/// Expands the 12-float source bind tail, a row-major 3x4 matrix, into a `Mat4` by transposing it.
pub fn bind_matrix(tail: &[f32; 12]) -> Mat4 {
    [
        tail[0], tail[4], tail[8], 0.0, tail[1], tail[5], tail[9], 0.0, tail[2], tail[6], tail[10], 0.0, tail[3],
        tail[7], tail[11], 1.0,
    ]
}

/// Collider-helper transform: `translation` with Euler `angles` in radians, composed as `Rx · Ry · Rz`.
pub fn helper_matrix(translation: Vec3, angles: Vec3) -> Mat4 {
    let [x, y, z] = angles;
    let cx = (x as f64).cos() as f32;
    let cy = (y as f64).cos() as f32;
    let cz = (z as f64).cos() as f32;
    let sx = (x as f64).sin() as f32;
    let sy = (y as f64).sin() as f32;
    let sz = (z as f64).sin() as f32;

    let rx = [1.0, 0.0, 0.0, 0.0, 0.0, cx, sx, 0.0, 0.0, -sx, cx, 0.0, 0.0, 0.0, 0.0, 1.0];
    let ry = [cy, 0.0, -sy, 0.0, 0.0, 1.0, 0.0, 0.0, sy, 0.0, cy, 0.0, 0.0, 0.0, 0.0, 1.0];
    let rz = [cz, sz, 0.0, 0.0, -sz, cz, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let mut result = multiply(&rx, &multiply(&ry, &rz));
    result[12] = translation[0];
    result[13] = translation[1];
    result[14] = translation[2];
    result
}

/// Preserve the SDK reciprocal estimate that feeds item-position transforms on x86_64.
#[cfg(target_arch = "x86_64")]
#[inline]
fn rcp_ss(value: f32) -> f32 {
    // SAFETY: the intrinsics only need SSE, which every x86_64 target enables; they touch no memory.
    unsafe {
        use core::arch::x86_64::{_mm_cvtss_f32, _mm_rcp_ss, _mm_set_ss};
        _mm_cvtss_f32(_mm_rcp_ss(_mm_set_ss(value)))
    }
}

/// Preserve the SDK reciprocal-square-root estimate that feeds item-origin normalization on x86_64.
#[cfg(target_arch = "x86_64")]
#[inline]
fn rsqrt_ss(value: f32) -> f32 {
    // SAFETY: the intrinsics only need SSE, which every x86_64 target enables; they touch no memory.
    unsafe {
        use core::arch::x86_64::{_mm_cvtss_f32, _mm_rsqrt_ss, _mm_set_ss};
        _mm_cvtss_f32(_mm_rsqrt_ss(_mm_set_ss(value)))
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn rcp_ss(value: f32) -> f32 {
    1.0 / value
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn rsqrt_ss(value: f32) -> f32 {
    1.0 / value.sqrt()
}

fn lane_product(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| a[i] * b[i])
}

fn lane_add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| a[i] + b[i])
}

fn lane_subtract(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn adjacent_pairs([a, b, c, d]: [f32; 4]) -> [f32; 4] {
    [b, a, d, c]
}

fn half_pairs([a, b, c, d]: [f32; 4]) -> [f32; 4] {
    [c, d, a, b]
}

fn rotate_lanes([a, b, c, d]: [f32; 4]) -> [f32; 4] {
    [b, c, d, a]
}

/// Inverse of `matrix`, or an error when its determinant is zero.
pub fn inverse(matrix: &Mat4) -> Result<Mat4, crate::CoreError> {
    // Paired-column cofactor expansion. Keep each multiply/add/subtract stored
    // separately: factoring the 3x3 determinants changes rounding and signed
    // zero. Observable grouping: copied Runtime 0048e0ea..0048e303.
    let c0 = [matrix[0], matrix[4], matrix[8], matrix[12]];
    let c1 = [matrix[9], matrix[13], matrix[1], matrix[5]];
    let c2 = [matrix[2], matrix[6], matrix[10], matrix[14]];
    let c3 = [matrix[11], matrix[15], matrix[3], matrix[7]];
    let p23 = adjacent_pairs(lane_product(c3, c2));
    let p12 = adjacent_pairs(lane_product(c1, c2));
    let p13 = adjacent_pairs(lane_product(half_pairs(c1), c3));
    let c2_half = half_pairs(c2);

    let mut minor0 = lane_subtract(lane_product(c1, half_pairs(p23)), lane_product(c1, p23));
    minor0 = lane_subtract(lane_add(lane_product(c3, p12), minor0), lane_product(c3, half_pairs(p12)));
    minor0 = lane_subtract(lane_add(lane_product(c2_half, p13), minor0), lane_product(c2_half, half_pairs(p13)));

    let terms = lane_product(c0, minor0);
    let determinant = (terms[1] + terms[3]) + (terms[0] + terms[2]);
    if determinant == 0.0 {
        return Err(crate::CoreError::SingularMatrix);
    }

    let p01 = adjacent_pairs(lane_product(c0, c1));
    let p03 = adjacent_pairs(lane_product(c3, c0));
    let p02 = adjacent_pairs(lane_product(c0, c2_half));

    let partial2 = half_pairs(lane_subtract(lane_product(half_pairs(p13), c0), lane_product(p13, c0)));
    let partial2 = lane_subtract(lane_product(c3, half_pairs(p01)), lane_add(lane_product(c3, p01), partial2));
    let minor2 = lane_subtract(lane_add(lane_product(c1, p03), partial2), lane_product(c1, half_pairs(p03)));

    let partial1 = half_pairs(lane_subtract(lane_product(half_pairs(p23), c0), lane_product(p23, c0)));
    let partial1 =
        lane_add(lane_subtract(partial1, lane_product(p03, c2_half)), lane_product(half_pairs(p03), c2_half));
    let minor1 = lane_subtract(lane_add(partial1, lane_product(c3, p02)), lane_product(c3, half_pairs(p02)));

    let partial3 = half_pairs(lane_subtract(lane_product(half_pairs(p12), c0), lane_product(p12, c0)));
    let partial3 =
        lane_subtract(lane_subtract(lane_product(p01, c2_half), partial3), lane_product(half_pairs(p01), c2_half));
    let minor3 = lane_add(lane_product(half_pairs(p02), c1), lane_subtract(partial3, lane_product(p02, c1)));

    // Inverse uses 2*r - determinant*(r*r); homogeneous position differs.
    let estimate = rcp_ss(determinant);
    let reciprocal = (estimate + estimate) - determinant * (estimate * estimate);
    let mut result = [0.0; 16];
    for (row, minor) in [minor0, minor1, minor2, minor3].iter().enumerate() {
        for column in 0..4 {
            result[row * 4 + column] = minor[column] * reciprocal;
        }
    }
    Ok(result)
}

/// Unit vector along `vector`, or zero when its squared length is below `epsilon`.
pub fn normalize(vector: Vec3, epsilon: f32) -> Vec3 {
    let x2 = vector[0] * vector[0];
    let y2 = vector[1] * vector[1];
    let z2 = vector[2] * vector[2];
    let square = (x2 + y2) + z2;
    if epsilon > square {
        return [0.0; 3];
    }
    let estimate = rsqrt_ss(square);
    let correction = 3.0 - ((square * estimate) * estimate);
    let factor = (0.5 * estimate) * correction;
    [vector[0] * factor, vector[1] * factor, vector[2] * factor]
}

fn transform_component(vector: Vec3, matrix: &Mat4, column: usize) -> f32 {
    let t0 = vector[0] * matrix[column];
    let t1 = vector[1] * matrix[4 + column];
    let t2 = vector[2] * matrix[8 + column];
    (t0 + t1) + t2
}

/// SDK Float4 point transform (4649d0), retaining w without perspective division.
pub fn transform_point4(vector: Vec3, matrix: &Mat4) -> [f32; 4] {
    std::array::from_fn(|column| {
        let t0 = vector[0] * matrix[column];
        let t1 = vector[1] * matrix[4 + column];
        let t2 = vector[2] * matrix[8 + column];
        (t0 + t1) + (t2 + matrix[12 + column])
    })
}

/// Transforms `vector` as a point by `matrix`, dividing by the resulting w.
pub fn transform_position(vector: Vec3, matrix: &Mat4) -> Vec3 {
    let [x, y, z, w] = transform_point4(vector, matrix);

    // Position transforms refine after the first w*r product, unlike inverse().
    let estimate = rcp_ss(w);
    let correction = (w * estimate) * estimate;
    let reciprocal = (estimate + estimate) - correction;
    [x * reciprocal, y * reciprocal, z * reciprocal]
}

/// Transforms `vector` as a direction by `matrix`, ignoring translation.
pub fn transform_normal(vector: Vec3, matrix: &Mat4) -> Vec3 {
    [
        transform_component(vector, matrix, 0),
        transform_component(vector, matrix, 1),
        transform_component(vector, matrix, 2),
    ]
}

/// Component-wise sum `a + b`.
pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Component-wise difference `a - b`.
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `vector` with every component multiplied by `factor`.
pub fn scale(vector: Vec3, factor: f32) -> Vec3 {
    [vector[0] * factor, vector[1] * factor, vector[2] * factor]
}

/// `a + (b - a) * t`, the unclamped linear interpolation from `a` to `b`.
pub fn lerp(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    add(a, scale(sub(b, a), t))
}

/// Cross product `a × b`.
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Dot product, rounded product by product and summed `(x + y) + z`.
/// For the camera and cloth source order, use [`dot_zyx`].
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    let x = a[0] * b[0];
    let y = a[1] * b[1];
    let z = a[2] * b[2];
    (x + y) + z
}

/// Dot product summed `(z + y) + x`, the source's camera and cloth arithmetic order.
pub fn dot_zyx(a: Vec3, b: Vec3) -> f32 {
    let z = a[2] * b[2];
    let y = a[1] * b[1];
    let x = a[0] * b[0];
    (z + y) + x
}

/// Euclidean length, `sqrt((x * x + y * y) + z * z)`.
pub fn length(vector: Vec3) -> f32 {
    dot(vector, vector).sqrt()
}

/// Right-handed view matrix from `eye` toward `target`, with `up` steering the roll.
pub fn look_at_rh(eye: Vec3, target: Vec3, up: Vec3, epsilon: f32) -> Mat4 {
    let z = normalize([eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]], epsilon);
    let x = normalize(cross(up, z), epsilon);
    let y = cross(z, x);
    [x[0], y[0], z[0], 0.0, x[1], y[1], z[1], 0.0, x[2], y[2], z[2], 0.0, -dot(x, eye), -dot(y, eye), -dot(z, eye), 1.0]
}

/// Right-handed perspective projection with vertical field of view `fov` in radians; depth maps to 0..=1.
pub fn projection(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let half_angle = fov * 0.5;
    let cosine = (half_angle as f64).cos() as f32;
    let sine = (half_angle as f64).sin() as f32;
    let cotangent = cosine / sine;
    let depth = far / (near - far);
    let mut result = [0.0; 16];
    result[0] = cotangent / aspect;
    result[5] = cotangent;
    result[10] = depth;
    result[11] = -1.0;
    result[14] = depth * near;
    result
}

/// Matrix from the rotation between directions `a` and `b` (neither is normalized), then `translation`.
pub fn quat_matrix(a: Vec3, b: Vec3, translation: Vec3) -> Mat4 {
    let cross = cross(a, b);
    let dot = (a[2] * b[2] + a[1] * b[1]) + a[0] * b[0];
    let denominator = ((dot + 1.0) * 2.0).sqrt();
    let x = cross[0] / denominator;
    let y = cross[1] / denominator;
    let z = cross[2] / denominator;
    let w = denominator * 0.5;
    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let wx = w * x;
    let wy = w * y;
    let wz = w * z;
    let twice = |value: f32| value + value;

    [
        1.0 - twice(yy + zz),
        twice(xy + wz),
        twice(xz - wy),
        0.0,
        twice(xy - wz),
        1.0 - twice(xx + zz),
        twice(yz + wx),
        0.0,
        twice(xz + wy),
        twice(yz - wx),
        1.0 - twice(xx + yy),
        0.0,
        translation[0],
        translation[1],
        translation[2],
        1.0,
    ]
}

/// Returns `(cos, sin)` using Cody-Waite quadrant reduction and the SDK lane polynomials.
/// NaN outputs do not specify a payload or sign. Source: SDK `004986a0`, dispatch `00515284` → `0048e620`.
pub fn sdk_sincos(angle: f32) -> (f32, f32) {
    const C100: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
    const C110: [f32; 4] = [1.0, -0.5, 1.0, -0.5];
    const C120: [f32; 4] = [-0.16666655, 0.041666646, -0.16666655, 0.041666646];
    const C130: [f32; 4] = [0.00833216, -0.0013887316, 0.00833216, -0.0013887316];
    const C140: [f32; 4] = [-0.00019515282, 0.000024433157, -0.00019515282, 0.000024433157];
    const C180: f32 = 8_388_608.0;
    const C190: [f32; 4] = [1.5703125, 0.0004837513, 7.5495336e-8, 2.563344e-12];
    const C1A0: f32 = 0.63661975;
    const SIGN: u32 = 0x8000_0000;
    const MANTISSA: u32 = 0x007f_ffff;

    let sign = angle.to_bits() & SIGN;
    let magnitude = f32::from_bits(angle.to_bits() & !SIGN);
    let biased = magnitude * C1A0 + C180;
    let quadrant = biased - C180;
    let mut split = lane_product(C190, [quadrant; 4]);
    let mut reduced = lane_subtract([magnitude; 4], split);
    for _ in 0..3 {
        split = rotate_lanes(split);
        reduced = lane_subtract(reduced, split);
    }

    let square = lane_product(reduced, reduced);
    let integer = biased.to_bits() & MANTISSA;
    let odd = integer & 1;
    let sin_sign = (((integer - odd) & 2) << 30) ^ sign;
    let cos_sign = ((integer + odd) & 2) << 30;
    let mut polynomial = lane_product(C140, square);
    for constant in [C130, C120] {
        polynomial = lane_product(lane_add(polynomial, constant), square);
    }
    polynomial = lane_add(polynomial, C110);
    let unpacked = [reduced[0], square[0], reduced[1], square[1]];
    let values = lane_add(lane_product(polynomial, unpacked), C100);
    let [cos, sin, ..] = if odd == 0 { adjacent_pairs(values) } else { values };
    (f32::from_bits(cos.to_bits() ^ cos_sign), f32::from_bits(sin.to_bits() ^ sin_sign))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f32, expected: f32, tolerance: f32) {
        assert!((actual - expected).abs() <= tolerance, "{actual:?} != {expected:?}");
    }

    #[cfg(target_arch = "x86_64")]
    fn rcp_estimate(value: f32) -> f32 {
        // SAFETY: the intrinsics only need SSE, which every x86_64 target enables; they touch no memory.
        unsafe {
            use core::arch::x86_64::{_mm_cvtss_f32, _mm_rcp_ss, _mm_set_ss};
            _mm_cvtss_f32(_mm_rcp_ss(_mm_set_ss(value)))
        }
    }

    #[cfg(target_arch = "x86_64")]
    fn rsqrt_estimate(value: f32) -> f32 {
        // SAFETY: the intrinsics only need SSE, which every x86_64 target enables; they touch no memory.
        unsafe {
            use core::arch::x86_64::{_mm_cvtss_f32, _mm_rsqrt_ss, _mm_set_ss};
            _mm_cvtss_f32(_mm_rsqrt_ss(_mm_set_ss(value)))
        }
    }

    #[cfg(target_arch = "x86_64")]
    fn inverse_refined_reciprocal(det: f32) -> f32 {
        let r = rcp_estimate(det);
        (r + r) - det * (r * r)
    }

    #[cfg(target_arch = "x86_64")]
    fn position_refined_reciprocal(w: f32) -> f32 {
        let r = rcp_estimate(w);
        (r + r) - (w * r) * r
    }

    #[test]
    fn identity_has_sdk_row_vector_layout() {
        assert_eq!(identity(), [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,]);
    }

    #[test]
    fn multiply_sums_four_products_left_to_right() {
        let mut a = [0.0; 16];
        let mut b = [0.0; 16];
        a[0] = 1.0e20;
        a[1] = -1.0e20;
        a[2] = 3.0;
        b[0] = 1.0;
        b[4] = 1.0;
        b[8] = 1.0;
        assert_eq!(multiply(&a, &b)[0].to_bits(), 3.0_f32.to_bits());
    }

    #[test]
    fn local_matrix_keeps_negative_angle_rotation_and_row_vector_translation() {
        let local = local_matrix(&[10.0, 20.0, 30.0, std::f32::consts::FRAC_PI_2, 0.0, 0.0, 2.0, 3.0, 4.0]);
        let point = transform_position([0.0, 1.0, 0.0], &local);
        close(point[0], 10.0, 1.0e-5);
        close(point[1], 20.0, 1.0e-5);
        close(point[2], 33.0, 1.0e-5);
    }

    #[test]
    fn bind_matrix_expands_the_source_tail_transposed() {
        assert_eq!(
            bind_matrix(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]),
            [1.0, 5.0, 9.0, 0.0, 2.0, 6.0, 10.0, 0.0, 3.0, 7.0, 11.0, 0.0, 4.0, 8.0, 12.0, 1.0,]
        );
    }

    #[test]
    fn helper_matrix_uses_rx_times_ry_times_rz_hierarchy() {
        let matrix = helper_matrix([0.0; 3], [std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2, 0.0]);
        let point = transform_position([0.0, 1.0, 0.0], &matrix);
        close(point[0], 1.0, 1.0e-5);
        close(point[1], 0.0, 1.0e-5);
        close(point[2], 0.0, 1.0e-5);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn inverse_scales_cofactors_with_the_refined_sse_reciprocal() {
        let matrix = [2.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 0.0, 0.0, 7.0];
        let inverse = inverse(&matrix).unwrap();
        let expected = 30.0 * inverse_refined_reciprocal(210.0);
        assert_eq!(inverse[15].to_bits(), expected.to_bits());
    }

    #[test]
    fn inverse_of_nonsymmetric_matrix_composes_to_identity() {
        let matrix = [2.0, 1.0, 0.0, 1.0, 0.0, 3.0, 1.0, 0.0, 0.0, 0.0, 4.0, 1.0, 0.0, 0.0, 0.0, 5.0];
        let inverse = inverse(&matrix).unwrap();
        let product = multiply(&matrix, &inverse);
        for row in 0..4 {
            for column in 0..4 {
                close(product[row * 4 + column], if row == column { 1.0 } else { 0.0 }, 2.0e-5);
            }
        }
    }

    #[test]
    fn inverse_reports_singular_input_with_context() {
        let singular = [1.0, 2.0, 3.0, 4.0, 1.0, 2.0, 3.0, 4.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0];
        let error = inverse(&singular).unwrap_err().to_string();
        assert!(error.contains("inverse") && error.contains("singular"), "{error}");
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn normalize_uses_the_refined_sse_rsqrt() {
        let vector = [3.0, 4.0, 0.0];
        let square = 25.0_f32;
        let r = rsqrt_estimate(square);
        let factor = (0.5 * r) * (3.0 - (square * r) * r);
        let expected = [vector[0] * factor, vector[1] * factor, 0.0];
        assert_eq!(normalize(vector, 0.0).map(f32::to_bits), expected.map(f32::to_bits));
    }

    #[test]
    fn normalize_returns_zero_below_epsilon() {
        assert_eq!(normalize([0.01, 0.0, 0.0], 0.001), [0.0; 3]);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn transform_position_uses_homogeneous_refinement_grouping() {
        let mut matrix = identity();
        matrix[3] = 0.25;
        matrix[7] = 0.125;
        matrix[12] = 1.0;
        matrix[15] = 0.5;
        let vector = [2.0, 1.0, 0.0];
        let w = ((vector[0] * matrix[3] + vector[1] * matrix[7]) + vector[2] * matrix[11]) + matrix[15];
        let reciprocal = position_refined_reciprocal(w);
        let expected = [3.0 * reciprocal, 1.0 * reciprocal, 0.0];
        assert_eq!(transform_position(vector, &matrix).map(f32::to_bits), expected.map(f32::to_bits));
    }

    #[test]
    fn light_point_transform_keeps_homogeneous_w_without_refining_it() {
        let mut matrix = identity();
        matrix[3] = 0.25;
        matrix[7] = 0.125;
        matrix[12] = 1.0;
        matrix[15] = 0.5;
        assert_eq!(transform_point4([2.0, 1.0, 0.0], &matrix), [3.0, 1.0, 0.0, 1.125]);
        assert_eq!(transform_point4([12.0, 300.0, 0.0], &identity()), [12.0, 300.0, 0.0, 1.0]);
    }

    #[test]
    fn transform_normal_ignores_translation() {
        let mut matrix = identity();
        matrix[12..15].copy_from_slice(&[91.0, -32.0, 17.0]);
        assert_eq!(transform_normal([1.0, 2.0, 3.0], &matrix), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn look_at_rh_places_eye_in_negative_view_translation() {
        let view = look_at_rh([0.0, 0.0, 5.0], [0.0; 3], [0.0, 1.0, 0.0], 1.0e-6);
        let expected = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -5.0, 1.0];
        for (actual, expected) in view.into_iter().zip(expected) {
            close(actual, expected, 1.0e-6);
        }
    }

    #[test]
    fn projection_maps_rh_near_and_far_planes_to_zero_and_one() {
        let projection = projection(std::f32::consts::FRAC_PI_2, 2.0, 1.0, 11.0);
        let near = transform_position([0.0, 0.0, -1.0], &projection);
        let far = transform_position([0.0, 0.0, -11.0], &projection);
        close(projection[0], 0.5, 1.0e-6);
        close(projection[5], 1.0, 1.0e-6);
        close(projection[11], -1.0, 0.0);
        close(near[2], 0.0, 1.0e-6);
        close(far[2], 1.0, 1.0e-6);
    }

    #[test]
    fn quat_matrix_does_not_normalize_its_direction_inputs() {
        let matrix = quat_matrix([2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]);
        let point = transform_position([1.0, 0.0, 0.0], &matrix);
        close(point[0], -3.0, 1.0e-6);
        close(point[1], 2.0, 1.0e-6);
        close(point[2], 0.0, 1.0e-6);
    }

    #[test]
    fn dot_and_length_sum_left_to_right() {
        // (1e8 + 1) rounds to 1e8 in f32, so the grouping `(x + y) + z` is visible; `x + (y + z)` would give 1.
        assert_eq!(dot([1.0e8, 1.0, -1.0e8], [1.0; 3]), 0.0);
        assert_eq!(length([3.0, 4.0, 12.0]), 13.0);
        assert_eq!(cross([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
        assert_eq!(lerp([0.0; 3], [2.0, 4.0, 6.0], 0.5), [1.0, 2.0, 3.0]);
    }

    // Previous implementation, kept independent of the portable lane operations.
    #[cfg(target_arch = "x86_64")]
    mod sse_reference {
        use super::{Mat4, Vec3, rcp_estimate, rsqrt_estimate};

        use core::arch::x86_64::{
            __m128, _mm_add_epi32, _mm_add_ps, _mm_and_ps, _mm_andnot_ps, _mm_castps_si128, _mm_castsi128_ps,
            _mm_loadu_ps, _mm_mul_ps, _mm_or_ps, _mm_setzero_ps, _mm_shuffle_ps, _mm_slli_epi32, _mm_storeu_ps,
            _mm_sub_epi32, _mm_sub_ps, _mm_unpacklo_ps, _mm_xor_ps,
        };

        // `_mm_shuffle_ps(v, v)` selectors: result lane i takes source lane (imm >> 2i) & 3.
        const ADJACENT_PAIRS: i32 = 0xB1; // [1, 0, 3, 2]
        const HALF_PAIRS: i32 = 0x4E; // [2, 3, 0, 1]
        const ROTATE_LANES: i32 = 0x39; // [1, 2, 3, 0]

        fn load(v: [f32; 4]) -> __m128 {
            // SAFETY: `v` is four readable f32 lanes; the load is unaligned-OK.
            unsafe { _mm_loadu_ps(v.as_ptr()) }
        }

        fn store(v: __m128) -> [f32; 4] {
            let mut out = [0.0f32; 4];
            // SAFETY: `out` has room for four f32 lanes.
            unsafe { _mm_storeu_ps(out.as_mut_ptr(), v) };
            out
        }

        fn lane_product(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            // SAFETY: `_mm_mul_ps` only needs SSE, which every x86_64 target enables; it touches no memory.
            store(unsafe { _mm_mul_ps(load(a), load(b)) })
        }

        fn lane_add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            // SAFETY: `_mm_add_ps` only needs SSE, which every x86_64 target enables; it touches no memory.
            store(unsafe { _mm_add_ps(load(a), load(b)) })
        }

        fn lane_subtract(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            // SAFETY: `_mm_sub_ps` only needs SSE, which every x86_64 target enables; it touches no memory.
            store(unsafe { _mm_sub_ps(load(a), load(b)) })
        }

        fn adjacent_pairs(v: [f32; 4]) -> [f32; 4] {
            let v = load(v);
            // SAFETY: SSE is the x86_64 baseline.
            store(unsafe { _mm_shuffle_ps::<ADJACENT_PAIRS>(v, v) })
        }

        fn half_pairs(v: [f32; 4]) -> [f32; 4] {
            let v = load(v);
            // SAFETY: SSE is the x86_64 baseline.
            store(unsafe { _mm_shuffle_ps::<HALF_PAIRS>(v, v) })
        }

        /// Inverse of `matrix`, or an error when its determinant is zero.
        pub(super) fn inverse(matrix: &Mat4) -> Result<Mat4, crate::CoreError> {
            // Paired-column cofactor expansion. Keep each multiply/add/subtract stored
            // separately: factoring the 3x3 determinants changes rounding and signed
            // zero. Observable grouping: copied Runtime 0048e0ea..0048e303.
            let c0 = [matrix[0], matrix[4], matrix[8], matrix[12]];
            let c1 = [matrix[9], matrix[13], matrix[1], matrix[5]];
            let c2 = [matrix[2], matrix[6], matrix[10], matrix[14]];
            let c3 = [matrix[11], matrix[15], matrix[3], matrix[7]];
            let p23 = adjacent_pairs(lane_product(c3, c2));
            let p12 = adjacent_pairs(lane_product(c1, c2));
            let p13 = adjacent_pairs(lane_product(half_pairs(c1), c3));
            let c2_half = half_pairs(c2);

            let mut minor0 = lane_subtract(lane_product(c1, half_pairs(p23)), lane_product(c1, p23));
            minor0 = lane_subtract(lane_add(lane_product(c3, p12), minor0), lane_product(c3, half_pairs(p12)));
            minor0 =
                lane_subtract(lane_add(lane_product(c2_half, p13), minor0), lane_product(c2_half, half_pairs(p13)));

            let terms = lane_product(c0, minor0);
            let determinant = (terms[1] + terms[3]) + (terms[0] + terms[2]);
            if determinant == 0.0 {
                return Err(crate::CoreError::SingularMatrix);
            }

            let p01 = adjacent_pairs(lane_product(c0, c1));
            let p03 = adjacent_pairs(lane_product(c3, c0));
            let p02 = adjacent_pairs(lane_product(c0, c2_half));

            let partial2 = half_pairs(lane_subtract(lane_product(half_pairs(p13), c0), lane_product(p13, c0)));
            let partial2 = lane_subtract(lane_product(c3, half_pairs(p01)), lane_add(lane_product(c3, p01), partial2));
            let minor2 = lane_subtract(lane_add(lane_product(c1, p03), partial2), lane_product(c1, half_pairs(p03)));

            let partial1 = half_pairs(lane_subtract(lane_product(half_pairs(p23), c0), lane_product(p23, c0)));
            let partial1 =
                lane_add(lane_subtract(partial1, lane_product(p03, c2_half)), lane_product(half_pairs(p03), c2_half));
            let minor1 = lane_subtract(lane_add(partial1, lane_product(c3, p02)), lane_product(c3, half_pairs(p02)));

            let partial3 = half_pairs(lane_subtract(lane_product(half_pairs(p12), c0), lane_product(p12, c0)));
            let partial3 = lane_subtract(
                lane_subtract(lane_product(p01, c2_half), partial3),
                lane_product(half_pairs(p01), c2_half),
            );
            let minor3 = lane_add(lane_product(half_pairs(p02), c1), lane_subtract(partial3, lane_product(p02, c1)));

            // Inverse uses 2*r - determinant*(r*r); homogeneous position differs.
            let estimate = rcp_estimate(determinant);
            let reciprocal = (estimate + estimate) - determinant * (estimate * estimate);
            let mut result = [0.0; 16];
            for (row, minor) in [minor0, minor1, minor2, minor3].iter().enumerate() {
                for column in 0..4 {
                    result[row * 4 + column] = minor[column] * reciprocal;
                }
            }
            Ok(result)
        }

        /// Unit vector along `vector`, or zero when its squared length is below `epsilon`.
        pub(super) fn normalize(vector: Vec3, epsilon: f32) -> Vec3 {
            let x2 = vector[0] * vector[0];
            let y2 = vector[1] * vector[1];
            let z2 = vector[2] * vector[2];
            let square = (x2 + y2) + z2;
            if epsilon > square {
                return [0.0; 3];
            }
            let estimate = rsqrt_estimate(square);
            let correction = 3.0 - ((square * estimate) * estimate);
            let factor = (0.5 * estimate) * correction;
            [vector[0] * factor, vector[1] * factor, vector[2] * factor]
        }

        /// SDK Float4 point transform (4649d0), retaining w without perspective division.
        pub(super) fn transform_point4(vector: Vec3, matrix: &Mat4) -> [f32; 4] {
            std::array::from_fn(|column| {
                let t0 = vector[0] * matrix[column];
                let t1 = vector[1] * matrix[4 + column];
                let t2 = vector[2] * matrix[8 + column];
                (t0 + t1) + (t2 + matrix[12 + column])
            })
        }

        /// Transforms `vector` as a point by `matrix`, dividing by the resulting w.
        pub(super) fn transform_position(vector: Vec3, matrix: &Mat4) -> Vec3 {
            let [x, y, z, w] = transform_point4(vector, matrix);

            // Position transforms refine after the first w*r product, unlike inverse().
            let estimate = rcp_estimate(w);
            let correction = (w * estimate) * estimate;
            let reciprocal = (estimate + estimate) - correction;
            [x * reciprocal, y * reciprocal, z * reciprocal]
        }

        type Lanes = [u32; 4];

        fn lanes(bits: Lanes) -> __m128 {
            // SAFETY: `bits` is four readable, unaligned-OK 32-bit lanes; a plain load keeps every bit pattern.
            unsafe { _mm_loadu_ps(bits.as_ptr().cast()) }
        }

        fn unlanes(value: __m128) -> Lanes {
            let mut bits = [0u32; 4];
            // SAFETY: `bits` has room for four 32-bit lanes.
            unsafe { _mm_storeu_ps(bits.as_mut_ptr().cast(), value) };
            bits
        }

        /// SDK packed sine/cosine `004986a0` (live dispatch `00515284` -> `0048e620`): Cody-Waite
        /// quadrant reduction and lane polynomials with the original PE constant vectors.
        /// Returns `(cos, sin)`. Libm differs on captured walk yaws; do not substitute it.
        pub(super) fn sdk_sincos(angle: f32) -> (f32, f32) {
            const C100: Lanes = [0x0, 0x3f80_0000, 0x0, 0x3f80_0000];
            const C110: Lanes = [0x3f80_0000, 0xbf00_0000, 0x3f80_0000, 0xbf00_0000];
            const C120: Lanes = [0xbe2a_aaa3, 0x3d2a_aaa5, 0xbe2a_aaa3, 0x3d2a_aaa5];
            const C130: Lanes = [0x3c08_839d, 0xbab6_061a, 0x3c08_839d, 0xbab6_061a];
            const C140: Lanes = [0xb94c_a1f0, 0x37cc_f5ce, 0xb94c_a1f0, 0x37cc_f5ce];
            const C150: Lanes = [2; 4];
            const C160: Lanes = [1; 4];
            const C170: Lanes = [0x007f_ffff; 4];
            const C180: Lanes = [0x4b00_0000; 4];
            const C190: Lanes = [0x3fc9_0000, 0x39fd_a000, 0x33a2_2000, 0x2c34_611a];
            const C1A0: Lanes = [0x3f22_f983; 4];
            const C1B0: Lanes = [0x8000_0000; 4];
            const C1C0: Lanes = [0x7fff_ffff; 4];
            // SAFETY: every intrinsic below is SSE/SSE2, the x86_64 baseline.
            let result = unsafe {
                let bits = _mm_castps_si128;
                let float = _mm_castsi128_ps;
                // `(value & C150) << 30` moves the quadrant's low bit pair into the sign/exponent position.
                let quadrant_bits = |value: __m128| float(_mm_slli_epi32::<30>(bits(_mm_and_ps(value, lanes(C150)))));

                let input = lanes([angle.to_bits(); 4]);
                let sign = _mm_and_ps(input, lanes(C1B0));
                let magnitude = _mm_and_ps(input, lanes(C1C0));
                let biased = _mm_add_ps(_mm_mul_ps(magnitude, lanes(C1A0)), lanes(C180));
                let quadrant = _mm_sub_ps(biased, lanes(C180));
                let mut split = _mm_mul_ps(lanes(C190), quadrant);
                let mut reduced = _mm_sub_ps(magnitude, split);
                for _ in 0..3 {
                    split = _mm_shuffle_ps::<ROTATE_LANES>(split, split);
                    reduced = _mm_sub_ps(reduced, split);
                }
                let square = _mm_mul_ps(reduced, reduced);
                let integer = _mm_and_ps(biased, lanes(C170));
                let odd = _mm_and_ps(integer, lanes(C160));
                let sin_sign = _mm_xor_ps(quadrant_bits(float(_mm_sub_epi32(bits(integer), bits(odd)))), sign);
                let cos_sign = quadrant_bits(float(_mm_add_epi32(bits(integer), bits(odd))));
                // `odd` is 0 or 1, so `0 - odd` is the all-ones mask exactly when the quadrant is odd.
                let swap = float(_mm_sub_epi32(bits(_mm_setzero_ps()), bits(odd)));
                let mut polynomial = _mm_mul_ps(lanes(C140), square);
                for constant in [C130, C120] {
                    polynomial = _mm_mul_ps(_mm_add_ps(polynomial, lanes(constant)), square);
                }
                // The final step multiplies by unpcklps(reduced, square) instead of square.
                polynomial = _mm_add_ps(polynomial, lanes(C110));
                let values = _mm_add_ps(_mm_mul_ps(polynomial, _mm_unpacklo_ps(reduced, square)), lanes(C100));
                let kept = _mm_and_ps(swap, values);
                let other = _mm_andnot_ps(swap, values);
                let selected = _mm_or_ps(kept, _mm_shuffle_ps::<ADJACENT_PAIRS>(other, other));
                unlanes(_mm_xor_ps(selected, _mm_unpacklo_ps(cos_sign, sin_sign)))
            };
            (f32::from_bits(result[0]), f32::from_bits(result[1]))
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn portable_lanes_match_sse() {
        fn check<const N: usize>(actual: [f32; N], expected: [f32; N], case: usize) {
            for (lane, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
                if expected.is_nan() {
                    assert!(actual.is_nan(), "case {case}, lane {lane}: {actual:?} is not NaN");
                } else {
                    assert_eq!(actual.to_bits(), expected.to_bits(), "case {case}, lane {lane}");
                }
            }
        }

        let mut state = 0x9e37_79b9_u32;
        let mut word = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for case in 0..1_000_000 {
            let angle = f32::from_bits(word());
            let (cos, sin) = sdk_sincos(angle);
            let (sse_cos, sse_sin) = sse_reference::sdk_sincos(angle);
            assert_eq!(
                [cos.to_bits(), sin.to_bits()],
                [sse_cos.to_bits(), sse_sin.to_bits()],
                "angle {angle:?} ({:#010x})",
                angle.to_bits()
            );

            let mut component = || {
                let bits = word();
                match case % 8 {
                    0 => f32::from_bits(bits & 0x807f_ffff),                 // subnormal
                    1 => f32::from_bits(bits & 0x8000_0000),                 // signed zero
                    2 => f32::from_bits((bits & 0x807f_ffff) | 0x7f00_0000), // huge finite
                    _ => (bits as i32 as f32) * (1.0 / 8_388_608.0),
                }
            };
            let vector = std::array::from_fn(|_| component());
            let matrix = std::array::from_fn(|_| component());
            let epsilon = if case % 2 == 0 { 0.0 } else { f32::MIN_POSITIVE };
            check(normalize(vector, epsilon), sse_reference::normalize(vector, epsilon), case);
            check(transform_position(vector, &matrix), sse_reference::transform_position(vector, &matrix), case);
            match (inverse(&matrix), sse_reference::inverse(&matrix)) {
                (Ok(actual), Ok(expected)) => check(actual, expected, case),
                (Err(crate::CoreError::SingularMatrix), Err(crate::CoreError::SingularMatrix)) => (),
                (actual, expected) => panic!("case {case}: {actual:?} != {expected:?}"),
            }
        }
        for angle in std::hint::black_box([0.0, -0.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN]) {
            let (cos, sin) = sdk_sincos(angle);
            let (sse_cos, sse_sin) = sse_reference::sdk_sincos(angle);
            assert_eq!(
                [cos.to_bits(), sin.to_bits()],
                [sse_cos.to_bits(), sse_sin.to_bits()],
                "angle {angle:?} ({:#010x})",
                angle.to_bits()
            );
        }
    }
}
