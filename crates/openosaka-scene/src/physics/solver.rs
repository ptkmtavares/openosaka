//! The modern secondary-motion solver, shared by the hair and the dress (setting `secondary_physics`).
//!
//! The original solvers have no momentum and no air: the hair damps every guide to 40% of its speed per substep and the
//! dress forgets its speed at every stage, so both just follow the body with a delay. This solver is the same
//! position-based scheme, and it is the one shared code path of both garments:
//!
//! * a loose particle keeps `retain` of its speed per substep (the rest is the drag of a still room: the speed is
//!   relative to the air, which does not move), is accelerated by a gravity the garment chooses and is pulled to a rest
//!   position by a spring: with `retain` a damped oscillator whose natural frequency and damping ratio the garment sets;
//! * the kinematic particles (the hair's roots, the dress's pins) belong to the body: the caller moves them, they take
//!   no correction and no contact;
//! * the links are distance constraints with an inverse mass of one for a loose particle and zero for a kinematic one,
//!   so a link between a pin and a loose point moves only the loose point and the garment stays on the body;
//! * the contact projection runs last, so what the solver hands back is out of the world.
//!
//! No allocation after [`Solver::new`], no randomness, one fixed order: the same inputs give the same bits.
use openosaka_core::math::{self, Vec3};
use std::collections::BTreeSet;

/// A distance constraint between particles `a` and `b`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pub(crate) a: usize,
    pub(crate) b: usize,
    /// Length the link holds.
    pub(crate) rest: f32,
    /// Share of the violation one pass removes (1 = the link is rigid in one pass; below 1 it stretches or bends).
    pub(crate) stiffness: f32,
}

/// How a family of loose particles moves between constraints.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Motion {
    /// Share of a particle's speed that survives one substep; `1 - retain` is the air drag.
    pub(crate) retain: f32,
    /// Acceleration of one substep, in units per substep squared.
    pub(crate) gravity: Vec3,
    /// Stiffness of the pull of a loose particle toward its rest position, in 1 per substep squared (zero: none, or no
    /// rest positions given). With `retain` it is a damped oscillator per particle: natural frequency `sqrt(spring)`, damping
    /// ratio `-ln(retain) / (2 sqrt(spring))`, in substeps.
    pub(crate) spring: f32,
}

/// One link as the relaxation runs it: the share of the correction each end takes is folded into its stiffness.
#[derive(Clone, Copy, Debug)]
struct Edge {
    a: usize,
    b: usize,
    rest: f32,
    on_a: f32,
    rest_squared: f32,
    on_b: f32,
}

/// The links of one garment and how its particles move; the particle state itself stays with the garment.
pub(crate) struct Solver {
    edges: Vec<Edge>,
    loose: Vec<bool>,
    motion: Motion,
    /// Gauss-Seidel passes over the links per substep.
    passes: u32,
    /// Share of link stiffness applied in compression.
    compression: f32,
}

impl Solver {
    /// `compression` is the share of stiffness applied to a link shorter than its rest length.
    /// `loose[i]` says whether particle `i` moves; links with no loose end are dropped. Links are ordered outwards
    /// from kinematic particles and regrouped within each ring so consecutive links share no particle.
    pub(crate) fn new(links: &[Link], loose: &[bool], motion: Motion, passes: u32, compression: f32) -> Self {
        let mut depth = vec![u32::MAX; loose.len()];
        let mut ring: Vec<usize> = (0..loose.len()).filter(|&i| !loose[i]).collect();
        for &i in &ring {
            depth[i] = 0;
        }
        let mut adjacent = vec![Vec::new(); loose.len()];
        for link in links {
            adjacent[link.a].push(link.b);
            if link.a != link.b {
                adjacent[link.b].push(link.a);
            }
        }
        while !ring.is_empty() {
            let mut next = Vec::new();
            for &i in &ring {
                for &other in &adjacent[i] {
                    if depth[other] == u32::MAX {
                        depth[other] = depth[i] + 1;
                        next.push(other);
                    }
                }
            }
            ring = next;
        }
        // A ring per depth, and one last ring for links no kinematic particle reaches.
        let deepest = depth.iter().copied().filter(|&d| d != u32::MAX).max().map_or(0, |d| d as usize);
        let mut levels: Vec<Vec<(BTreeSet<usize>, Vec<Edge>)>> = (0..=deepest + 1).map(|_| Vec::new()).collect();
        for link in links {
            let (wa, wb) = (f32::from(u8::from(loose[link.a])), f32::from(u8::from(loose[link.b])));
            let total = wa + wb;
            if total == 0.0 {
                continue;
            }
            let edge = Edge {
                a: link.a,
                b: link.b,
                rest: link.rest,
                rest_squared: link.rest * link.rest,
                on_a: link.stiffness * wa / total,
                on_b: link.stiffness * wb / total,
            };
            let level = match depth[link.a].min(depth[link.b]) {
                u32::MAX => deepest + 1,
                level => level as usize,
            };
            let groups = &mut levels[level];
            let slot = groups
                .iter()
                .position(|(used, _)| !used.contains(&link.a) && !used.contains(&link.b))
                .unwrap_or_else(|| {
                    groups.push((BTreeSet::new(), Vec::new()));
                    groups.len() - 1
                });
            groups[slot].0.insert(link.a);
            groups[slot].0.insert(link.b);
            groups[slot].1.push(edge);
        }
        let edges = levels.into_iter().flatten().flat_map(|(_, edges)| edges).collect();
        Self { edges, loose: loose.to_vec(), motion, passes, compression }
    }

