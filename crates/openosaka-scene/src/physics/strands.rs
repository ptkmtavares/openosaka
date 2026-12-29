//! The strands a model adds to its hair (`hair.strands` of its physics descriptor): chains of joints that swing beside the
//! sixteen guides of [`modern_hair`](super::modern_hair), on the same solver, against the same collider world.
//!
//! The parent of a chain's root carries it. Each joint below the root is a damped oscillator around the place the carrier
//! takes it to, or, by its `hang`, around the place it would have under an upright carrier: a pigtail longer than the arm
//! falls to the floor when she lies down instead of standing off her head. The solved points turn the joints: a joint
//! points at the one below it, in the frame its parent has after its own turn.
use openosaka_content::{
    ModelAsset, NodeReference,
    physics::{Meets, StrandDef},
};
use openosaka_core::math::{self, Mat4, Vec3};

use super::{
    colliders::{ColliderWorld, Contact, Garment, Lengths, Penetration, Points},
    hair_face::{FaceFrame, HairFace},
    modern_hair::{
        BEND_STIFFNESS, MIDDLE_ROUNDS, PASSES, SLEEP_AFTER, SLEEP_DRIFT, SLEEP_MOTION, SUBSTEPS, WIND_PUSH, WIND_REACH,
        blown, fill, hair_motion, take, untilt,
    },
    solver::{Link, Solver},
    wind::Wind,
};
use crate::{
    SceneError,
    animation::{PoseNodeId, PoseState},
    error::contract,
};

/// Cosine under which a joint points so nearly opposite to how it was modelled that no single turn is defined: it keeps
/// its modelled direction for that update.
const OPPOSITE: f32 = -0.9999;

/// One chain: its points are `first..first + joints` of [`AddedStrands`].
struct Chain {
    carrier: PoseNodeId,
    /// The direction that is up in the rest pose of the model, in the frame of the carrier.
    up: Vec3,
    hang: f32,
    first: usize,
    joints: usize,
}

/// The added strands of the actor and their state.
pub(crate) struct AddedStrands {
    chains: Vec<Chain>,
    /// Per point: its joint, the joint's modelled local transform, the chain it is in, and where the carrier holds it.
    nodes: Vec<PoseNodeId>,
    modelled: Vec<Mat4>,
    chain_of: Vec<usize>,
    in_carrier: Vec<Vec3>,
    /// The segments, upper end first.
    pairs: Vec<(usize, usize)>,
    solver: Solver,
    points: Vec<Vec3>,
    previous: Vec<Vec3>,
    rest: Vec<Vec3>,
    /// Per chain: the carrier's world matrix and the root's position, as of the last update.
    carriers: Vec<Mat4>,
    roots: Vec<Vec3>,
    seeded: bool,
    /// Points, then segment middles.
    probes: Vec<Vec3>,
    probes_before: Vec<Vec3>,
    probe_radius: Vec<f32>,
    probe_loose: Vec<bool>,
    middles: Vec<Vec3>,
    /// The points as the update started.
    start: Vec<Vec3>,
    swept_from: Vec<Option<Vec3>>,
    /// Per point: its root is inside a room volume this update, which does not hold it out.
    rooted: Vec<bool>,
    previous_head: Option<Mat4>,
    garment: Garment,
    /// Mean segment length (world units).
    reference: f32,
    wind_reach: f32,
    carry: f32,
    gust: f32,
    quiet: u32,
    moved: f32,
    met: bool,
}

/// The direction that is up in the rest pose of `model`, in the frame of its transform `name`.
pub(crate) fn rest_up(model: &ModelAsset, name: &str) -> Result<Vec3, SceneError> {
    let mut at =
        model.nodes.iter().position(|node| node.name == name && matches!(node.reference, NodeReference::Transform(_)));
    let mut global = math::IDENTITY;
    while let Some(index) = at {
        if let NodeReference::Transform(transform) = model.nodes[index].reference {
            global = math::multiply(&global, &math::local_matrix(&model.transforms[transform].scalars));
        }
        at = model.nodes[index].parent;
    }
    Ok(math::normalize(math::transform_normal([0.0, 1.0, 0.0], &math::inverse(&global)?), f32::EPSILON))
}

