//! The source hair: the sixteen HGM hair points, the nine distance links between them and the source's integration
//! stage. The modern hair (`physics::modern_hair`) keeps this state and replaces only the stages.
use openosaka_core::math::{self, Mat4, Vec3};

use super::NORMAL_EPSILON;
use super::links::{ClothPair, apply_pair_constraints, integrate_points};
use crate::{SceneError, error::contract};

/// The seven hair points the head carries: `Hair::integrate_step` resets them to the anchors before every stage.
pub(crate) const HAIR_ANCHORS: [usize; 7] = [0, 3, 6, 8, 10, 12, 14];
/// The nine guide pairs (indices of the HGM hair points) in the serialized order of the source's constraints.
pub(crate) const HAIR_TOPOLOGY: [(usize, usize); 9] =
    [(0, 1), (1, 2), (3, 4), (4, 5), (6, 7), (8, 9), (10, 11), (12, 13), (14, 15)];
/// The first `HAIR_TOPOLOGY` pair of the back hair (the strands behind the head), which hangs by its weight at rest.
pub(crate) const HAIR_BACK_FIRST: usize = 4;
/// The guide pairs that are the two ends of a strand of two segments (the modern hair resists bending there).
pub(crate) const HAIR_BENDS: [(usize, usize); 2] = [(0, 2), (3, 5)];
/// Velocity damping of an integration stage of the hair (the cloth's stage has none).
pub(super) const HAIR_DAMPING: f32 = 0.4;
/// Integration steps of the hair per simulation tick; each is followed by a constraint pass, and the shared force is
/// spread over them.
pub(crate) const HAIR_SUBSTEPS: u32 = 5;

/// Persistent selected-rig hair solver state.
///
/// `initial_fk` must be the source-generated global translations for the named
/// 16 HGM hair transforms; `rest_local` must be their source HGM local
/// translations. Captured solver points are not valid constructor inputs.
pub struct Hair {
    points: [Vec3; 16],
    previous: [Vec3; 16],
    rest_local: [Vec3; 16],
    pairs: [ClothPair; 9],
    /// Rest distance of the ends of each two-segment strand ([`HAIR_BENDS`]): what the modern hair's bend links hold.
    chords: [f32; 2],
}

impl Hair {
    /// Seeds hair current/previous points and derives all nine source rest lengths.
    pub fn new(initial_fk: [Vec3; 16], rest_local: [Vec3; 16]) -> Result<Self, SceneError> {
        if initial_fk.iter().flatten().any(|value| !value.is_finite())
            || rest_local.iter().flatten().any(|value| !value.is_finite())
        {
            return Err(contract("hair constructor requires finite source FK and HGM rest translations".into()));
        }
        let pairs = core::array::from_fn(|index| {
            let (a, b) = HAIR_TOPOLOGY[index];
            ClothPair {
                a,
                b,
                weight: 0.5,
                rest_length: math::length(math::sub(initial_fk[a], initial_fk[b])),
                welded: false,
            }
        });
        Ok(Self {
            points: initial_fk,
            previous: initial_fk,
            rest_local,
            pairs,
            chords: HAIR_BENDS.map(|(a, c)| math::length(math::sub(initial_fk[a], initial_fk[c]))),
        })
    }

    /// Current source solver points in the fixed HGM hair-node order.
    pub fn points(&self) -> &[Vec3; 16] {
        &self.points
    }

    /// Previous integration points; pair constraints do not rewrite this buffer.
    pub fn previous_points(&self) -> &[Vec3; 16] {
        &self.previous
    }

    /// Resets the seven anchored nodes, then performs one source integration stage.
    ///
    /// Pair corrections remain a separate call because the source caller performs
    /// them after every integration stage.
    pub fn integrate_step(&mut self, anchors: [Vec3; 7], force: Vec3) {
        for (slot, index) in HAIR_ANCHORS.into_iter().enumerate() {
            self.points[index] = anchors[slot];
        }
        integrate_points(&mut self.points, &mut self.previous, HAIR_DAMPING, force, HAIR_SUBSTEPS);
    }

    /// Applies the nine source distance constraints in their serialized order.
    pub fn constrain_pairs(&mut self) {
        apply_pair_constraints(&mut self.points, &self.pairs);
    }

