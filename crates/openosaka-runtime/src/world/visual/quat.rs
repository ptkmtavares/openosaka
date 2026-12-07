//! Unit-quaternion math of the inertialization: the product, the rotation vector and the conversions to and from the
//! Euler triples of a transform.

use std::f64::consts::{PI, TAU};

use super::{DEGENERATE_ANGLE, GIMBAL_COS};

/// Unit quaternion `[w, x, y, z]`; rotates like the column-vector transpose of `local_matrix`'s rotation.
pub(super) type Quat = [f64; 4];

/// Dot product of two quaternions; its sign tells the hemisphere they share.
pub(super) fn dot(a: &Quat, b: &Quat) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The conjugate, the inverse of a unit quaternion.
pub(super) fn conj(q: &Quat) -> Quat {
    [q[0], -q[1], -q[2], -q[3]]
}

/// The Hamilton product `a * b`: `b` first, then `a`.
pub(super) fn mul(a: &Quat, b: &Quat) -> Quat {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// Rotation vector of the shortest-path rotation (angle in [0, pi]).
pub(super) fn rotation_vector(q: &Quat) -> [f64; 3] {
    let sign = if q[0] < 0.0 { -1.0 } else { 1.0 };
    let (w, v) = (q[0] * sign, [q[1] * sign, q[2] * sign, q[3] * sign]);
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let k = if n < DEGENERATE_ANGLE { 2.0 / w.max(DEGENERATE_ANGLE) } else { 2.0 * n.atan2(w) / n };
    v.map(|c| c * k)
}

/// The quaternion of a rotation vector (axis times angle, radians): the inverse of [`rotation_vector`].
pub(super) fn exp(r: &[f64; 3]) -> Quat {
    let angle = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
    let k = if angle < DEGENERATE_ANGLE { 0.5 } else { (angle * 0.5).sin() / angle };
    [(angle * 0.5).cos(), r[0] * k, r[1] * k, r[2] * k]
}

/// The rotation of `local_matrix`: angles are negated, rows are row-vector images; the quaternion is of the transpose.
pub(super) fn euler_to_quat(euler: &[f32; 3]) -> Quat {
    let [a, b, c] = euler.map(|v| -(v as f64));
    let (sa, ca, sb, cb, sc, cc) = (a.sin(), a.cos(), b.sin(), b.cos(), c.sin(), c.cos());
    let r = [
        [cc * cb, -sc * cb, sb],
        [cc * sb * sa + sc * ca, cc * ca - sc * sb * sa, -cb * sa],
        [sc * sa - cc * sb * ca, sc * sb * ca + cc * sa, cb * ca],
    ];
    // Column-vector matrix m = r transposed.
    let m = |i: usize, j: usize| r[j][i];
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [s / 4.0, (m(2, 1) - m(1, 2)) / s, (m(0, 2) - m(2, 0)) / s, (m(1, 0) - m(0, 1)) / s]
    } else if m(0, 0) > m(1, 1) && m(0, 0) > m(2, 2) {
        let s = (1.0 + m(0, 0) - m(1, 1) - m(2, 2)).sqrt() * 2.0;
        [(m(2, 1) - m(1, 2)) / s, s / 4.0, (m(0, 1) + m(1, 0)) / s, (m(0, 2) + m(2, 0)) / s]
    } else if m(1, 1) > m(2, 2) {
        let s = (1.0 + m(1, 1) - m(0, 0) - m(2, 2)).sqrt() * 2.0;
        [(m(0, 2) - m(2, 0)) / s, (m(0, 1) + m(1, 0)) / s, s / 4.0, (m(1, 2) + m(2, 1)) / s]
    } else {
        let s = (1.0 + m(2, 2) - m(0, 0) - m(1, 1)).sqrt() * 2.0;
        [(m(1, 0) - m(0, 1)) / s, (m(0, 2) + m(2, 0)) / s, (m(1, 2) + m(2, 1)) / s, s / 4.0]
    };
    let n = dot(&q, &q).sqrt();
    q.map(|v| v / n)
}

/// Inverse of `euler_to_quat`, on the equivalent Euler triple nearest `reference` (no turn jumps).
pub(super) fn quat_to_euler(q: &Quat, reference: &[f32; 3]) -> [f32; 3] {
    let [w, x, y, z] = *q;
    // Row-vector matrix entries r[i][j] = column-vector matrix [j][i].
    let r00 = 1.0 - 2.0 * (y * y + z * z);
    let r01 = 2.0 * (x * y + w * z);
    let r02 = 2.0 * (x * z - w * y);
    let r10 = 2.0 * (x * y - w * z);
    let r11 = 1.0 - 2.0 * (x * x + z * z);
    let r12 = 2.0 * (y * z + w * x);
    let r22 = 1.0 - 2.0 * (x * x + y * y);
    let [ra, rb, rc] = reference.map(|v| -(v as f64));
    let cos_b = r00.hypot(r01);
    let b = r02.atan2(cos_b);
    let (a, c) = if cos_b > GIMBAL_COS {
        ((-r12).atan2(r22), (-r01).atan2(r00))
    } else if r02 > 0.0 {
        (r10.atan2(r11) - rc, rc)
    } else {
        (rc - r10.atan2(r11), rc)
    };
    let wrap = |reference: f64, v: f64| reference + (v - reference + PI).rem_euclid(TAU) - PI;
    let near = [wrap(ra, a), wrap(rb, b), wrap(rc, c)];
    let alt = [wrap(ra, a + PI), wrap(rb, PI - b), wrap(rc, c + PI)];
    let cost = |e: &[f64; 3]| (e[0] - ra).abs() + (e[1] - rb).abs() + (e[2] - rc).abs();
    let best = if cost(&alt) < cost(&near) { alt } else { near };
    best.map(|v| -v as f32)
}
