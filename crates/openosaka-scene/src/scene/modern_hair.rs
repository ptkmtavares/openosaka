//! The modern hair (setting `secondary_physics`): the nine free guides of the hair on the
//! shared solver ([`Solver`]) and the collider world.
//!
//! Seven guides are roots the head carries; the nine free guides hang from them. The original solver resets the roots
//! at every substep and damps every guide to 40% of its speed, so a strand follows the head rigidly and never swings.
//! Here the roots travel from their last position to the new one across the substeps of an update, so a moving head
//! drags the strands. Every free guide is a damped oscillator around its rest position, the place the head carries it
//! to (the front locks: their position at construction; the back strands: straight down from their roots by the rod length;
//! both kept in the frame of the head): natural frequency [`NATURAL_FREQUENCY`], damping ratio
//! [`DAMPING_RATIO`]. The drag over the stiffness sets how far a strand trails the head while it walks, the damping ratio
//! how it swings back when the head stops (one overshoot of a few percent). A strand is a chain of links at the source rest lengths, the two strands of two segments also
//! resist bending ([`BEND_STIFFNESS`]). After every substep the guides and the middle of every segment are held out of the
//! shoulders, arms, torso and the room by [`Garment::project`], with the strand's own half-width as clearance; what each
//! can touch is searched once, at the start of the update (`Garment::begin`).
//!
//! A strand whose root jumps farther than the world's carry distance (a share of the actor's reference length) in one update (a relocation, a pose cut) is carried along
//! with it instead of being whipped across the room.
use crate::error::contract;
use openosaka_content::{contract::HAIR_NAMES, physics::Meets};
use openosaka_core::math::{self, Mat4, Vec3};

use super::{
    SceneAssets,
    body_skin::{bind_position, bind_scale, distance_to_segment, for_each_weighted},
    colliders::{BASE_HAIR_REFERENCE, ColliderWorld, Contact, Garment, Lengths, Penetration, Points},
};
use crate::{
    SceneError,
    pose::PoseState,
    secondary::{HAIR_ANCHORS, HAIR_BACK_FIRST, HAIR_BENDS, HAIR_TOPOLOGY, Hair, add3, scale3, sub3},
    secondary_solver::{Link, Motion, Solver},
};

/// Hair guides (`HAIR_NAMES`).
const GUIDES: usize = 16;
/// Guide pairs (a drawn segment each).
const SEGMENTS: usize = 9;
/// Guides the head carries.
const ROOTS: usize = HAIR_ANCHORS.len();
/// Points the colliders work on: every guide, then the middle of every segment.
const PROBES: usize = GUIDES + SEGMENTS;
/// Integration substeps of one update.
const SUBSTEPS: u32 = 4;
/// Relaxation passes over the links per substep.
const PASSES: u32 = 2;
/// Collision rounds over the guides and the middles of the segments per substep.
const MIDDLE_ROUNDS: usize = 2;
/// Natural frequency of a free guide around its rest position, radians per update. A guide whose rest moves at `v` units
/// per update lags it by `2 DAMPING_RATIO v / NATURAL_FREQUENCY` (drag over stiffness): the original's 8 units of trail at
/// a walking `v` of 0.7 (the rods and the roots shorten the lag of the guides near them, see the packet).
pub(crate) const NATURAL_FREQUENCY: f32 = 0.11;
/// Damping ratio of a free guide: 0.8 swings past its rest by 1.5% once and is within a tenth of the trail after about
/// `2.3 / (0.8 NATURAL_FREQUENCY)` updates; 1 does not overshoot, 0.5 swings 16%.
pub(crate) const DAMPING_RATIO: f32 = 0.8;
/// Share of the bend one pass removes between the ends of a strand of two segments.
const BEND_STIFFNESS: f32 = 0.2;

fn lerp(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    add3(a, scale3(sub3(b, a), t))
}

fn midpoint(a: Vec3, b: Vec3) -> Vec3 {
    scale3(add3(a, b), 0.5)
}

/// Persistent state of the modern hair; the guides themselves live in [`Hair`].
pub(crate) struct ModernHair {
    solver: Solver,
    /// Per guide: the root slot (index into `HAIR_ANCHORS`) of its strand.
    root_of: [usize; GUIDES],
    /// Per guide: moved by the solver (every guide but the roots).
    loose: [bool; GUIDES],
    previous_anchors: Option<[Vec3; ROOTS]>,
    /// Where the head carries each guide, in the frame of the head.
    rest_in_head: [Vec3; GUIDES],
    /// `rest_in_head` in the world of this update.
    rest: [Vec3; GUIDES],
    probes: [Vec3; PROBES],
    probes_before: [Vec3; PROBES],
    probe_loose: [bool; PROBES],
    probe_radius: [f32; PROBES],
    /// Mean rest length of a strand's segments (world units): the reference length of the hair.
    reference: f32,
    /// Root travel in one update above which its strand is carried along rather than dragged (world units).
    carry: f32,
    /// The hair's side of the collider world: its candidates and contact settings.
    garment: Garment,
}