    /// Rest lengths of the nine guide pairs in `HAIR_TOPOLOGY` order (what the modern solver keeps its rods at).
    pub(crate) fn rest_lengths(&self) -> [f32; 9] {
        core::array::from_fn(|index| self.pairs[index].rest_length)
    }

    /// Rest distance between the ends of each strand of two segments (`HAIR_BENDS` order).
    pub(crate) fn rest_chords(&self) -> [f32; 2] {
        self.chords
    }

    /// Current and previous points for the modern solver, which integrates and constrains them itself.
    pub(crate) fn state_mut(&mut self) -> (&mut [Vec3; 16], &mut [Vec3; 16]) {
        (&mut self.points, &mut self.previous)
    }

    /// Builds the source nine local matrices for a candidate guide configuration.
    pub fn overrides_at(&self, points: &[Vec3; 16], head_world: &Mat4) -> Result<[Mat4; 9], SceneError> {
        let head_inverse = math::inverse(head_world)?;
        Ok(HAIR_TOPOLOGY.map(|(a, b)| {
            guide_matrix(
                a,
                self.rest_direction(a, b),
                math::sub(points[b], points[a]),
                &head_inverse,
                self.rest_local[a],
            )
        }))
    }

    /// Direction of the source guide rotation before it is posed.
    pub(super) fn rest_direction(&self, a: usize, b: usize) -> Vec3 {
        math::normalize(self.rest_local[if a == 1 || a == 4 { a } else { b }], NORMAL_EPSILON)
    }
}

/// The rotation used by the drawn guide and by modern collision clearance (which supplies zero translation).
pub(super) fn guide_matrix(a: usize, rest: Vec3, direction: Vec3, inverse: &Mat4, translation: Vec3) -> Mat4 {
    let local = if a == 1 {
        math::transform_normal(math::normalize(direction, NORMAL_EPSILON), inverse)
    } else {
        math::normalize(math::transform_normal(direction, inverse), NORMAL_EPSILON)
    };
    math::quat_matrix(rest, local, translation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::DEFAULT_FORCE;
    use crate::physics::tests::hair_fixture;

    #[test]
    fn hair_constructor_rejects_non_finite_fk_or_hgm_inputs() {
        let mut initial = [[0.0; 3]; 16];
        initial[0][1] = f32::NAN;
        assert!(Hair::new(initial, [[0.0; 3]; 16]).is_err());

        let mut rest = [[0.0; 3]; 16];
        rest[0][2] = f32::INFINITY;
        assert!(Hair::new([[0.0; 3]; 16], rest).is_err());
    }

    #[test]
    fn hair_resets_anchors_before_each_step_and_retains_the_reset_positions() {
        let mut hair = hair_fixture();
        let anchors = core::array::from_fn(|index| [index as f32, 0.0, 0.0]);
        hair.integrate_step(anchors, DEFAULT_FORCE);
        let first = *hair.points();

        let moved = core::array::from_fn(|index| [index as f32, 10.0, 0.0]);
        hair.integrate_step(moved, DEFAULT_FORCE);

        assert_eq!(hair.previous_points()[0], moved[0]);
        assert_eq!(hair.previous_points()[1], first[1]);
        assert_eq!(hair.points()[0][1], 10.0 + (HAIR_DAMPING * 10.0 + DEFAULT_FORCE[1] / HAIR_SUBSTEPS as f32));
    }

    #[test]
    fn hair_constructor_uses_the_nine_source_adjacent_pairs_and_fk_rest_lengths() {
        let initial = core::array::from_fn(|index| [index as f32, 0.0, 0.0]);
        let rest = [[0.0, 1.0, 0.0]; 16];
        let hair = Hair::new(initial, rest).unwrap();
        let endpoints = hair.pairs.map(|pair| (pair.a, pair.b));

        assert_eq!(endpoints, [(0, 1), (1, 2), (3, 4), (4, 5), (6, 7), (8, 9), (10, 11), (12, 13), (14, 15)]);
        assert!(hair.pairs.iter().all(|pair| pair.weight == 0.5 && pair.rest_length == 1.0));
    }
}
