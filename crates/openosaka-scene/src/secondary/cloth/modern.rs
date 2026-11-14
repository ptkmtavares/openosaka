//! The modern dress of `secondary_physics`: the shared solver over the links of the garment, the skirt as one damped
//! oscillator in the frame of the body (swing), the silhouette tether, the skin hold and sleep, all against the collider
//! world. [`DynamicCloth::update_modern`] is the stage loop the scene runs while it has a collider world; the original
//! dress ([`super::source`]) never reads any of this.
use openosaka_content::physics::{ClothProfile, Gravity, Silhouette};
use openosaka_core::math::{self, Mat4, Vec3};

use super::{BodyEvent, ClothFrame, ClothUpdate, DynamicCloth, SourceVertex, Stage, TYPE7_SUBSTEPS};
use crate::SceneError;
use crate::scene::colliders::{
    BASE_GARMENT_REFERENCE, ColliderWorld, Contact, Garment, GarmentCost, Penetration, Points, Shape, nanos,
};
use crate::secondary::DEFAULT_FORCE;
use crate::secondary::helpers::Collider;
use crate::secondary::links::{ClothPair, SEAM_REST_LENGTH};
use crate::secondary_solver::{Link, Motion, Solver};

/// Whether the modern dress has come to rest ([`Sleep::motion`](openosaka_content::physics::Sleep::motion) of its profile).
#[derive(Clone, Copy)]
pub(super) struct Sleep {
    /// Updates running that everything was at rest.
    pub(super) quiet: u32,
    /// How far the pinned points moved since it fell asleep.
    pub(super) drift: Vec3,
    /// How far the loose points moved on average in the last update that ran the stages.
    pub(super) moved: f32,
}

impl Default for Sleep {
    fn default() -> Self {
        Self { quiet: 0, drift: [0.0; 3], moved: f32::INFINITY }
    }
}

/// The skirt as one oscillator in the frame of the body ([`DynamicCloth::advance_swing`]).
#[derive(Clone, Copy, Default)]
pub(super) struct Swing {
    /// Offset of the skirt from where the body carries it (units).
    pub(super) offset: Vec3,
    /// Speed of that offset (units per update).
    pub(super) speed: Vec3,
    /// Motion of the pinned points over the last update.
    pub(super) body: Vec3,
}

/// What only the modern dress keeps beside the state the two dresses share ([`DynamicCloth`]).
pub(super) struct ModernCloth {
    /// How the modern dress behaves: its contacts, swing, silhouette tether, skin hold and sleep.
    pub(super) profile: ClothProfile,
    /// The shared solver over the links of the garment's `pairs`, built when first used and again after a cold seed (which
    /// derives the rest lengths).
    pub(super) solver: Option<Solver>,
    /// Clearance of every point from a surface in the modern dress ([`ClothProfile::clearance`]).
    pub(super) radius: Vec<f32>,
    /// The skirt as one damped oscillator in the frame of the body: its offset from the body and the speed of that offset
    /// (units, units per update), and the motion of the pinned points of the last update.
    pub(super) swing: Swing,
    /// Sleep of the modern dress ([`Sleep`]).
    pub(super) sleep: Sleep,
    /// The loose points where this update began, to measure how far the stages moved them.
    start: Vec<Vec3>,
    /// Where the body carries every loose point rigidly this update (its source skinning with the current palette of the
    /// dynamic bone): the reference of the tether, which skips the points near it.
    rigid: Vec<Vec3>,
    /// Per point, how much of the push out of the body's skin it takes: none next to the pins, all from the profile's
    /// `skin.rows` links on.
    pub(super) skin_share: Vec<f32>,
    /// What the modern stages of this garment cost so far (the observation of the collider world).
    pub(super) cost: GarmentCost,
    /// The garment's side of the collider world: its candidates, its pins and its hold on the skin.
    pub(super) garment: Garment,
    /// Mean rest length of the links that are not seam welds, as of the last cold seed (world units); the reference length
    /// of the garment.
    pub(super) reference: f32,
}

