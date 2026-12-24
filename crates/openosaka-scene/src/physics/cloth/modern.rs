//! The modern dress of `secondary_physics`: the shared solver over the links of the garment, drawn to the place the pose gives
//! it ([`super::drape`]), the skirt as one damped oscillator in the frame of the body (swing), the silhouette tether, the skin
//! hold and sleep, all against the collider world. [`DynamicCloth::update_modern`] is the stage loop the scene runs while it
//! has a collider world; the original dress ([`super::source`]) never reads any of this.
use openosaka_content::physics::{ClothProfile, Gravity, Silhouette};
use openosaka_core::math::{self, Vec3};

use super::drape::{hang, hung};
use super::{BodyEvent, ClothFrame, ClothUpdate, DynamicCloth, SourceVertex, Stage, TYPE7_SUBSTEPS};
use crate::SceneError;
use crate::physics::DEFAULT_FORCE;
use crate::physics::colliders::{
    BASE_GARMENT_REFERENCE, ColliderWorld, Contact, Garment, GarmentCost, Penetration, Points, Shape, Silhouettes,
    nanos,
};
use crate::physics::cover::Sheet;
use crate::physics::helper_colliders::{Collider, source_colliders};
use crate::physics::links::{ClothPair, SEAM_REST_LENGTH};
use crate::physics::solver::{Link, Motion, Solver};

/// Stages of one update of a garment with a drape. The original needs five to find where the cloth hangs, step by step; a
/// drape says it, and two are enough to settle the links and the contacts around it. Source: modern tuning.
const DRAPED_STAGES: usize = 2;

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
    /// Where every loose point belongs this update ([`DynamicCloth::find_rest`]): what the drape draws it to, and the reference
    /// of the tether, which skips the points near it.
    pub(super) rest: Vec<Vec3>,
    /// How far down the skirt each point hangs, 0 at the waist to 1 at the hem.
    pub(super) hang: Vec<f32>,
    /// How far `rest` leans behind the body at each point this update (units).
    pub(super) lean: Vec<Vec3>,
    /// The way to the outside of the thighs for each point a thigh has crossed, zero for the others.
    pub(super) crossed: Vec<Vec3>,
    /// Per point, how much of its contact distance the body shapes hold it at: less by the profile's `skin.tightness` next to the
    /// pins, all of it from `skin.rows` links on.
    pub(super) skin_share: Vec<f32>,
    /// The bind pose the rest is carried from: `bind`, a garment with a drape turned down where it flares too wide.
    pub(super) hung: Vec<Vec3>,
    /// The bind pose of the garment and its triangles: what covers which skin is found from them.
    bind: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    /// What the modern stages of this garment cost so far (the observation of the collider world).
    pub(super) cost: GarmentCost,
    /// The garment's side of the collider world: its candidates, its pins and its hold on the skin.
    pub(super) garment: Garment,
    /// Mean rest length of the links that are not seam welds, as of the last cold seed (world units); the reference length
    /// of the garment.
    pub(super) reference: f32,
}

