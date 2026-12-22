use super::assets::Asset;
use super::{
    CameraMatrices, FAR_PLANE, GeometryDef, Mat4, MaterialDef, NodeReference, PoseNodeId, PoseState,
    QUEUE_BUCKET_COUNT, QUEUE_CONTEXT_SLOT, QueuePass, SceneAssets, SceneError, SceneMaterialOwner, ShaderFamily,
    contract, parse_value, shader_family, strip_instance_suffix,
};
use crate::Catalog;
use crate::debug::ReferenceInputs;

#[derive(Clone, Copy)]
pub(crate) struct QueuedSceneEntry {
    pub(crate) queue_index: usize,
    pub(crate) asset_index: usize,
    pub(crate) mesh_index: usize,
    pub(crate) world: Mat4,
    pub(crate) camera: CameraMatrices,
    pub(crate) signed_depth: f32,
}

pub(crate) struct ResolvedSceneQueue<'source> {
    /// Construction (traversal at rest) position; a re-parent that has no anchor entry restores by it.
    pub(super) home: usize,
    /// Currently queued away from its construction position by a re-parent to a non-source parent.
    pub(super) displaced: bool,
    pub(crate) asset_index: usize,
    pub(crate) mesh_index: usize,
    pub(crate) transform_node: PoseNodeId,
    pub(super) source_mesh: &'source str,
    pub(super) source_transform: &'source str,
    pub(crate) context_slot: u32,
    pub(crate) far: f32,
    pub(crate) bucket_count: usize,
    pub(crate) submeshes: Vec<usize>,
    pub(crate) materials: Vec<SceneMaterialOwner>,
    /// How far the vertices of a rigid row of a mod's model get from their node, in the node's units, so that a node
    /// shrunk to nothing is left undrawn; `None` for every other row.
    reach: Option<f32>,
}

/// World reach under which a mod's row is not drawn: far under a pixel from any of the room's cameras. A mod parks the
/// parts of an effect between showings by shrinking their nodes (a clip may not scale to zero), and each would still
/// cost a draw.
const MIN_DRAWN_REACH: f32 = 0.025;

impl ResolvedSceneQueue<'_> {
    /// Whether `world`, the matrix of the row's node, shrinks everything the row draws to nothing.
    pub(crate) fn collapsed(&self, world: &Mat4) -> bool {
        self.reach.is_some_and(|reach| collapsed(reach, world))
    }
}

/// Whether vertices within `reach` of their node all land within [`MIN_DRAWN_REACH`] of it under `world`.
fn collapsed(reach: f32, world: &Mat4) -> bool {
    let axis_squared = |row: usize| world[row..row + 3].iter().map(|value| value * value).sum::<f32>();
    let longest_squared = axis_squared(0).max(axis_squared(4)).max(axis_squared(8));
    longest_squared * reach * reach < MIN_DRAWN_REACH * MIN_DRAWN_REACH
}

/// The reach of a row whose node's matrix places its vertices: a mesh of a mod's model with no skinned, simulated or
/// overlay submesh.
fn rigid_reach(asset: &Asset, mesh_index: usize) -> Option<f32> {
    if asset.is_base() {
        return None;
    }
    asset.model.meshes[mesh_index].submeshes.iter().try_fold(0.0_f32, |reach, submesh| {
        let material = &asset.model.materials[submesh.material_index];
        let geometry = &asset.model.geometries[submesh.geometry_index];
        if !matches!(shader_family(geometry, material), Ok(ShaderFamily::Room | ShaderFamily::Static)) {
            return None;
        }
        let [half_extent, x, y, z] = *asset.geometry_bounds.get(submesh.geometry_index)?;
        Some(reach.max((x * x + y * y + z * z).sqrt() + half_extent * 3.0_f32.sqrt()))
    })
}

/// The only geometry whose `+0x41` is 1 in the captures (60/61 snapshots are 0); its
/// rule is UNKNOWN beyond the name.
const GEOMETRY_FLAG41_SET: &str = "room_windowGlassShape_025";