impl ModernCloth {
    /// The modern state of a garment of `vertices` joined by `pairs`.
    pub(super) fn new(vertices: &[SourceVertex], pairs: &[ClothPair], profile: &ClothProfile) -> Self {
        let count = vertices.len();
        Self {
            profile: *profile,
            solver: None,
            radius: vec![profile.clearance; count],
            swing: Swing::default(),
            sleep: Sleep::default(),
            start: vec![[0.0; 3]; count],
            rigid: vec![[0.0; 3]; count],
            skin_share: profile.skin.map_or_else(|| vec![1.0; count], |hold| skin_shares(vertices, pairs, hold.rows)),
            cost: GarmentCost {
                loose: u32::try_from(vertices.iter().filter(|vertex| vertex.dynamic_weight > 0.0).count())
                    .unwrap_or(u32::MAX),
                ..GarmentCost::default()
            },
            garment: Garment::new(),
            reference: BASE_GARMENT_REFERENCE,
        }
    }

    /// The garment was seeded (the rest lengths of `pairs` are derived): the solver is built again and the reference length
    /// is the mean of the links.
    pub(super) fn seeded(&mut self, pairs: &[ClothPair]) {
        self.solver = None;
        self.reference = mean_link_length(pairs);
    }
}

impl DynamicCloth {
    /// One update of the modern dress against the collider world `world`: the shared skeleton of
    /// [`DynamicCloth::update_source`], with the modern stage loop and the modern settling.
    pub(crate) fn update_modern(
        &mut self,
        frame: ClothFrame<'_>,
        body: BodyEvent,
        force: Vec3,
        colliders: &[Collider; 6],
        emit: bool,
        world: &mut ColliderWorld,
    ) -> Result<ClothUpdate, SceneError> {
        self.update_with(&frame, body, colliders, emit, |cloth, stage| match stage {
            Stage::Settle => cloth.settle_modern(world, colliders),
            Stage::Advance { steps, previous } => {
                cloth.modern_stages(world, steps, force, (previous, colliders), frame.palettes);
            }
        })
    }

