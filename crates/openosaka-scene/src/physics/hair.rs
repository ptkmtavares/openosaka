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
/// The `HAIR_TOPOLOGY` pairs of each strand of two segments, upper then lower: the lower guide is a child of the upper.
const HAIR_CHAINED: [(usize, usize); 2] = [(0, 1), (2, 3)];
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

    /// [`Hair::overrides_at`] for the modern hair, whose lower segments are drawn where the solver holds them: each lower
    /// guide of a front lock is turned from its own rest direction, relative to the upper guide it hangs from. The source
    /// leaves one lower guide where the upper one takes it and turns the other from the rest direction of the upper.
    pub(crate) fn chained_overrides_at(&self, points: &[Vec3; 16], head_world: &Mat4) -> Result<[Mat4; 9], SceneError> {
        let mut overrides = self.overrides_at(points, head_world)?;
        let head_inverse = math::inverse(head_world)?;
        for (upper, lower) in HAIR_CHAINED {
            let (a, b) = HAIR_TOPOLOGY[lower];
            let turn = guide_turn(self.segment_rest(b), math::sub(points[b], points[a]), &head_inverse);
            let upper = overrides[upper];
            // The inverse of a rotation is its transpose; the translations are not part of either turn.
            let undo = core::array::from_fn(|i| {
                if i / 4 == 3 || i % 4 == 3 { math::IDENTITY[i] } else { upper[i % 4 * 4 + i / 4] }
            });
            overrides[lower] = math::multiply(&turn, &undo);
            overrides[lower][12..15].copy_from_slice(&self.rest_local[a]);
        }
        Ok(overrides)
    }

    /// Direction of the source guide rotation before it is posed.
    fn rest_direction(&self, a: usize, b: usize) -> Vec3 {
        self.segment_rest(if a == 1 || a == 4 { a } else { b })
    }

    /// The modelled direction of the segment that ends at guide `b`, in the frame of the guide above it.
    pub(super) fn segment_rest(&self, b: usize) -> Vec3 {
        math::normalize(self.rest_local[b], NORMAL_EPSILON)
    }
}

/// The source's rotation of the guide `a`, from `rest` to the world `direction`. That of guide 1 is not normalized in the
/// frame of the head, whose scale leaves it next to no turn.
fn guide_matrix(a: usize, rest: Vec3, direction: Vec3, inverse: &Mat4, translation: Vec3) -> Mat4 {
    let local = if a == 1 {
        math::transform_normal(math::normalize(direction, NORMAL_EPSILON), inverse)
    } else {
        math::normalize(math::transform_normal(direction, inverse), NORMAL_EPSILON)
    };
    math::quat_matrix(rest, local, translation)
}

/// The turn, in the frame of the head, of a segment modelled along `rest` that points along the world `direction`:
/// `inverse` is the inverse of the head's world matrix. The modern hair draws its front locks and measures their
/// clearance with it.
pub(super) fn guide_turn(rest: Vec3, direction: Vec3, inverse: &Mat4) -> Mat4 {
    let local = math::normalize(math::transform_normal(direction, inverse), NORMAL_EPSILON);
    math::quat_matrix(rest, local, [0.0; 3])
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

    /// Where the node chain of the front lock rooted at guide `root` draws the lock's end.
    fn drawn_end(hair: &Hair, overrides: &[Mat4; 9], slot: usize, root: usize) -> Vec3 {
        let middle = math::multiply(&overrides[slot + 1], &overrides[slot]);
        math::transform_position(hair.rest_local[root + 2], &middle)
    }

    #[test]
    fn modern_overrides_draw_a_swung_front_lock_where_the_solver_holds_it() {
        // The lower segment is modelled at an angle to the upper one, and the head is scaled as the game scales her.
        let segments = [[0.0, -3.0, -0.1], [0.0, -4.0, 1.4]];
        let head = math::local_matrix(&[40.0, 90.0, -7.0, 0.4, 1.1, -0.2, 16.66, 16.66, 16.66]);
        for (slot, root) in [(0, 0), (2, 3)] {
            let mut rest = [[0.0, -1.0, 0.0]; 16];
            rest[root] = [0.5, 8.0, -1.0];
            (rest[root + 1], rest[root + 2]) = (segments[0], segments[1]);
            let hair = Hair::new([[0.0; 3]; 16], rest).unwrap();
            // Upper and lower segment: at rest, swung as one piece, bent at the middle.
            for (upper, lower) in [(0.0_f32, 0.0_f32), (0.3, 0.3), (0.5, -0.2)] {
                let swung = |segment: Vec3, angle: f32| {
                    let turn = math::local_matrix(&[0.0, 0.0, 0.0, 0.0, 0.0, angle, 1.0, 1.0, 1.0]);
                    math::transform_normal(segment, &turn)
                };
                let mut held = rest;
                held[root + 1] = math::add(held[root], swung(segments[0], upper));
                held[root + 2] = math::add(held[root + 1], swung(segments[1], lower));
                let points = held.map(|point| math::transform_position(point, &head));
                let overrides = hair.chained_overrides_at(&points, &head).unwrap();
                let end = drawn_end(&hair, &overrides, slot, root);
                let off = math::length(math::sub(end, held[root + 2]));
                assert!(off < 1e-4, "root {root}, turns {upper} and {lower}: drawn {off} units off");
            }
        }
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