impl ModernHair {
    /// `rest_in_head`: where the head carries every guide, in the frame of the head. `radii` are the half-width of each strand (its
    /// clearance from a surface), in `HAIR_TOPOLOGY` order. `actor_reference` is the reference length of the actor
    /// ([`ColliderWorld::reference_length`]): the distance a root may travel in one update before its strand is carried is a share of it.
    pub(crate) fn new(
        hair: &Hair,
        rest_in_head: [Vec3; GUIDES],
        radii: &[f32; SEGMENTS],
        actor_reference: f32,
    ) -> Self {
        let lengths = hair.rest_lengths();
        let sum: f32 = lengths.iter().sum();
        let reference = if sum.is_finite() && sum > 0.0 { sum / SEGMENTS as f32 } else { BASE_HAIR_REFERENCE };
        let mut links: Vec<Link> = (0..SEGMENTS)
            .map(|index| {
                let (a, b) = HAIR_TOPOLOGY[index];
                Link { a, b, rest: lengths[index], stiffness: 1.0 }
            })
            .collect();
        for (&(a, c), rest) in HAIR_BENDS.iter().zip(hair.rest_chords()) {
            links.push(Link { a, b: c, rest, stiffness: BEND_STIFFNESS });
        }
        let substeps = SUBSTEPS as f32;
        // Per substep: the frequency and the drag that gives the damping ratio.
        let frequency = NATURAL_FREQUENCY / substeps;
        let motion = Motion {
            retain: (-2.0 * DAMPING_RATIO * frequency).exp(),
            gravity: [0.0; 3],
            spring: frequency * frequency,
        };
        let mut root_of = [usize::MAX; GUIDES];
        for (slot, &guide) in HAIR_ANCHORS.iter().enumerate() {
            root_of[guide] = slot;
        }
        for &(a, b) in &HAIR_TOPOLOGY {
            root_of[b] = root_of[a];
        }
        let loose: [bool; GUIDES] = core::array::from_fn(|guide| !HAIR_ANCHORS.contains(&guide));
        let loose_guides = loose;
        let mut probe_loose = [true; PROBES];
        probe_loose[..GUIDES].copy_from_slice(&loose);
        let mut probe_radius = [0.0; PROBES];
        for (index, &(_, b)) in HAIR_TOPOLOGY.iter().enumerate() {
            probe_radius[b] = radii[index];
            probe_radius[GUIDES + index] = radii[index];
        }
        Self {
            solver: Solver::new(&links, &loose_guides, motion, PASSES, 1.0),
            root_of,
            loose,
            previous_anchors: None,
            rest_in_head,
            rest: [[0.0; 3]; GUIDES],
            probes: [[0.0; 3]; PROBES],
            probes_before: [[0.0; 3]; PROBES],
            probe_loose,
            probe_radius,
            reference,
            carry: Lengths::of(actor_reference).carry,
            garment: Garment::new(),
        }
    }

    /// The reference length of the hair (world units): the mean rest length of its nine strand segments.
    #[cfg(test)]
    pub(crate) fn reference_length(&self) -> f32 {
        self.reference
    }

