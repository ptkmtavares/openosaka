//! What the latest [`Session::frame`] draws of the actor: her posed meshes, and where her head and feet are in the
//! picture for close-ups. It follows the skinned vertices the frame draws, so it holds for a replaced body.

use openosaka_core::math::{self, Mat4, Vec3};
use openosaka_rules::tables::AccessoryDef;
use openosaka_scene::debug::{ActorMesh, ActorRegion, actor_meshes};

use super::{Session, SessionError, failed};

/// Rectangles `[left, top, right, bottom]` of the latest [`Session::frame`], in fractions of its width and height,
/// around parts of the actor; `None` for a part no drawn vertex belongs to, as while she is hidden.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CloseUps {
    /// Her head: everything the `head` joint carries, hair and worn pieces included, down to the lowest vertex of the
    /// head itself, so long hair below the chin is left out.
    pub head: Option<[f32; 4]>,
    /// Both feet: everything the joints `ashiL1` and `ashiR1` and those below them carry.
    pub feet: Option<[f32; 4]>,
}

impl<'s> Session<'s> {
    /// The meshes of the actor and of what she wears as the latest [`Self::frame`] draws them, in the room's
    /// coordinates; empty before a frame and while she is hidden. Skins on the CPU and allocates.
    pub(crate) fn actor_meshes(&self) -> Result<Vec<ActorMesh<'s>>, SessionError> {
        let Some(shown) = &self.shown else { return Ok(Vec::new()) };
        let items = self.world.sim.items();
        // Only what she wears is drawn, and two accessories may share a model.
        let worn: Vec<&'s AccessoryDef> = self
            .world
            .tables
            .ruleset()
            .tables()
            .accessories
            .iter()
            .filter(|accessory| items.is_worn(&accessory.name))
            .collect();
        actor_meshes(self.assets, &shown.scene, &worn).map_err(failed)
    }

    /// Where her head and feet are in the latest [`Self::frame`].
    ///
    /// # Errors
    /// The frame's camera view cannot be inverted.
    pub fn close_ups(&self) -> Result<CloseUps, SessionError> {
        let meshes = self.actor_meshes()?;
        let Some(shown) = &self.shown else { return Ok(CloseUps::default()) };
        let clip = math::multiply(&shown.scene.camera.view, &shown.scene.camera.projection);
        Ok(close_ups(&meshes, &clip))
    }
}

/// The rectangles of `meshes` under the view-projection `clip`.
fn close_ups(meshes: &[ActorMesh<'_>], clip: &Mat4) -> CloseUps {
    // Rows that weigh no bone belong to no triangle, so only the corners of triangles count.
    let corners = || {
        meshes.iter().flat_map(|mesh| {
            mesh.triangles.iter().flatten().filter_map(|&index| {
                let index = index as usize;
                Some((*mesh.vertices.get(index)?, *mesh.regions.get(index)?))
            })
        })
    };
    let chin = corners()
        .filter(|(_, region)| *region == ActorRegion::Skull)
        .map(|(vertex, _)| vertex[1])
        .fold(f32::INFINITY, f32::min);
    let floor = if chin.is_finite() { chin } else { f32::NEG_INFINITY };
    let rect = |wanted: fn(ActorRegion) -> bool, floor: f32| {
        corners()
            .filter(|&(vertex, region)| wanted(region) && vertex[1] >= floor)
            .filter_map(|(vertex, _)| project(vertex, clip))
            .fold(None, |rect: Option<[f32; 4]>, [x, y]| {
                Some(rect.map_or([x, y, x, y], |[left, top, right, bottom]| {
                    [left.min(x), top.min(y), right.max(x), bottom.max(y)]
                }))
            })
    };
    CloseUps {
        head: rect(|region| matches!(region, ActorRegion::Skull | ActorRegion::Head), floor),
        feet: rect(|region| matches!(region, ActorRegion::LeftFoot | ActorRegion::RightFoot), f32::NEG_INFINITY),
    }
}

/// `point` in fractions of the picture from its top left corner; `None` behind the camera.
fn project(point: Vec3, clip: &Mat4) -> Option<[f32; 2]> {
    let [x, y, _, w] = math::transform_point4(point, clip);
    (w > 0.0).then(|| [f32::midpoint(x / w, 1.0), f32::midpoint(-y / w, 1.0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_is_cut_at_the_chin_and_the_feet_are_not() {
        use ActorRegion::{Head, LeftFoot, RightFoot, Skull};
        // The identity projects x and y as they are: `x` from -1..1 to 0..1, `y` upwards.
        let vertices = vec![
            [-0.5, 0.0, 0.0],
            [0.5, 0.5, 0.0],
            [0.0, 0.5, 0.0],
            // Hair under the chin, and one vertex no triangle uses.
            [1.0, -1.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, -1.0, 0.0],
            [0.0, -0.5, 0.0],
        ];
        let regions = vec![Skull, Skull, Head, Head, Skull, LeftFoot, RightFoot];
        let mesh = ActorMesh { accessory: None, vertices, regions, triangles: vec![[0, 1, 2], [2, 2, 3], [5, 5, 6]] };
        let found = close_ups(&[mesh], &math::IDENTITY);
        assert_eq!(found.head, Some([0.25, 0.25, 0.75, 0.5]));
        assert_eq!(found.feet, Some([0.0, 0.75, 0.5, 1.0]));
        assert_eq!(close_ups(&[], &math::IDENTITY), CloseUps::default());
    }
}
