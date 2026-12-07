//! The collider world as an observer sees it: the body capsules and the skinned body mesh in the pose of the last observation, for
//! the tools that measure what a garment does against the body (the dress audit of `openosaka-runtime`).
//!
//! A witness owns a collider world of its own, built from the same descriptors and in the same way as the scene's, so it exists
//! (and shows the same shapes) with `secondary_physics` off too, where the scene has none. It reads the scene's pose and changes
//! nothing of the simulation: the scene never reads a witness.
use openosaka_content::physics::Meets;
use openosaka_core::math::{Mat4, Vec3};

use super::ColliderWorld;
use super::shapes::held_by_pins;
use crate::scene::{ResolvedSceneQueue, SceneAssets};
use crate::{SceneError, animation::PoseState};

/// One body capsule of the collider world, in the pose of the last `BodyWitness::observe`.
#[derive(Clone, Debug, PartialEq)]
pub struct CapsuleView {
    /// The names of its two bones, `from->to` (the descriptor's order).
    pub name: String,
    /// One end of the axis.
    pub a: Vec3,
    /// The other end.
    pub b: Vec3,
    /// Radius of the capsule (world units).
    pub radius: f32,
    /// Whether the dress collides with it (its `meets` has the dress tag).
    pub dress: bool,
    /// Whether the hair collides with it.
    pub hair: bool,
    /// Whether its descriptor left `meets` to the default: a garment pinned inside it leaves it out of its colliders.
    pub derivable: bool,
}

/// A collider world kept for observation: see the module documentation.
pub struct BodyWitness {
    world: ColliderWorld,
    memo: Vec<(usize, Mat4)>,
    capsules: Vec<CapsuleView>,
    skin: Vec<(Vec3, Vec3)>,
    triangles: Vec<[u32; 3]>,
    /// Per vertex of the body mesh: the slot in `bones` of the bone that carries it the most, and whether the dress ignores it.
    vertices: Vec<(u8, bool)>,
    bones: Vec<String>,
}

impl BodyWitness {
    /// Builds an independent collider world for observing the scene's body.
    pub(crate) fn new(
        assets: &SceneAssets,
        pose: &PoseState<'_>,
        queue: &[ResolvedSceneQueue<'_>],
        actor: usize,
    ) -> Result<Self, SceneError> {
        let (world, _) = ColliderWorld::new(assets, pose, queue, actor)?;
        let name = |slot: usize| pose.node_name(world.nodes[slot]).map(str::to_string);
        let mut capsules = Vec::with_capacity(world.body.len());
        for shape in &world.body {
            capsules.push(CapsuleView {
                name: format!("{}->{}", name(shape.from)?, name(shape.to)?),
                a: [0.0; 3],
                b: [0.0; 3],
                radius: shape.radius,
                dress: shape.meets.has(Meets::DRESS),
                hair: shape.meets.has(Meets::HAIR),
                derivable: shape.pins,
            });
        }
        let (triangles, vertices, bones) = match &world.skin {
            None => (Vec::new(), Vec::new(), Vec::new()),
            Some(skin) => (
                skin.triangle_list().to_vec(),
                skin.vertex_bones().collect(),
                skin.bone_nodes()
                    .iter()
                    .map(|&node| pose.node_name(node).map(str::to_string))
                    .collect::<Result<_, _>>()?,
            ),
        };
        Ok(Self { world, memo: Vec::new(), capsules, skin: Vec::new(), triangles, vertices, bones })
    }

    /// Poses the capsules and skins the body mesh as the scene's pose of `epoch` has them (see `AutonomousScene::observe_body`).
    pub(crate) fn observe(&mut self, pose: &mut PoseState<'_>, epoch: u64) -> Result<(), SceneError> {
        self.world.refresh_skin(pose, epoch)?;
        self.memo.clear();
        self.world.begin_tick(pose, epoch, &mut self.memo)?;
        for (view, shape) in self.capsules.iter_mut().zip(&self.world.current) {
            (view.a, view.b) = (shape.a, shape.b);
        }
        if let Some(skin) = &self.world.skin {
            skin.skin_into(&mut self.skin);
        }
        Ok(())
    }

    /// The body capsules of the world in the pose of the last observation, in the descriptor's order.
    pub fn capsules(&self) -> &[CapsuleView] {
        &self.capsules
    }

    /// `(position, normal)` of every vertex of the body mesh in the pose of the last observation (empty without a body mesh).
    pub fn skin(&self) -> &[(Vec3, Vec3)] {
        &self.skin
    }

    /// The triangles of the body mesh (indices into [`skin`](Self::skin)).
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Per vertex of the body mesh: the index in [`bone_names`](Self::bone_names) of the bone that carries it the most, and whether
    /// the dress ignores it (the arms).
    pub fn vertex_bones(&self) -> &[(u8, bool)] {
        &self.vertices
    }

    /// The names of the bones the body mesh is skinned to.
    pub fn bone_names(&self) -> &[String] {
        &self.bones
    }

    /// The capsules (bit `i` for `capsules()[i]`) that hold a pinned point of a garment standing at `points` (the `loose` ones move),
    /// as a garment finds them at its first update; the garment leaves out those of them that are [`derivable`](CapsuleView::derivable).
    /// Returns an error if the point and loose-flag counts differ.
    pub fn held_by_pins(&self, points: &[Vec3], loose: &[bool]) -> Result<u32, SceneError> {
        if points.len() != loose.len() {
            return Err(crate::error::contract(format!(
                "cloth has {} points but {} loose flags",
                points.len(),
                loose.len()
            )));
        }
        Ok(held_by_pins(&self.world.current[..self.world.body.len()], points, loose))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::colliders::{BASE_ACTOR_REFERENCE, Shape};

    #[test]
    fn pin_observation_rejects_mismatched_point_flags() {
        let shape = Shape { a: [0.0; 3], b: [0.0; 3], radius: 2.0 };
        let witness = BodyWitness {
            world: ColliderWorld::synthetic(&[shape], &[], BASE_ACTOR_REFERENCE),
            memo: Vec::new(),
            capsules: Vec::new(),
            skin: Vec::new(),
            triangles: Vec::new(),
            vertices: Vec::new(),
            bones: Vec::new(),
        };
        let points = [[0.0; 3]];
        assert_eq!(witness.held_by_pins(&points, &[false]).unwrap(), 1);
        assert_eq!(witness.held_by_pins(&points, &[true]).unwrap(), 0);
        assert!(witness.held_by_pins(&points, &[]).is_err());
        assert!(witness.held_by_pins(&[], &[false]).is_err());
    }
}