/// Material owner values derive from the HGM material, its bound texture and the loader contract
/// (`0045f080`/`0046a900`); the only captured exception is one geometry `+0x41` bit.
pub(super) fn source_material_owner(
    material: &MaterialDef,
    geometry: &GeometryDef,
    texture_alpha: bool,
    catalog: &Catalog<'_>,
) -> SceneMaterialOwner {
    SceneMaterialOwner {
        source_material: material.name.clone(),
        source_geometry: geometry.name.clone(),
        rgb: [material.rgba[0], material.rgba[1], material.rgba[2]],
        // `+0x40` of the skinned clones (types 3/4/7) is never initialised (Wine debug-heap fill in the
        // captures); the derivable value is `1 - alpha` (a deliberate modern-presentation choice).
        transparency: 1.0 - material.rgba[3],
        // Loader `0045f080` stores `+0x78 = 1.0` for every material type except 0; the HGM tuple's w is 0.
        extra: material.extra.map(|[x, y, z, _]| [x, y, z, 1.0]),
        flags: [
            // `+0x60` = bound texture `+0x44` (`00469cb0`), set by `00468340` from the D3D surface format.
            u8::from(texture_alpha),
            // `+0x61` = `rgba[3] != 1.0`: 61/61 fixture snapshots.
            u8::from(material.rgba[3] != 1.0),
            u8::from(source_name_matches(GEOMETRY_FLAG41_SET, &geometry.name)),
        ],
        fade_slot: catalog
            .time_of_day_material_owners()
            .iter()
            .position(|names| names.contains(&material.name.as_str())),
    }
}

/// Enqueues every mesh of the subtree in HGM pre-order. Selection is by the transform render gates at
/// preparation time (`PoseState::render_enabled`), as the traversal guard does in the original.
fn append_scene_node_queues<'source>(
    catalog: &Catalog<'_>,
    assets: &'source SceneAssets,
    pose: &PoseState<'source>,
    asset_index: usize,
    scene_node_index: usize,
    parent_transform: Option<usize>,
    queues: &mut Vec<ResolvedSceneQueue<'source>>,
) -> Result<(), SceneError> {
    let asset = &assets.assets[asset_index];
    let scene_node = &asset.model.nodes[scene_node_index];
    let (current_transform, mesh_index) = match scene_node.reference {
        NodeReference::Transform(transform) => (Some(transform), None),
        NodeReference::Mesh(mesh) => (parent_transform, Some(mesh)),
    };

    if let Some(mesh_index) = mesh_index {
        let transform_index = parent_transform.ok_or_else(|| {
            contract(format!("{}/{}: source mesh has no hierarchy transform parent", asset.name, scene_node.name))
        })?;
        let transform_node = pose.node_for_transform(asset_index, transform_index)?;
        let source_transform = asset.model.transforms[transform_index].name.as_str();
        let mesh = &asset.model.meshes[mesh_index];
        let mut submeshes = Vec::with_capacity(mesh.submeshes.len());
        let mut materials = Vec::with_capacity(mesh.submeshes.len());
        for (submesh_index, submesh) in mesh.submeshes.iter().enumerate() {
            let material = &asset.model.materials[submesh.material_index];
            let geometry = &asset.model.geometries[submesh.geometry_index];
            submeshes.push(submesh_index);
            let mut owner = source_material_owner(
                material,
                geometry,
                assets.material_texture_has_alpha(asset_index, submesh.material_index)?,
                catalog,
            );
            if asset_index >= assets.source_asset_count() {
                owner.fade_slot = None;
                owner.flags[2] = 0;
            }
            materials.push(owner)
        }
        if !submeshes.is_empty() {
            queues.push(ResolvedSceneQueue {
                home: queues.len(),
                displaced: false,
                asset_index,
                mesh_index,
                transform_node,
                source_mesh: &mesh.name,
                source_transform,
                context_slot: QUEUE_CONTEXT_SLOT,
                far: FAR_PLANE,
                bucket_count: QUEUE_BUCKET_COUNT,
                submeshes,
                materials,
                reach: rigid_reach(asset, mesh_index),
            });
        }
    }

    for &child in &scene_node.children {
        append_scene_node_queues(catalog, assets, pose, asset_index, child, current_transform, queues)?;
    }
    Ok(())
}

pub(crate) fn append_asset_scene_queues<'source>(
    catalog: &Catalog<'_>,
    assets: &'source SceneAssets,
    pose: &PoseState<'source>,
    asset_index: usize,
    queues: &mut Vec<ResolvedSceneQueue<'source>>,
) -> Result<(), SceneError> {
    for &root in &assets.assets[asset_index].model.roots {
        append_scene_node_queues(catalog, assets, pose, asset_index, root, None, queues)?;
    }
    Ok(())
}