    /// One update: the roots move to `anchors`, the free guides integrate and, after each substep, `world` (the body
    /// is drawn) holds them and the segment middles out of the shoulders, arms, torso and the room. Returns how many
    /// strands were carried along with a relocating root.
    pub(crate) fn step(
        &mut self,
        hair: &mut Hair,
        anchors: [Vec3; ROOTS],
        head_world: &Mat4,
        mut world: Option<&mut ColliderWorld>,
    ) -> usize {
        let (points, previous) = hair.state_mut();
        for (rest, kept) in self.rest.iter_mut().zip(&self.rest_in_head) {
            *rest = math::transform_position(*kept, head_world);
        }
        // The first update seeds the free guides where the head carries them, at rest: not in the pose the hair was built in
        // (the back strands would fall from it to hang for the first ~25 updates).
        if self.previous_anchors.is_none() {
            for guide in (0..GUIDES).filter(|&guide| self.loose[guide]) {
                (points[guide], previous[guide]) = (self.rest[guide], self.rest[guide]);
            }
        }
        let mut from = self.previous_anchors.unwrap_or(anchors);
        let mut carried = 0;
        for slot in 0..ROOTS {
            let shift = sub3(anchors[slot], from[slot]);
            if shift[0] * shift[0] + shift[1] * shift[1] + shift[2] * shift[2] > self.carry * self.carry {
                carried += 1;
                for guide in (0..GUIDES).filter(|&guide| self.root_of[guide] == slot && self.loose[guide]) {
                    points[guide] = add3(points[guide], shift);
                    previous[guide] = add3(previous[guide], shift);
                }
                from[slot] = anchors[slot];
            }
        }
        let contact = Contact::hair(self.reference);
        // The candidates of the whole update are found once, from where the guides and the segment middles stand when it starts:
        // every window of the search is dilated by the travel of one update, so the projections of the substeps test the same
        // pairs, and those of the guides alone are the front of the list the guides and middles found (see
        // `Garment::project`). A strand that travels farther than that in one update is caught by the next update's pairs:
        // the carry distance of a root (6 units on the base actor) is above the dilation (`Lengths::travel`, 4), so a strand
        // dragged 4 to 6 units in one update can meet a shape one update late.
        if let Some(world) = world.as_deref_mut() {
            fill(&mut self.probes, points);
            self.garment.begin(world, contact, None, &self.probes, &self.probe_radius, &self.probe_loose, &[]);
        }
        for substep in 1..=SUBSTEPS {
            let alpha = substep as f32 / SUBSTEPS as f32;
            let (probes, probes_before, probe_radius) = (&mut self.probes, &mut self.probes_before, &self.probe_radius);
            let garment = &mut self.garment;
            self.solver.substep(
                points,
                previous,
                &self.rest,
                |points, previous| {
                    for (slot, &guide) in HAIR_ANCHORS.iter().enumerate() {
                        previous[guide] = points[guide];
                        points[guide] = lerp(from[slot], anchors[slot], alpha);
                    }
                },
                |points, previous| {
                    let Some(world) = world.as_deref_mut() else { return };
                    // The middles go first (a middle that moves takes its guides with it, which can put a guide back:
                    // two rounds), then the guides alone, so that what the last projection leaves is a guide on the
                    // right side and a middle between two of them.
                    for _ in 0..MIDDLE_ROUNDS {
                        fill(probes, points);
                        fill(probes_before, previous);
                        garment.project(
                            world,
                            Points { points: &mut *probes, previous: &mut *probes_before, radius: probe_radius },
                            alpha,
                        );
                        take(points, previous, probes, probes_before);
                    }
                    garment.project(world, Points { points, previous, radius: &probe_radius[..GUIDES] }, alpha);
                },
            );
        }
        self.previous_anchors = Some(anchors);
        if let Some(world) = world {
            world.count_carried(carried);
        }
        carried
    }

    /// How far the guides and segment middles of the hair (with the strand's half-width) are inside the room and the body shapes
    /// the hair meets in `world`, as of its last tick.
    pub(crate) fn penetration(&mut self, hair: &Hair, world: &ColliderWorld) -> Penetration {
        fill(&mut self.probes, hair.points());
        world.penetration(&self.garment, Meets::HAIR, &self.probes, &self.probe_radius, &self.probe_loose, &[])
    }
}

/// Guides, then segment middles.
fn fill(probes: &mut [Vec3; PROBES], guides: &[Vec3]) {
    probes[..GUIDES].copy_from_slice(guides);
    for (index, &(a, b)) in HAIR_TOPOLOGY.iter().enumerate() {
        probes[GUIDES + index] = midpoint(guides[a], guides[b]);
    }
}

/// Takes a projection's result back: the guides it moved, and a segment whose middle it moved shifts with it (a middle
/// carried by a root takes its free end with it twice over, since the root does not move). The shift is a teleport, not a
/// speed: the velocities of the guides it moved stay as they were.
fn take(points: &mut [Vec3], previous: &mut [Vec3], probes: &[Vec3; PROBES], probes_before: &[Vec3; PROBES]) {
    let middles: [Vec3; SEGMENTS] = core::array::from_fn(|index| {
        let (a, b) = HAIR_TOPOLOGY[index];
        midpoint(points[a], points[b])
    });
    points[..GUIDES].copy_from_slice(&probes[..GUIDES]);
    previous[..GUIDES].copy_from_slice(&probes_before[..GUIDES]);
    for (index, &(a, b)) in HAIR_TOPOLOGY.iter().enumerate() {
        let delta = sub3(probes[GUIDES + index], middles[index]);
        if delta == [0.0; 3] {
            continue;
        }
        if HAIR_ANCHORS.contains(&a) {
            shift(points, previous, b, scale3(delta, 2.0));
        } else {
            shift(points, previous, a, delta);
            shift(points, previous, b, delta);
        }
    }
}

