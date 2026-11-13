use openosaka_scene::scene::{PreparedDraw, PreparedScene, ShaderFamily, VertexSource};

use crate::{
    RenderError,
    pipelines::{TRIANGLE_LIST, draw_layout},
    resources::{GeometryBuffers, draw_buffers},
};

const SOURCE_STRIP: u32 = 5;
/// Bytes per source index: the `u16` index format.
const INDEX_BYTES: usize = 2;

pub(crate) fn validate_draw(
    scene: &PreparedScene<'_, '_>,
    draw: &PreparedDraw<'_, '_>,
    texture_count: usize,
    geometry_buffers: &[Vec<Option<GeometryBuffers>>],
    generated: &Option<GeometryBuffers>,
) -> Result<(), RenderError> {
    if draw.matrix_register_base != draw.shader_family.matrix_register_base() {
        return Err(RenderError(format!(
            "draw {} matrix register block does not match source shader family",
            draw.queue_sequence
        )));
    }
    let span = match draw.primitive_type {
        SOURCE_STRIP => draw.primitive_count.checked_add(2),
        TRIANGLE_LIST => draw.primitive_count.checked_mul(3),
        _ => None,
    };
    if span != Some(draw.index_count)
        || draw.vertex_count == 0
        || draw.first_index != 0
        || draw.index_count < 3
        || draw.geometry.index_count != draw.index_count
        || draw.geometry.index_bytes.len() != draw.index_count as usize * INDEX_BYTES
    {
        return Err(RenderError(format!("draw {} has an inconsistent source triangle span", draw.queue_sequence)));
    }
    if draw.texture_frame_id >= texture_count {
        return Err(RenderError(format!(
            "draw {} has unresolved texture frame {}",
            draw.queue_sequence, draw.texture_frame_id
        )));
    }
    if draw.light_index >= scene.lights.len() {
        return Err(RenderError(format!(
            "draw {} references missing source light {}",
            draw.queue_sequence, draw.light_index
        )));
    }
    if scene.palette_rows.get(draw.palette_rows.clone()).is_none() {
        return Err(RenderError(format!("draw {} palette range is outside prepared scene", draw.queue_sequence)));
    }
    if draw.shader_family == ShaderFamily::Dynamic && draw.matrix_rows != scene.pv_rows {
        return Err(RenderError(format!("draw {} dynamic c4 rows do not match generated PV", draw.queue_sequence)));
    }
    if let Some(why) = skin_rows_error(
        draw.shader_family,
        draw.light_index,
        &draw.matrix_rows,
        &scene.projection_rows,
        scene.overlay.as_ref().map(|overlay| &overlay.projection_rows),
    ) {
        return Err(RenderError(format!("draw {} {why}", draw.queue_sequence)));
    }
    if (draw.shader_family == ShaderFamily::Dynamic) != (draw.vertex_source == VertexSource::DynamicCloth) {
        return Err(RenderError(format!(
            "draw {} dynamic shader/cloth source binding is inconsistent",
            draw.queue_sequence
        )));
    }
    if draw.vertex_source == VertexSource::DynamicCloth && draw.cloth_index.is_none()
        || draw.vertex_source == VertexSource::Model && draw.cloth_index.is_some()
    {
        return Err(RenderError(format!(
            "draw {} has an inconsistent dynamic cloth solver reference",
            draw.queue_sequence
        )));
    }
    let geometry = draw_buffers(generated, geometry_buffers, draw)
        .ok_or_else(|| RenderError(format!("draw {} has no uploaded source geometry", draw.queue_sequence)))?;
    let index_buffer = &geometry.index;
    if draw.vertex_count != geometry.vertex_count
        || geometry.stride != draw_layout(draw).0
        || index_buffer.count != draw.geometry.index_count
    {
        return Err(RenderError(format!(
            "draw {} source stream counts/layout disagree with uploaded GPU buffers (draw vertices {}, buffer vertices {}, draw indices {}, buffer indices {}, draw stride {}, buffer stride {}, generated {})",
            draw.queue_sequence,
            draw.vertex_count,
            geometry.vertex_count,
            draw.geometry.index_count,
            index_buffer.count,
            draw_layout(draw).0,
            geometry.stride,
            draw.generated
        )));
    }
    if draw.vertex_source == VertexSource::DynamicCloth {
        let cloth_index = draw
            .cloth_index
            .ok_or_else(|| RenderError(format!("draw {} has no dynamic cloth solver index", draw.queue_sequence)))?;
        let cloth = scene.cloths.get(cloth_index).ok_or_else(|| {
            RenderError(format!("draw {} references an absent prepared dynamic cloth solver", draw.queue_sequence))
        })?;
        let expected_bytes =
            usize::try_from(geometry.vertex_count).ok().and_then(|count| count.checked_mul(geometry.stride));
        // CONFIRMED source layouts: type6 mask 0x0cc3/56 and type7 mask 0x0dc3/60.
        let source_layout = matches!(
            (draw.material.source_type, draw.geometry.mask, draw.geometry.stride),
            (6, 0x0cc3, 56) | (7, 0x0dc3, 60)
        );
        if !source_layout || expected_bytes != Some(cloth.output_vertices().len()) {
            return Err(RenderError(format!(
                "draw {} dynamic source geometry does not match its generated cloth stream",
                draw.queue_sequence
            )));
        }
    }
    Ok(())
}

