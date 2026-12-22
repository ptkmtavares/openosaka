//! The stage of the overlay: its orthographic camera and light, and the placement of the money dial wheels and of the
//! candidate item under the TV root.
use super::{
    Asset, ITEM_DEPTH, ITEM_ORIGIN, ITEM_TILT, Mat4, MeshNode, ModelAsset, NodeReference, ORTHO_FAR, ORTHO_NEAR,
    PoseState, PreparedLight, RADIANS_PER_DIGIT, SceneAssets, SceneError, UNITS_PER_PIXEL, VIEW_DEPTH, WHEEL_ORIGIN,
    WHEEL_SPACING, math,
};
use crate::Catalog;
use openosaka_rules::tables::OverlayLightDef;

/// Mesh nodes in model order, with their scene-node and mesh indices.
pub(crate) fn mesh_nodes(assets: &SceneAssets, asset: usize) -> Vec<MeshNode<'_>> {
    assets.assets[asset]
        .model
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| match node.reference {
            NodeReference::Mesh(mesh) => Some((index, node.name.as_str(), mesh)),
            NodeReference::Transform(_) => None,
        })
        .collect()
}

/// `D3DXMatrixOrthoRH(w*100, h*100, 100, 100000)`: P22 = 1/(zn-zf), P32 = zn/(zn-zf), P33 = 1.
pub(crate) fn overlay_projection(viewport: (u32, u32)) -> Mat4 {
    let width = viewport.0 as f32 * UNITS_PER_PIXEL;
    let height = viewport.1 as f32 * UNITS_PER_PIXEL;
    let p22 = 1.0 / (ORTHO_NEAR - ORTHO_FAR);
    let p32 = ORTHO_NEAR / (ORTHO_NEAR - ORTHO_FAR);
    [2.0 / width, 0.0, 0.0, 0.0, 0.0, 2.0 / height, 0.0, 0.0, 0.0, 0.0, p22, 0.0, 0.0, 0.0, p32, 1.0]
}

/// View matrix shared by the shop and ending overlays.
pub(crate) fn overlay_view() -> Mat4 {
    let mut view = math::IDENTITY;
    view[14] = VIEW_DEPTH;
    view
}

/// Translation matrix in the scene's row-vector convention.
pub(super) fn translation(x: f32, y: f32, z: f32) -> Mat4 {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
}

/// Directional light used by overlay draws.
pub(crate) fn overlay_light(catalog: &Catalog<'_>) -> PreparedLight<'static> {
    let [x, y, z] = catalog.overlay_constants().direction;
    PreparedLight {
        sequence: 0,
        source_transform_name: "",
        rgba: catalog.overlay_constants().diffuse,
        world_position: [x, y, z, 0.0],
        view_position: [x * 0.5, y * 0.5, z * 0.5, 0.5],
    }
}

/// `c82`: the world light direction in object space, normalised, halved, with bias `0.5` in w.
pub(crate) fn object_light(constants: &OverlayLightDef, world: &Mat4) -> Result<[f32; 4], SceneError> {
    let inverse = math::inverse(world)?;
    let [x, y, z] = constants.direction;
    let direction: [f32; 3] =
        std::array::from_fn(|column| x * inverse[column] + y * inverse[4 + column] + z * inverse[8 + column]);
    let length = (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2]).sqrt();
    Ok([direction[0] / length * 0.5, direction[1] / length * 0.5, direction[2] / length * 0.5, 0.5])
}

/// Wheel `k` transform: rotation about X by the source `4e5648` radians per returned digit position.
pub(super) fn wheel_transform(tv_root: [f32; 2], k: usize, position: f32) -> Mat4 {
    let theta = RADIANS_PER_DIGIT * position;
    let (sin, cos) = (theta.sin(), theta.cos());
    [
        1.0,
        0.0,
        0.0,
        0.0,
        0.0,
        cos,
        sin,
        0.0,
        0.0,
        -sin,
        cos,
        0.0,
        tv_root[0] + WHEEL_ORIGIN[0] - WHEEL_SPACING * k as f32,
        tv_root[1] + WHEEL_ORIGIN[1],
        0.0,
        1.0,
    ]
}

/// The item world transform of `00426090` at `spin` (row-vector convention): `T(-c) * S * Rz(tilt) * Ry(spin) *
/// T(p)`, so the rotation rows are `S * Rz * Ry` and the translation is `p - c * (S * Rz * Ry)`. `p` is the
/// item origin `(root.x - 11300, root.y + 14000, 10000)` (`root.z = 0`, CONFIRMED `[root+0x8c]`).
pub(super) fn item_world(scale: f32, centre: [f32; 3], spin: f32, root: [f32; 2]) -> Mat4 {
    let (tilt_sin, tilt_cos) = ITEM_TILT.sin_cos();
    let (sin, cos) = spin.sin_cos();
    let rows =
        [[tilt_cos * cos, tilt_sin, -tilt_cos * sin], [-tilt_sin * cos, tilt_cos, tilt_sin * sin], [sin, 0.0, cos]];
    let mut matrix = math::IDENTITY;
    for (row, values) in rows.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            matrix[row * 4 + column] = value * scale;
        }
    }
    let origin = [root[0] + ITEM_ORIGIN[0], root[1] + ITEM_ORIGIN[1], ITEM_DEPTH];
    for column in 0..3 {
        matrix[12 + column] = origin[column]
            - (centre[0] * matrix[column] + centre[1] * matrix[4 + column] + centre[2] * matrix[8 + column]);
    }
    matrix
}