    /// Replaces the motion parameters used by subsequent substeps.
    pub(crate) fn set_motion(&mut self, motion: Motion) {
        self.motion = motion;
    }

    /// One substep, in the one order every garment shares: the loose particles integrate, `pin` places the kinematic
    /// ones (and anything else the garment blends in), the links relax, and `collide` has the last word. Both closures
    /// get `(points, previous)`; `previous` holds the position each loose particle had at the start of the substep. `rest`
    /// is where each particle is pulled to (`Motion::spring`); empty when there is no spring.
    pub(crate) fn substep(
        &self,
        points: &mut [Vec3],
        previous: &mut [Vec3],
        rest: &[Vec3],
        pin: impl FnOnce(&mut [Vec3], &mut [Vec3]),
        collide: impl FnOnce(&mut [Vec3], &mut [Vec3]),
    ) {
        self.integrate(points, previous, rest);
        pin(points, previous);
        for _ in 0..self.passes {
            self.relax(points);
        }
        collide(points, previous);
    }

    /// Verlet with drag (position-based, no velocity state): the loose particles move by their kept speed plus the gravity of the substep and the pull
    /// toward their rest position.
    fn integrate(&self, points: &mut [Vec3], previous: &mut [Vec3], rest: &[Vec3]) {
        if self.motion.retain == 0.0 && self.motion.spring == 0.0 {
            for ((point, before), &free) in points.iter_mut().zip(previous.iter_mut()).zip(&self.loose) {
                if free {
                    *before = *point;
                    *point = math::add(*point, self.motion.gravity);
                }
            }
            return;
        }
        for (index, ((point, before), &free)) in points.iter_mut().zip(previous.iter_mut()).zip(&self.loose).enumerate()
        {
            if !free {
                continue;
            }
            let current = *point;
            let speed = math::scale(math::sub(current, *before), self.motion.retain);
            let pull =
                rest.get(index).map_or([0.0; 3], |rest| math::scale(math::sub(*rest, current), self.motion.spring));
            *point = math::add(math::add(math::add(current, speed), self.motion.gravity), pull);
            *before = current;
        }
    }