type Rows = [[f32; 4]; 4];

/// Why a skin draw's c8 rows disagree with the projection it draws under, if they do. An overlay skin (the shop's
/// BODYBLADE pieces on light 2, an accessory piece on light 1) carries the overlay's orthographic projection; every
/// other skin carries the main camera's.
fn skin_rows_error(
    family: ShaderFamily,
    light_index: usize,
    rows: &Rows,
    projection: &Rows,
    overlay_projection: Option<&Rows>,
) -> Option<&'static str> {
    match family {
        // The whole check sits in the arm body, not its guard: a matching overlay skin must not fall through to the
        // perspective comparison below.
        ShaderFamily::Skin3 if light_index == 2 || overlay_projection == Some(rows) => overlay_projection
            .is_none_or(|overlay| rows != overlay)
            .then_some("overlay skin c8 rows do not match its orthographic projection"),
        ShaderFamily::Skin4 | ShaderFamily::Skin3 | ShaderFamily::Skin2 if rows != projection => {
            Some("skin c8 rows do not match generated projection")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERSPECTIVE: Rows = [[1.0; 4]; 4];
    const ORTHOGRAPHIC: Rows = [[2.0; 4]; 4];
    const OVERLAY_MESSAGE: &str = "overlay skin c8 rows do not match its orthographic projection";
    const SKIN_MESSAGE: &str = "skin c8 rows do not match generated projection";

    fn check(family: ShaderFamily, light_index: usize, rows: &Rows, overlay: bool) -> Option<&'static str> {
        skin_rows_error(family, light_index, rows, &PERSPECTIVE, overlay.then_some(&ORTHOGRAPHIC))
    }

    #[test]
    fn an_overlay_skin_with_the_overlay_projection_is_accepted() {
        assert_eq!(check(ShaderFamily::Skin3, 2, &ORTHOGRAPHIC, true), None);
    }

    #[test]
    fn an_overlay_skin_with_perspective_rows_or_without_an_overlay_is_rejected() {
        assert_eq!(check(ShaderFamily::Skin3, 2, &PERSPECTIVE, true), Some(OVERLAY_MESSAGE));
        assert_eq!(check(ShaderFamily::Skin3, 2, &ORTHOGRAPHIC, false), Some(OVERLAY_MESSAGE));
    }

    #[test]
    fn a_scene_skin_takes_the_perspective_projection() {
        assert_eq!(check(ShaderFamily::Skin3, 0, &PERSPECTIVE, true), None);
        for family in [ShaderFamily::Skin2, ShaderFamily::Skin4] {
            for overlay in [true, false] {
                assert_eq!(check(family, 0, &ORTHOGRAPHIC, overlay), Some(SKIN_MESSAGE), "{family:?}");
                assert_eq!(check(family, 2, &ORTHOGRAPHIC, overlay), Some(SKIN_MESSAGE), "{family:?}");
            }
        }
        assert_eq!(check(ShaderFamily::Skin3, 0, &ORTHOGRAPHIC, false), Some(SKIN_MESSAGE));
        assert_eq!(check(ShaderFamily::Skin3, 1, &ORTHOGRAPHIC, false), Some(SKIN_MESSAGE));
    }

    #[test]
    fn an_overlay_skin_on_the_overlay_light_is_accepted_with_its_projection() {
        assert_eq!(check(ShaderFamily::Skin3, 1, &ORTHOGRAPHIC, true), None);
    }

    #[test]
    fn other_families_are_not_checked_here() {
        assert_eq!(check(ShaderFamily::OverlayStatic, 1, &ORTHOGRAPHIC, true), None);
    }
}
