//! The overlay draws: the textures and UV channels of the shop models, one prepared draw per submesh and the generated
//! speech balloon.
use super::stage::object_light;
use super::{
    BALLOON_VERTEX_BYTES, GeneratedModel, IDENTITY_UV, Mat4, PRIMITIVE_TRIANGLE_STRIP, PreparedDraw,
    QueuePass, SceneAssets, SceneError, ShaderFamily, UV_BYTES, VertexSource, math, primitive, shader_rows,
};
use crate::Catalog;
use crate::animation::{TEXTURE_CHANNEL_COMPONENTS, TEXTURE_CHANNEL_FIRST_COMPONENT};
use crate::error::contract;
use openosaka_content::contract::ShopShader;
use std::sync::LazyLock;

/// Per-target UV channels (`TVAnimateTexture`), written into `channels` (emptied first): `(texture name, [tu, tv, rw, su,
/// sv])`, the controls at components 15..19. Targets without a channel keep `[0, 0, 0, 1, 1]`.
pub(super) fn uv_channels_into<'s>(samples: &[(&'s str, u32, f32)], channels: &mut Vec<(&'s str, [f32; 5])>) {
    channels.clear();
    for &(target, component, value) in samples {
        let Some(index) =
            component.checked_sub(TEXTURE_CHANNEL_FIRST_COMPONENT).filter(|index| *index < TEXTURE_CHANNEL_COMPONENTS)
        else {
            continue;
        };
        let slot = match channels.iter().position(|(name, _)| *name == target) {
            Some(slot) => slot,
            None => {
                channels.push((target, [0.0, 0.0, 0.0, 1.0, 1.0]));
                channels.len() - 1
            }
        };
        channels[slot].1[index as usize] = value;
    }
}

/// `c91..c92` for a texture: `M = S*R(rw)`, translation `(tu, tv) + c - M*c` about `c = (0.5, 0.5)`.
/// Matches the captured `shopping_table` rotation (cos, sin) and the scroll translations; the scale
/// convention for `su`/`sv` is unverified (all captured values are 1).
fn texture_affine(channels: &[(&str, [f32; 5])], name: Option<&str>) -> [[f32; 4]; 2] {
    let Some(name) = name else { return IDENTITY_UV };
    let Some((_, [tu, tv, rw, su, sv])) = channels.iter().find(|(target, _)| *target == name) else {
        return IDENTITY_UV;
    };
    let (sin, cos) = rw.sin_cos();
    let (m00, m01) = (su * cos, -su * sin);
    let (m10, m11) = (sv * sin, sv * cos);
    let tx = tu + 0.5 - (m00 * 0.5 + m01 * 0.5);
    let ty = tv + 0.5 - (m10 * 0.5 + m11 * 0.5);
    [[m00, m01, 0.0, tx], [m10, m11, 0.0, ty]]
}

/// Texture index and name for a loaded overlay texture (the shop's and the ending's).
pub(crate) fn texture_index<'a>(assets: &'a SceneAssets, name: &str) -> Result<(&'a str, usize), SceneError> {
    assets
        .texture_name_indices
        .get(name)
        .map(|&index| (assets.textures[index].name.as_str(), index))
        .ok_or_else(|| contract(format!("overlay texture {name} was not preloaded")))
}

/// Texture name and frame id for an overlay material, unless `override_name` replaces it.
fn overlay_texture<'source>(
    assets: &'source SceneAssets,
    asset: usize,
    material_index: usize,
    override_name: Option<&str>,
) -> Result<(Option<&'source str>, usize), SceneError> {
    if let Some(name) = override_name {
        let (name, index) = texture_index(assets, name)?;
        return Ok((Some(name), index));
    }
    match assets.material_texture_resource(asset, material_index)? {
        None => {
            let (_, white) = texture_index(assets, "WHITETEX")?;
            Ok((None, white))
        }
        Some((resource_asset, resource_index)) => {
            let resource = &assets.assets[resource_asset].resources[resource_index];
            let [frame] = resource.frames.as_slice() else {
                return Err(contract(format!(
                    "shop overlay texture {} has {} frames; a single frame is required",
                    resource.name,
                    resource.frames.len()
                )));
            };
            Ok((Some(resource.name.as_str()), *frame))
        }
    }
}