    /// The modern stage loop (`secondary_physics`): the shared solver moves the loose points with inertia, the links
    /// relax and the collider world (body, room and the six helpers) has the last word.
    fn modern_stages(
        &mut self,
        world: &mut ColliderWorld,
        steps: usize,
        force: Vec3,
        (previous_colliders, colliders): (&[Collider; 6], &[Collider; 6]),
        palettes: &[Mat4],
    ) {
        let started = std::time::Instant::now();
        if world.still(self.modern.profile.sleep.motion)
            && !helpers_moved(previous_colliders, colliders, self.modern.profile.sleep.motion)
            && self.sleeps()
        {
            self.previous.copy_from_slice(&self.points);
            return;
        }
        self.modern.start.copy_from_slice(&self.points);
        self.carried_targets(&palettes[self.dynamic_bone]);
        let mut solver = self.modern.solver.take().unwrap_or_else(|| self.build_modern());
        // The skirt is left behind by the body as one damped oscillator; the loose points are shifted by what it moved
        // this update, spread over the stages, and the links and the colliders take it from there.
        let shift = self.advance_swing();
        let force = match self.modern.profile.gravity {
            Gravity::Shared => force,
            Gravity::World => DEFAULT_FORCE,
        };
        solver.set_motion(Motion {
            spring: 0.0,
            retain: self.modern.profile.retain,
            gravity: math::add(
                math::scale(force, 1.0 / TYPE7_SUBSTEPS as f32),
                math::scale(shift, 1.0 / steps.max(1) as f32),
            ),
        });
        let (helpers_before, helpers_now) = (helper_shapes(previous_colliders), helper_shapes(colliders));
        let helpers: Option<(&[Shape], &[Shape])> = Some((&helpers_before, &helpers_now));
        self.modern.garment.begin(
            world,
            Contact::of(&self.modern.profile, self.modern.reference),
            helpers,
            &self.points,
            &self.modern.radius,
            &self.loose,
            &self.modern.skin_share,
        );
        self.modern.garment.drag(self.modern.profile.drag * self.pin_speed());
        let silhouette = self.modern.profile.silhouette;
        for step in 0..steps {
            let alpha = step as f32 / steps as f32;
            let (points, previous) = (&mut self.points, &mut self.previous);
            let (radius, rigid, loose) = (&self.modern.radius, &self.modern.rigid, &self.loose);
            let garment = &mut self.modern.garment;
            let vertices = &self.vertices;
            let (current, before) = (&self.current_baseline, &self.previous_baseline);
            solver.substep(
                points,
                previous,
                &[],
                |points, _| {
                    for (index, vertex) in vertices.iter().enumerate() {
                        let delta = math::sub(current[index], before[index]);
                        let base = math::add(before[index], math::scale(delta, alpha));
                        points[index] = math::add(base, math::scale(points[index], vertex.dynamic_weight));
                    }
                },
                |points, previous| {
                    if let Some(silhouette) = silhouette {
                        tether(points, rigid, loose, radius, world, &helpers_now, silhouette);
                    }
                    garment.project(world, Points { points, previous, radius }, alpha);
                },
            );
        }
        let (mut total, mut count) = (0.0_f32, 0_u32);
        for ((now, before), _) in
            self.points.iter().zip(&self.modern.start).zip(&self.loose).filter(|(_, loose)| **loose)
        {
            (total, count) = (total + math::length(math::sub(*now, *before)), count + 1);
        }
        self.modern.sleep.moved = total / count.max(1) as f32;
        self.follow_swing();
        self.modern.solver = Some(solver);
        let elapsed = started.elapsed();
        let (shapes, volumes) = self.modern.garment.last_counts();
        self.modern.cost = GarmentCost {
            nanos: self.modern.cost.nanos.saturating_add(nanos(elapsed)),
            updates: self.modern.cost.updates + 1,
            shapes,
            volumes,
            ..self.modern.cost
        };
        world.record(elapsed, false);
    }

    /// Where the body carries every loose point rigidly this update: its source skinning with the dynamic bone's palette.
    fn carried_targets(&mut self, dynamic: &Mat4) {
        for (index, vertex) in self.vertices.iter().enumerate().filter(|(_, vertex)| vertex.dynamic_weight > 0.0) {
            let carried = math::scale(math::transform_position(vertex.position, dynamic), vertex.dynamic_weight);
            self.modern.rigid[index] = math::add(self.current_baseline[index], carried);
        }
    }

    /// Whether the dress sleeps this update: everything it depends on was at rest for `sleep.after` updates and still is.
    pub(super) fn sleeps(&mut self) -> bool {
        let rest = self.modern.profile.sleep;
        let motion = self.pinned_motion();
        let swing = (math::length(self.modern.swing.offset), math::length(self.modern.swing.speed));
        let quiet = math::length(motion) <= rest.motion
            && swing.0 <= rest.swing[0]
            && swing.1 <= rest.swing[1]
            && self.modern.sleep.moved <= rest.moved;
        if !quiet {
            self.modern.sleep = Sleep { moved: self.modern.sleep.moved, ..Sleep::default() };
            return false;
        }
        self.modern.sleep.quiet = self.modern.sleep.quiet.saturating_add(1);
        if self.modern.sleep.quiet <= rest.after {
            return false;
        }
        self.modern.sleep.drift = math::add(self.modern.sleep.drift, motion);
        if math::length(self.modern.sleep.drift) > rest.drift {
            self.modern.sleep = Sleep { moved: self.modern.sleep.moved, ..Sleep::default() };
            return false;
        }
        true
    }