/// Whether the surface of the head holds the probe `index` out: a joint below a root, or the middle of a segment between two
/// of them. The segment at a root starts on the head, and a push of its middle moves the joint below it by twice as much:
/// the joint, which is held out on its own, would jump out and drift back on alternate updates.
fn meets_head(index: usize, count: usize, loose: &[bool], pairs: &[(usize, usize)]) -> bool {
    loose[if index < count { index } else { pairs[index - count].0 }]
}

fn translation(matrix: &Mat4) -> Vec3 {
    [matrix[12], matrix[13], matrix[14]]
}

impl AddedStrands {
    /// The strands `defs` of the actor `asset`, whose model is `model`; `None` when it adds none. `actor_reference` is the
    /// reference length of the actor.
    pub(crate) fn new(
        model: &ModelAsset,
        pose: &PoseState<'_>,
        asset: usize,
        defs: &[StrandDef],
        actor_reference: f32,
    ) -> Result<Option<Self>, SceneError> {
        if defs.is_empty() {
            return Ok(None);
        }
        let mut chains = Vec::with_capacity(defs.len());
        let (mut nodes, mut modelled, mut chain_of) = (Vec::new(), Vec::new(), Vec::new());
        let (mut in_carrier, mut pairs, mut links) = (Vec::new(), Vec::new(), Vec::new());
        let (mut radius, mut loose, mut lengths) = (Vec::new(), Vec::new(), Vec::new());
        for def in defs {
            let first = nodes.len();
            let mut global = math::IDENTITY;
            for joint in &def.joints {
                let node = pose
                    .find_node(asset, joint)
                    .ok_or_else(|| contract(format!("{}: hair strand joint {joint} is missing", model.name)))?;
                // The rest pose of the model, not the one a clip may hold while the strands are built.
                let modelled_at =
                    model.transforms.iter().find(|transform| transform.name == *joint).ok_or_else(|| {
                        contract(format!("{}: hair strand joint {joint} has no transform", model.name))
                    })?;
                let local = math::local_matrix(&modelled_at.scalars);
                global = math::multiply(&local, &global);
                loose.push(nodes.len() > first);
                nodes.push(node);
                modelled.push(local);
                chain_of.push(chains.len());
                in_carrier.push(translation(&global));
                radius.push(def.radius);
            }
            let carrier = pose
                .actor_parent(nodes[first])?
                .ok_or_else(|| contract(format!("{}: hair strand {} has no parent", model.name, def.joints[0])))?;
            let world = pose.fresh_actor_fk(carrier)?;
            let apart = |a: usize, b: usize| {
                math::length(math::transform_normal(math::sub(in_carrier[b], in_carrier[a]), &world))
            };
            for a in first..nodes.len() - 1 {
                lengths.push(apart(a, a + 1));
                pairs.push((a, a + 1));
                links.push(Link { a, b: a + 1, rest: apart(a, a + 1), stiffness: 1.0 });
            }
            for a in first..nodes.len().saturating_sub(2).max(first) {
                links.push(Link { a, b: a + 2, rest: apart(a, a + 2), stiffness: BEND_STIFFNESS });
            }
            let up = rest_up(model, pose.node_name(carrier)?)?;
            chains.push(Chain { carrier, up, hang: def.hang, first, joints: def.joints.len() });
        }
        let count = nodes.len();
        let reference = lengths.iter().sum::<f32>() / lengths.len() as f32;
        if !(reference > 0.0 && reference.is_finite()) {
            return Err(contract(format!("{}: the hair strands have no length", model.name)));
        }
        let solver = Solver::new(&links, &loose, hair_motion(), PASSES, 1.0);
        let probes = count + pairs.len();
        radius.extend(pairs.iter().map(|&(_, b)| radius[b]).collect::<Vec<_>>());
        loose.resize(probes, true);
        Ok(Some(Self {
            carriers: vec![math::IDENTITY; chains.len()],
            roots: vec![[0.0; 3]; chains.len()],
            chains,
            nodes,
            modelled,
            chain_of,
            in_carrier,
            middles: vec![[0.0; 3]; pairs.len()],
            pairs,
            solver,
            points: vec![[0.0; 3]; count],
            previous: vec![[0.0; 3]; count],
            rest: vec![[0.0; 3]; count],
            start: vec![[0.0; 3]; count],
            seeded: false,
            probes: vec![[0.0; 3]; probes],
            probes_before: vec![[0.0; 3]; probes],
            probe_radius: radius,
            probe_loose: loose,
            swept_from: vec![None; probes],
            rooted: vec![false; count],
            previous_head: None,
            garment: Garment::new(),
            reference,
            wind_reach: WIND_REACH * actor_reference,
            carry: Lengths::of(actor_reference).carry,
            gust: 0.0,
            quiet: 0,
            moved: f32::INFINITY,
            met: false,
        }))
    }