/// Immutable constructor/source copy of `TvBalloonGeometry` (`00425062`): one black triangle with
/// constructor vertices `(0,0,-100)`, `(0,2400,-100)`, `(4800,500,-100)` with no HGM source.
/// The live vertex-2 XY snapshot is applied only at upload; material colour is black through `c78`.
static BALLOON: LazyLock<GeneratedModel> = LazyLock::new(|| {
    let mut vertices = Vec::with_capacity(BALLOON_VERTEX_BYTES);
    for position in [[0.0f32, 0.0, -100.0], [0.0, 2400.0, -100.0], [4800.0, 500.0, -100.0]] {
        for value in position {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
        vertices.extend_from_slice(&[0u8; UV_BYTES]);
    }
    GeneratedModel::new(
        "TvBalloonShape",
        "TvBalloonGeometry",
        "TvBalloonMaterial",
        [0.0, 0.0, 0.0, 1.0],
        vertices,
        &[0, 1, 2],
    )
});

/// Builds the balloon model now, when the shop scene is made, rather than at the first shop frame.
pub(super) fn load_balloon() {
    LazyLock::force(&BALLOON);
}

/// Pushes one HGM mesh's submeshes under `world` (one draw each).
#[expect(
    clippy::too_many_arguments,
    reason = "one draw is described by asset, mesh, transforms, texture and channels; a struct would only move the list"
)]
pub(crate) fn push_mesh_draws<'source>(
    catalog: &Catalog<'_>,
    assets: &'source SceneAssets,
    asset: usize,
    mesh: usize,
    node_name: &'source str,
    world: Mat4,
    view: &Mat4,
    projection: &Mat4,
    texture: Option<&str>,
    channels: &[(&str, [f32; 5])],
    depth_write: bool,
    draws: &mut Vec<PreparedDraw<'source, 'source>>,
) -> Result<(), SceneError> {
    let asset_data = &assets.assets[asset];
    let model = &asset_data.model;
    let mesh_data = &model.meshes[mesh];
    let matrix = math::multiply(&math::multiply(&world, view), projection);
    let constants = catalog.overlay_constants();
    let object_light_position = object_light(&constants, &world)?;
    for (submesh_index, submesh) in mesh_data.submeshes.iter().enumerate() {
        let geometry = &model.geometries[submesh.geometry_index];
        let material = &model.materials[submesh.material_index];
        let shader_family = match ShopShader::of(geometry, material) {
            Some(ShopShader::Static) => ShaderFamily::OverlayStatic,
            Some(ShopShader::Room) => ShaderFamily::OverlayRoom,
            Some(ShopShader::Skin) => ShaderFamily::Skin3,
            None => {
                return Err(contract(format!(
                    "{}/{}: shop overlay geometry stride {} has no captured shader family",
                    asset_data.name, geometry.name, geometry.stride
                )));
            }
        };
        let (primitive_type, primitive_count) = primitive(geometry)?;
        let (texture_resource_name, texture_frame_id) =
            overlay_texture(assets, asset, submesh.material_index, texture)?;
        let uv_rows = texture_affine(channels, texture_resource_name);
        draws.push(PreparedDraw {
            queue_sequence: draws.len() as u64,
            blend_queue_id: None,
            material_sequence: 0,
            context_slot: 0,
            pass: if depth_write { QueuePass::Primary } else { QueuePass::Secondary },
            bucket: 0,
            source_mesh_name: &mesh_data.name,
            source_transform_name: node_name,
            asset_index: asset,
            mesh_index: mesh,
            submesh_index,
            geometry_index: submesh.geometry_index,
            material_index: submesh.material_index,
            mesh: mesh_data,
            submesh,
            geometry,
            material,
            primitive_type,
            first_index: 0,
            index_count: geometry.index_count,
            vertex_count: geometry.vertex_count,
            primitive_count,
            vertex_source: VertexSource::Model,
            cloth_index: None,
            shader_family,
            depth_write,
            texture_resource_name,
            texture_frame: 0,
            texture_frame_id,
            matrix_register_base: shader_family.matrix_register_base(),
            matrix_rows: shader_rows(if shader_family == ShaderFamily::Skin3 { projection } else { &matrix }),
            perspective_projection: false,
            world,
            palette_rows: 0..0,
            material_rgba: material.rgba,
            material_extra: None,
            source_flags: [0; 3],
            ambient: constants.ambient,
            uv_rows,
            light_index: 1,
            object_light_position,
            generated: false,
            balloon_tip: None,
        });
    }
    Ok(())
}

/// The generated balloon draw under `world` (TV-root translation).
pub(super) fn push_balloon<'source>(
    catalog: &Catalog<'_>,
    assets: &'source SceneAssets,
    world: Mat4,
    view: &Mat4,
    projection: &Mat4,
    draws: &mut Vec<PreparedDraw<'source, 'source>>,
    tip: Option<[f32; 2]>,
) -> Result<(), SceneError> {
    let model = &*BALLOON;
    let constants = catalog.overlay_constants();
    let matrix = math::multiply(&math::multiply(&world, view), projection);
    let (_, white) = texture_index(assets, "WHITETEX")?;
    draws.push(PreparedDraw {
        queue_sequence: draws.len() as u64,
        blend_queue_id: None,
        material_sequence: 0,
        context_slot: 0,
        pass: QueuePass::Primary,
        bucket: 0,
        source_mesh_name: &model.mesh.name,
        source_transform_name: "TvBalloon",
        asset_index: usize::MAX,
        mesh_index: 0,
        submesh_index: 0,
        geometry_index: 0,
        material_index: 0,
        mesh: &model.mesh,
        submesh: &model.submesh,
        geometry: &model.geometry,
        material: &model.material,
        primitive_type: PRIMITIVE_TRIANGLE_STRIP,
        first_index: 0,
        index_count: model.geometry.index_count,
        vertex_count: 3,
        primitive_count: 1,
        vertex_source: VertexSource::Model,
        cloth_index: None,
        shader_family: ShaderFamily::OverlayFlat,
        depth_write: true,
        texture_resource_name: None,
        texture_frame: 0,
        texture_frame_id: white,
        matrix_register_base: 0,
        matrix_rows: shader_rows(&matrix),
        perspective_projection: false,
        world,
        palette_rows: 0..0,
        material_rgba: model.material.rgba,
        material_extra: None,
        source_flags: [0; 3],
        ambient: constants.ambient,
        uv_rows: IDENTITY_UV,
        light_index: 1,
        object_light_position: object_light(&constants, &world)?,
        generated: true,
        balloon_tip: tip,
    });
    Ok(())
}