impl ModernCloth {
    /// The modern state of a garment of `vertices` joined by `pairs`, whose mesh has the `triangles`.
    pub(super) fn new(
        vertices: &[SourceVertex],
        pairs: &[ClothPair],
        triangles: Vec<[u32; 3]>,
        profile: &ClothProfile,
    ) -> Self {
        let count = vertices.len();
        let (rows, pins) = rows_from_pins(vertices, pairs);
        let bind: Vec<Vec3> = vertices.iter().map(|vertex| vertex.position).collect();
        Self {
            profile: *profile,
            solver: None,
            radius: vec![profile.clearance; count],
            swing: Swing::default(),
            sleep: Sleep::default(),
            start: vec![[0.0; 3]; count],
            rest: vec![[0.0; 3]; count],
            hang: hang(&rows),
            lean: vec![[0.0; 3]; count],
            crossed: vec![[0.0; 3]; count],
            skin_share: profile.skin.map_or_else(|| vec![1.0; count], |hold| skin_shares(&rows, hold.rows)),
            hung: if profile.drape.is_some() { hung(&bind, &pins) } else { bind.clone() },
            bind,
            triangles,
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
    /// Whether the modern dress is held outside the skin of the body, so that its update reads the skin of the pose.
    pub(crate) fn holds_skin(&self) -> bool {
        self.modern.profile.skin.is_some()
    }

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
            Stage::Settle => {
                cloth.hang_at_rest(&frame);
                cloth.settle_modern(world, colliders);
            }
            Stage::Advance { steps, previous } => {
                cloth.modern_stages(world, steps, force, (previous, colliders), &frame);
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
        frame: &ClothFrame<'_>,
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
        let mut solver = self.modern.solver.take().unwrap_or_else(|| self.build_modern());
        // The skirt is left behind by the body as one damped oscillator; the loose points are shifted by what it moved
        // this update, spread over the stages, and the links and the colliders take it from there.
        let shift = self.advance_swing();
        let drape = self.modern.profile.drape;
        let lean = drape.map_or([0.0; 3], |drape| math::scale(self.modern.swing.offset, drape.lag));
        let (helpers_before, helpers_now) = (helper_shapes(previous_colliders), helper_shapes(colliders));
        self.find_rest(&frame.palettes[self.dynamic_bone], &frame.parents, thighs(&helpers_now), lean);
        if drape.is_some() {
            self.fit_drape(world);
        }
        // The gravity of the update is the same however many stages it is spread over.
        let fall = steps as f32 / TYPE7_SUBSTEPS as f32;
        let (stages, fall) = if drape.is_some() { (steps.min(DRAPED_STAGES), fall.min(1.0)) } else { (steps, fall) };
        let stage = 1.0 / stages.max(1) as f32;
        let force = match self.modern.profile.gravity {
            Gravity::Shared => force,
            Gravity::World => DEFAULT_FORCE,
        };
        solver.set_motion(Motion {
            // `hold` of the way over the whole update, in equal shares per stage.
            spring: drape.map_or(0.0, |drape| 1.0 - (1.0 - drape.hold).powf(stage)),
            retain: self.modern.profile.retain,
            gravity: math::scale(math::add(math::scale(force, fall), shift), stage),
        });
        self.meet(world, &helpers_before, &helpers_now);
        self.modern.garment.drag(self.modern.profile.drag * self.pin_speed());
        // The tether's shapes stand still during the stages; only the points move.
        let silhouette = self.modern.profile.silhouette.map(|silhouette| (silhouette, world.silhouettes(&helpers_now)));
        for step in 0..stages {
            // The last projection must use the pose that will be drawn, including the pins and thigh capsules.
            let alpha = (step + 1) as f32 / stages as f32;
            let (points, previous) = (&mut self.points, &mut self.previous);
            let (radius, rest, loose) = (&self.modern.radius, &self.modern.rest, &self.loose);
            let garment = &mut self.modern.garment;
            let vertices = &self.vertices;
            let (current, before) = (&self.current_baseline, &self.previous_baseline);
            solver.substep(
                points,
                previous,
                rest,
                |points, _| {
                    for (index, vertex) in vertices.iter().enumerate() {
                        let delta = math::sub(current[index], before[index]);
                        let base = math::add(before[index], math::scale(delta, alpha));
                        points[index] = math::add(base, math::scale(points[index], vertex.dynamic_weight));
                    }
                },
                |points, previous| {
                    if let Some((silhouette, shapes)) = &silhouette {
                        tether(points, rest, loose, radius, world, shapes, *silhouette);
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

    /// Fits the drape into `world`. The rest of a point inside the furniture or the floor is laid on top, or the cloth on the floor
    /// around a sitting girl would be drawn through it and creep over it forever. The points a thigh has crossed come back over it,
    /// where the room lets them: a contact would push the ones past the bone out on the far side, and hold them there against the
    /// drape.
    fn fit_drape(&mut self, world: &ColliderWorld) {
        world.lay(&mut self.modern.rest, &self.points, &self.modern.radius);
        for (index, &way) in self.modern.crossed.iter().enumerate().filter(|&(_, way)| *way != [0.0; 3]) {
            if world.allows_surface_push(self.points[index], way, self.modern.radius[index], |_| false) {
                self.points[index] = math::add(self.points[index], way);
                self.previous[index] = math::add(self.previous[index], way);
            }
        }
    }

    /// Puts every loose point where it belongs in the pose of `frame`: a garment first seen on a sitting girl lies on her lap.
    pub(super) fn hang_at_rest(&mut self, frame: &ClothFrame<'_>) {
        // The helpers' force belongs to an update, not to a seed.
        let helpers = helper_shapes(&source_colliders(frame.parents, &mut [0.0; 3], [false; 2]));
        self.find_rest(&frame.palettes[self.dynamic_bone], &frame.parents, thighs(&helpers), [0.0; 3]);
        for ((point, rest), _) in
            self.points.iter_mut().zip(&self.modern.rest).zip(&self.loose).filter(|(_, loose)| **loose)
        {
            *point = *rest;
        }
    }

    /// Starts the contacts of an update: finds what the garment can touch in `world`, its helper shapes going from `before` to
    /// `now`.
    fn meet(&mut self, world: &ColliderWorld, before: &[Shape], now: &[Shape]) {
        self.modern.garment.begin(
            world,
            Contact::of(&self.modern.profile, self.modern.reference),
            Some((before, now)),
            &self.points,
            &self.modern.radius,
            &self.loose,
            &self.modern.skin_share,
        );
        let sheet = Sheet { positions: &self.modern.bind, triangles: &self.modern.triangles, loose: &self.loose };
        self.modern.garment.cover(world, sheet);
    }

    /// Whether the dress sleeps this update: everything it depends on was at rest for `sleep.after` updates and still is.
    pub(super) fn sleeps(&mut self) -> bool {
        let rest = self.modern.profile.sleep;
        let motion = self.pinned_motion();
        let swing = (math::length(self.modern.swing.offset), math::length(self.modern.swing.speed));
        let quiet = math::length(motion) <= rest.motion
            && swing.0 <= rest.swing.offset
            && swing.1 <= rest.swing.speed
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
    /// from where they belong without the lean (a least-squares fit of their offsets, each weighted as the shift reaches it)
    /// plus the swing's `slack` is let go, with its speed, or a skirt held against the legs would spring forward when she stops.
    fn follow_swing(&mut self) {
        let Some(params) = self.modern.profile.swing else { return };
        let (mut sum, mut weights) = ([0.0_f32; 3], 0.0_f32);
        for (index, (vertex, point)) in self.vertices.iter().zip(&self.points).enumerate() {
            let weight = vertex.dynamic_weight;
            let upright = math::sub(self.modern.rest[index], self.modern.lean[index]);
            sum = math::add(sum, math::scale(math::sub(*point, upright), weight));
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
        self.meet(world, &helpers, &helpers);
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
    /// says stays), the garment meets the new world as a stranger (its candidates, pins and coverage are found again) and the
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

/// How much of its contact distance the body shapes hold each point of the dress at: its row less one, over `rows` (the skin
/// hold's), from 0 to 1. The rows next to the pins already stand where the animation puts the waist, and a capsule around the
/// spine is wider than the waist: a full push there stands the skirt off the body (a waist that looks wide).
pub(super) fn skin_shares(row_of: &[Option<u32>], rows: f32) -> Vec<f32> {
    row_of.iter().map(|row| row.map_or(1.0, |row| ((row as f32 - 1.0) / rows).clamp(0.0, 1.0))).collect()
}

/// What each point hangs from: its row (the number of links to the nearest pinned point) and that pin, `None` where no link
/// leads
/// to one.
fn rows_from_pins(vertices: &[SourceVertex], pairs: &[ClothPair]) -> (Vec<Option<u32>>, Vec<Option<usize>>) {
    let mut rows: Vec<Option<u32>> =
        vertices.iter().map(|vertex| (vertex.dynamic_weight == 0.0).then_some(0)).collect();
    let mut pins: Vec<Option<usize>> = rows.iter().enumerate().map(|(index, row)| row.map(|_| index)).collect();
    let mut adjacent = vec![Vec::new(); vertices.len()];
    for pair in pairs {
        adjacent[pair.a].push(pair.b);
        adjacent[pair.b].push(pair.a);
    }
    let mut queue: Vec<(usize, u32)> =
        rows.iter().enumerate().filter_map(|(index, row)| row.map(|row| (index, row))).collect();
    let mut cursor = 0;
    while cursor < queue.len() {
        let (from, row) = queue[cursor];
        for &to in &adjacent[from] {
            if rows[to].is_none() {
                rows[to] = Some(row + 1);
                pins[to] = pins[from];
                queue.push((to, row + 1));
            }
        }
        cursor += 1;
    }
    (rows, pins)
}

/// Holds every loose point within `silhouette.distance` of the nearest body shape, before the body and the room have the last
/// word: the skirt of a lying girl stays beside her instead of falling out onto the mattress.
fn tether(
    points: &mut [Vec3],
    rest: &[Vec3],
    loose: &[bool],
    radius: &[f32],
    world: &ColliderWorld,
    shapes: &Silhouettes,
    silhouette: Silhouette,
) {
    for index in (0..points.len()).filter(|&index| loose[index]) {
        // Cheap first: a point near where it belongs is near the body.
        let off = math::sub(points[index], rest[index]);
        if math::dot(off, off) <= silhouette.rigid_near * silhouette.rigid_near {
            continue;
        }
        if let Some(target) = world.silhouette_shell(points[index], radius[index], shapes, silhouette.distance) {
            points[index] = target;
        }
    }
}

/// The two thighs of the helper shapes, the left one first.
fn thighs([left, right, ..]: &[Shape; 6]) -> [Shape; 2] {
    [*left, *right]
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
mod tests {
    use super::super::tests::update_without_contacts;
    use super::*;
    use crate::physics::colliders::{ColliderWorld, GarmentCost};
    use crate::physics::helper_colliders::ColliderParents;
    use crate::physics::tests::{cloth_fixture, far_parents, identity_with_x, vertex, vertex_bytes, words};

    #[test]
    fn the_cold_modern_hem_is_seeded_over_the_lap() {
        // A strip along the front of the skirt, pinned at the waist, with room to reach the knees.
        let rows: [[f32; 15]; 10] = std::array::from_fn(|i| {
            vertex([8.0, 5.0 - 4.0 * i as f32, 0.0], [1.0, 0.0, 0.0], [u32::from(i == 0), 0, 0])
        });
        let descriptor = words(&[
            1,
            u32::MAX,
            2,
            u32::MAX,
            3,
            u32::MAX,
            4,
            u32::MAX,
            5,
            u32::MAX,
            6,
            u32::MAX,
            7,
            u32::MAX,
            8,
            u32::MAX,
            9,
            u32::MAX,
            u32::MAX,
        ]);
        let (geometry, material) = cloth_fixture(&vertex_bytes(&rows), &descriptor);
        let identity = math::IDENTITY;
        let turned = [0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let world_pose = |koshi, leg| ColliderParents { koshi, leg_l1: leg, leg_r1: leg };
        let palettes = [identity; 2];
        let mut force = DEFAULT_FORCE;
        let colliders = source_colliders(far_parents(), &mut force, [false; 2]);
        let mut world = ColliderWorld::synthetic(&[], &[], crate::physics::colliders::BASE_ACTOR_REFERENCE);
        for (case, parents, lap) in [
            ("sitting", world_pose(identity, turned), true),
            ("standing", world_pose(identity, identity), false),
            ("lying", world_pose(turned, turned), false),
        ] {
            let mut skirt = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
            let check = |skirt: &DynamicCloth| {
                let points = skirt.current_points();
                assert_eq!(points[0], [8.0, 5.0, 0.0], "{case}: waist moved");
                let [forward, height, _] = points[9];
                if lap {
                    assert!(forward > 24.0 && height > 0.0, "{case}: hem is not over the thighs");
                } else {
                    // Lying, the cloth falls toward the ground too.
                    assert!(forward == 8.0 && height <= -31.0, "{case}: skirt does not hang down: {:?}", points[9]);
                }
            };
            skirt.initialize_with_pose(&palettes, Some(parents)).unwrap();
            check(&skirt);
            skirt
                .update_modern(
                    ClothFrame { palettes: &palettes, parents, elapsed_ms: 16.0 },
                    BodyEvent::Authoritative,
                    DEFAULT_FORCE,
                    &colliders,
                    true,
                    &mut world,
                )
                .unwrap();
            check(&skirt);
        }
    }

    /// The skirt of the modern dress is driven by the pinned points' motion; a glide of the presented body (20 units in
    /// one update, of which the loose points are carried along with all but what the cloth follows itself) must not kick
    /// it harder than a run does.
    #[test]
    fn a_glide_of_the_presented_body_does_not_kick_the_skirt() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        cloth.previous_baseline[0] = [0.0; 3];
        cloth.current_baseline[0] = [20.0, 0.0, 0.0];
        let mut worst = 0.0_f32;
        for _ in 0..200 {
            worst = worst.max(math::length(cloth.advance_swing()));
            cloth.previous_baseline[0] = cloth.current_baseline[0];
        }
        assert!(worst > 0.1, "a glide drives the skirt: {worst}");
        let limit = ClothProfile::skirt().swing.unwrap().limit;
        assert!(worst <= 2.0 * limit, "a 20 unit glide kicked the skirt {worst} units in one update");
        assert!(math::length(cloth.modern.swing.offset) < 0.05, "and it settles: {:?}", cloth.modern.swing.offset);
    }

    /// The skirt answers to the body's travel along the floor: a body that sinks as much as it moves back (onto a seat or a bed)
    /// drives it much less than one that walks, and one that only sinks does not drive it at all.
    #[test]
    fn the_skirt_answers_to_the_level_travel_of_the_body() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let travel = |cloth: &mut DynamicCloth, step: Vec3| {
            cloth.current_baseline[0] = step;
            cloth.travel()
        };
        let walking = travel(&mut cloth, [0.5, 0.0, 0.0]);
        assert!(walking[0] > 0.0 && walking[1] == 0.0, "a walk drives the skirt along the floor: {walking:?}");
        let sinking = travel(&mut cloth, [0.0, -0.5, 0.0]);
        assert_eq!(sinking, [0.0; 3], "a body that only sinks does not");
        // A motion that sinks as much as it moves back has half of it level, to the sharpness; the same length along the floor
        // keeps all of its level part.
        let sitting = travel(&mut cloth, [0.5, -0.5, 0.0]);
        let along = travel(&mut cloth, [0.5 * 2.0_f32.sqrt(), 0.0, 0.0]);
        let expected = along[0] * 0.5_f32.powi(ClothProfile::skirt().swing.unwrap().sharpness) * 0.5_f32.sqrt();
        assert!(
            (sitting[0] - expected).abs() < 1e-4,
            "sinking as fast as it moves back drives {sitting:?}, not {expected}"
        );
    }

    /// The body shapes hold the skirt at a distance that grows with its links from the pins: the least for the row next to them,
    /// all of it from the skin hold's `rows` rows on, and for everything that no link reaches.
    #[test]
    fn the_rows_next_to_the_pins_keep_the_least_distance_from_the_body() {
        let vertex = |dynamic_weight| SourceVertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            weights: [1.0, 0.0, 0.0],
            bones: [0; 3],
            lanes: 1,
            dynamic_weight,
        };
        let vertices: Vec<SourceVertex> = [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0].into_iter().map(vertex).collect();
        let link = |a, b| ClothPair { a, b, weight: 0.5, rest_length: 1.0, welded: false };
        // A chain 0-1-2-3-4-5 hanging from the pin; 6 is linked to nothing.
        let pairs = [link(0, 1), link(1, 2), link(2, 3), link(3, 4), link(4, 5)];
        let rows = ClothProfile::skirt().skin.unwrap().rows;
        let mut reversed = pairs;
        reversed.reverse();
        let expected = [0.0, 0.0, 1.0 / rows, 2.0 / rows, 1.0, 1.0, 1.0];
        for links in [&pairs, &reversed] {
            let shares = skin_shares(&rows_from_pins(&vertices, links).0, rows);
            for (index, (share, expected)) in shares.iter().zip(expected).enumerate() {
                assert!((share - expected).abs() < 1e-6, "point {index} keeps {share} of the distance, not {expected}");
            }
        }
    }

    /// Starting the secondary physics again starts the garment's cost, solver and side of the collider world (the pins it found)
    /// over, keeping what is fixed by the garment.
    #[test]
    fn restarting_the_modern_physics_resets_the_cost_and_the_solver() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let loose = cloth.cost().loose;
        cloth.modern.cost = GarmentCost { nanos: 7, updates: 3, loose, shapes: 5, volumes: 2 };
        cloth.modern.solver = Some(cloth.build_modern());
        let world = crate::physics::colliders::ColliderWorld::synthetic(
            &[],
            &[],
            crate::physics::colliders::BASE_ACTOR_REFERENCE,
        );
        let contact = crate::physics::colliders::Contact::of(&cloth.modern.profile, cloth.modern.reference);
        let points = [[0.0; 3]; 2];
        cloth.modern.garment.begin(&world, contact, None, &points, &[0.0; 2], &[false; 2], &[1.0; 2]);
        assert_eq!(cloth.pinned(), Some(0), "the first update found the pins");
        cloth.restart_modern();
        assert_eq!(cloth.cost(), GarmentCost { loose, ..GarmentCost::default() });
        assert!(cloth.modern.solver.is_none());
        assert_eq!(cloth.pinned(), None, "a new world finds them again");
    }

    /// A modern dress that stood at rest for a few updates sleeps; it wakes when the body moves, or when the pinned points
    /// have crept away.
    #[test]
    fn a_dress_at_rest_goes_to_sleep_and_wakes_when_the_body_moves() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        cloth.modern.sleep.moved = 0.0;
        let rest = ClothProfile::skirt().sleep;
        for _ in 0..rest.after {
            assert!(!cloth.sleeps(), "it takes a few quiet updates to fall asleep");
        }
        assert!(cloth.sleeps());
        // A walking body wakes it, and it has to be quiet again for as long as before.
        cloth.current_baseline[0] = [1.0, 0.0, 0.0];
        assert!(!cloth.sleeps());
        cloth.previous_baseline[0] = cloth.current_baseline[0];
        for _ in 0..rest.after {
            assert!(!cloth.sleeps());
        }
        assert!(cloth.sleeps());
        // Creeping away by less than the motion limit each update still wakes it once it has gone `rest.drift`.
        let step = rest.motion * 0.5;
        let mut updates = 0;
        while cloth.sleeps() {
            cloth.previous_baseline[0] = cloth.current_baseline[0];
            cloth.current_baseline[0][0] += step;
            updates += 1;
            assert!(updates < 100, "it never woke");
        }
        assert!(updates as f32 * step <= 2.0 * rest.drift, "woke after {updates} updates");
        // A swing that has not died down keeps it awake.
        cloth.previous_baseline[0] = cloth.current_baseline[0];
        cloth.modern.swing.offset = [1.0, 0.0, 0.0];
        assert!(!cloth.sleeps());
    }

    /// A glided body is followed on every tick of a run, however fast (the loose points are carried with the body), and a
    /// relocation inside the run re-seeds (and resets) again.
    #[test]
    fn a_glide_keeps_carrying_and_reseeds_on_a_relocation() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = DEFAULT_FORCE;
        let colliders = source_colliders(far_parents(), &mut force, [true; 2]);
        let cold = [openosaka_core::math::IDENTITY; 2];
        update_without_contacts(
            &mut cloth,
            ClothFrame { palettes: &cold, parents: far_parents(), elapsed_ms: 0.0 },
            BodyEvent::Authoritative,
            force,
            &colliders,
        )
        .unwrap();
        // The presentation moves 8 units per tick, then jumps 60.
        let mut resets = Vec::new();
        let mut gaps = Vec::new();
        for presented_x in [8.0_f32, 16.0, 24.0, 84.0] {
            let presented = [identity_with_x(presented_x); 2];
            let outcome = update_without_contacts(
                &mut cloth,
                ClothFrame { palettes: &presented, parents: far_parents(), elapsed_ms: 50.0 },
                BodyEvent::Glide,
                force,
                &colliders,
            )
            .unwrap();
            resets.push(outcome.reset);
            gaps.push(cloth.current_points()[1][0] - presented_x);
        }
        assert_eq!(resets, [false, false, false, true]);
        // Half-weighted points settle onto their pinned neighbour; a point left behind would trail by 8, 16, 24 units.
        assert!(
            gaps.iter().all(|gap| (0.0..=1.0 + 1e-3).contains(gap)),
            "the loose point lagged the pinned one: {gaps:?}"
        );
    }

    /// A glided body that turns takes the skirt around with it: the loose point travels with its own rigid target, so it ends where
    /// the body carries it, not where it was (a translation by the pins' mean step leaves it behind when the pins barely move).
    #[test]
    fn a_glided_turn_carries_the_loose_points_around_the_body() {
        // Vertex 0 is pinned 5 units out (the turn steps it 7 units: a glide); vertex 1, 10 units out the other way, is wholly on
        // the dynamic bone (the stages leave it alone, the link keeps it from the pin).
        let rows =
            [vertex([0.0, 0.0, 5.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([10.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = [0.0; 3];
        let colliders = source_colliders(far_parents(), &mut force, [false; 2]);
        let cold = [openosaka_core::math::IDENTITY; 2];
        let frame = |palettes, elapsed_ms| ClothFrame { palettes, parents: far_parents(), elapsed_ms };
        update_without_contacts(&mut cloth, frame(&cold, 0.0), BodyEvent::Authoritative, [0.0; 3], &colliders).unwrap();
        // A quarter turn about the vertical axis, both bones.
        let mut turn = openosaka_core::math::IDENTITY;
        turn[0] = 0.0;
        turn[2] = -1.0;
        turn[8] = 1.0;
        turn[10] = 0.0;
        let turned = [turn; 2];
        let target = openosaka_core::math::transform_position([10.0, 0.0, 0.0], &turn);
        assert!(math::length(math::sub(target, [10.0, 0.0, 0.0])) > 3.0, "the turn moves the rigid target");
        // A full update of stages: by its last one the pin stands (nearly) where the turn puts it.
        let outcome =
            update_without_contacts(&mut cloth, frame(&turned, 50.0), BodyEvent::Glide, [0.0; 3], &colliders).unwrap();
        assert!(!outcome.reset, "a glided turn is carried, not re-seeded");
        let point = cloth.current_points()[1];
        assert!(
            math::length(math::sub(point, target)) < 1.0,
            "the loose point at {point:?} was left behind its target {target:?}"
        );
    }
    /// `profile` of a garment `factor` times as large: every length (and speed, per update) of it scaled.
    fn scaled(profile: ClothProfile, factor: f32) -> ClothProfile {
        let mut profile = profile;
        profile.clearance *= factor;
        profile.max_push *= factor;
        if let Some(swing) = profile.swing.as_mut() {
            (swing.slack, swing.limit) = (swing.slack * factor, swing.limit * factor);
        }
        if let Some(hold) = profile.silhouette.as_mut() {
            (hold.distance, hold.rigid_near) = (hold.distance * factor, hold.rigid_near * factor);
        }
        if let Some(hold) = profile.skin.as_mut() {
            (hold.offset, hold.tightness) = (hold.offset * factor, hold.tightness * factor);
        }
        let rest = &mut profile.sleep;
        (rest.motion, rest.moved, rest.drift) = (rest.motion * factor, rest.moved * factor, rest.drift * factor);
        rest.swing.offset *= factor;
        rest.swing.speed *= factor;
        profile
    }

    /// A 2 x 3 ribbon hanging from two pins, 2 units between its columns and rows, beside a body capsule and over a floor, all
    /// `factor` times as large as at 1, with gravity `factor` times as strong; the pins walk 30 updates and stand 30 more. Returns
    /// the points after each of 60 updates and how many contact rounds the world moved a point in.
    fn ribbon_beside_a_body(factor: f32) -> (Vec<Vec<Vec3>>, u64) {
        use crate::physics::colliders::{BASE_ACTOR_REFERENCE, Shape};
        let at = |x: f32, y: f32| [x * factor, y * factor, 0.0];
        let pin = |x: f32| vertex(at(x, 0.0), [1.0, 0.0, 0.0], [0, 0, 0]);
        let loose = |x: f32, y: f32| vertex(at(x, y), [0.5, 0.5, 0.0], [0, 1, 0]);
        let rows = [pin(-1.0), pin(1.0), loose(-1.0, -2.0), loose(1.0, -2.0), loose(-1.0, -4.0), loose(1.0, -4.0)];
        let end = 0xffff_ffff;
        let descriptor = words(&[end, end, 0, 3, end, 1, end, 2, 5, end, 3, end]);
        let (geometry, mut material) = cloth_fixture(&vertex_bytes(&rows), &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let profile = scaled(ClothProfile::skirt(), factor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &profile).unwrap();
        // A capsule the middle row brushes against, a floor the bottom row rests on; both clear of the pins.
        let capsule =
            Shape { a: [0.0, -6.0 * factor, -factor], b: [0.0, -2.5 * factor, -factor], radius: 1.5 * factor };
        let floor = [[-50.0 * factor, -10.0 * factor, -50.0 * factor], [50.0 * factor, -3.8 * factor, 50.0 * factor]];
        let mut world = ColliderWorld::synthetic(&[capsule], &[floor], BASE_ACTOR_REFERENCE * factor);
        let mut scratch = DEFAULT_FORCE;
        let colliders = source_colliders(far_parents(), &mut scratch, [true; 2]);
        let force = math::scale(DEFAULT_FORCE, factor);
        let mut history = Vec::new();
        for update in 0..60_u8 {
            let walked = f32::from(update.min(30)) * 0.1 * factor;
            let palettes = [identity_with_x(walked), math::IDENTITY];
            let frame = ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 50.0 };
            cloth.update_modern(frame, BodyEvent::Authoritative, force, &colliders, true, &mut world).unwrap();
            history.push(cloth.current_points().to_vec());
        }
        (history, world.stats().pushed)
    }

    /// A world, a body and a garment `k` times as large, with `k` times the gravity, move `k` times as far (the relative lengths
    /// of the collider world and the garment: contact skin, travel, settling, reaches).
    #[test]
    fn a_scaled_world_and_garment_move_in_proportion() {
        let (small, pushed) = ribbon_beside_a_body(1.0);
        assert!(pushed > 20, "the fixture must touch the body and the floor, or the test proves nothing: {pushed}");
        let (large, _) = ribbon_beside_a_body(2.0);
        for (update, (small, large)) in small.iter().zip(&large).enumerate() {
            for (point, (small, large)) in small.iter().zip(large).enumerate() {
                for axis in 0..3 {
                    let expected = 2.0 * small[axis];
                    assert!(
                        (large[axis] - expected).abs() <= 1e-4 * expected.abs().max(1.0),
                        "update {update} point {point} axis {axis}: {} is not twice {}",
                        large[axis],
                        small[axis]
                    );
                }
            }
        }
    }
}