fn shift(points: &mut [Vec3], previous: &mut [Vec3], guide: usize, delta: Vec3) {
    points[guide] = add3(points[guide], delta);
    previous[guide] = add3(previous[guide], delta);
}

/// The share of the half-width the back strands keep from the body: a back strand is a ribbon that lies against the back, so its
/// half-width runs sideways along the surface and only its thickness (~a quarter) counts against it. With the whole half-width the
/// neck and shoulder shapes pushed the tips 18-35 degrees off the vertical at rest (they stood off the back). A rule of the
/// clearance, not a measurement of the asset.
const BACK_CLEARANCE_SHARE: f32 = 0.25;
/// The weight a guide's bone must hold of a strip vertex for the strand to carry the vertex. Measured on the imported OSAKA
/// strip: the weights on a strand's first guide are either at most 0.071 (the blend toward a neighbouring bone, 18/255) or at
/// least 0.498 (127/255, half of a vertex shared with the next bone or the static `hair_NonDeformation`): a quarter sits in
/// the gap, and a half would drop the shared vertices (the weights are bytes, 127/255 is under a half).
const CARRY_SHARE: f32 = 0.25;

/// The half-width of each drawn strand (`HAIR_TOPOLOGY` order) of the actor `osaka`, derived from its skinned hair strip: the
/// largest distance of a strip vertex the strand carries to the segment of its guides, in the bind pose and in world units, times
/// [`BACK_CLEARANCE_SHARE`] for the back strands. The strip is every skinned vertex a hair guide carries ([`CARRY_SHARE`]); the
/// strand of a guide is the one the original rotates along (its first guide, `HAIR_TOPOLOGY`), so a mod hair of other vertices
/// derives its own half-widths, and a strand that carries no vertex has half-width 0.
pub(crate) fn derive_strand_radii(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    osaka: usize,
) -> Result<[f32; SEGMENTS], SceneError> {
    let mut nodes = Vec::with_capacity(GUIDES);
    let mut guides: [Option<Vec3>; GUIDES] = [None; GUIDES];
    for (guide, name) in HAIR_NAMES.iter().enumerate() {
        let node = pose
            .find_node(osaka, name)
            .ok_or_else(|| contract(format!("OSAKA/{name}: hair guide transform is missing")))?;
        // The bind matrix maps the bind pose to the origin: the guide stands where its inverse puts the origin.
        // A guide that is not a skin joint (a rigid mesh, an empty) has no bind matrix: it carries no strip, its strand measures 0.
        guides[guide] = bind_position(pose, node).ok();
        nodes.push(node);
    }
    let Some(scale) = nodes.iter().find_map(|&node| bind_scale(pose, node).ok()) else { return Ok([0.0; SEGMENTS]) };
    let mut radii = [0.0; SEGMENTS];
    for_each_weighted(assets, pose, osaka, None, |position, lanes| {
        let guide_lanes =
            lanes.iter().filter_map(|&(node, weight)| Some((nodes.iter().position(|&n| n == node)?, weight)));
        carry(&mut radii, &guides, position, guide_lanes);
    })?;
    Ok(finish(radii, scale))
}

/// Widens the strand of every guide that carries at least [`CARRY_SHARE`] of a strip vertex at `position` (bind pose);
/// `lanes` are the (guide, weight) pairs of the vertex.
fn carry(
    radii: &mut [f32; SEGMENTS],
    guides: &[Option<Vec3>; GUIDES],
    position: Vec3,
    lanes: impl IntoIterator<Item = (usize, f32)>,
) {
    for (guide, weight) in lanes {
        if weight >= CARRY_SHARE {
            widen(radii, guides, guide, position);
        }
    }
}

/// Grows the half-width of the strand whose first guide is `guide` (nothing when it is not one) to hold a vertex at `position`.
fn widen(radii: &mut [f32; SEGMENTS], guides: &[Option<Vec3>; GUIDES], guide: usize, position: Vec3) {
    if let Some(strand) = HAIR_TOPOLOGY.iter().position(|&(a, _)| a == guide) {
        let (a, b) = HAIR_TOPOLOGY[strand];
        if let (Some(a), Some(b)) = (guides[a], guides[b]) {
            radii[strand] = radii[strand].max(distance_to_segment(position, a, b));
        }
    }
}

