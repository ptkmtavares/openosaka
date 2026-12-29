//! The collider world of one actor: its construction from the physics descriptors of a scene's models, its refresh from the
//! pose at the start of an update, and the queries the garments and the observation views make of it.
use openosaka_content::physics::{self, Meets};
use openosaka_core::math::{self, Mat4, Vec3};

use super::shapes::Capsule;
use super::volumes::{blocks_sweep, bounds_of, depth, volume};
use super::{
    BASE_ACTOR_REFERENCE, BodyShape, ColliderWorld, Garment, Lengths, MAX_CAPSULES, MAX_SHAPES, MAX_VOLUMES, NO_SHAPE,
    Penetration, SecondaryStats, Shape, Skipped, nanos,
};
use crate::SceneError;
use crate::animation::{PoseNodeId, PoseState};
use crate::physics::body_skin::{BodyMesh, BodySkin, MIN_FIT_VERTICES, derive_capsule_radii, segment_lengths};
use crate::physics::hair_face::HairFace;
use crate::scene::{Asset, ResolvedSceneQueue, SceneAssets};

/// The reference length of an actor whose body capsules have segments of the world `lengths`: their sum. An actor with no
/// measurable capsule has no size to be relative to: it gets the base actor's, which leaves every length as it was, in world units.
fn reference_of(lengths: impl IntoIterator<Item = f32>) -> f32 {
    let sum: f32 = lengths.into_iter().sum();
    if sum.is_finite() && sum > 0.0 { sum } else { BASE_ACTOR_REFERENCE }
}

/// A target the descriptor of `owner` names and the model lacks: an error on a base model (the embedded descriptor must
/// resolve), a skipped collider on a mod's.
fn missing(owner: &Asset, what: String, reason: String, skipped: &mut Vec<Skipped>) -> Result<(), SceneError> {
    if owner.is_base() {
        return Err(crate::error::contract(format!("collider world: {}/{what}: {reason}", owner.name)));
    }
    skipped.push(Skipped { layer: owner.layer.to_string(), model: owner.name.clone(), what, reason });
    Ok(())
}

/// How far a push of the `body` shapes can carry a point: see [`ColliderWorld::push_reach`].
pub(super) fn push_reach_of(body: &[BodyShape], lengths: &Lengths) -> f32 {
    (body.iter().fold(0.0_f32, |largest, shape| largest.max(shape.radius)) + lengths.skin).max(lengths.skin_push)
}

/// Room for the body shapes and the six helpers of a garment.
const SILHOUETTES: usize = MAX_SHAPES + 6;

/// The shapes a silhouette is measured against; made by [`ColliderWorld::silhouettes`].
pub(crate) struct Silhouettes {
    capsules: [Capsule; SILHOUETTES],
    count: usize,
}

