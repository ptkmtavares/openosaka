//! Blending of two consecutive presented states (presentation interpolation).
//!
//! Plain per-element mixing of two rotation matrices shortens the bones in between (the halfway matrix of a 90
//! degree turn has columns of length 0.71). Transforms therefore mix as translation (lerp), rotation (nlerp of the
//! quaternions of their polar decomposition) and stretch (lerp), which keeps bone lengths and scale.
#![expect(clippy::neg_cmp_op_on_partial_ord, reason = "bit-exact source arithmetic: keep the original form")]

pub(crate) type M3 = [[f32; 3]; 3];

/// A 3x3 determinant at or below this magnitude counts as singular (no inverse, no polar rotation).
const SINGULAR_DETERMINANT: f32 = 1e-12;
/// Newton iterations of the polar decomposition before it is accepted as it stands.
const POLAR_MAX_ITERATIONS: usize = 24;
/// The polar iteration has converged once no matrix element moves by more than this.
const POLAR_CONVERGED: f32 = 1e-7;

/// Linear mix; equal bits and non-finite pairs pass through exactly, `t == 1` returns `b` exactly.
pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    if a.to_bits() == b.to_bits() || !(a.is_finite() && b.is_finite()) { b } else { a * (1.0 - t) + b * t }
}

pub(crate) fn mix_all<const N: usize>(a: &[f32; N], b: &[f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|index| mix(a[index], b[index], t))
}

pub(crate) fn mix_rows<const R: usize>(a: &[[f32; 4]; R], b: &[[f32; 4]; R], t: f32) -> [[f32; 4]; R] {
    std::array::from_fn(|row| mix_all(&a[row], &b[row], t))
}

fn matmul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

fn transpose(m: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| m[j][i]))
}

