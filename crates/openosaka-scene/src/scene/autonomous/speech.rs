//! The speech balloon of a mod's script: one textured quad over the actor's head, drawn under the overlay camera after
//! everything else. Its picture is the speech's image, or the balloon the renderer writes its lines in. Not in the
//! original.

use crate::SceneError;
use crate::camera::CameraMatrices;
use crate::overlay::shop::{OverlayCamera, UNITS_PER_PIXEL, overlay_projection, overlay_view};
use crate::scene::{
    AutonomousScene, BlendQueueId, GENERATED_VERTEX_STRIDE, GeneratedModel, PreparedDraw, SpeechAnchor, VertexSource,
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

/// The balloon that shows.
#[derive(Clone, Copy)]
pub(crate) struct SpeechState {
    /// Index of its speech in `SceneAssets::speeches`.
    speech: usize,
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
    /// Shows the balloon of the speech `name` over the actor from the next prepared frame, laid out on a UI canvas of
    /// `viewport` pixels; `None` shows none.
    ///
    /// # Errors
    /// The scene did not load `name`: it is no speech of the rules.
    pub fn set_speech(&mut self, name: Option<&str>, viewport: (u32, u32)) -> Result<(), SceneError> {
        self.speech = match name {
            None => None,
            Some(name) => {
                let speech = self
                    .assets
                    .speeches
                    .iter()
                    .position(|speech| speech.name == name)
                    .ok_or_else(|| SceneError::Contract(format!("speech {name} is not loaded")))?;
                LazyLock::force(&QUAD);
                Some(SpeechState { speech, viewport })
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
        let assets = self.assets;
        let shown = &assets.speeches[speech.speech];
        let anchor = SpeechAnchor { point: [x, y], size: shown.size };
        let world = world(&anchor, speech.viewport);
        let matrix = math::multiply(&math::multiply(&world, &overlay_view()), &overlay_projection(speech.viewport));
        // An image goes by its texture's name, a composed balloon by its speech's.
        let resource = assets.textures.get(shown.frame).map_or(&shown.name, |texture| &texture.name);
        let draw = PreparedDraw {
            blend_queue_id: Some(BlendQueueId::Speech(shown.frame)),
            vertex_source: VertexSource::Speech,
            texture_resource_name: Some(resource),
            ..QUAD.draw("speech", world, &matrix, shown.frame)
        };
        Ok(Some(SpeechDraw { draw, anchor, viewport: speech.viewport, camera: OverlayCamera::of(speech.viewport) }))
    }
}
