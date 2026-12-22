//! Whether a point of the frame falls on the actor: what a click on her is tested against.

use openosaka_core::math::{self, Vec3};

use super::{AutonomousScene, SceneError};
use crate::physics::body_skin;

/// The node of the flat shadow disc under the actor, which is part of her model and not part of her.
const SHADOW_NODE: &str = "maruKage";

impl AutonomousScene<'_> {
    /// Whether the point `[x, y]`, in fractions of the frame's width and height from its top left corner, falls on a
    /// mesh of the actor as the camera of the latest pass sees her: her own, what hangs from her and the garments skinned
    /// to her bones. `false` before the first pass and while she is hidden. Skins her vertices on the CPU: meant for a
    /// click, not for every frame.
    ///
    /// # Errors
    /// The pose has no transform for a node or bone of a mesh.
    pub fn actor_at(&mut self, [x, y]: [f32; 2]) -> Result<bool, SceneError> {
        let Some(camera) = self.current_camera else { return Ok(false) };
        if !self.pose.render_enabled(self.actor_root)? {
            return Ok(false);
        }
        let clip = math::multiply(&camera.view, &camera.projection);
        // Normalized device coordinates, with y upwards.
        let point = [x * 2.0 - 1.0, 1.0 - y * 2.0];
        let assets = self.assets;
        let epoch = self.epoch;
        let (mut palettes, mut vertices) = (Vec::new(), Vec::new());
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
            let mut hers = queue.asset_index == self.osaka_asset;
            let mut up = Some(node);
            while let Some(id) = up.filter(|_| !hers) {
                hers = id == self.actor_root;
                up = self.pose.actor_parent(id)?;
            }
            let asset = &assets.assets[queue.asset_index];
            for &index in &queue.submeshes {
                let submesh = &asset.model.meshes[queue.mesh_index].submeshes[index];
                let bones = asset.material_bones.get(submesh.material_index).map_or(&[][..], Vec::as_slice);
                if !hers && !bones.iter().any(|bone| bone.asset == self.osaka_asset) {
                    continue;
                }
                let geometry = &asset.model.geometries[submesh.geometry_index];
                let stride = geometry.stride as usize;
                let Some(layout) = openosaka_content::vertex_layout(geometry.mask, stride) else { continue };
                let rows = geometry.vertex_bytes.chunks_exact(stride).take(geometry.vertex_count as usize);
                let project = |position: Vec3| {
                    let [x, y, _, w] = math::transform_point4(position, &clip);
                    (w > 0.0).then(|| [x / w, y / w])
                };
                vertices.clear();
                match layout.weights {
                    Some((_, lanes)) if !bones.is_empty() => {
                        palettes.clear();
                        for bone in bones {
                            let node = self.pose.node_for_transform(bone.asset, bone.transform)?;
                            palettes.push(self.pose.dynamic_palette(node, epoch)?);
                        }
                        let skinned = body_skin::skinned_positions(rows, usize::from(lanes), &palettes);
                        vertices.extend(skinned.map(|position| position.and_then(project)));
                    }
                    _ => {
                        let world = self.pose.global_at(node, epoch)?;
                        vertices.extend(rows.map(|row| {
                            let field =
                                |at: usize| f32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
                            project(math::transform_position([field(0), field(4), field(8)], &world))
                        }));
                    }
                }
                let corner = |index: u32| vertices.get(index as usize).copied().flatten();
                if geometry.triangles_iter().any(|[a, b, c]| {
                    let (Some(a), Some(b), Some(c)) = (corner(a), corner(b), corner(c)) else { return false };
                    contains([a, b, c], point)
                }) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Whether `point` is inside or on the triangle, whichever way its corners go round; never for one seen edge on.
fn contains([a, b, c]: [[f32; 2]; 3], point: [f32; 2]) -> bool {
    let side = |from: [f32; 2], to: [f32; 2], at: [f32; 2]| {
        (to[0] - from[0]) * (at[1] - from[1]) - (to[1] - from[1]) * (at[0] - from[0])
    };
    let area = side(a, b, c);
    area != 0.0 && [side(a, b, point), side(b, c, point), side(c, a, point)].into_iter().all(|edge| edge * area >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_contains_its_inside_whichever_way_its_corners_go() {
        let triangle = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let reversed = [triangle[0], triangle[2], triangle[1]];
        for corners in [triangle, reversed] {
            assert!(contains(corners, [0.25, 0.25]));
            assert!(contains(corners, [0.5, 0.5]), "an edge counts");
            assert!(!contains(corners, [0.75, 0.75]));
            assert!(!contains(corners, [-0.1, 0.5]));
        }
        assert!(!contains([[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]], [1.0, 1.0]), "seen edge on");
    }
}