    /// Where the carriers take point `index` at rest, given where they take the point above it.
    fn carried(&self, index: usize, above: Option<Vec3>) -> Vec3 {
        let slot = self.chain_of[index];
        let (chain, carrier) = (&self.chains[slot], &self.carriers[slot]);
        let place = |index: usize| math::transform_position(self.in_carrier[index], carrier);
        match above {
            Some(above) if chain.hang > 0.0 => {
                let up = math::normalize(math::transform_normal(chain.up, carrier), f32::EPSILON);
                math::add(above, untilt(up, chain.hang, math::sub(place(index), place(index - 1))))
            }
            _ => place(index),
        }
    }

    /// One update: the carriers' pose is read from `pose` (`memo` is the update's forward kinematics memo), the joints
    /// below the roots integrate and `world`, while the body is drawn, holds them out of the body and the room. `face` is
    /// the surface of the head, which the guides own.
    pub(crate) fn step(
        &mut self,
        pose: &PoseState<'_>,
        memo: &mut Vec<(usize, Mat4)>,
        head_world: &Mat4,
        winds: &[Wind],
        face: Option<&HairFace>,
        world: Option<&mut ColliderWorld>,
    ) -> Result<(), SceneError> {
        self.gust = super::modern_hair::next_gust(self.gust);
        for (slot, chain) in self.chains.iter().enumerate() {
            self.carriers[slot] = pose.fresh_actor_fk_memo(chain.carrier, memo)?;
        }
        let calm = winds.iter().all(Wind::is_calm);
        let mut drifted = 0.0_f32;
        for index in 0..self.points.len() {
            let above = self.probe_loose[index].then(|| self.probes_before[index - 1]);
            // `probes_before` holds the rest without wind while it is found: a joint hangs from its parent's rest.
            let rest = self.carried(index, above);
            self.probes_before[index] = rest;
            drifted = drifted.max(math::length(math::sub(rest, self.rest[index])));
        }
        if self.sleeps(calm, drifted, world.as_deref()) {
            return Ok(());
        }
        let count = self.points.len();
        self.rest.copy_from_slice(&self.probes_before[..count]);
        if !calm {
            for index in (0..count).filter(|&index| self.probe_loose[index]) {
                let push = WIND_PUSH * self.reference;
                self.rest[index] = blown(self.rest[index], winds, self.wind_reach, push, self.gust, index);
            }
        }
        if !self.seeded {
            self.points.copy_from_slice(&self.rest);
            self.previous.copy_from_slice(&self.rest);
        }
        let mut relocated = false;
        for (slot, chain) in self.chains.iter().enumerate() {
            let root = self.rest[chain.first];
            let shift = math::sub(root, if self.seeded { self.roots[slot] } else { root });
            if math::dot(shift, shift) > self.carry * self.carry {
                relocated = true;
                for index in chain.first..chain.first + chain.joints {
                    self.points[index] = math::add(self.points[index], shift);
                    self.previous[index] = math::add(self.previous[index], shift);
                }
                self.roots[slot] = root;
            }
        }
        self.simulate(head_world, relocated, face, world);
        for (slot, chain) in self.chains.iter().enumerate() {
            self.roots[slot] = self.points[chain.first];
        }
        self.previous_head = Some(*head_world);
        self.seeded = true;
        Ok(())
    }

