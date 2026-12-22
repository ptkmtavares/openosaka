//! The speech balloon of a mod's script: one textured quad over the actor's head, drawn under the overlay camera after
//! everything else. Not in the original.

use crate::SceneError;
use crate::camera::CameraMatrices;
use crate::overlay::shop::{OverlayCamera, UNITS_PER_PIXEL, overlay_projection, overlay_view};
use crate::scene::{
    AutonomousScene, BlendQueueId, GENERATED_VERTEX_STRIDE, GeneratedModel, PRIMITIVE_TRIANGLE_STRIP, PreparedDraw,
    QueuePass, ShaderFamily, SpeechAnchor, VertexSource, shader_rows,
};
use openosaka_core::math::{self, Mat4};
use std::sync::LazyLock;

/// How far above her head joint the bottom of the balloon stands, in room units; her head ends about this far above it.
const HEAD_CLEARANCE: f32 = 45.0;
/// Z of the balloon in the overlay's space: nearer than every part of the shop's overlay.
const DEPTH: f32 = 40_000.0;

/// A quad of width and height one that stands on the middle of its bottom edge: a four-vertex strip, position and UV.
static QUAD: LazyLock<GeneratedModel> = LazyLock::new(|| {
    let mut vertices = Vec::with_capacity(4 * GENERATED_VERTEX_STRIDE as usize);
    for value in [
        [-0.5f32, 1.0, 0.0, 0.0, 0.0],
        [-0.5, 0.0, 0.0, 0.0, 1.0],
        [0.5, 1.0, 0.0, 1.0, 0.0],
        [0.5, 0.0, 0.0, 1.0, 1.0],
    ]
    .into_iter()
    .flatten()
    {
        vertices.extend_from_slice(&value.to_le_bytes());
    }
    GeneratedModel::new("speechShape", "speechGeometry", "speechShader", [1.0; 4], vertices, &[0, 1, 2, 3])
});

/// The balloon's place on a canvas of `viewport` UI pixels, kept whole on the canvas and on whole pixels.
pub(in crate::scene) fn world(anchor: &SpeechAnchor, viewport: (u32, u32)) -> Mat4 {
    let half = [viewport.0 as f32 * 0.5, viewport.1 as f32 * 0.5];
    let [width, height] = anchor.size;
    // The left and bottom edges, in pixels from the middle of the canvas, y up.
    let left = (anchor.point[0] * half[0] - width * 0.5).min(half[0] - width).max(-half[0]).round();
    let bottom = (anchor.point[1] * half[1]).min(half[1] - height).max(-half[1]).round();
    let mut world = math::IDENTITY;
    (world[0], world[5]) = (width * UNITS_PER_PIXEL, height * UNITS_PER_PIXEL);
    world[12] = (left + width * 0.5) * UNITS_PER_PIXEL;
    world[13] = bottom * UNITS_PER_PIXEL;
    world[14] = DEPTH;
    world
}

/// The overlay camera of a canvas of `viewport` UI pixels.
fn camera(viewport: (u32, u32)) -> OverlayCamera {
    let projection = overlay_projection(viewport);
    OverlayCamera {
        pv_rows: shader_rows(&math::multiply(&overlay_view(), &projection)),
        projection_rows: shader_rows(&projection),
    }
}

/// The balloon that shows.
#[derive(Clone, Copy)]
pub(crate) struct SpeechState<'source> {
    /// Catalog name of its texture.
    name: &'source str,
    /// Index of the texture in `SceneAssets::textures`.
    frame: usize,
    /// The UI canvas it is laid out on.
    viewport: (u32, u32),
}

/// What [`AutonomousScene::speech_draw`] adds to a frame.
pub(crate) struct SpeechDraw<'source> {
    pub(crate) draw: PreparedDraw<'source, 'source>,
    pub(crate) anchor: SpeechAnchor,
    pub(crate) viewport: (u32, u32),
    pub(crate) camera: OverlayCamera,
}

impl<'source> AutonomousScene<'source> {
    /// Shows the speech balloon of the catalog texture `texture` over the actor from the next prepared frame, laid out
    /// on a UI canvas of `viewport` pixels; `None` shows none.
    ///
    /// # Errors
    /// The scene did not load `texture`: it is no speech of the rules.
    pub fn set_speech(&mut self, texture: Option<&str>, viewport: (u32, u32)) -> Result<(), SceneError> {
        self.speech = match texture {
            None => None,
            Some(texture) => {
                let (name, &frame) = self
                    .assets
                    .texture_name_indices
                    .get_key_value(texture)
                    .ok_or_else(|| SceneError::Contract(format!("speech texture {texture} is not loaded")))?;
                LazyLock::force(&QUAD);
                Some(SpeechState { name, frame, viewport })
            }
        };
        Ok(())
    }

    /// The balloon's draw, where it stands, the UI canvas it is on and that canvas's camera; `None` while none shows
    /// or she is not drawn.
    pub(crate) fn speech_draw(&mut self, main: &CameraMatrices) -> Result<Option<SpeechDraw<'source>>, SceneError> {
        let Some(speech) = self.speech else { return Ok(None) };
        let head = self.hair_state.head;
        if !self.pose.render_enabled(head)? {
            return Ok(None);
        }
        let joint = self.pose.global_at(head, self.epoch)?;
        let above = [joint[12], joint[13] + HEAD_CLEARANCE, joint[14]];
        let [x, y, _] = math::transform_position(above, &math::multiply(&main.view, &main.projection));
        let image = &self.assets.textures[speech.frame].image;
        let anchor = SpeechAnchor { point: [x, y], size: [image.width as f32, image.height as f32] };
        let world = world(&anchor, speech.viewport);
        let matrix = math::multiply(&math::multiply(&world, &overlay_view()), &overlay_projection(speech.viewport));
        let model = &*QUAD;
        let draw = PreparedDraw {
            queue_sequence: 0,
            blend_queue_id: Some(BlendQueueId::Speech(speech.frame)),
            material_sequence: 0,
            context_slot: 0,
            pass: QueuePass::Secondary,
            bucket: 0,
            source_mesh_name: &model.mesh.name,
            source_transform_name: "speech",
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
            vertex_count: model.geometry.vertex_count,
            primitive_count: model.geometry.vertex_count - 2,
            vertex_source: VertexSource::Speech,
            cloth_index: None,
            shader_family: ShaderFamily::OverlayFlat,
            depth_write: false,
            texture_resource_name: Some(speech.name),
            texture_frame: 0,
            texture_frame_id: speech.frame,
            matrix_register_base: 0,
            matrix_rows: shader_rows(&matrix),
            perspective_projection: false,
            world,
            palette_rows: 0..0,
            material_rgba: model.material.rgba,
            material_extra: None,
            source_flags: [0; 3],
            ambient: [0.0; 4],
            uv_rows: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]],
            light_index: 0,
            object_light_position: [0.0; 4],
            generated: false,
            balloon_tip: None,
        };
        Ok(Some(SpeechDraw { draw, anchor, viewport: speech.viewport, camera: camera(speech.viewport) }))
    }
}
