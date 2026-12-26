//! The actor as a prepared scene draws her: the posed vertices of her meshes, of what she wears and of the parts of
//! other models that her bones carry, each with the part of her rig that moves it. Read from the draws and palettes of
//! the frame, so it holds for any body the content installs. The dynamic garments are left out.

use openosaka_core::math::{self, Mat4, Vec3};
use openosaka_rules::tables::{AccessoryDef, AccessoryLook};

use crate::SceneError;
use crate::error::contract;
use crate::physics::{BONE_INDEX_RECIPROCAL, body_skin};
use crate::scene::{Asset, PreparedDraw, PreparedScene, SceneAssets, VertexSource};

/// The part of the rig that carries a vertex: the joint itself or anything below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorRegion {
    /// The `head` joint itself: the skull and the face, down to the chin.
    Skull,
    /// What hangs below `head`: hair, ears, what she wears on it.
    Head,
    /// The `ashiL1` joint and below: the left foot.
    LeftFoot,
    /// The `ashiR1` joint and below: the right foot.
    RightFoot,
    /// Everything else.
    Rest,
}

/// One drawn mesh of the actor in the room's coordinates.
#[derive(Clone, Debug)]
pub struct ActorMesh<'k> {
    /// The accessory the mesh belongs to, by its key; `None` for her body and clothes.
    pub accessory: Option<&'k str>,
    /// World position of every vertex row; a row that weighs no bone sits at the origin and no triangle uses it.
    pub vertices: Vec<Vec3>,
    /// Per vertex, the part of the rig that carries it most.
    pub regions: Vec<ActorRegion>,
    /// Indices into `vertices`.
    pub triangles: Vec<[u32; 3]>,
}

/// The actor's meshes in `scene`, a frame prepared from `assets`; `accessories` are the declarations to tell what she
/// wears apart from her body. Empty while she is hidden. Skins on the CPU and allocates: meant for one frame at a time.
///
/// # Errors
/// The camera's view cannot be inverted.
pub fn actor_meshes<'k>(
    assets: &SceneAssets,
    scene: &PreparedScene<'_, '_>,
    accessories: &[&'k AccessoryDef],
) -> Result<Vec<ActorMesh<'k>>, SceneError> {
    let actor = assets.actor_asset.ok_or_else(|| contract("the scene has no actor model".into()))?;
    let model = assets.assets.get(actor).ok_or_else(|| contract("the actor model is missing".into()))?;
    let regions = regions(model);
    let region_of = |name: &str| transform_named(model, name).map_or(ActorRegion::Rest, |index| regions[index]);
    // The palettes of a frame are in view space.
    let unview = math::inverse(&scene.camera.view)?;
    let mut meshes = Vec::new();
    for draw in &scene.draws {
        if draw.vertex_source != VertexSource::Model || draw.generated {
            continue;
        }
        let Some(asset) = assets.assets.get(draw.asset_index) else { continue };
        let bindings = asset.material_bones.get(draw.material_index).map_or(&[][..], Vec::as_slice);
        // A model of an accessory with its own joint follows that joint as a whole.
        let bound = accessories.iter().find_map(|accessory| match &accessory.look {
            AccessoryLook::Bound(look) if look.model == asset.name => Some((accessory.name.as_str(), &look.joint)),
            _ => None,
        });
        let hers = draw.asset_index == actor;
        if !hers && bound.is_none() && !bindings.iter().any(|bone| bone.asset == actor) {
            continue;
        }
        let worn_node = || {
            accessories.iter().find_map(|accessory| match &accessory.look {
                AccessoryLook::Node(node) if hers && under(model, draw.source_transform_name, node) => {
                    Some(accessory.name.as_str())
                }
                _ => None,
            })
        };
        let accessory = bound.map(|(key, _)| key).or_else(worn_node);
        let (vertices, carriers) = pose(scene, draw, &unview);
        let regions = match (bound, carriers) {
            // What hangs from the skull is on the head, and no part of the skull.
            (Some((_, joint)), _) => {
                let region = match region_of(joint) {
                    ActorRegion::Skull => ActorRegion::Head,
                    other => other,
                };
                vec![region; vertices.len()]
            }
            (None, Some(carriers)) => carriers
                .into_iter()
                .map(|slot| {
                    slot.and_then(|slot| bindings.get(slot))
                        .filter(|bone| bone.asset == actor)
                        .map_or(ActorRegion::Rest, |bone| {
                            regions.get(bone.transform).copied().unwrap_or(ActorRegion::Rest)
                        })
                })
                .collect(),
            (None, None) => vec![region_of(draw.source_transform_name); vertices.len()],
        };
        meshes.push(ActorMesh { accessory, vertices, regions, triangles: draw.geometry.triangles_iter().collect() });
    }
    Ok(meshes)
}