    /// The substeps of one update, from the points as they are to the roots at `rest`.
    fn simulate(
        &mut self,
        head_world: &Mat4,
        relocated: bool,
        face: Option<&HairFace>,
        mut world: Option<&mut ColliderWorld>,
    ) {
        let Self {
            chains,
            chain_of,
            pairs,
            solver,
            points,
            previous,
            rest,
            roots,
            seeded,
            probes,
            probes_before,
            probe_radius,
            probe_loose,
            middles,
            start,
            swept_from,
            rooted,
            previous_head,
            garment,
            reference,
            moved,
            ..
        } = self;
        let count = points.len();
        let from = |slot: usize| if *seeded { roots[slot] } else { rest[chains[slot].first] };
        start.copy_from_slice(points);
        let head_inverse = math::inverse(head_world).ok();
        let frame = head_inverse.as_ref().map(|inverse| FaceFrame::new(head_world, inverse));
        let mut skin = 0.0;
        if let Some(world) = world.as_deref_mut() {
            skin = Lengths::of(world.reference_length()).skin;
            fill(probes, points, pairs);
            // The points are swept from where the last drawn head saw them, except across a relocation.
            let last = previous_head.as_ref().filter(|_| !relocated).and_then(|head| math::inverse(head).ok());
            for (index, swept) in swept_from.iter_mut().enumerate() {
                *swept = last
                    .as_ref()
                    .filter(|_| face.is_some() && probe_loose[index])
                    .map(|inverse| math::transform_position(probes[index], inverse));
            }
            garment.begin(world, Contact::hair(*reference), None, probes, probe_radius, probe_loose, &[]);
            garment.release_rooted(world, |probe| {
                let point = if probe < count { probe } else { pairs[probe - count].1 };
                (rest[chains[chain_of[point]].first], probe_radius[probe])
            });
            for (point, rooted) in rooted.iter_mut().enumerate() {
                *rooted = garment.is_released(point);
            }
        }
        for substep in 1..=SUBSTEPS {
            let alpha = substep as f32 / SUBSTEPS as f32;
            let surface = frame.as_ref().zip(face).filter(|_| substep == SUBSTEPS);
            solver.substep(
                points,
                previous,
                rest,
                |points, previous| {
                    for (slot, chain) in chains.iter().enumerate() {
                        previous[chain.first] = points[chain.first];
                        points[chain.first] = math::lerp(from(slot), rest[chain.first], alpha);
                    }
                },
                |points, previous| {
                    let Some(world) = world.as_deref_mut() else { return };
                    let mut project =
                        |world: &mut ColliderWorld, points: &mut [Vec3], previous: &mut [Vec3], radius: &[f32]| {
                            let contact = surface.map(|(frame, face)| {
                                |index: usize, radius: f32, point| {
                                    if !meets_head(index, count, probe_loose, pairs) {
                                        return None;
                                    }
                                    let (normal, gap) = frame.contact(face, point, radius + skin, swept_from[index])?;
                                    let depth = radius + skin - gap;
                                    (depth > 0.0).then_some((normal, depth))
                                }
                            });
                            let set = Points { points, previous, radius };
                            garment.project_with(world, set, alpha, None::<fn(usize, f32, Vec3) -> f32>, contact)
                        };
                    for _ in 0..MIDDLE_ROUNDS {
                        fill(probes, points, pairs);
                        fill(probes_before, previous, pairs);
                        if !project(world, probes, probes_before, probe_radius) {
                            return;
                        }
                        let pinned = |point: usize| !probe_loose[point];
                        // The surface of the head may not push a segment through the room.
                        let allows = |point: usize, at: Vec3, shift: Vec3| {
                            surface.is_none()
                                || rooted[point]
                                || world.allows_surface_push(at, shift, probe_radius[point], |_| false)
                        };
                        take(points, previous, probes, probes_before, pairs, middles, pinned, allows);
                    }
                    project(world, points, previous, &probe_radius[..count]);
                },
            );
        }
        *moved =
            points.iter().zip(start.iter()).fold(0.0, |most, (now, was)| most.max(math::length(math::sub(*now, *was))));
    }

    /// Forgets where the strands were: the next update puts them where the carriers take them, at rest.
    pub(crate) fn restart(&mut self) {
        (self.seeded, self.previous_head) = (false, None);
        (self.quiet, self.moved) = (0, f32::INFINITY);
    }

    /// Whether no point moved in the last computed update.
    pub(crate) fn hangs(&self) -> bool {
        self.moved <= SLEEP_MOTION
    }

    /// Whether the strands sleep this update: the air is calm, `world` stands still, no point moved in the last computed
    /// update and the carriers hold every point within [`SLEEP_DRIFT`] of where it had it, for [`SLEEP_AFTER`] updates.
    fn sleeps(&mut self, calm: bool, drifted: f32, world: Option<&ColliderWorld>) -> bool {
        let met = core::mem::replace(&mut self.met, world.is_some());
        let still = self.seeded
            && calm
            && met == self.met
            && self.hangs()
            && drifted <= SLEEP_DRIFT
            && world.is_none_or(|world| world.still(SLEEP_MOTION));
        self.quiet = if still { self.quiet.saturating_add(1) } else { 0 };
        self.quiet > SLEEP_AFTER
    }

