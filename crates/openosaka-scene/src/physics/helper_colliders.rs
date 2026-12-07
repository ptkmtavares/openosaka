//! The source helper colliders of the dress: six capsules and spheres generated from the HGM globals of the hip and the
//! upper legs, and the shared secondary force the two leg helpers write while they are generated.
use openosaka_core::math::{self, Mat4, Vec3};
use std::sync::LazyLock;

/// Shared secondary-force words (`00520438..440`), initialized by `00473de0`
/// and restored only after the engine-pass queue flush (`004715a6`).
pub const DEFAULT_FORCE: Vec3 = [0.0, -0.81666666, 0.0];

/// Scale of the force a leg helper's normalized axis writes into the shared secondary force: X and Z are the axis
/// components times it, Y is minus it.
const LEG_FORCE_SCALE: f32 = 0.27222222;

/// Source-generated HGM globals consumed by the six selected type7 helpers.
#[derive(Clone, Copy)]
pub struct ColliderParents {
    /// Global matrix of the `koshi` (hip) node.
    pub koshi: Mat4,
    /// Global matrix of the `leg_l1` (left upper leg) node.
    pub leg_l1: Mat4,
    /// Global matrix of the `leg_r1` (right upper leg) node.
    pub leg_r1: Mat4,
}

/// One source helper collider as the dress's solvers read it: kind 0 is a capsule (`scalars` = radius, length, broadphase
/// radius; `vectors` = the two ends, the axis, the center), kind 1 a sphere (`scalars` = radius, squared radius;
/// `vectors[0]` = the center).
#[derive(Clone, Copy)]
pub(crate) struct Collider {
    pub(super) kind: u32,
    pub(super) scalars: [f32; 3],
    pub(super) vectors: [Vec3; 4],
}

#[derive(Clone, Copy)]
enum HelperParent {
    Koshi,
    LegL1,
    LegR1,
}

#[derive(Clone, Copy)]
struct HelperSource {
    parent: HelperParent,
    translation: Vec3,
    angles: Vec3,
    radius: f32,
    length: Option<f32>,
}

/// The source helper colliders of the dress (`COLLIDER_HELPERS`): shapes the collider world holds beside the body's capsules.
pub(crate) const HELPER_COUNT: usize = COLLIDER_HELPERS.len();

/// Orientation of the first Koshi capsule. Source: original `COLLIDER_HELPERS` angle word `3fc90fd8`.
#[expect(clippy::approx_constant, reason = "the original capsule uses a distinct binary32 word")]
const KOSHI_CAPSULE_ANGLE: f32 = 1.570796;

const COLLIDER_HELPERS: [HelperSource; 6] = [
    HelperSource {
        parent: HelperParent::LegL1,
        translation: [-0.024, -1.497, -0.023],
        angles: [0.06616542, 0.048101265, 0.067160256],
        radius: 0.485,
        length: Some(3.0),
    },
    HelperSource {
        parent: HelperParent::LegR1,
        translation: [-0.024, -1.497, -0.023],
        angles: [0.06616542, 0.048101265, 0.067160256],
        radius: 0.485,
        length: Some(3.0),
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [0.0, -0.061, 0.095],
        angles: [0.0, 0.0, KOSHI_CAPSULE_ANGLE],
        radius: 0.41,
        length: Some(1.0),
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [0.0, 0.158, 0.103],
        angles: [0.0; 3],
        radius: 0.45,
        length: None,
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [0.209, -0.201, -0.002],
        angles: [0.0; 3],
        radius: 0.637,
        length: None,
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [-0.209, -0.201, -0.002],
        angles: [0.0; 3],
        radius: 0.637,
        length: None,
    },
];

/// Local helper transforms are fixed by the source table for the lifetime of the process.
static LOCAL_HELPERS: LazyLock<[Mat4; HELPER_COUNT]> =
    LazyLock::new(|| COLLIDER_HELPERS.map(|source| math::helper_matrix(source.translation, source.angles)));

fn parent_matrix(parent: HelperParent, parents: &ColliderParents) -> &Mat4 {
    match parent {
        HelperParent::Koshi => &parents.koshi,
        HelperParent::LegL1 => &parents.leg_l1,
        HelperParent::LegR1 => &parents.leg_r1,
    }
}

