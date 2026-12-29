//! What a point of the frame falls on: what a click is tested against.

use openosaka_content::SubmeshDef;
use openosaka_core::math::{self, Mat4};

use super::{AutonomousScene, PoseNodeId, PoseState, SceneError, strip_instance_suffix};
use crate::physics::body_skin;
use crate::scene::Asset;

/// The node of the flat shadow disc under the actor, which is part of her model and not part of her.
const SHADOW_NODE: &str = "maruKage";

/// What a point of the frame falls on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// The actor.
    Actor,
    /// The node at this position of the ones asked about.
    Node(usize),
}

impl AutonomousScene<'_> {
    /// The scene node a click on `name` falls on: the first of that name in the models of the room and the actor.
    /// Decorations are not among them.
    pub fn click_node(&self, name: &str) -> Option<PoseNodeId> {
        let name = strip_instance_suffix(name);
        (0..self.assets.source_asset_count()).find_map(|asset| self.pose.find_node(asset, name))
    }

    /// What the point `[x, y]`, in fractions of the frame's width and height from its top left corner, falls on as the
    /// camera of the latest pass sees the room; `None` for nothing that answers and before the first pass.
    ///
    /// The surface nearest to the camera there decides: one that hangs under a node of `nodes` is that node, the closest
    /// one above it when several are. A surface with no such node above it hides the nodes behind it, but not the actor,
    /// who answers wherever the point falls on her: her own meshes, what hangs from her and the garments skinned to her
    /// bones. What is not drawn neither answers nor hides, and neither do her shadow and the decorations; how transparent
    /// a surface is does not count.
    ///
    /// Projects the vertices on the CPU, the actor's only when `nodes` is empty: meant for a click, not for every frame.
    ///
    /// # Errors
    /// The pose has no transform for a node or bone of a mesh.
    pub fn hit_at(&mut self, [x, y]: [f32; 2], nodes: &[PoseNodeId]) -> Result<Option<Hit>, SceneError> {
        let Some(camera) = self.current_camera else { return Ok(None) };
        let mut sight = Sight {
            clip: math::multiply(&camera.view, &camera.projection),
            // Normalized device coordinates, with y upwards.
            point: [x * 2.0 - 1.0, 1.0 - y * 2.0],
            epoch: self.epoch,
            palettes: Vec::new(),
            vertices: Vec::new(),
        };
        let assets = self.assets;
        let mut on_actor = false;
        // How near the nearest surface is, and the asked node it hangs under.
        let mut nearest: Option<(f32, Option<usize>)> = None;
        for queue in &self.queue {
            let node = queue.transform_node;
            if !self.pose.render_enabled(node)?
                || self.pose.node_name(node)? == SHADOW_NODE
                || self
                    .prop_roots
                    .get(queue.asset_index)
                    .copied()
                    .flatten()
                    .is_some_and(|root| self.pose.render_gate(root).is_ok_and(|gate| gate == 0.0))
            {
                continue;
            }
            let mut hangs_from_her = queue.asset_index == self.osaka_asset;
            let mut asked = None;
            let mut up = Some(node);
            while let Some(id) = up {
                hangs_from_her |= id == self.actor_root;
                asked = asked.or_else(|| nodes.iter().position(|&node| node == id));
                up = self.pose.actor_parent(id)?;
            }
            let asset = &assets.assets[queue.asset_index];
            for submesh in &asset.model.meshes[queue.mesh_index].submeshes {
                let bones = asset.material_bones.get(submesh.material_index).map_or(&[][..], Vec::as_slice);
                let hers = hangs_from_her || bones.iter().any(|bone| bone.asset == self.osaka_asset);
                if !hers && (nodes.is_empty() || queue.asset_index >= assets.source_asset_count()) {
                    continue;
                }
                let Some(nearness) = sight.nearness(&mut self.pose, asset, node, submesh)? else { continue };
                on_actor |= hers;
                if on_actor && nodes.is_empty() {
                    return Ok(Some(Hit::Actor));
                }
                if nearest.is_none_or(|(before, _)| nearness > before) {
                    nearest = Some((nearness, asked));
                }
            }
        }
        Ok(match nearest {
            Some((_, Some(asked))) => Some(Hit::Node(asked)),
            _ => on_actor.then_some(Hit::Actor),
        })
    }
}

/// The line of sight through one point of the frame, with the buffers its tests reuse.
struct Sight {
    /// World to clip space.
    clip: Mat4,
    /// The point in normalized device coordinates.
    point: [f32; 2],
    /// The epoch of the pose.
    epoch: u64,
    palettes: Vec<Mat4>,
    /// The vertices of the submesh in clip space, `[x, y, w]`, with the point moved to the origin.
    vertices: Vec<Option<[f32; 3]>>,
}