    /// Turns the joints so that each points at the one below it, where the solver holds it.
    pub(crate) fn pose_joints(&self, pose: &mut PoseState<'_>) -> Result<(), SceneError> {
        for (chain, carrier) in self.chains.iter().zip(&self.carriers) {
            let mut parent = *carrier;
            for index in chain.first..chain.first + chain.joints - 1 {
                let local = turned(
                    &self.modelled[index],
                    translation(&self.modelled[index + 1]),
                    math::sub(self.points[index + 1], self.points[index]),
                    &math::inverse(&parent)?,
                );
                pose.set_local_override(self.nodes[index], local)?;
                parent = math::multiply(&local, &parent);
            }
        }
        Ok(())
    }

    /// Gives the joints their modelled pose back.
    pub(crate) fn release(&self, pose: &mut PoseState<'_>) -> Result<(), SceneError> {
        self.nodes.iter().try_for_each(|&node| pose.clear_local_override(node))
    }

    /// How far the points and segment middles are inside the room and the body, as of the last update.
    pub(crate) fn penetration(&mut self, world: &ColliderWorld, face: Option<&HairFace>) -> Penetration {
        let count = self.points.len();
        fill(&mut self.probes, &self.points, &self.pairs);
        let Some(head) = self.previous_head.as_ref() else { return Penetration::default() };
        let inverse = math::inverse(head).ok();
        let frame = inverse.as_ref().map(|inverse| FaceFrame::new(head, inverse)).zip(face);
        world.penetration_with(
            &self.garment,
            Meets::HAIR,
            (&self.probes, &self.probe_radius, &self.probe_loose),
            &[],
            |_, radius, _| radius,
            |index, radius, point| {
                frame
                    .as_ref()
                    .filter(|_| meets_head(index, count, &self.probe_loose, &self.pairs))
                    .and_then(|(frame, face)| frame.contact(face, point, radius, None))
                    .map_or(0.0, |(_, gap)| (radius - gap).max(0.0))
            },
        )
    }
}

/// The local matrix of a joint modelled as `modelled`, turned so that its child, at `child` in its frame, lies along the
/// world direction `along`; `parent_inverse` is the inverse of the parent's world matrix.
fn turned(modelled: &Mat4, child: Vec3, along: Vec3, parent_inverse: &Mat4) -> Mat4 {
    let from = math::normalize(math::transform_normal(child, modelled), f32::EPSILON);
    let to = math::normalize(math::transform_normal(along, parent_inverse), f32::EPSILON);
    if from == [0.0; 3] || to == [0.0; 3] || math::dot(from, to) < OPPOSITE {
        return *modelled;
    }
    let mut local = math::multiply(modelled, &math::quat_matrix(from, to, [0.0; 3]));
    local[12..15].copy_from_slice(&modelled[12..15]);
    local
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_joint_puts_its_child_where_the_solver_holds_it() {
        let modelled = math::local_matrix(&[0.5, 2.0, -1.0, 0.3, -0.2, 0.7, 1.0, 1.0, 1.0]);
        let parent = math::local_matrix(&[4.0, 1.0, 2.0, 0.4, 1.1, -0.6, 16.66, 16.66, 16.66]);
        let child = [0.2, -3.0, 0.4];
        let inverse = math::inverse(&parent).unwrap();
        let root = math::transform_position(translation(&modelled), &parent);
        for along in [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.3, 0.5, -0.8]] {
            let local = turned(&modelled, child, along, &inverse);
            let drawn = math::transform_position(child, &math::multiply(&local, &parent));
            let distance = 16.66 * math::length(child);
            let wanted = math::add(root, math::scale(math::normalize(along, f32::EPSILON), distance));
            assert!(math::length(math::sub(drawn, wanted)) < 1e-2, "{along:?}: {drawn:?}, not {wanted:?}");
            assert_eq!(local[12..15], modelled[12..15], "the joint stays where it is");
        }
    }

    #[test]
    fn a_joint_with_no_defined_turn_keeps_its_modelled_pose() {
        let modelled = math::local_matrix(&[0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        for along in [[0.0, 1.0, 0.0], [0.0; 3]] {
            assert_eq!(turned(&modelled, [0.0, -2.0, 0.0], along, &math::IDENTITY), modelled, "{along:?}");
        }
    }
}