// `force_helpers` masks only the shared-force writes. The existing fixed-six
// collision representation does not model a partially gated helper list.
pub(crate) fn source_colliders(parents: ColliderParents, force: &mut Vec3, force_helpers: [bool; 2]) -> [Collider; 6] {
    core::array::from_fn(|index| {
        let source = COLLIDER_HELPERS[index];
        let local = &LOCAL_HELPERS[index];
        let world = math::multiply(local, parent_matrix(source.parent, &parents));
        let origin = math::transform_position([0.0; 3], &world);
        let radius_edge = math::transform_position([source.radius, 0.0, 0.0], &world);
        let radius_delta = math::sub(radius_edge, origin);
        let radius_square = math::dot_zyx(radius_delta, radius_delta);
        let radius = radius_square.sqrt();
        if let Some(length) = source.length {
            let length_edge = math::transform_position([length, 0.0, 0.0], &world);
            let length_delta = math::sub(length_edge, origin);
            let world_length = math::dot_zyx(length_delta, length_delta).sqrt();
            let half_length = length * 0.5;
            let a = math::transform_position([0.0, half_length, 0.0], &world);
            let b = math::transform_position([0.0, -half_length, 0.0], &world);
            let delta = math::sub(b, a);
            // CONFIRMED `004527a9..0045284c`: only the two leg helpers have +10c set;
            // generation order is LegL, LegR, Koshi, then three Koshi spheres.
            if index < force_helpers.len() && force_helpers[index] && delta[1] > 0.0 {
                let length = ((delta[2] * delta[2] + delta[0] * delta[0]) + delta[1] * delta[1]).sqrt();
                // Preserve the force branch's Z²+X²+Y² grouping, not the collider-axis dot.
                // Original x87 retained reciprocal precision for Z is not yet measured.
                let normalized = math::scale(delta, 1.0 / length);
                let k = LEG_FORCE_SCALE;
                *force = [normalized[0] * k, -k, normalized[2] * k];
            }
            let axis = source_shape_normalize(delta);
            let center = math::scale(math::add(a, b), 0.5);
            let broadphase = radius * radius + world_length * world_length;
            Collider { kind: 0, scalars: [radius, world_length, broadphase], vectors: [a, b, axis, center] }
        } else {
            Collider { kind: 1, scalars: [radius, radius_square, 0.0], vectors: [origin, [0.0; 3], [0.0; 3], [0.0; 3]] }
        }
    })
}

/// Normalizes with the reciprocal of the source's square root of the dot, without a zero guard.
pub(super) fn source_shape_normalize(vector: Vec3) -> Vec3 {
    let reciprocal_length = 1.0 / math::dot_zyx(vector, vector).sqrt();
    math::scale(vector, reciprocal_length)
}

/// The local matrix of source helper `index` (its serialized translation and angles), for the tests that stand a helper at a
/// chosen place.
#[cfg(test)]
pub(super) fn helper_local(index: usize) -> Mat4 {
    let source = COLLIDER_HELPERS[index];
    math::helper_matrix(source.translation, source.angles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::tests::{far_parents, helper_parent};

    #[test]
    fn leg_force_is_positive_only_full_xyz_and_last_flagged_helper_wins() {
        let mut parents = far_parents();
        let mut force = DEFAULT_FORCE;
        source_colliders(parents, &mut force, [true; 2]);
        assert_eq!(force, DEFAULT_FORCE, "upright legs leave the shared words untouched");

        parents.koshi = helper_parent(2, [3.0, 4.0, 12.0]);
        source_colliders(parents, &mut force, [true; 2]);
        assert_eq!(force, DEFAULT_FORCE, "positive Koshi is not force-flagged");

        parents.leg_l1 = helper_parent(0, [3.0, 4.0, 12.0]);
        source_colliders(parents, &mut force, [true; 2]);
        let k = 0.27222222;
        for (actual, expected) in force.into_iter().zip([3.0 / 13.0 * k, -k, 12.0 / 13.0 * k]) {
            assert!((actual - expected).abs() < 0.00001, "{actual} != {expected}");
        }
        let left = force;
        parents.leg_r1 = helper_parent(1, [-12.0, 4.0, 3.0]);
        source_colliders(parents, &mut force, [true; 2]);
        for (actual, expected) in force.into_iter().zip([-12.0 / 13.0 * k, -k, 3.0 / 13.0 * k]) {
            assert!(
                (actual - expected).abs() < 0.00001,
                "right leg must overwrite, not average: {actual} != {expected}"
            );
        }
        assert_ne!(force, left);
        let last_positive = force;
        source_colliders(parents, &mut force, [true, false]);
        assert_eq!(force, left, "a hidden right-leg ancestor cannot overwrite the left helper");
        source_colliders(parents, &mut force, [false; 2]);
        assert_eq!(force, left, "suppressed helpers leave the shared words untouched");
        source_colliders(parents, &mut force, [false, true]);
        assert_eq!(force, last_positive, "an eligible right helper still produces independently");
        parents.leg_l1 = [0.0; 16];
        parents.leg_l1[15] = 1.0;
        parents.leg_r1 = far_parents().leg_r1;
        source_colliders(parents, &mut force, [true; 2]);
        assert_eq!(force, last_positive, "zero/nonpositive helpers must not restore default");
    }
}