impl Sight {
    /// How near the closest triangle of `submesh` under the point is ([`nearness`]), with the submesh drawn at `node`;
    /// `None` when the point misses it.
    fn nearness(
        &mut self,
        pose: &mut PoseState<'_>,
        asset: &Asset,
        node: PoseNodeId,
        submesh: &SubmeshDef,
    ) -> Result<Option<f32>, SceneError> {
        let geometry = &asset.model.geometries[submesh.geometry_index];
        let stride = geometry.stride as usize;
        let Some(layout) = openosaka_content::vertex_layout(geometry.mask, stride) else { return Ok(None) };
        let bones = asset.material_bones.get(submesh.material_index).map_or(&[][..], Vec::as_slice);
        let rows = geometry.vertex_bytes.chunks_exact(stride).take(geometry.vertex_count as usize);
        let (clip, [px, py]) = (&self.clip, self.point);
        let project = |position| {
            let [x, y, _, w] = math::transform_point4(position, clip);
            [x - px * w, y - py * w, w]
        };
        self.vertices.clear();
        match layout.weights {
            Some((_, lanes)) if !bones.is_empty() => {
                self.palettes.clear();
                for bone in bones {
                    let bone = pose.node_for_transform(bone.asset, bone.transform)?;
                    self.palettes.push(pose.dynamic_palette(bone, self.epoch)?);
                }
                let skinned = body_skin::skinned_positions(rows, usize::from(lanes), &self.palettes);
                self.vertices.extend(skinned.map(|position| position.map(project)));
            }
            _ => {
                let world = pose.global_at(node, self.epoch)?;
                self.vertices.extend(rows.map(|row| {
                    let field = |at: usize| f32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
                    Some(project(math::transform_position([field(0), field(4), field(8)], &world)))
                }));
            }
        }
        let corner = |index: u32| self.vertices.get(index as usize).copied().flatten();
        Ok(geometry
            .triangles_iter()
            .filter_map(|[a, b, c]| nearness([corner(a)?, corner(b)?, corner(c)?]))
            .reduce(f32::max))
    }
}

/// How near a triangle is where the origin falls inside or on it, whichever way its corners go round: the inverse of the
/// view depth there. `None` when the origin misses it, for one seen edge on and for one behind the camera.
///
/// The corners are `[x, y, w]` in clip space. They are not divided by `w`, so a triangle that reaches behind the camera
/// answers for the part in front of it.
fn nearness([a, b, c]: [[f32; 3]; 3]) -> Option<f32> {
    let cross = |from: [f32; 3], to: [f32; 3]| from[0] * to[1] - from[1] * to[0];
    // The weight of each corner at the origin, up to a common factor.
    let weights = [cross(b, c), cross(c, a), cross(a, b)];
    let one_side = weights.iter().all(|&weight| weight >= 0.0) || weights.iter().all(|&weight| weight <= 0.0);
    let nearness = weights.iter().sum::<f32>() / (weights[0] * a[2] + weights[1] * b[2] + weights[2] * c[2]);
    (one_side && nearness > 0.0 && nearness.is_finite()).then_some(nearness)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nearness of a triangle at the view depths `w`, with corners given on the screen, at the screen point `at`.
    fn at(corners: [[f32; 2]; 3], w: [f32; 3], at: [f32; 2]) -> Option<f32> {
        let clip = |index: usize| {
            let ([x, y], w) = (corners[index], w[index]);
            [(x - at[0]) * w, (y - at[1]) * w, w]
        };
        nearness([clip(0), clip(1), clip(2)])
    }

    const TRIANGLE: [[f32; 2]; 3] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];

    #[test]
    fn a_triangle_is_hit_inside_whichever_way_its_corners_go() {
        for corners in [TRIANGLE, [TRIANGLE[0], TRIANGLE[2], TRIANGLE[1]]] {
            let hit = |point| at(corners, [1.0; 3], point).is_some();
            assert!(hit([0.25, 0.25]));
            assert!(hit([0.5, 0.5]), "an edge counts");
            assert!(!hit([0.75, 0.75]));
            assert!(!hit([-0.1, 0.5]));
        }
        assert_eq!(at([[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]], [1.0; 3], [1.0, 1.0]), None, "seen edge on");
    }

    #[test]
    fn the_triangle_in_front_is_the_nearer_one_at_the_point() {
        let near = |w, point| at(TRIANGLE, w, point).expect("hit");
        assert!(near([2.0; 3], [0.2, 0.2]) > near([3.0; 3], [0.2, 0.2]));
        // Two triangles that cross: which one is in front depends on the point.
        let (flat, slanted) = ([4.0; 3], [2.0, 8.0, 2.0]);
        assert!(near(slanted, [0.1, 0.1]) > near(flat, [0.1, 0.1]));
        assert!(near(slanted, [0.9, 0.05]) < near(flat, [0.9, 0.05]));
    }

    #[test]
    fn only_the_part_of_a_triangle_in_front_of_the_camera_is_hit() {
        // A floor that starts behind the camera: x to the side, y below the eye, w the depth.
        let floor = [[-9.0, -1.0, -4.0], [9.0, -1.0, -4.0], [0.0, -1.0, 40.0]];
        let seen = |x: f32, y: f32| nearness(floor.map(|[cx, cy, w]| [cx - x * w, cy - y * w, w]));
        let depth = 1.0 / seen(0.0, -0.1).expect("the floor ahead");
        assert!((depth - 10.0).abs() < 1e-3, "{depth}");
        assert_eq!(seen(0.0, 0.1), None, "above the horizon only the part behind the camera is in line");
    }
}