impl ColliderWorld {
    /// Builds the world of the scene `assets` from the physics descriptors of its models (`effective`): the body capsules and the
    /// body mesh of the actor `actor`, and the room volumes of every model. A target the descriptor of a model of a mod names and
    /// the model lacks is dropped and returned (documented in `docs/modding/Secondary-Physics.md`); on a base model it is an error.
    pub(crate) fn new(
        assets: &SceneAssets,
        pose: &PoseState<'_>,
        queue: &[ResolvedSceneQueue<'_>],
        actor: usize,
    ) -> Result<(Self, Vec<Skipped>), SceneError> {
        let owner = &assets.assets[actor];
        let descriptor = physics::effective(&owner.model);
        let mut skipped = Vec::new();
        let mut nodes: Vec<PoseNodeId> = Vec::new();
        let mut slot_of = |id: PoseNodeId| {
            nodes.iter().position(|&known| known == id).unwrap_or_else(|| {
                nodes.push(id);
                nodes.len() - 1
            })
        };
        // The capsules whose two bones resolve; a capsule with no radius gets the one the skin gives it (below).
        let mut resolved = Vec::with_capacity(descriptor.capsules.len());
        for capsule in &descriptor.capsules {
            let what = format!("capsule {}->{}", capsule.from, capsule.to);
            if resolved.len() == MAX_CAPSULES {
                missing(owner, what, format!("too many capsules (the world holds {MAX_CAPSULES})"), &mut skipped)?;
                continue;
            }
            let bone = |name: &str| pose.find_node(actor, name).ok_or_else(|| format!("bone {name} is missing"));
            match bone(&capsule.from).and_then(|from| Ok((from, bone(&capsule.to)?))) {
                Ok(ends) => resolved.push((capsule, what, ends)),
                Err(reason) => missing(owner, what, reason, &mut skipped)?,
            }
        }
        let underived: Vec<_> = resolved.iter().filter(|(capsule, ..)| capsule.radius.is_none()).map(|r| r.2).collect();
        let mut derived = if underived.is_empty() {
            Vec::new()
        } else {
            derive_capsule_radii(assets, pose, actor, descriptor.body_mesh.as_deref(), &underived)?
        }
        .into_iter();
        let mut shapes = Vec::with_capacity(resolved.len());
        let mut arm_slots = Vec::new();
        for (capsule, what, (from, to)) in resolved {
            let Some(radius) = capsule.radius.or_else(|| derived.next().flatten()) else {
                let reason = format!(
                    "its radius cannot be derived from the skin: fewer than {MIN_FIT_VERTICES} vertices carry bone {} the most, or a bone has no bind matrix",
                    capsule.from
                );
                missing(owner, what, reason, &mut skipped)?;
                continue;
            };
            let shape = BodyShape {
                from: slot_of(from),
                to: slot_of(to),
                radius,
                meets: capsule.meets.unwrap_or(Meets::DRESS),
                pins: capsule.meets.is_none(),
            };
            if capsule.ignore_skin {
                arm_slots.extend([shape.from, shape.to]);
            }
            shapes.push(shape);
        }
        // The reference length is that of the capsules that remained: a skipped one measures nothing of this actor.
        let reference =
            reference_of(segment_lengths(pose, shapes.iter().map(|shape| (nodes[shape.from], nodes[shape.to]))));
        let lengths = Lengths::of(reference);
        let arm_nodes: Vec<PoseNodeId> = arm_slots.into_iter().map(|slot| nodes[slot]).collect();
        let mut volumes = Vec::new();
        // The base models' volumes first: a mod's cannot take the places the base room needs (a base volume that does not fit
        // would be an error, a mod's is skipped with a warning).
        let mut order: Vec<usize> = (0..assets.source_asset_count()).collect();
        order.sort_by_key(|&index| !assets.assets[index].is_base());
        for index in order {
            let asset = &assets.assets[index];
            for source in &physics::effective(&asset.model).volumes {
                if volumes.len() == MAX_VOLUMES {
                    missing(
                        asset,
                        format!("volume {}", source.geometry),
                        format!("too many volumes (the world holds {MAX_VOLUMES})"),
                        &mut skipped,
                    )?;
                    continue;
                }
                match volume(assets, queue, index, source)? {
                    Some(found) => volumes.push(found),
                    None => missing(
                        asset,
                        format!("volume {}", source.geometry),
                        "its mesh is missing from the scene".into(),
                        &mut skipped,
                    )?,
                }
            }
        }
        let skin = match &descriptor.body_mesh {
            None => None,
            Some(mesh) => {
                let skin = BodySkin::new(assets, pose, actor, mesh, &arm_nodes, &lengths)?;
                if skin.is_none() {
                    missing(owner, format!("body mesh {mesh}"), "it has no skinned vertices".into(), &mut skipped)?;
                }
                skin
            }
        };
        let positions = vec![[0.0; 3]; nodes.len()];
        let reach = push_reach_of(&shapes, &lengths);
        let derivable = shapes.iter().enumerate().fold(0, |bits, (slot, shape)| bits | (u32::from(shape.pins) << slot));
        let world = Self {
            nodes,
            positions,
            body: shapes,
            previous: [NO_SHAPE; MAX_SHAPES],
            current: [NO_SHAPE; MAX_SHAPES],
            volumes,
            epoch: None,
            reach,
            reference,
            lengths,
            derivable,
            stats: SecondaryStats::default(),
            skin,
        };
        Ok((world, skipped))
    }

    /// The palettes of the body mesh in the pose of this update (the skin the dress meets, see [`BodySkin`]).
    pub(crate) fn refresh_skin(&mut self, pose: &mut PoseState<'_>, epoch: u64) -> Result<(), SceneError> {
        self.skin.as_mut().map_or(Ok(()), |skin| skin.refresh(pose, epoch))
    }

    /// Every vertex of the body mesh as `(position, normal)` in the pose of the last [`refresh_skin`](Self::refresh_skin).
    pub(crate) fn body_skin(&self) -> BodyMesh {
        self.skin.as_ref().map_or_else(BodyMesh::default, BodySkin::mesh)
    }

    /// The names of the bones whose skin the dress ignores (tests; empty without a body mesh).
    #[cfg(test)]
    pub(crate) fn ignored_skin_bones(&self, pose: &PoseState<'_>) -> Vec<String> {
        self.skin.as_ref().map_or_else(Vec::new, |skin| skin.ignored_bones(pose))
    }

    /// How many room volumes the world holds (the ones the models' descriptors named and the scene draws).
    pub(crate) fn volume_count(&self) -> usize {
        self.volumes.len()
    }

    /// The reference length of the actor (world units): the sum of the segment lengths of its body capsules in the bind pose.
    /// Every length of the world that belongs to no asset is a share of it ([`Lengths`]).
    pub(crate) fn reference_length(&self) -> f32 {
        self.reference
    }

    /// Contact and timing counters recorded by this world.
    pub(crate) fn stats(&self) -> SecondaryStats {
        self.stats
    }

    /// One more step of the secondary physics took `elapsed`; `update` marks the hair step, once per update.
    pub(crate) fn record(&mut self, elapsed: std::time::Duration, update: bool) {
        self.stats.nanos += nanos(elapsed);
        self.stats.updates += u64::from(update);
    }

    /// How far a body push can carry a point (units): the radius of the largest body shape plus the skin, and never less than
    /// [`Lengths::skin_push`], which pushes the dress that far whatever the shapes are. The room volumes near a garment are found for
    /// this reach, so a push never ends inside a volume the garment's candidates left out.
    pub(crate) fn push_reach(&self) -> f32 {
        self.reach
    }

    /// The body did not come from anywhere to where it is in this tick: nothing is swept along with it.
    pub(crate) fn stand(&mut self) {
        self.previous = self.current;
    }

    /// No body shape moved more than `tolerance` (units) since the update before: what the garments collide with is where
    /// it was.
    pub(crate) fn still(&self, tolerance: f32) -> bool {
        let (now, before) = (&self.current[..self.body.len()], &self.previous[..self.body.len()]);
        now.iter().zip(before).all(|(now, before)| {
            (0..3).all(|axis| {
                (now.a[axis] - before.a[axis]).abs() <= tolerance && (now.b[axis] - before.b[axis]).abs() <= tolerance
            })
        })
    }

    /// Adds the number of hair strands carried by their relocated roots.
    pub(crate) fn count_carried(&mut self, strands: usize) {
        self.stats.carried += strands as u64;
    }

    /// Start of one update: the body capsules from the pose (current becomes previous) and the volumes' nodes. A second
    /// call in the same epoch changes nothing. `memo` is the update's parent-chain memo of the actor's forward kinematics.
    pub(crate) fn begin_tick(
        &mut self,
        pose: &PoseState<'_>,
        epoch: u64,
        memo: &mut Vec<(usize, Mat4)>,
    ) -> Result<(), SceneError> {
        if self.epoch == Some(epoch) {
            return Ok(());
        }
        let first = self.epoch.is_none();
        self.epoch = Some(epoch);
        for (position, &node) in self.positions.iter_mut().zip(&self.nodes) {
            let matrix = pose.fresh_actor_fk_memo(node, memo)?;
            *position = [matrix[12], matrix[13], matrix[14]];
        }
        self.previous = self.current;
        for (slot, shape) in self.body.iter().enumerate() {
            self.current[slot] =
                Shape { a: self.positions[shape.from], b: self.positions[shape.to], radius: shape.radius };
        }
        if first {
            self.previous = self.current;
        }
        for volume in &mut self.volumes {
            volume.active = pose.render_enabled(volume.node)?;
            if !volume.active {
                continue;
            }
            let matrix = pose.global_peek(volume.node, epoch)?;
            if volume.matrix.is_some_and(|last| last.iter().zip(&matrix).all(|(a, b)| a.to_bits() == b.to_bits())) {
                continue;
            }
            let [lo, hi] = volume.local;
            volume.set_world(bounds_of((0..8).map(|corner| {
                let pick = |axis: usize| if corner >> axis & 1 == 1 { hi[axis] } else { lo[axis] };
                math::transform_position([pick(0), pick(1), pick(2)], &matrix)
            })));
            volume.matrix = Some(matrix);
        }
        Ok(())
    }

    /// The body shapes and the garment's own `extra` ones, prepared for [`silhouette_shell`](Self::silhouette_shell): they
    /// do not move during the stages of a garment's update, so one preparation serves all its points and stages.
    pub(crate) fn silhouettes(&self, extra: &[Shape]) -> Silhouettes {
        let mut silhouettes = Silhouettes { capsules: [Capsule::of(&NO_SHAPE); SILHOUETTES], count: 0 };
        let shapes = self.current.iter().take(self.body.len()).chain(extra);
        for (capsule, shape) in silhouettes.capsules.iter_mut().zip(shapes) {
            *capsule = Capsule::of(shape);
            silhouettes.count += 1;
        }
        silhouettes
    }

    /// Where a point of clearance `radius` that is more than `reach` from the surface of the nearest of `shapes` is brought
    /// to: the shell at `reach` around that shape, moved out of the room if it falls into it. `None` for a point that is
    /// near enough.
    pub(crate) fn silhouette_shell(&self, point: Vec3, radius: f32, shapes: &Silhouettes, reach: f32) -> Option<Vec3> {
        let (mut near, mut found) = (f32::INFINITY, None);
        for shape in &shapes.capsules[..shapes.count] {
            let q = shape.nearest(point);
            let away = math::sub(point, q);
            let distance = math::dot(away, away).sqrt();
            let gap = distance - shape.radius - radius;
            // Within reach of one shape is within reach: no need to look for the nearest.
            if gap <= reach {
                return None;
            }
            if gap < near {
                (near, found) = (gap, Some((q, away, shape.radius, distance)));
            }
        }
        let (q, away, shape_radius, distance) = found?;
        let target = math::add(q, math::scale(away, (shape_radius + radius + reach) / distance));
        Some(self.feasible(target, point, radius))
    }

    /// `target` moved vertically out of the cloth's room bounds, by the top unless `from` is below the volume. A target under a
    /// volume that `from` stands above (through a thin floor) is on top of it too.
    /// The silhouette tether uses the same compressed surface as the cloth contact pass.
    pub(crate) fn feasible(&self, target: Vec3, from: Vec3, radius: f32) -> Vec3 {
        let mut target = target;
        self.lay(core::slice::from_mut(&mut target), &[from], &[radius]);
        target
    }

    /// Every one of the `targets` made [`feasible`](Self::feasible) for the point `from` and the clearance `radius` of its place.
    pub(crate) fn lay(&self, targets: &mut [Vec3], from: &[Vec3], radius: &[f32]) {
        let widest = radius.iter().copied().fold(0.0, f32::max) + self.lengths.skin;
        let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for target in targets.iter() {
            low = core::array::from_fn(|axis| low[axis].min(target[axis]));
            high = core::array::from_fn(|axis| high[axis].max(target[axis]));
        }
        for volume in self.volumes.iter().filter(|volume| volume.active) {
            let [lo, hi] = volume.cloth_world;
            // Nothing over or under it, or everything above it.
            if [0, 2].into_iter().any(|axis| high[axis] <= lo[axis] - widest || low[axis] >= hi[axis] + widest)
                || low[1] >= hi[1] + widest
            {
                continue;
            }
            for ((target, from), radius) in targets.iter_mut().zip(from).zip(radius) {
                let clearance = radius + self.lengths.skin;
                let (bottom, top) = (lo[1] - clearance, hi[1] + clearance);
                let over = [0, 2]
                    .into_iter()
                    .all(|axis| target[axis] > lo[axis] - clearance && target[axis] < hi[axis] + clearance);
                let below = from[1] <= bottom;
                if over && target[1] < top && (target[1] > bottom || !below) {
                    target[1] = if below { bottom } else { top };
                }
            }
        }
    }

    /// A swept surface correction may exceed the candidate search window, so it checks all active room volumes, except those
    /// `released` says (by index) do not hold the point out.
    pub(crate) fn allows_surface_push(
        &self,
        from: Vec3,
        push: Vec3,
        radius: f32,
        released: impl Fn(usize) -> bool,
    ) -> bool {
        self.volumes
            .iter()
            .enumerate()
            .filter(|&(index, volume)| volume.active && !released(index))
            .all(|(_, volume)| !blocks_sweep(&volume.world, radius, from, push, &self.lengths))
    }

    /// The surface carried by the actor's head that holds the hair out: the triangles of the descriptor's head mesh, or
    /// of the body mesh the dress uses when it names none. A head mesh with no triangle on the head is reported in `lines`.
    pub(crate) fn hair_face(
        &self,
        assets: &SceneAssets,
        pose: &PoseState<'_>,
        (actor, head): (usize, PoseNodeId),
        lines: &mut Vec<String>,
    ) -> Result<Option<HairFace>, SceneError> {
        let Ok(bind) = pose.bind(head) else { return Ok(None) };
        let inverse_bind = math::inverse(bind)?;
        let surface = |skin: &BodySkin| HairFace::new(skin.rigid_triangles(head), bind, &inverse_bind);
        let owner = &assets.assets[actor];
        let Some(mesh) = &physics::effective(&owner.model).head_mesh else {
            return Ok(self.skin.as_ref().and_then(surface));
        };
        let face = BodySkin::new(assets, pose, actor, mesh, &[], &self.lengths)?.as_ref().and_then(surface);
        if face.is_none() {
            let reason = "it has no skinned triangle on the head".into();
            let mut skipped = Vec::new();
            missing(owner, format!("head mesh {mesh}"), reason, &mut skipped)?;
            lines.extend(skipped.iter().map(ToString::to_string));
        }
        Ok(face)
    }

    /// Counts the contact rounds one projection of a garment made into [`SecondaryStats`].
    pub(super) fn count_contacts(&mut self, pushed: u64, dropped: u64, intruded: u64) {
        self.stats.pushed += pushed;
        self.stats.dropped += dropped;
        self.stats.intruded += intruded;
    }

    /// How far the loose `points` (clearance `radius`) are inside the room and the body shapes that `meets` names, less the ones
    /// the `garment` is not to collide with (see [`BodyShape::pins`]), as of the last [`begin_tick`](Self::begin_tick).
    pub(crate) fn penetration(
        &self,
        garment: &Garment,
        meets: Meets,
        points: &[Vec3],
        radius: &[f32],
        loose: &[bool],
        extra: &[Shape],
    ) -> Penetration {
        self.penetration_with(garment, meets, (points, radius, loose), extra, |_, r, _| r, |_, _, _| 0.0)
    }

    /// Measures the directional capsule clearance and any extra body surface used by the hair.
    pub(crate) fn penetration_with(
        &self,
        garment: &Garment,
        meets: Meets,
        (points, radius, loose): (&[Vec3], &[f32], &[bool]),
        extra: &[Shape],
        clearance: impl Fn(usize, f32, Vec3) -> f32,
        surface_depth: impl Fn(usize, f32, Vec3) -> f32,
    ) -> Penetration {
        let excluded = garment.pinned().map_or(0, |held| held & self.derivable);
        let mut found = Penetration::default();
        for i in (0..points.len()).filter(|&i| loose[i]) {
            let (p, r) = (points[i], radius[i]);
            let environment = self
                .volumes
                .iter()
                .enumerate()
                .filter(|&(index, volume)| volume.active && !garment.releases(i, index))
                .filter_map(|(_, volume)| depth(volume.bounds(garment.compresses_room()), r, p, &self.lengths))
                .fold(0.0_f32, f32::max);
            let gap = |shape: &Shape| {
                let away = math::sub(p, shape.nearest(p));
                let distance = math::length(away);
                let normal =
                    if distance > f32::EPSILON { math::scale(away, distance.recip()) } else { [0.0, 1.0, 0.0] };
                distance - shape.radius - clearance(i, r, normal)
            };
            let mut body = surface_depth(i, r, p);
            let mut stray = f32::INFINITY;
            for (slot, shape) in self.body.iter().enumerate() {
                let gap = gap(&self.current[slot]);
                stray = stray.min(gap.max(0.0));
                if shape.counts(meets) && excluded >> slot & 1 == 0 {
                    body = body.max(-gap);
                }
            }
            for shape in extra {
                stray = stray.min(gap(shape).max(0.0));
            }
            if stray.is_finite() {
                found.stray = found.stray.max(stray);
            }
            found.environment = found.environment.max(environment);
            found.body = found.body.max(body);
            found.points += u32::from(environment > 0.0 || body > 0.0);
        }
        found
    }
}
