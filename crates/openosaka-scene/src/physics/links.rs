//! The distance links of the secondary motion: the link record the hair and the dress share, and the source's
//! integration and constraint stages over a list of them.
use openosaka_core::math::{self, Vec3};

/// Rest length at or below which a constraint pair is a seam: its two points are welded together. Also how close two
/// vertices must sit for the links of a cloth without `groups` to weld them (`derived_pairs`).
pub(super) const SEAM_REST_LENGTH: f32 = 0.01;

/// One distance link between two solver points of a hair or a dress, with the share of the length error each end takes.
#[derive(Clone, Copy)]
pub(super) struct ClothPair {
    pub(super) a: usize,
    pub(super) b: usize,
    pub(super) weight: f32,
    pub(super) rest_length: f32,
    /// A seam weld derived from the mesh (`derived_pairs`): the two ends are one point of the body, so the link rests at zero
    /// length whatever the scale of the world and `copy_short_seams` always copies `b` into `a`. Never set on the source's own
    /// links (`groups`), which keep the original's rule (a rest length at most `SEAM_REST_LENGTH` at the seed).
    pub(super) welded: bool,
}

/// One integration stage: every point moves by its damped velocity plus its share (`1 / substeps`) of `force`.
pub(super) fn integrate_points(points: &mut [Vec3], previous: &mut [Vec3], damping: f32, force: Vec3, substeps: u32) {
    let acceleration = force.map(|component| component / substeps as f32);
    for (point, previous_point) in points.iter_mut().zip(previous) {
        let current = *point;
        let old = *previous_point;
        for axis in 0..3 {
            let delta = current[axis] - old[axis];
            let damped = delta * damping;
            let velocity = damped + acceleration[axis];
            point[axis] = current[axis] + velocity;
        }
        *previous_point = current;
    }
}

/// Applies the distance constraints in order, each moving both ends by its half of the length error.
pub(super) fn apply_pair_constraints(points: &mut [Vec3], pairs: &[ClothPair]) {
    for pair in pairs {
        let (a, b) = (points[pair.a], points[pair.b]);
        let delta = math::sub(a, b);
        let length = math::length(delta);
        if length == 0.0 {
            continue;
        }
        let difference = pair.rest_length - length;
        let fraction = difference / length;
        let amount = fraction * pair.weight;
        let correction = math::scale(delta, amount);
        points[pair.a] = math::add(a, correction);
        points[pair.b] = math::sub(b, correction);
    }
}

/// Puts the first end of every seam link (a weld, a rest length at most [`SEAM_REST_LENGTH`], or NaN) on its second end.
pub(super) fn copy_short_seams(points: &mut [Vec3], pairs: &[ClothPair]) {
    for pair in pairs {
        if pair.welded || !(pair.rest_length > SEAM_REST_LENGTH) {
            points[pair.a] = points[pair.b];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloth_source_integration_updates_previous_after_each_stage() {
        let mut points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let mut previous = points;
        let force = [0.0, -49.0 / 60.0, 0.0];

        integrate_points(&mut points, &mut previous, 0.0, force, 5);

        assert_eq!(previous, [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
        assert_eq!(points[0][1], force[1] / 5.0);
    }

    #[test]
    fn short_rest_seam_copies_b_into_a() {
        let mut points = [[7.0, 2.0, 1.0], [3.0, 4.0, 5.0]];
        let pair = ClothPair { a: 0, b: 1, weight: 0.5, rest_length: 0.01, welded: false };

        copy_short_seams(&mut points, &[pair]);

        assert_eq!(points[0], points[1]);
    }

    #[test]
    fn pair_constraint_applies_source_half_weight_to_length_error() {
        let mut points = [[2.0, 0.0, 0.0], [0.0, 0.0, 0.0]];
        let pair = ClothPair { a: 0, b: 1, weight: 0.5, rest_length: 1.0, welded: false };

        apply_pair_constraints(&mut points, &[pair]);

        assert_eq!(points, [[1.5, 0.0, 0.0], [0.5, 0.0, 0.0]]);
    }
}