/// Bind-pose half-widths to world units (`scale`), the back strands with their clearance share.
fn finish(mut radii: [f32; SEGMENTS], scale: f32) -> [f32; SEGMENTS] {
    for (strand, radius) in radii.iter_mut().enumerate() {
        *radius *= scale * if strand >= HAIR_BACK_FIRST { BACK_CLEARANCE_SHARE } else { 1.0 };
    }
    radii
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guides on a vertical line, 10 apart: guide `n` at height `-10 n`.
    fn column() -> [Option<Vec3>; GUIDES] {
        core::array::from_fn(|guide| Some([0.0, -10.0 * guide as f32, 0.0]))
    }

    #[test]
    fn a_strand_is_as_wide_as_its_farthest_vertex_from_its_segment() {
        let guides = column();
        let mut radii = [0.0; SEGMENTS];
        // Strand 4 runs from guide 6 to guide 7 (from y -60 to y -70).
        for position in [[3.0, -65.0, 0.0], [0.0, -64.0, -2.0], [0.0, -74.0, 0.0], [-1.0, -60.0, 1.0]] {
            widen(&mut radii, &guides, 6, position);
        }
        // Beside the segment 3, past its end 4 (the distance is to the segment, not to its line), the rest nearer.
        assert_eq!(radii[4], 4.0);
        assert!(radii.iter().enumerate().all(|(strand, &radius)| strand == 4 || radius == 0.0), "{radii:?}");
    }

    #[test]
    fn a_vertex_a_second_guide_carries_widens_no_strand() {
        let guides = column();
        let mut radii = [0.0; SEGMENTS];
        widen(&mut radii, &guides, 7, [9.0, -65.0, 0.0]);
        widen(&mut radii, &guides, 2, [9.0, -25.0, 0.0]);
        assert_eq!(radii, [0.0; SEGMENTS], "guide 7 ends strand 4 and guide 2 ends strand 1: neither carries a strip");
    }

    #[test]
    fn a_strand_whose_guide_is_not_a_joint_measures_nothing_instead_of_failing() {
        let mut guides = column();
        guides[7] = None;
        let mut radii = [0.0; SEGMENTS];
        widen(&mut radii, &guides, 6, [3.0, -64.0, 0.0]);
        assert_eq!(radii, [0.0; SEGMENTS], "strand 4 has no segment to measure from");
        widen(&mut radii, &guides, 0, [3.0, -4.0, 0.0]);
        assert_eq!(radii[0], 3.0, "the others are measured as before");
    }

    #[test]
    fn a_segment_that_collapsed_to_a_point_measures_from_the_point() {
        let mut guides = column();
        guides[7] = guides[6];
        let mut radii = [0.0; SEGMENTS];
        widen(&mut radii, &guides, 6, [3.0, -64.0, 0.0]);
        assert!((radii[4] - 5.0).abs() < 1e-6, "{radii:?}");
    }

    /// A synthetic strip: a front strand (guide 0, segment to guide 1, y from 0 to -10), the next (guide 1, to -20) and a back one
    /// (guide 6, y from -60 to -70). A vertex whose weight on a guide is under a quarter, or that an end guide carries, widens
    /// nothing; the world scale and the back clearance apply last.
    #[test]
    fn a_synthetic_strip_derives_the_half_widths_in_world_units() {
        let guides = column();
        let mut radii = [0.0; SEGMENTS];
        let strip: [(Vec3, &[(usize, f32)]); 6] = [
            ([2.0, -5.0, 0.0], &[(0, 1.0)]),
            ([3.0, -10.0, 0.0], &[(0, 0.5), (1, 0.5)]),
            ([40.0, -5.0, 0.0], &[(0, 0.07), (2, 0.93)]),
            ([8.0, -65.0, 0.0], &[(6, 1.0)]),
            ([0.0, -65.0, 60.0], &[(6, 0.2)]),
            ([50.0, -65.0, 0.0], &[(7, 1.0)]),
        ];
        for (position, lanes) in strip {
            carry(&mut radii, &guides, position, lanes.iter().copied());
        }
        let world = finish(radii, 2.0);
        assert_eq!(world, [6.0, 6.0, 0.0, 0.0, 8.0 * 2.0 * BACK_CLEARANCE_SHARE, 0.0, 0.0, 0.0, 0.0]);
    }
}