    /// One pass over the links. A link with a kinematic end moves only the loose end.
    fn relax(&self, points: &mut [Vec3]) {
        for edge in &self.edges {
            let delta = math::sub(points[edge.a], points[edge.b]);
            let squared = math::dot(delta, delta);
            if self.compression == 0.0 && squared <= edge.rest_squared {
                continue;
            }
            let length = squared.sqrt();
            if length == 0.0 {
                continue;
            }
            let fold = if length < edge.rest { self.compression } else { 1.0 };
            let correction = math::scale(delta, (edge.rest - length) / length * fold);
            let a = math::scale(correction, edge.on_a);
            let b = if edge.on_b == edge.on_a { a } else { math::scale(correction, edge.on_b) };
            points[edge.a] = math::add(points[edge.a], a);
            points[edge.b] = math::sub(points[edge.b], b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAVITY: Vec3 = [0.0, -0.1, 0.0];

    fn chain(retain: f32) -> (Solver, Vec<Vec3>, Vec<Vec3>) {
        let links: Vec<Link> = (0..3).map(|i| Link { a: i, b: i + 1, rest: 2.0, stiffness: 1.0 }).collect();
        let solver =
            Solver::new(&links, &[false, true, true, true], Motion { retain, gravity: GRAVITY, spring: 0.0 }, 3, 1.0);
        let points: Vec<Vec3> = (0..4).map(|i| [2.0 * i as f32, 0.0, 0.0]).collect();
        (solver, points.clone(), points)
    }

    fn run(solver: &Solver, points: &mut [Vec3], previous: &mut [Vec3], steps: usize) {
        for _ in 0..steps {
            solver.substep(points, previous, &[], |_, _| {}, |_, _| {});
        }
    }

    #[test]
    fn a_pinned_chain_hangs_straight_down_at_its_rest_lengths() {
        let (solver, mut points, mut previous) = chain(0.9);
        run(&solver, &mut points, &mut previous, 4000);
        assert_eq!(points[0], [0.0; 3], "the pin never moves");
        for i in 0..3 {
            let length = math::length(math::sub(points[i + 1], points[i]));
            assert!((length - 2.0).abs() < 0.1, "link {i} is {length} long");
        }
        assert!(points[3][1] < -5.5 && points[3][0].abs() < 0.1, "the tip hangs below the pin: {:?}", points[3]);
    }

    #[test]
    fn a_particle_keeps_its_speed_and_a_dragged_one_loses_it() {
        for (retain, farther) in [(1.0_f32, true), (0.5, false)] {
            let mut points = [[0.0; 3]];
            let mut previous = [[-1.0, 0.0, 0.0]];
            let solver = Solver::new(&[], &[true], Motion { retain, gravity: [0.0; 3], spring: 0.0 }, 0, 1.0);
            run(&solver, &mut points, &mut previous, 10);
            assert_eq!(points[0][0] > 9.0, farther, "retain {retain}: x {}", points[0][0]);
        }
    }

    #[test]
    fn a_kinematic_end_takes_no_correction() {
        let links = [Link { a: 0, b: 1, rest: 1.0, stiffness: 1.0 }];
        let solver =
            Solver::new(&links, &[false, true], Motion { retain: 1.0, gravity: [0.0; 3], spring: 0.0 }, 1, 1.0);
        let mut points = [[0.0; 3], [3.0, 0.0, 0.0]];
        let mut previous = points;
        solver.substep(&mut points, &mut previous, &[], |_, _| {}, |_, _| {});
        assert_eq!(points, [[0.0; 3], [1.0, 0.0, 0.0]]);
    }

    #[test]
    fn collide_has_the_last_word() {
        let (solver, mut points, mut previous) = chain(0.9);
        solver.substep(&mut points, &mut previous, &[], |_, _| {}, |points, _| points[3] = [9.0; 3]);
        assert_eq!(points[3], [9.0; 3]);
    }

    /// A particle pulled to its rest with `retain` is a damped oscillator: released from 1 unit away it swings past its rest by
    /// `exp(-pi z / sqrt(1 - z^2))` (z the damping ratio) and no more, whatever the natural frequency.
    #[test]
    fn a_pulled_particle_swings_past_its_rest_by_the_damping_ratio_says() {
        let frequency = 0.1_f32;
        for ratio in [0.5_f32, 0.8] {
            let motion =
                Motion { retain: (-2.0 * ratio * frequency).exp(), gravity: [0.0; 3], spring: frequency * frequency };
            let solver = Solver::new(&[], &[true], motion, 0, 1.0);
            let (mut points, mut previous) = (vec![[1.0, 0.0, 0.0]], vec![[1.0, 0.0, 0.0]]);
            let mut lowest = 0.0_f32;
            for _ in 0..400 {
                solver.substep(&mut points, &mut previous, &[[0.0; 3]], |_, _| {}, |_, _| {});
                lowest = lowest.min(points[0][0]);
            }
            let expected = (-core::f32::consts::PI * ratio / (1.0 - ratio * ratio).sqrt()).exp();
            assert!(
                (-lowest - expected).abs() < 0.02,
                "ratio {ratio}: swings {} past its rest, expected {expected}",
                -lowest
            );
            assert!(points[0][0].abs() < 1e-3, "and settles: {}", points[0][0]);
        }
    }
}