    /// How far the body carries a pinned point in this update on average (units; zero without any).
    fn pin_speed(&self) -> f32 {
        let (sum, pinned) = self.vertices.iter().enumerate().filter(|(_, vertex)| vertex.dynamic_weight == 0.0).fold(
            (0.0_f32, 0_u32),
            |(sum, count), (index, _)| {
                (sum + math::length(math::sub(self.current_baseline[index], self.previous_baseline[index])), count + 1)
            },
        );
        sum / pinned.max(1) as f32
    }

    /// Mean motion of the pinned points over this update (zero without any), at most the swing's `limit` long.
    fn pinned_motion(&self) -> Vec3 {
        let (sum, pinned) = self.vertices.iter().enumerate().filter(|(_, vertex)| vertex.dynamic_weight == 0.0).fold(
            ([0.0_f32; 3], 0_u32),
            |(sum, count), (index, _)| {
                (math::add(sum, math::sub(self.current_baseline[index], self.previous_baseline[index])), count + 1)
            },
        );
        let mean = if pinned == 0 { [0.0; 3] } else { math::scale(sum, 1.0 / pinned as f32) };
        let length = math::length(mean);
        match self.modern.profile.swing {
            Some(swing) if length > f32::EPSILON => {
                math::scale(mean, swing.limit * (length / swing.limit).tanh() / length)
            }
            _ => mean,
        }
    }

    /// The part of the pinned points' motion the skirt answers to: the body's travel along the floor, as much as the motion is
    /// level (the swing's `sharpness` powers of its horizontal share). A body that sinks onto a seat or a bed moves down as
    /// much as back, and the skirt on its thighs goes with it, not left behind: a skirt trailing that was kicked under the
    /// thighs, behind the knees.
    pub(super) fn travel(&self) -> Vec3 {
        let Some(swing) = self.modern.profile.swing else { return [0.0; 3] };
        let motion = self.pinned_motion();
        let level = motion[0] * motion[0] + motion[2] * motion[2];
        let total = level + motion[1] * motion[1];
        if total <= f32::EPSILON {
            return [0.0; 3];
        }
        let share = (level / total).powi(swing.sharpness);
        [motion[0] * share, 0.0, motion[2] * share]
    }

    /// One update of the skirt oscillator (the profile's swing): `offset'' = -w^2 offset - 2 z w (offset' + v) - a` for a
    /// body of velocity `v` and acceleration `a`. Returns how far the skirt moved in the body's frame this update.
    pub(super) fn advance_swing(&mut self) -> Vec3 {
        let Some(params) = self.modern.profile.swing else {
            return [0.0; 3];
        };
        let motion = self.travel();
        let swing = &mut self.modern.swing;
        let accel = math::sub(motion, swing.body);
        swing.body = motion;
        let (w, z) = (params.frequency, params.damping);
        let pull =
            math::add(math::scale(swing.offset, w * w), math::scale(math::add(swing.speed, motion), 2.0 * z * w));
        swing.speed = math::sub(math::sub(swing.speed, pull), accel);
        swing.offset = math::add(swing.offset, swing.speed);
        math::add(swing.speed, math::scale(motion, params.carry))
    }

    /// The skirt cannot lag farther than the body lets it: what the oscillator holds beyond how far the loose points are
    /// from where the body carries them (a least-squares fit of their offsets, each weighted as the shift reaches it) plus
    /// the swing's `slack` is let go, with its speed, or a skirt held against the legs would spring forward when she stops.
    fn follow_swing(&mut self) {
        let Some(params) = self.modern.profile.swing else { return };
        let (mut sum, mut weights) = ([0.0_f32; 3], 0.0_f32);
        for ((vertex, point), rigid) in self.vertices.iter().zip(&self.points).zip(&self.modern.rigid) {
            let weight = vertex.dynamic_weight;
            sum = math::add(sum, math::scale(math::sub(*point, *rigid), weight));
            weights += weight * weight;
        }
        if weights <= 0.0 {
            return;
        }
        let held = math::length(self.modern.swing.offset);
        let reach = math::length(math::scale(sum, 1.0 / weights)) + params.slack;
        if held > reach {
            let keep = reach / held;
            self.modern.swing.offset = math::scale(self.modern.swing.offset, keep);
            self.modern.swing.speed = math::scale(self.modern.swing.speed, keep);
        }
    }