pub(crate) fn append_actor_scene_queues<'source>(
    catalog: &Catalog<'_>,
    assets: &'source SceneAssets,
    pose: &PoseState<'source>,
    asset_index: usize,
    queues: &mut Vec<ResolvedSceneQueue<'source>>,
) -> Result<(), SceneError> {
    let model = &assets.assets[asset_index].model;
    let root = model
        .nodes
        .iter()
        .position(|node| node.name == "osaka2002")
        .ok_or_else(|| contract("OSAKA/osaka2002: actor hierarchy root is missing".into()))?;
    append_scene_node_queues(catalog, assets, pose, asset_index, root, None, queues)
}

pub(crate) fn resolve_time_of_day_gate(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    queues: &[ResolvedSceneQueue<'_>],
    owner: &str,
) -> Option<PoseNodeId> {
    for asset in 0..assets.source_asset_count() {
        if let Some(node) = pose.find_node(asset, owner) {
            return Some(node);
        }
    }
    queues.iter().filter(|queue| queue.asset_index < assets.source_asset_count()).find_map(|queue| {
        queue
            .materials
            .iter()
            .any(|material| material.source_geometry == owner || material.source_material == owner)
            .then_some(queue.transform_node)
    })
}

pub(crate) fn source_name_matches(source: &str, hgm_name: &str) -> bool {
    source == hgm_name || strip_instance_suffix(source) == hgm_name || source == strip_instance_suffix(hgm_name)
}

/// The node `name` of `asset`, or else the node of its name without the `::the` instance suffix.
fn find_node_either(pose: &PoseState<'_>, asset: usize, name: &str) -> Option<PoseNodeId> {
    pose.find_node(asset, name).or_else(|| pose.find_node(asset, strip_instance_suffix(name)))
}

pub(crate) fn resolve_pose_node(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    name: &str,
    preferred_asset: Option<usize>,
) -> Result<PoseNodeId, SceneError> {
    if let Some(asset) = preferred_asset
        && let Some(node) = find_node_either(pose, asset, name)
    {
        return Ok(node);
    }
    let mut found = None;
    for asset in 0..assets.source_asset_count() {
        if let Some(node) = find_node_either(pose, asset, name) {
            if found.is_some() {
                return Err(contract(format!(
                    "source transform {name:?} resolves in multiple HGM assets; an exact owner is required"
                )));
            }
            found = Some(node);
        }
    }
    found.ok_or_else(|| contract(format!("source transform {name:?} is absent from selected HGM assets")))
}

pub(crate) fn resolve_mesh_asset(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    source_mesh: &str,
    source_transform: &str,
) -> Result<(usize, usize), SceneError> {
    let mut matching = None;
    let mut matching_count = 0;
    for (asset_index, asset) in assets.assets.iter().take(assets.source_asset_count()).enumerate() {
        if find_node_either(pose, asset_index, source_transform).is_none() {
            continue;
        }
        for (mesh_index, mesh) in asset.model.meshes.iter().enumerate() {
            if source_name_matches(source_mesh, &mesh.name) {
                matching = Some((asset_index, mesh_index));
                matching_count += 1;
            }
        }
    }
    match (matching_count, matching) {
        (1, Some(only)) => Ok(only),
        (0, _) => Err(contract(format!(
            "source mesh {source_mesh:?} / transform {source_transform:?}: exact HGM mesh/transform join is absent"
        ))),
        _ => Err(contract(format!(
            "source mesh {source_mesh:?} / transform {source_transform:?}: exact HGM mesh/transform join is ambiguous"
        ))),
    }
}

pub(crate) fn resolve_queue_submeshes(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    inputs: &ReferenceInputs,
) -> Result<Vec<Vec<usize>>, SceneError> {
    let mut resolved = Vec::with_capacity(inputs.queue.len());
    for (queue_index, queue) in inputs.queue.iter().enumerate() {
        let (asset_index, mesh_index) =
            resolve_mesh_asset(assets, pose, &queue.source_mesh, &queue.source_transform)
                .map_err(|error| SceneError::within(format!("queue-inputs sequence {}", queue.sequence), error))?;
        let asset = &assets.assets[asset_index];
        let mesh = &asset.model.meshes[mesh_index];
        let material_rows = &inputs.queue_materials[queue_index];
        let mut used = vec![false; mesh.submeshes.len()];
        let mut submesh_indices = Vec::with_capacity(material_rows.len());
        for &material_index in material_rows {
            let material_input = &inputs.materials[material_index];
            if material_input.phase != queue.phase {
                return Err(contract(format!(
                    "queue-inputs sequence {} material {}: callback crosses the enqueue phase",
                    queue.sequence, material_input.sequence
                )));
            }
            let submesh_index = mesh
                .submeshes
                .iter()
                .enumerate()
                .find_map(|(index, submesh)| {
                    if used[index] {
                        return None;
                    }
                    let material = &asset.model.materials[submesh.material_index];
                    let geometry = &asset.model.geometries[submesh.geometry_index];
                    (source_name_matches(&material_input.source_material, &material.name)
                        && source_name_matches(&material_input.source_geometry, &geometry.name))
                    .then_some(index)
                })
                .ok_or_else(|| {
                    contract(format!(
                        "queue-inputs sequence {} material {} {}/{}: exact unmatched HGM submesh is missing",
                        queue.sequence,
                        material_input.sequence,
                        material_input.source_material,
                        material_input.source_geometry
                    ))
                })?;
            used[submesh_index] = true;
            submesh_indices.push(submesh_index);
        }
        resolved.push(submesh_indices);
    }
    Ok(resolved)
}

pub(crate) fn resolve_skin_consumer_nodes(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    inputs: &ReferenceInputs,
    queue_submeshes: &[Vec<usize>],
) -> Result<Vec<PoseNodeId>, SceneError> {
    let mut nodes = vec![None; inputs.skin_consumers.len()];
    for (&(queue_sequence, material_sequence, phase), consumer_indices) in &inputs.skin_consumers_by_draw {
        let queue_index =
            inputs.queue.iter().position(|input| input.sequence == queue_sequence && input.phase == phase).ok_or_else(
                || {
                    contract(format!(
                        "skin palette queue sequence {queue_sequence} phase {phase}: source enqueue is missing"
                    ))
                },
            )?;
        let queue = &inputs.queue[queue_index];
        let (asset_index, mesh_index) =
            resolve_mesh_asset(assets, pose, &queue.source_mesh, &queue.source_transform)
                .map_err(|error| SceneError::within(format!("skin palette queue sequence {queue_sequence}"), error))?;
        let asset = &assets.assets[asset_index];
        let mesh = &asset.model.meshes[mesh_index];
        let material_ordinal = inputs.queue_materials[queue_index]
            .iter()
            .position(|&index| inputs.materials[index].sequence == material_sequence)
            .ok_or_else(|| {
                contract(format!(
                    "skin palette queue {queue_sequence} material {material_sequence}: exact callback span is missing"
                ))
            })?;
        let material_callback_index = inputs.queue_materials[queue_index][material_ordinal];
        let submesh_index = *queue_submeshes[queue_index].get(material_ordinal).ok_or_else(|| {
            contract(format!(
                "skin palette queue {queue_sequence} material {material_sequence}: exact HGM submesh join is missing"
            ))
        })?;
        let submesh = mesh.submeshes.get(submesh_index).ok_or_else(|| {
            contract(format!("skin palette queue {queue_sequence}: HGM submesh {submesh_index} is missing"))
        })?;
        let material = &asset.model.materials[submesh.material_index];
        let geometry = &asset.model.geometries[submesh.geometry_index];
        let material_input = &inputs.materials[material_callback_index];
        if !source_name_matches(&material_input.source_material, &material.name)
            || !source_name_matches(&material_input.source_geometry, &geometry.name)
        {
            return Err(contract(format!(
                "skin palette queue {queue_sequence} material {material_sequence}: input {}/{} differs from HGM {}/{}",
                material_input.source_material, material_input.source_geometry, material.name, geometry.name
            )));
        }
        let bones = &asset.material_bones[submesh.material_index];
        if consumer_indices.len() != material.bone_names.len() || consumer_indices.len() != bones.len() {
            return Err(contract(format!(
                "skin palette queue {queue_sequence} material {material_sequence} {}/{}: {} direct source getters do not cover {} HGM bone slots",
                asset.name,
                material.name,
                consumer_indices.len(),
                bones.len()
            )));
        }
        for (bone_index, &consumer_index) in consumer_indices.iter().enumerate() {
            let consumer = &inputs.skin_consumers[consumer_index];
            let bone_name = material.bone_names[bone_index].as_str();
            if consumer.queue_sequence != queue_sequence
                || consumer.material_sequence != material_sequence
                || consumer.phase != phase
                || !source_name_matches(&consumer.node, bone_name)
                || !source_name_matches(&consumer.source_mesh, &mesh.name)
                || !source_name_matches(&consumer.source_material, &material.name)
                || !source_name_matches(&consumer.source_geometry, &geometry.name)
            {
                return Err(contract(format!(
                    "skin-consumer-inputs sequence {} prep {} pointer pair {:#x}/{:#x}: ordered source bone {:?} does not match HGM slot {} {:?}",
                    consumer.sequence,
                    consumer.preparation_sequence,
                    consumer.material_pointer,
                    consumer.geometry_pointer,
                    consumer.node,
                    bone_index,
                    bone_name
                )));
            }
            let binding = bones[bone_index];
            let node = pose.node_for_transform(binding.asset, binding.transform).map_err(|error| {
                SceneError::within(
                    format!("skin-consumer-inputs sequence {} HGM bone {:?}", consumer.sequence, bone_name),
                    error,
                )
            })?;
            if nodes[consumer_index].replace(node).is_some() {
                return Err(contract(format!(
                    "skin-consumer-inputs sequence {}: HGM bone binding was assigned twice",
                    consumer.sequence
                )));
            }
        }
    }
    nodes
        .into_iter()
        .enumerate()
        .map(|(index, node)| {
            node.ok_or_else(|| {
                contract(format!("skin-consumer-inputs row {} has no exact HGM bone binding", index + 1))
            })
        })
        .collect()
}

/// Largest bucket count whose indices an `f32` represents exactly.
const MAX_BUCKETS: usize = 1 << 24;

pub(crate) fn depth_bucket(signed_depth: f32, far: f32, buckets: usize, pass: QueuePass) -> Result<u32, SceneError> {
    if !signed_depth.is_finite() || !far.is_finite() || far <= 0.0 || buckets == 0 || buckets > MAX_BUCKETS {
        return Err(contract("source queue has invalid signed depth, far plane, or bucket count".into()));
    }
    let width = far / buckets as f32;
    if !width.is_finite() || width <= 0.0 {
        return Err(contract("source queue far/bucket width is invalid".into()));
    }
    let raw = match pass {
        QueuePass::Primary => (-signed_depth / width).trunc(),
        QueuePass::Secondary => (signed_depth / width).trunc() + buckets as f32,
    };
    let maximum = buckets - 1;
    if !raw.is_finite() || raw < i64::MIN as f32 || raw > i64::MAX as f32 {
        return Err(contract("source queue depth bucket does not fit signed integer range".into()));
    }
    Ok((raw as i64).clamp(0, maximum as i64) as u32)
}

pub(crate) fn sequence_list(raw: &str, context: &str) -> Result<Vec<u64>, SceneError> {
    if raw.is_empty() {
        return Err(contract(format!("{context}: expected a non-empty sequence list")));
    }
    raw.split(',').map(|word| parse_value(word, context)).collect()
}

/// Largest value of an 8-bit colour channel.
const CHANNEL_MAX: f32 = 255.0;

pub(crate) fn argb_rgba(color: u32) -> [f32; 4] {
    [
        ((color >> 16) & 0xff) as f32 / CHANNEL_MAX,
        ((color >> 8) & 0xff) as f32 / CHANNEL_MAX,
        (color & 0xff) as f32 / CHANNEL_MAX,
        ((color >> 24) & 0xff) as f32 / CHANNEL_MAX,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_row_shrunk_to_nothing_on_every_axis_is_left_undrawn() {
        let scaled = |x: f32, y: f32, z: f32| -> Mat4 {
            [x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 0.0, z, 0.0, 500.0, 60.0, 7.0, 1.0]
        };
        assert!(collapsed(40.0, &scaled(0.0004, 0.0004, 0.0004)), "parked under a parked parent");
        assert!(!collapsed(40.0, &scaled(0.02, 0.02, 0.02)), "small but visible");
        assert!(!collapsed(40.0, &scaled(1.0, 0.0004, 0.0004)), "a thin line still draws");
        assert!(!collapsed(4000.0, &scaled(0.001, 0.001, 0.001)), "a model in small units is not nothing");
    }
}