fn determinant(m: &M3) -> f32 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// `(m^-1)^T`: the cofactor matrix over the determinant.
fn inverse_transpose(m: &M3) -> Option<M3> {
    let det = determinant(m);
    if !(det.abs() > SINGULAR_DETERMINANT) {
        return None;
    }
    let cofactor = |i: usize, j: usize| {
        let (r0, r1) = ((i + 1) % 3, (i + 2) % 3);
        let (c0, c1) = ((j + 1) % 3, (j + 2) % 3);
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    Some(std::array::from_fn(|i| std::array::from_fn(|j| cofactor(i, j) / det)))
}

/// The rotation `R` of `m = R * S` (`S` symmetric): Newton iteration `R <- (R + R^-T) / 2`. `None` for a
/// singular or mirrored matrix, which the caller mixes linearly instead.
fn polar_rotation(m: &M3) -> Option<M3> {
    if !(determinant(m) > SINGULAR_DETERMINANT) {
        return None;
    }
    let mut rotation = *m;
    for _ in 0..POLAR_MAX_ITERATIONS {
        let inverse = inverse_transpose(&rotation)?;
        let next: M3 = std::array::from_fn(|i| std::array::from_fn(|j| 0.5 * (rotation[i][j] + inverse[i][j])));
        let delta = (0..9).map(|k| (next[k / 3][k % 3] - rotation[k / 3][k % 3]).abs()).fold(0.0, f32::max);
        rotation = next;
        if delta < POLAR_CONVERGED {
            break;
        }
    }
    Some(rotation)
}

/// `[w, x, y, z]` of a rotation matrix.
fn quaternion(r: &M3) -> [f32; 4] {
    let trace = r[0][0] + r[1][1] + r[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [0.25 * s, (r[2][1] - r[1][2]) / s, (r[0][2] - r[2][0]) / s, (r[1][0] - r[0][1]) / s]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [(r[2][1] - r[1][2]) / s, 0.25 * s, (r[0][1] + r[1][0]) / s, (r[0][2] + r[2][0]) / s]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [(r[0][2] - r[2][0]) / s, (r[0][1] + r[1][0]) / s, 0.25 * s, (r[1][2] + r[2][1]) / s]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [(r[1][0] - r[0][1]) / s, (r[0][2] + r[2][0]) / s, (r[1][2] + r[2][1]) / s, 0.25 * s]
    };
    normalized(q)
}

fn normalized(q: [f32; 4]) -> [f32; 4] {
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    q.map(|v| v / length)
}

fn rotation_matrix([w, x, y, z]: [f32; 4]) -> M3 {
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

fn nlerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let sign = if a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    normalized(std::array::from_fn(|k| a[k] * (1.0 - t) + b[k] * sign * t))
}

/// What `mix_affine_with` derives from the two endpoints alone: the polar rotations' quaternions and the stretches,
/// or `Linear` when either basis has no rotation (singular or mirrored), or when the endpoints are equal, which
/// `mix_affine_with` returns without reading this.
pub(crate) enum AffineEnds {
    Linear,
    Polar { qa: [f32; 4], qb: [f32; 4], sa: M3, sb: M3 },
}

impl AffineEnds {
    pub(crate) fn new(a: &[[f32; 4]; 3], b: &[[f32; 4]; 3]) -> Self {
        // Most transforms of two frames did not move: their decomposition would be computed and never read.
        if a == b {
            return Self::Linear;
        }
        let basis = |rows: &[[f32; 4]; 3]| -> M3 { std::array::from_fn(|i| std::array::from_fn(|j| rows[i][j])) };
        let (ma, mb) = (basis(a), basis(b));
        let (Some(ra), Some(rb)) = (polar_rotation(&ma), polar_rotation(&mb)) else { return Self::Linear };
        let (sa, sb) = (matmul(&transpose(&ra), &ma), matmul(&transpose(&rb), &mb));
        Self::Polar { qa: quaternion(&ra), qb: quaternion(&rb), sa, sb }
    }
}

/// Mixes two affine transforms in shader-row form (`[R | t]`, three rows of four): translation by lerp, rotation by
/// nlerp, stretch by lerp. Endpoints are exact. `ends` must be `AffineEnds::new(a, b)`.
pub(crate) fn mix_affine_with(ends: &AffineEnds, a: &[[f32; 4]; 3], b: &[[f32; 4]; 3], t: f32) -> [[f32; 4]; 3] {
    if t <= 0.0 || a == b {
        return *a;
    }
    if t >= 1.0 {
        return *b;
    }
    let AffineEnds::Polar { qa, qb, sa, sb } = ends else { return mix_rows(a, b, t) };
    let rotation = rotation_matrix(nlerp(*qa, *qb, t));
    let stretch: M3 = std::array::from_fn(|i| std::array::from_fn(|j| mix(sa[i][j], sb[i][j], t)));
    let m = matmul(&rotation, &stretch);
    let result = std::array::from_fn(|i| [m[i][0], m[i][1], m[i][2], mix(a[i][3], b[i][3], t)]);
    if result.iter().flatten().all(|v| v.is_finite()) { result } else { mix_rows(a, b, t) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn_y(angle: f32, scale: f32) -> [[f32; 4]; 3] {
        let (s, c) = angle.sin_cos();
        [[c * scale, 0.0, s * scale, 1.0], [0.0, scale, 0.0, 2.0], [-s * scale, 0.0, c * scale, 3.0]]
    }

    fn column_lengths(m: &[[f32; 4]; 3]) -> [f32; 3] {
        std::array::from_fn(|j| (0..3).map(|i| m[i][j] * m[i][j]).sum::<f32>().sqrt())
    }

    /// The halfway matrix of a quarter turn keeps unit bone length (a linear mix gives 0.71) and a stretch mixes
    /// linearly; translation is a lerp; the endpoints are exact.
    #[test]
    fn rotation_keeps_the_bone_length_and_endpoints_are_exact() {
        let (a, b) = (turn_y(0.0, 1.0), turn_y(std::f32::consts::FRAC_PI_2, 1.0));
        let mid = mix_affine_with(&AffineEnds::new(&a, &b), &a, &b, 0.5);
        for length in column_lengths(&mid) {
            assert!((length - 1.0).abs() < 1e-4, "{length}");
        }
        assert!(
            column_lengths(&mix_rows(&a, &b, 0.5)).iter().any(|length| *length < 0.9),
            "the linear mix does shrink"
        );
        let (expected_s, expected_c) = (std::f32::consts::FRAC_PI_4.sin(), std::f32::consts::FRAC_PI_4.cos());
        assert!((mid[0][0] - expected_c).abs() < 1e-3 && (mid[0][2] - expected_s).abs() < 1e-3);
        assert_eq!((mid[0][3], mid[1][3], mid[2][3]), (1.0, 2.0, 3.0));
        let ends = AffineEnds::new(&a, &b);
        assert_eq!((mix_affine_with(&ends, &a, &b, 0.0), mix_affine_with(&ends, &a, &b, 1.0)), (a, b));
        let (grown_a, grown_b) = (turn_y(0.0, 1.0), turn_y(1.0, 3.0));
        for length in column_lengths(&mix_affine_with(&AffineEnds::new(&grown_a, &grown_b), &grown_a, &grown_b, 0.5)) {
            assert!((length - 2.0).abs() < 1e-3, "{length}");
        }
    }

    /// Opposite-sign quaternions and a mirrored matrix still give finite, bounded results.
    #[test]
    fn long_turns_and_mirrors_stay_finite() {
        let (a, b) = (turn_y(0.1, 1.0), turn_y(6.2, 1.0));
        for t in [0.25, 0.5, 0.75] {
            assert!(
                column_lengths(&mix_affine_with(&AffineEnds::new(&a, &b), &a, &b, t))
                    .iter()
                    .all(|l| (l - 1.0).abs() < 1e-3)
            );
        }
        let mirrored = [[-1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        assert!(
            mix_affine_with(&AffineEnds::new(&a, &mirrored), &a, &mirrored, 0.5)
                .iter()
                .flatten()
                .all(|v| v.is_finite())
        );
    }
}