    /// After a cold seed or a reset the garment stands still on the body: the world holds it out, with no speed.
    fn settle_modern(&mut self, world: &mut ColliderWorld, colliders: &[Collider; 6]) {
        self.previous.copy_from_slice(&self.points);
        self.modern.swing = Swing::default();
        self.modern.sleep = Sleep::default();
        let helpers = helper_shapes(colliders);
        self.modern.garment.begin(
            world,
            Contact::of(&self.modern.profile, self.modern.reference),
            Some((&helpers, &helpers)),
            &self.points,
            &self.modern.radius,
            &self.loose,
            &self.modern.skin_share,
        );
        self.modern.garment.project(
            world,
            Points { points: &mut self.points, previous: &mut self.previous, radius: &self.modern.radius },
            1.0,
        );
        self.previous.copy_from_slice(&self.points);
    }

    /// How far the loose points are inside the room and the body shapes the dress meets as of the last tick.
    pub(crate) fn penetration(&self, world: &ColliderWorld) -> Penetration {
        let helpers = self.previous_colliders.as_ref().map(helper_shapes);
        world.penetration(
            &self.modern.garment,
            self.modern.profile.meets,
            &self.points,
            &self.modern.radius,
            &self.loose,
            helpers.as_ref().map_or(&[], |shapes| shapes),
        )
    }

    /// The body capsules that hold a pinned point of the garment at its first update, as a bit set over the capsules; `None` until
    /// then.
    pub(crate) fn pinned(&self) -> Option<u32> {
        self.modern.garment.pinned()
    }

    /// How the modern dress behaves (the profile of its material).
    pub(crate) fn profile(&self) -> ClothProfile {
        self.modern.profile
    }

    /// The six helper colliders of the last update as `(a, b, radius)` (a sphere has `a == b`); `None` before the first update.
    pub(crate) fn helper_capsules(&self) -> Option<[(Vec3, Vec3, f32); 6]> {
        self.previous_colliders
            .as_ref()
            .map(|colliders| helper_shapes(colliders).map(|shape| (shape.a, shape.b, shape.radius)))
    }

    /// The secondary physics starts over (a new collider world): the cost counters restart (what the garment's `loose` count
    /// says stays), the garment meets the new world as a stranger (its candidates, pins and skin lists are found again) and the
    /// solver is built again from the links.
    pub(crate) fn restart_modern(&mut self) {
        self.modern.cost = GarmentCost { loose: self.modern.cost.loose, ..GarmentCost::default() };
        self.modern.garment = Garment::new();
        self.modern.solver = None;
    }

    /// What the modern stages of this garment cost so far.
    pub(crate) fn cost(&self) -> GarmentCost {
        self.modern.cost
    }

    /// The reference length of the garment (world units): the mean rest length of the links that are not seam welds
    /// (`rest_length > SEAM_REST_LENGTH`) at the last cold seed.
    #[cfg(test)]
    pub(crate) fn reference_length(&self) -> f32 {
        self.modern.reference
    }

    /// The shared solver over the links of the source pairs (stiffness twice the source weight: the source moves both
    /// ends by `weight` of the violation, the shared solver one pass of `stiffness`).
    pub(super) fn build_modern(&self) -> Solver {
        let links: Vec<Link> = self
            .pairs
            .iter()
            .map(|pair| Link { a: pair.a, b: pair.b, rest: pair.rest_length, stiffness: 2.0 * pair.weight })
            .collect();
        Solver::new(
            &links,
            &self.loose,
            Motion { retain: 0.0, gravity: [0.0; 3], spring: 0.0 },
            self.modern.profile.passes,
            self.modern.profile.compression,
        )
    }
}