/// The posed vertices of `draw` and, for a skinned one, the palette slot that carries each most.
fn pose(
    scene: &PreparedScene<'_, '_>,
    draw: &PreparedDraw<'_, '_>,
    unview: &Mat4,
) -> (Vec<Vec3>, Option<Vec<Option<usize>>>) {
    let geometry = draw.geometry;
    let stride = geometry.stride as usize;
    let field = |row: &[u8], index: usize| {
        let at = index * 4;
        f32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]])
    };
    let rows = || geometry.vertex_bytes.chunks_exact(stride.max(1)).take(geometry.vertex_count as usize);
    let lanes = openosaka_content::vertex_layout(geometry.mask, stride)
        .and_then(|layout| layout.weights)
        .map(|(_, lanes)| usize::from(lanes));
    let palette = scene.palette_rows.get(draw.palette_rows.clone()).filter(|rows| !rows.is_empty());
    let (Some(lanes), Some(palette)) = (lanes, palette) else {
        let vertices = rows()
            .map(|row| math::transform_position([field(row, 0), field(row, 1), field(row, 2)], &draw.world))
            .collect();
        return (vertices, None);
    };
    let palettes: Vec<Mat4> = palette
        .iter()
        .map(|shader| {
            let matrix: Mat4 = std::array::from_fn(|at| match (at / 4, at % 4) {
                (column, row) if row < 3 => shader[row][column],
                (3, _) => 1.0,
                _ => 0.0,
            });
            math::multiply(&matrix, unview)
        })
        .collect();
    let vertices = body_skin::skinned_positions(rows(), lanes, &palettes).map(Option::unwrap_or_default).collect();
    // A type4 row: position, normal, `lanes` weights, then the selectors, three times the palette slot.
    let carriers = rows()
        .map(|row| {
            let lane =
                (0..lanes).fold(0, |best, lane| if field(row, 6 + lane) > field(row, 6 + best) { lane } else { best });
            let selector = (field(row, 6 + lanes + lane) * BONE_INDEX_RECIPROCAL).trunc();
            (selector >= 0.0 && field(row, 6 + lane) > 0.0).then_some(selector as usize)
        })
        .collect();
    (vertices, Some(carriers))
}

/// The index of the transform of `model` named `name`.
fn transform_named(model: &Asset, name: &str) -> Option<usize> {
    model.model.transforms.iter().position(|transform| transform.name == name)
}

/// The names of the transform nodes of `model` from the one named `name` up to its root.
fn chain<'a>(model: &'a Asset, name: &str) -> impl Iterator<Item = &'a str> {
    use openosaka_content::NodeReference;
    let nodes = &model.model.nodes;
    let start =
        nodes.iter().position(|node| matches!(node.reference, NodeReference::Transform(_)) && node.name == name);
    std::iter::successors(start, |&index| nodes.get(index).and_then(|node| node.parent))
        .filter_map(|index| nodes.get(index))
        .map(|node| node.name.as_str())
}

/// Whether the node `name` is `ancestor` or below it.
fn under(model: &Asset, name: &str, ancestor: &str) -> bool {
    chain(model, name).any(|node| node == ancestor)
}

/// The region of every transform of the actor's model.
fn regions(model: &Asset) -> Vec<ActorRegion> {
    model.model.transforms.iter().map(|transform| region(&transform.name, chain(model, &transform.name))).collect()
}

/// The region of the joint `name`, whose chain of nodes up to the root is `chain` (itself first).
fn region<'a>(name: &str, mut chain: impl Iterator<Item = &'a str>) -> ActorRegion {
    if name == "head" {
        return ActorRegion::Skull;
    }
    chain
        .find_map(|node| match node {
            "head" => Some(ActorRegion::Head),
            "ashiL1" => Some(ActorRegion::LeftFoot),
            "ashiR1" => Some(ActorRegion::RightFoot),
            _ => None,
        })
        .unwrap_or(ActorRegion::Rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_joint_belongs_to_the_nearest_named_part_above_it() {
        for (chain, expected) in [
            (&["head", "neck", "koshi"][..], ActorRegion::Skull),
            (&["hairBackCe", "hairBone", "head", "neck"][..], ActorRegion::Head),
            (&["ashiL1", "LegL2", "legL1"][..], ActorRegion::LeftFoot),
            (&["ashiR_e", "ashiR2", "ashiR1", "LegR2"][..], ActorRegion::RightFoot),
            (&["LegL2", "legL1", "koshi"][..], ActorRegion::Rest),
        ] {
            assert_eq!(region(chain[0], chain.iter().copied()), expected, "{chain:?}");
        }
    }
}