/// Per-node pose of an item model, written into `out` (emptied first): the current local matrix of each node (its TRS,
/// which the item clip drives) and whether the node is drawn. The shop shows the candidate whatever the save owns, so a
/// node is drawn when its HGM rest attributes allow it, or when the item clip has enabled it through its `v` controls.
/// The room's element gate (ownership) is not used; BODYBLADE's `bodyBlade_b*` nodes are skin bones, not mesh variants.
pub(super) fn pose_locals_into(
    pose: &PoseState<'_>,
    asset: usize,
    model: &ModelAsset,
    group: Option<usize>,
    out: &mut Vec<(Mat4, bool)>,
) -> Result<(), SceneError> {
    out.clear();
    for index in 0..model.nodes.len() {
        let id = pose.node_for_scene_node(asset, index)?;
        let local = match model.nodes[index].reference {
            NodeReference::Transform(_) => math::local_matrix(&pose.local_scalars(id)?),
            _ => math::IDENTITY,
        };
        out.push((local, rest_visible(model, index, group) || pose.render_enabled(id)?));
    }
    Ok(())
}

/// HGM rest visibility of a node from the item group down: every transform on its path, up to and including the
/// group, has a nonzero attribute. Ancestors above the group are the room's placement and do not hide the shop item.
fn rest_visible(model: &ModelAsset, index: usize, group: Option<usize>) -> bool {
    let mut cursor = Some(index);
    while let Some(current) = cursor {
        let node = &model.nodes[current];
        if let NodeReference::Transform(transform) = node.reference
            && model.transforms[transform].attribute == 0
        {
            return false;
        }
        if Some(current) == group {
            break;
        }
        cursor = node.parent;
    }
    true
}

/// Item draw pieces (`00426090`): every drawn mesh under the group node `group`, or of the whole model when `group` is
/// `None`, as `(mesh, node name, chain)` in `pieces` (emptied first), the chain relative to the group and including the
/// group's own TRS, plus the bounds centre `c` and half-extent `w` (`00463740`): the union of per-mesh boxes, each
/// centre taken through its chain and each radius (the geometry bounds radius, HGM `prefix[0]`) scaled by the chain's
/// largest column norm. `boxes` is the scratch of those boxes. `None` when no mesh is drawn.
pub(super) fn item_pieces_into<'s>(
    asset: &'s Asset,
    group: Option<usize>,
    locals: &[(Mat4, bool)],
    pieces: &mut Vec<(usize, &'s str, Mat4)>,
    boxes: &mut Vec<([f32; 3], f32)>,
) -> Option<([f32; 3], f32)> {
    pieces.clear();
    boxes.clear();
    let chain = match group {
        Some(group) if !locals[group].1 => return None,
        Some(group) => locals[group].0,
        None => math::IDENTITY,
    };
    collect_item(asset, group, chain, locals, pieces, boxes);
    if boxes.is_empty() {
        return None;
    }
    let mut low = [f32::MAX; 3];
    let mut high = [f32::MIN; 3];
    for (centre, radius) in boxes.iter() {
        for axis in 0..3 {
            low[axis] = low[axis].min(centre[axis] - radius);
            high[axis] = high[axis].max(centre[axis] + radius);
        }
    }
    let centre: [f32; 3] = std::array::from_fn(|axis| (low[axis] + high[axis]) * 0.5);
    let half = (0..3).map(|axis| high[axis] - centre[axis]).fold(f32::MIN, f32::max);
    Some((centre, half))
}

fn collect_item<'s>(
    asset: &'s Asset,
    parent: Option<usize>,
    parent_chain: Mat4,
    locals: &[(Mat4, bool)],
    pieces: &mut Vec<(usize, &'s str, Mat4)>,
    boxes: &mut Vec<([f32; 3], f32)>,
) {
    let model = &asset.model;
    for (index, node) in model.nodes.iter().enumerate().filter(|(_, node)| node.parent == parent) {
        let (local, drawn) = locals[index];
        if !drawn {
            continue;
        }
        let chain = math::multiply(&local, &parent_chain);
        match node.reference {
            NodeReference::Mesh(mesh) => {
                for submesh in &model.meshes[mesh].submeshes {
                    let [radius, cx, cy, cz] = asset.geometry_bounds[submesh.geometry_index];
                    let centre = math::transform_position([cx, cy, cz], &chain);
                    boxes.push((centre, radius * max_column_norm(&chain)));
                }
                pieces.push((mesh, node.name.as_str(), chain));
            }
            _ => collect_item(asset, Some(index), chain, locals, pieces, boxes),
        }
    }
}

/// Largest column length of the 3x3 part of a row-vector matrix (the radius scale of `00463740`).
fn max_column_norm(matrix: &Mat4) -> f32 {
    (0..3)
        .map(|column| (matrix[column].powi(2) + matrix[4 + column].powi(2) + matrix[8 + column].powi(2)).sqrt())
        .fold(0.0, f32::max)
}