/// The mean rest length of the `pairs` that are not seam welds (`rest_length > SEAM_REST_LENGTH`), in world units; the base
/// dress's when every link is a weld.
fn mean_link_length(pairs: &[ClothPair]) -> f32 {
    let (sum, count) = pairs
        .iter()
        .filter(|pair| pair.rest_length > SEAM_REST_LENGTH)
        .fold((0.0_f32, 0_u32), |(sum, count), pair| (sum + pair.rest_length, count + 1));
    if count > 0 && sum.is_finite() { sum / count as f32 } else { BASE_GARMENT_REFERENCE }
}

/// A helper collider moved by more than `tolerance` (the sleep rule's `motion`) in any component between two updates.
fn helpers_moved(before: &[Collider; 6], now: &[Collider; 6], tolerance: f32) -> bool {
    before.iter().zip(now).any(|(before, now)| {
        let vectors = before.vectors.iter().zip(&now.vectors).flat_map(|(a, b)| a.iter().zip(b));
        let scalars = before.scalars.iter().zip(&now.scalars);
        before.kind != now.kind || vectors.chain(scalars).any(|(a, b)| (a - b).abs() > tolerance)
    })
}

/// How much of the push out of the skin of the body each point of the dress takes: the number of links to the nearest pinned
/// point less one, over `rows` (the skin hold's), from 0 to 1. The rows next to the pins already stand where the animation puts
/// the waist; the skin is a plane through the vertices around the point, and across the narrow of the waist that plane lies out
/// beyond the surface, so a push to it there stands the skirt off the body (a waist that looks wide).
pub(super) fn skin_shares(vertices: &[SourceVertex], pairs: &[ClothPair], rows: f32) -> Vec<f32> {
    let mut links: Vec<Option<u32>> =
        vertices.iter().map(|vertex| (vertex.dynamic_weight == 0.0).then_some(0)).collect();
    loop {
        let mut grew = false;
        for pair in pairs {
            for (from, to) in [(pair.a, pair.b), (pair.b, pair.a)] {
                if let Some(row) = links[from]
                    && links[to].is_none_or(|known| known > row + 1)
                {
                    links[to] = Some(row + 1);
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    links.iter().map(|row| row.map_or(1.0, |row| ((row as f32 - 1.0) / rows).clamp(0.0, 1.0))).collect()
}

/// Holds every loose point within `silhouette.distance` of the nearest body shape, before the body and the room have the last
/// word: the skirt of a lying girl stays beside her instead of falling out onto the mattress.
fn tether(
    points: &mut [Vec3],
    rigid: &[Vec3],
    loose: &[bool],
    radius: &[f32],
    world: &ColliderWorld,
    helpers: &[Shape],
    silhouette: Silhouette,
) {
    for index in (0..points.len()).filter(|&index| loose[index]) {
        // Cheap first: a point near where the body carries it is near the body.
        let off = math::sub(points[index], rigid[index]);
        if math::dot(off, off) <= silhouette.rigid_near * silhouette.rigid_near {
            continue;
        }
        if let Some(target) = world.silhouette_shell(points[index], radius[index], helpers, silhouette.distance) {
            points[index] = target;
        }
    }
}

/// The six source helpers as capsules and spheres of the collider world.
pub(super) fn helper_shapes(colliders: &[Collider; 6]) -> [Shape; 6] {
    colliders.map(|collider| {
        let [a, b] =
            if collider.kind == 0 { [collider.vectors[0], collider.vectors[1]] } else { [collider.vectors[0]; 2] };
        Shape { a, b, radius: collider.scalars[0] }
    })
}

#[cfg(test)]
mod tests;
