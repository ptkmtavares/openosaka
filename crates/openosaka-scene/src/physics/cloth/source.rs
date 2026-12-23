//! The original dress stage loop for the source's type-6 and type-7 cloth. The shared seeding code also initializes
//! modern state, but the `secondary_physics = off` stages do not use it.
use openosaka_core::math::{self, Vec3};

use super::{BodyEvent, ClothFrame, ClothUpdate, DynamicCloth, Stage, TYPE7_SUBSTEPS};
use crate::SceneError;
use crate::physics::NORMAL_EPSILON;
use crate::physics::helper_colliders::Collider;
use crate::physics::links::{apply_pair_constraints, integrate_points};

/// Velocity damping of an integration stage of the cloth (the source's type-7 constant; the hair's is `HAIR_DAMPING`).
const TYPE7_DAMPING: f32 = 0.0;

impl DynamicCloth {
    /// One update of the original dress: the shared skeleton of `DynamicCloth::update_modern` with the source's stage
    /// loop and no settling. `body` says how the presented palettes relate to the authoritative pose
    /// ([`BodyEvent`]); the baseline reset is decided on the presented palettes and it.
    pub(crate) fn update_source(
        &mut self,
        frame: ClothFrame<'_>,
        body: BodyEvent,
        force: Vec3,
        colliders: &[Collider; 6],
        emit: bool,
    ) -> Result<ClothUpdate, SceneError> {
        self.update_with(&frame, body, colliders, emit, |cloth, stage| {
            if let Stage::Advance { steps, previous } = stage {
                cloth.source_stages(steps, force, previous, colliders);
            }
        })
    }

    /// The original stage loop: integrate, constrain pairs (type6 right after the integration, type7 after the
    /// colliders), mix the baseline, collide with the six helpers.
    fn source_stages(
        &mut self,
        steps: usize,
        force: Vec3,
        previous_colliders: &[Collider; 6],
        colliders: &[Collider; 6],
    ) {
        // CONFIRMED `0046d3e0` vs `0046ec90`: type6 constrains pairs right after integration
        // (`004741a0`); type7 constrains after colliders (`004744d0`).
        let pairs_first = self.lanes == 2;
        for step in 0..steps {
            integrate_points(&mut self.points, &mut self.previous, TYPE7_DAMPING, force, TYPE7_SUBSTEPS);
            if pairs_first {
                apply_pair_constraints(&mut self.points, &self.pairs);
            }
            let alpha = step as f32 / steps as f32;
            self.mix_baseline(alpha);
            let stage_colliders = interpolate_colliders(previous_colliders, colliders, alpha);
            let spans = stage_colliders.map(|collider| {
                let [a, b, ..] = collider.vectors;
                [math::sub(a, b), math::sub(b, a)]
            });
            for point in &mut self.points {
                *point = collide_point(*point, &stage_colliders, &spans);
            }
            if !pairs_first {
                apply_pair_constraints(&mut self.points, &self.pairs);
            }
        }
    }

    /// The pins follow the baseline `alpha` of the way through the update; a loose point blends the baseline lanes
    /// that are not the dynamic bone's with itself (source skinning: `w = 1` leaves it alone).
    fn mix_baseline(&mut self, alpha: f32) {
        for (index, vertex) in self.vertices.iter().enumerate() {
            let baseline_delta = math::sub(self.current_baseline[index], self.previous_baseline[index]);
            let mixture = math::add(
                math::add(self.previous_baseline[index], math::scale(baseline_delta, alpha)),
                math::scale(self.points[index], vertex.dynamic_weight),
            );
            self.points[index] = mixture;
        }
    }
}

fn interpolate_colliders(previous: &[Collider; 6], current: &[Collider; 6], alpha: f32) -> [Collider; 6] {
    core::array::from_fn(|index| {
        let old = previous[index];
        let new = current[index];
        let mut vectors = old.vectors;
        for lane in 0..4 {
            let before = math::scale(old.vectors[lane], 1.0 - alpha);
            let after = math::scale(new.vectors[lane], alpha);
            vectors[lane] = math::add(before, after);
            if old.kind == 0 && lane == 2 {
                vectors[lane] = math::normalize(vectors[lane], NORMAL_EPSILON);
            }
        }
        Collider { kind: new.kind, scalars: new.scalars, vectors }
    })
}

fn collide_point(mut point: Vec3, colliders: &[Collider; 6], spans: &[[Vec3; 2]; 6]) -> Vec3 {
    for (collider, &[ab, ba]) in colliders.iter().zip(spans) {
        if collider.kind == 0 {
            let [a, b, axis, center] = collider.vectors;
            let radius = collider.scalars[0];
            let broadphase = collider.scalars[2];
            let center_delta = math::sub(point, center);
            if math::dot_zyx(center_delta, center_delta) >= broadphase
                || math::dot_zyx(ab, math::sub(point, b)) <= 0.0
            {
                continue;
            }
            let projection = math::dot_zyx(ba, math::sub(point, a));
            if projection <= 0.0 {
                continue;
            }
            let nearest = math::add(a, math::scale(axis, projection / collider.scalars[1]));
            let delta = math::sub(point, nearest);
            let square = math::dot_zyx(delta, delta);
            if square == 0.0 || radius * radius < square {
                continue;
            }
            let distance = square.sqrt();
            point = math::add(nearest, math::scale(math::scale(delta, 1.0 / distance), radius));
        } else {
            let nearest = collider.vectors[0];
            let radius = collider.scalars[0];
            let delta = math::sub(point, nearest);
            let square = math::dot_zyx(delta, delta);
            if square >= collider.scalars[1] || square == 0.0 {
                continue;
            }
            let distance = square.sqrt();
            point = math::add(nearest, math::scale(math::scale(delta, 1.0 / distance), radius));
        }
    }
    point
}
