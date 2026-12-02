//! Ending scene draws (`engine+0x230`, G5): the end-roll credits and the black mask in the indicator
//! pass, and the smoke particles in the main pass during Init and FadeOut. The gates, mask alpha, roll cursor and
//! particles come from the simulation (`openosaka_sim::ending`); the runtime converts them to
//! [`EndingOverlay`](crate::overlay::ending::EndingOverlay).

use super::shop as tv_overlay;
use crate::scene::{
    AutonomousScene, CachedClip, CameraMatrices, ClipGroup, GENERATED_VERTEX_STRIDE, GeneratedModel, Mat4,
    OverlayCamera, PRIMITIVE_TRIANGLE_STRIP, PoseState, PreparedDraw, PreparedScene, QueuePass, SOURCE_EPSILON,
    SceneAssets, SceneError, ShaderFamily, TextureLoader, UV_BYTES, Vec3, VertexSource, contract, depth_bucket, math,
    shader_rows,
};
use std::sync::LazyLock;

/// Models of the ending scene: `model/model03.bin` members `ENDROLL` and `SMOKE`.
pub const ENDING_MODELS: &[&str] = &["ENDROLL", "SMOKE"];
/// Initial capacity of the scratch that holds the `ENDROLL` group's material transparency samples (a size hint only).
const ROLL_TRANSPARENCY_HINT: usize = 14;
/// Smoke puffs the ending presents at most: the particle array of the ending in `openosaka_sim` (`PARTICLES`). Each puff
/// draws the smoke model once.
const SMOKE_PUFFS: usize = 64;
const ROLL_MODEL: &str = "ENDROLL";
const SMOKE_MODEL: &str = "SMOKE";
pub(crate) const ROLL_GROUP: &str = "endRoll";
/// End images that replace the HGM's `dummy_end_*` resources at scene creation (`00469cb0`).
const END_TEXTURES: [&str; 4] = ["END_CONGRATULATIONS", "END_GRADATION", "END_STAFF1", "END_STAFF2"];
/// Credits root scale: `window height * 0.2083333` in x and y, `500` in z (EndRoll.update).
const CREDITS_SCALE_PER_PIXEL: f32 = 0.2083333;
const CREDITS_DEPTH: f32 = 500.0;
/// Indicator queue (`00452f2b` / `00470a66`), shared by the credits and mask.
const INDICATOR_FAR: f32 = 100_000.0;
const INDICATOR_BUCKETS: usize = 1024;
/// Mask quad (`endingMaskGeometry`): `(±80000, ±60000, -1000)`, UV `(0, 0)`.
const MASK_HALF_WIDTH: f32 = 80_000.0;
const MASK_HALF_HEIGHT: f32 = 60_000.0;
const MASK_DEPTH: f32 = -1000.0;
/// Vertices of the mask quad (a strip of two triangles).
const MASK_VERTICES: usize = 4;
/// Node name of the generated mask draw.
const MASK_NODE: &str = "endingMask";
/// The credit material whose `byte[+0x60]` transparent marker is set from the start (live census: only the two
/// `gradUpperShape`/`gradBottomShape` nodes; LIKELY written by `0041b4f0` through `00469cb0`).
const STATIC_TRANSPARENT_MATERIAL: &str = "gradation";

/// End image bound to a credits material by name (the 13-material table of `00469cb0`).
/// Materials not listed keep their HGM resource (`black` stays untextured).
pub(crate) fn end_texture(material: &str) -> Option<&'static str> {
    Some(match material {
        "gradation" => "END_GRADATION",
        "congraturations" | "congraturationsB1" | "congraturationsB2" | "TITLE" | "TITLE_Blur" | "LOGO_MOTO"
        | "LOGO_Blur1" => "END_CONGRATULATIONS",
        "project1" | "STAFFA" => "END_STAFF1",
        "STAFFB" | "aeeYouNextTime" | "URL1" => "END_STAFF2",
        _ => return None,
    })
}

/// Loads the four end images (`model/texture03.bin`, the textures the credits materials rebind to).
pub(crate) fn load_end_textures(textures: &mut TextureLoader<'_, '_>) -> Result<(), SceneError> {
    for name in END_TEXTURES {
        textures.load(name)?;
    }
    Ok(())
}

/// One smoke particle as drawn this pass: the mesh values of its last update (`+0x54`, `+0x58`) and
/// its material alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmokePuff {
    /// Particle position, written into the translation of the smoke node (the puff is billboarded toward the eye).
    pub translation: [f32; 3],
    /// Mesh size (`+0x58`).
    pub size: f32,
    /// Mesh rotation in radians (`+0x54`).
    pub angle: f32,
    /// Material alpha of the particle (1 opaque).
    pub alpha: f32,
}

/// Ending scene state for one engine pass. `smoke` is empty outside Init and FadeOut.
#[derive(Clone, Debug, PartialEq)]
pub struct EndingOverlay {
    /// Client viewport in pixels, width then height.
    pub viewport: (u32, u32),
    /// Presentation gates: `root` is the indicator root `E`, `credits` is `X`, `mask` is `M`.
    pub root: bool,
    /// Credits gate (`X`): with `root`, the credits roll is drawn.
    pub credits: bool,
    /// Mask gate (`M`): with `root`, the full-screen mask is drawn with `mask_alpha`.
    pub mask: bool,
    /// Mask colour alpha (0 transparent, 1 black).
    pub mask_alpha: f32,
    /// Cursor of the material state sampled when this pass is submitted; only its integer part is used.
    pub roll_cursor: Option<f32>,
    /// Cursor used for transform records captured after callback one of the engine pass.
    pub roll_pose_cursor: Option<f32>,
    /// Smoke particles in update order.
    pub smoke: Vec<SmokePuff>,
}

/// Ending scene assets and clip (`ENDROLL` model, `endRoll` group) bound to the scene pose.
pub(crate) struct EndingScene<'source> {
    roll_asset: usize,
    smoke_asset: usize,
    roll: CachedClip<'source>,
    overlay: Option<EndingOverlay>,
    /// The smoke buffer the next overlay takes while none is installed (see [`AutonomousScene::take_ending_smoke`]).
    smoke_spare: Vec<SmokePuff>,
    transparency_scratch: Vec<(&'source str, f32)>,
    /// `byte[+0x61]` of the credit materials: set when a draw applies them (`00469f80`, blend flag `+0x68`).
    credits_marked: bool,
    /// The pass being prepared enqueued the unmarked credit materials in the opaque bucket (`00470f50`); the opaque
    /// draw (`00472240`) applies them, setting the marker, and then skips them.
    credits_opaque: bool,
    /// The nodes and buffers the overlay's pass works with.
    pub(crate) work: EndingWorkspace<'source>,
}

/// What the ending's pass reads and refills at every pass: the mesh nodes of its models (fixed, found once) and the
/// draws it writes (emptied at the start of a pass, never freed), so that a pass allocates nothing once they have
/// grown. `main` goes after the room (main pass); `indicator` uses the overlay camera (indicator pass).
#[derive(Default)]
pub(crate) struct EndingWorkspace<'source> {
    roll_nodes: Vec<tv_overlay::MeshNode<'source>>,
    smoke_nodes: Vec<tv_overlay::MeshNode<'source>>,
    pub(crate) main: Vec<PreparedDraw<'source, 'source>>,
    pub(crate) indicator: Vec<PreparedDraw<'source, 'source>>,
}

/// Camera and stage of the ending's draws for one pass; the draws are in the scene's [`EndingWorkspace`].
pub(crate) struct EndingFrame {
    pub camera: OverlayCamera,
    /// The UI viewport the indicator draws were prepared for.
    pub viewport: (u32, u32),
    /// How many draws the main pass takes (`work.main`).
    pub main_len: usize,
}

/// The mask quad: a four-vertex strip for the two triangles of `endingMaskGeometry`, position and UV
/// (stride 20, the flat program of `TvBalloon`).
static MASK: LazyLock<GeneratedModel> = LazyLock::new(|| {
    let mut vertices = Vec::with_capacity(MASK_VERTICES * GENERATED_VERTEX_STRIDE as usize);
    for position in [
        [-MASK_HALF_WIDTH, MASK_HALF_HEIGHT, MASK_DEPTH],
        [-MASK_HALF_WIDTH, -MASK_HALF_HEIGHT, MASK_DEPTH],
        [MASK_HALF_WIDTH, MASK_HALF_HEIGHT, MASK_DEPTH],
        [MASK_HALF_WIDTH, -MASK_HALF_HEIGHT, MASK_DEPTH],
    ] {
        for value in position {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
        vertices.extend_from_slice(&[0u8; UV_BYTES]);
    }
    GeneratedModel::new("endingMaskShape", "endingMaskGeometry", "endingMaskShader", [0.0; 4], vertices, &[0, 1, 2, 3])
});

impl<'source> EndingScene<'source> {
    pub(crate) fn new(
        assets: &'source SceneAssets,
        pose: &PoseState<'source>,
        clip: &'source ClipGroup,
    ) -> Result<Self, SceneError> {
        let asset = |name: &str| {
            assets
                .assets
                .iter()
                .position(|asset| asset.name == name)
                .ok_or_else(|| contract(format!("ending scene requires model {name}")))
        };
        let roll_asset = asset(ROLL_MODEL)?;
        let smoke_asset = asset(SMOKE_MODEL)?;
        // The main pass draws every puff with the whole smoke model at most; the indicator pass the credits' meshes and the
        // mask.
        let work = EndingWorkspace {
            roll_nodes: tv_overlay::mesh_nodes(assets, roll_asset),
            smoke_nodes: tv_overlay::mesh_nodes(assets, smoke_asset),
            main: Vec::with_capacity(SMOKE_PUFFS * assets.demand(smoke_asset).0),
            indicator: Vec::with_capacity(assets.demand(roll_asset).0 + 1),
        };
        LazyLock::force(&MASK);
        Ok(Self {
            roll_asset,
            smoke_asset,
            roll: CachedClip::new(clip, pose, roll_asset)?,
            overlay: None,
            smoke_spare: Vec::with_capacity(SMOKE_PUFFS),
            transparency_scratch: Vec::with_capacity(ROLL_TRANSPARENCY_HINT),
            credits_marked: false,
            credits_opaque: false,
            work,
        })
    }

    /// Engine pass start (callback one): the credit queue state of this pass. The credit nodes are traversed
    /// only while the root and credits gates are on; the first pass that does so finds every blend-flagged material
    /// unmarked.
    fn begin_pass(&mut self) {
        let queued = self.overlay.as_ref().is_some_and(|overlay| overlay.root && overlay.credits);
        self.credits_opaque = queued && !self.credits_marked;
        self.credits_marked |= queued;
    }

    fn refresh_alpha(
        &mut self,
        draws: &mut [PreparedDraw<'_, 'source>],
        cursor: Option<f32>,
    ) -> Result<(), SceneError> {
        let Some(cursor) = cursor else { return Ok(()) };
        self.roll.material_transparency_into(ROLL_GROUP, cursor.trunc(), &mut self.transparency_scratch)?;
        for draw in draws.iter_mut().filter(|draw| draw.asset_index == self.roll_asset) {
            if let Some(&(_, transparency)) =
                self.transparency_scratch.iter().find(|(material, _)| *material == draw.material.name)
            {
                draw.material_rgba[3] = 1.0 - transparency;
            }
        }
        Ok(())
    }
}

/// World matrix of one smoke puff, the billboard branch of the queue enqueue `00470f50` (mesh flag `+0x50`):
/// `S(size, size, 1) * Rz(angle) * B * L` in the row-vector convention. `L` is the smoke node's world matrix whose
/// translation components were written with the particle position (`00457540`); `B` is the shortest-arc rotation
/// (`00462200`: quaternion `(a x d, 1 + a . d) / sqrt(2 (1 + a . d))`) taking `a = (0, 0, 1)` to the unit vector `d`
/// from the puff to the camera eye, which is the translation row of the inverse view (`00471420` through `00462060`).
/// Every step rounds to f32 (x87 control word `007f`); products are `D3DXMatrixMultiply`. `Rz` is the x87 body of
/// `D3DXMatrixRotationZ` (`00476eef`): `FSINCOS` of the f32 angle with both results stored as f32, which is the f64
/// sine and cosine rounded to f32 (the packed SDK sincos of the Y and X rotations differs in the last bit). The
/// 64 captured world matrices of ending frame 102 fix the composition, see `tests` below.
fn puff_world(puff: &SmokePuff, node: &Mat4, eye: Vec3) -> Mat4 {
    let mut local = *node;
    local[12..15].copy_from_slice(&puff.translation);
    let toward_eye = math::normalize([eye[0] - local[12], eye[1] - local[13], eye[2] - local[14]], SOURCE_EPSILON);
    let billboard = shortest_arc_rotation([0.0, 0.0, 1.0], toward_eye);
    let (sin, cos) = f64::from(puff.angle).sin_cos();
    let (sin, cos) = (sin as f32, cos as f32);
    let mut spin = math::IDENTITY;
    (spin[0], spin[1], spin[4], spin[5]) = (cos, sin, -sin, cos);
    let mut scale = math::IDENTITY;
    (scale[0], scale[5]) = (puff.size, puff.size);
    let world = math::multiply(&billboard, &local);
    let world = math::multiply(&spin, &world);
    math::multiply(&scale, &world)
}

/// `00462200`: rotation matrix of the quaternion that takes unit vector `a` to unit vector `d` (operation order of
/// the x87 body; `D3DXMatrixRotationQuaternion` layout).
fn shortest_arc_rotation(a: Vec3, d: Vec3) -> Mat4 {
    let cross = [d[2] * a[1] - a[2] * d[1], a[2] * d[0] - d[2] * a[0], a[0] * d[1] - d[0] * a[1]];
    let dot = ((a[2] * d[2]) + (a[1] * d[1])) + (a[0] * d[0]);
    let sum = dot + 1.0;
    let root = (sum + sum).sqrt();
    let (x, y, z) = (cross[0] / root, cross[1] / root, cross[2] / root);
    let w = root * 0.5;
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (yx, zx, zy) = (y * x, z * x, z * y);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    let mut matrix = math::IDENTITY;
    matrix[0] = 1.0 - (yy + zz) * 2.0;
    matrix[1] = (yx + wz) * 2.0;
    matrix[2] = (zx - wy) * 2.0;
    matrix[4] = (yx - wz) * 2.0;
    matrix[5] = 1.0 - (xx + zz) * 2.0;
    matrix[6] = (wx + zy) * 2.0;
    matrix[8] = (wy + zx) * 2.0;
    matrix[9] = (zy - wx) * 2.0;
    matrix[10] = 1.0 - (xx + yy) * 2.0;
    matrix
}

/// Credits root matrix: `(h*0.2083333, h*0.2083333, 500)` scale (`X` instance).
pub(crate) fn credits_root(height: u32) -> Mat4 {
    let scale = height as f32 * CREDITS_SCALE_PER_PIXEL;
    [scale, 0.0, 0.0, 0.0, 0.0, scale, 0.0, 0.0, 0.0, 0.0, CREDITS_DEPTH, 0.0, 0.0, 0.0, 0.0, 1.0]
}

impl<'source> AutonomousScene<'source> {
    /// Installs the ending state for the next pass; `None` hides the ending (scene finished).
    pub fn set_ending(&mut self, overlay: Option<EndingOverlay>) -> Result<(), SceneError> {
        match (self.overlays.ending.as_mut(), overlay) {
            (Some(ending), overlay) => {
                if overlay.is_none() {
                    // The next ending scene creates fresh materials (marker clear).
                    ending.credits_marked = false;
                    ending.credits_opaque = false;
                    // The smoke buffer of the overlay that goes is the next overlay's.
                    if let Some(gone) = ending.overlay.take() {
                        ending.smoke_spare = gone.smoke;
                    }
                }
                ending.overlay = overlay;
                Ok(())
            }
            (None, None) => Ok(()),
            (None, Some(_)) => Err(contract("ending overlay requires the ENDROLL model and clip".into())),
        }
    }

    /// The installed ending overlay's smoke buffer, emptied, so the next overlay can refill its capacity; the buffer the
    /// ending keeps for it before one is installed.
    pub fn take_ending_smoke(&mut self) -> Vec<SmokePuff> {
        let Some(ending) = self.overlays.ending.as_mut() else { return Vec::new() };
        let mut smoke = match ending.overlay.as_mut() {
            Some(overlay) => std::mem::take(&mut overlay.smoke),
            None => std::mem::take(&mut ending.smoke_spare),
        };
        smoke.clear();
        smoke
    }

    /// Marks the engine pass start of the ending's credit queue state; called by [`Self::advance_pass`].
    pub(crate) fn begin_ending_pass(&mut self) {
        if let Some(ending) = self.overlays.ending.as_mut() {
            ending.begin_pass();
        }
    }

    /// Pass-end state of the ending's draws. Credit alphas come from the live materials at the draw. The mask
    /// is queued in the bucket of its transparent marker at callback one (`alpha != 1`, `00469cd0`) while the draw
    /// (`00472240` opaque, `004723a0` transparent) reads the marker again at the pass end, so a mask whose marker
    /// changed in between (`FadeOut.exit` sets alpha 1) is skipped; otherwise it takes the pass-end alpha.
    pub fn refresh_ending_alpha(&mut self, prepared: &mut PreparedScene<'_, 'source>) -> Result<(), SceneError> {
        let Some(ending) = self.overlays.ending.as_mut() else { return Ok(()) };
        let Some(overlay) = ending.overlay.as_ref() else { return Ok(()) };
        let (cursor, mask_alpha) = (overlay.roll_cursor, overlay.mask_alpha);
        ending.refresh_alpha(prepared.draws.make_mut(), cursor)?;
        if let Some(index) = prepared.draws.iter().position(|draw| draw.source_transform_name == MASK_NODE) {
            if (prepared.draws[index].material_rgba[3] != 1.0) == (mask_alpha != 1.0) {
                prepared.draws.make_mut()[index].material_rgba[3] = mask_alpha;
            } else {
                prepared.draws.make_mut().remove(index);
            }
        }
        Ok(())
    }

    /// Applies the `endRoll` pose at this pass's cursor (`00402170`, EndRoll).
    pub(crate) fn apply_ending_clip(&mut self) -> Result<(), SceneError> {
        let Some(ending) = self.overlays.ending.as_ref() else { return Ok(()) };
        let Some(overlay) = ending.overlay.as_ref() else { return Ok(()) };
        let Some(cursor) = overlay.roll_pose_cursor else { return Ok(()) };
        // The queue record carries callback-one transforms; component-20 alpha reads the live pass-end material.
        ending.roll.apply_supported_group(&mut self.pose, ROLL_GROUP, cursor.trunc())
    }

    /// World matrix of an ENDROLL node under the credits root, or `None` when the node is gated off. Computed
    /// from the current scalars: the roll clip rewrites them on every scene update, but the global cache is
    /// keyed by the actor epoch, which frozen updates do not advance.
    fn roll_world(&self, asset: usize, scene_index: usize, root: &Mat4) -> Result<Option<Mat4>, SceneError> {
        let node = self.pose.node_for_scene_node(asset, scene_index)?;
        if !self.pose.render_enabled(node)? {
            return Ok(None);
        }
        Ok(Some(math::multiply(&self.pose.fresh_actor_fk(node)?, root)))
    }

    /// Ending draws for this pass, or `None` while the ending is not presented. The draws are left in the ending's
    /// [`EndingWorkspace`], which the caller drains.
    pub(crate) fn ending_frame(&mut self, smoke_camera: CameraMatrices) -> Result<Option<EndingFrame>, SceneError> {
        let Some(ending) = self.overlays.ending.as_mut() else { return Ok(None) };
        let Some(overlay) = ending.overlay.take() else { return Ok(None) };
        // The overlay and the workspace leave the ending for the pass, so that the pass can use the scene as a whole,
        // and go back whatever the outcome.
        let mut work = std::mem::take(&mut ending.work);
        let assets = (ending.roll_asset, ending.smoke_asset, ending.credits_opaque);
        let sampled = match overlay.roll_cursor {
            Some(cursor) => {
                ending.roll.material_transparency_into(ROLL_GROUP, cursor.trunc(), &mut ending.transparency_scratch)
            }
            None => {
                ending.transparency_scratch.clear();
                Ok(())
            }
        };
        let frame = sampled.and_then(|()| self.ending_frame_in(smoke_camera, &overlay, assets, &mut work));
        if let Some(ending) = self.overlays.ending.as_mut() {
            ending.overlay = Some(overlay);
            ending.work = work;
        }
        frame
    }

    /// [`ending_frame`](Self::ending_frame) for `overlay` in `work`, with the roll's material transparency already
    /// sampled; `(roll, smoke, credits_opaque)` are the asset indices of the ending's models and its queue state.
    fn ending_frame_in(
        &mut self,
        smoke_camera: CameraMatrices,
        overlay: &EndingOverlay,
        (roll_asset, smoke_asset, credits_opaque): (usize, usize, bool),
        work: &mut EndingWorkspace<'source>,
    ) -> Result<Option<EndingFrame>, SceneError> {
        work.main.clear();
        work.indicator.clear();
        let transparency =
            self.overlays.ending.as_ref().map_or(&[][..], |ending| ending.transparency_scratch.as_slice());
        let assets = self.assets;
        let epoch = self.epoch;
        let view = tv_overlay::overlay_view();
        let projection = tv_overlay::overlay_projection(overlay.viewport);
        let camera = OverlayCamera {
            pv_rows: shader_rows(&math::multiply(&view, &projection)),
            projection_rows: shader_rows(&projection),
        };
        let mut queued_credits = 0_u64;

        // Smoke (main pass): one SMOKE mesh draw per particle under `smoke_camera`, the camera as it stood when callback one's
        // scene update queued it (before that update's camera update). `00470f50` queues each into the main
        // context's transparent buckets by its view-space depth, so `prepare` sorts them with the scene draws.
        if !overlay.smoke.is_empty() {
            let inverse_view = math::inverse(&smoke_camera.view)?;
            let eye = [inverse_view[12], inverse_view[13], inverse_view[14]];
            let (far, buckets) = self
                .queue
                .iter()
                .find(|row| row.context_slot == 0)
                .map(|row| (row.far, row.bucket_count))
                .ok_or_else(|| contract("the main context has no queue row for the ending smoke".into()))?;
            // Source order: the ending scene update enqueues the smoke (`0041d257`) before the main root (`00453930`),
            // so on an equal bucket smoke precedes the scene's rows; `prepare` shifts those rows behind these ordinals.
            let first_sequence = 0_u64;
            for (ordinal, puff) in overlay.smoke.iter().enumerate() {
                for &(scene_index, name, mesh) in &work.smoke_nodes {
                    // The factory enables the smoke mesh (`smokeShape+0x50 = 1`), so no render gate applies.
                    let node_id = self.pose.node_for_scene_node(smoke_asset, scene_index)?;
                    let node = self.pose.global_at(node_id, epoch)?;
                    let world = puff_world(puff, &node, eye);
                    let bucket = depth_bucket(
                        math::multiply(&world, &smoke_camera.view)[14],
                        far,
                        buckets,
                        QueuePass::Secondary,
                    )?;
                    let start = work.main.len();
                    tv_overlay::push_mesh_draws(
                        assets,
                        smoke_asset,
                        mesh,
                        name,
                        world,
                        &smoke_camera.view,
                        &smoke_camera.projection,
                        None,
                        &[],
                        false,
                        &mut work.main,
                    )?;
                    for draw in &mut work.main[start..] {
                        draw.shader_family = ShaderFamily::Static;
                        // Main-pass smoke is drawn under the main camera: it follows a re-projection of the shown frame.
                        draw.perspective_projection = true;
                        draw.material_rgba = [1.0, 1.0, 1.0, puff.alpha];
                        // The main pass has only the room light; smoke is lit by it (the indicator uses light 1).
                        draw.light_index = 0;
                        draw.bucket = bucket;
                        draw.queue_sequence = first_sequence + ordinal as u64;
                    }
                }
            }
        }

        // Indicator pass: the credits (X), each mesh with its end image, under the overlay camera.
        // E hides its whole subtree (the mask included) when its gate is off (FadeIn exit).
        if overlay.root && overlay.credits {
            let root = credits_root(overlay.viewport.1);
            for &(scene_index, name, mesh) in &work.roll_nodes {
                let Some(world) = self.roll_world(roll_asset, scene_index, &root)? else { continue };
                let enqueue_ordinal = queued_credits;
                queued_credits += 1;
                let model = &assets.assets[roll_asset].model;
                let [submesh] = model.meshes[mesh].submeshes.as_slice() else {
                    return Err(contract(format!("ENDROLL/{name} must have exactly one submesh")));
                };
                let material = model.materials[submesh.material_index].name.as_str();
                // The first pass queues the unmarked credit materials as opaque and its draw skips them; only the
                // statically transparent gradation (`+0x60`) is queued and drawn as transparent.
                if credits_opaque && material != STATIC_TRANSPARENT_MATERIAL {
                    continue;
                }
                let start = work.indicator.len();
                tv_overlay::push_mesh_draws(
                    assets,
                    roll_asset,
                    mesh,
                    name,
                    world,
                    &view,
                    &projection,
                    end_texture(material),
                    &[],
                    false,
                    &mut work.indicator,
                )?;
                let signed_depth = math::transform_position([world[12], world[13], world[14]], &view)[2];
                let bucket = depth_bucket(signed_depth, INDICATOR_FAR, INDICATOR_BUCKETS, QueuePass::Secondary)?;
                let alpha = transparency
                    .iter()
                    .find(|(target, _)| *target == material)
                    .map(|(_, transparency)| 1.0 - transparency);
                for draw in &mut work.indicator[start..] {
                    draw.context_slot = 1;
                    draw.queue_sequence = enqueue_ordinal;
                    draw.bucket = bucket;
                    if let Some(alpha) = alpha {
                        draw.material_rgba[3] = alpha;
                    }
                }
            }
        }
        if overlay.root && overlay.mask {
            let index = work.indicator.len();
            push_mask(assets, &view, &projection, overlay.mask_alpha, &mut work.indicator)?;
            work.indicator[index].queue_sequence = queued_credits;
        }
        // 004715f0 flushes opaque before transparent, ascending buckets and FIFO records within each bucket.
        // Explicit enqueue/child ordinals retain equal-depth order without an allocating stable sort.
        work.indicator.sort_unstable_by_key(|draw| {
            (
                draw.context_slot,
                match draw.pass {
                    QueuePass::Primary => 0_u8,
                    QueuePass::Secondary => 1_u8,
                },
                draw.bucket,
                draw.queue_sequence,
                draw.submesh_index,
            )
        });
        if work.main.is_empty() && work.indicator.is_empty() {
            return Ok(None);
        }
        Ok(Some(EndingFrame { camera, viewport: overlay.viewport, main_len: work.main.len() }))
    }
}

/// The black mask quad under the overlay camera; its colour alpha is `alpha` through `c78`.
fn push_mask<'source>(
    assets: &'source SceneAssets,
    view: &Mat4,
    projection: &Mat4,
    alpha: f32,
    draws: &mut Vec<PreparedDraw<'source, 'source>>,
) -> Result<(), SceneError> {
    let model = &*MASK;
    let world = math::IDENTITY;
    let matrix = math::multiply(&math::multiply(&world, view), projection);
    let (_, white) = tv_overlay::texture_index(assets, "WHITETEX")?;
    let pass = if alpha == 1.0 { QueuePass::Primary } else { QueuePass::Secondary };
    draws.push(PreparedDraw {
        queue_sequence: draws.len() as u64,
        material_sequence: 0,
        context_slot: 1,
        pass,
        bucket: depth_bucket(view[14], INDICATOR_FAR, INDICATOR_BUCKETS, pass)?,
        source_mesh_name: &model.mesh.name,
        source_transform_name: MASK_NODE,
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
        vertex_count: 4,
        primitive_count: 2,
        vertex_source: VertexSource::Model,
        cloth_index: None,
        shader_family: ShaderFamily::OverlayFlat,
        depth_write: false,
        texture_resource_name: None,
        texture_frame: 0,
        texture_frame_id: white,
        matrix_register_base: 0,
        matrix_rows: shader_rows(&matrix),
        perspective_projection: false,
        world,
        palette_rows: 0..0,
        material_rgba: [0.0, 0.0, 0.0, alpha],
        material_extra: None,
        source_flags: [0; 3],
        ambient: [0.0; 4],
        uv_rows: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]],
        light_index: 1,
        object_light_position: [0.0; 4],
        generated: true,
        balloon_tip: None,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Index of the particle whose captured position is the draw's translation: a particle that starts within updates
    /// 99..=102 has moved on the later ones only.
    fn particle_index(particles: &[Vec<f32>], translation: [f32; 3]) -> usize {
        let near = |position: [f32; 3]| (0..3).all(|axis| (position[axis] - translation[axis]).abs() < 1.0e-3);
        let owners: Vec<usize> = (0..particles.len())
            .filter(|&index| {
                let p = &particles[index];
                (0..=4).any(|moves| near([0, 1, 2].map(|axis| p[axis] - moves as f32 * p[3 + axis])))
            })
            .collect();
        assert_eq!(owners.len(), 1, "exactly one particle at translation {translation:?}");
        owners[0]
    }

    /// Ending frame 102: the renderer's view, the 64 smoke draws' world matrices and c78 alpha, and the Present
    /// record of the particles (word tables; see the header of the file).
    const CAPTURE: &str = include_str!("../../tests/data/ending_smoke_world.txt");
    /// `0x3c8efa33`: the degree-to-radian factor of `00457540`.
    const DEG_TO_RAD: f32 = 0.017453289;
    const LIFETIME: f32 = 10.0;
    const HIDDEN_SIZE: f32 = 0.0001;

    fn rows(tag: &str) -> Vec<Vec<u32>> {
        CAPTURE
            .lines()
            .filter_map(|line| line.strip_prefix(tag)?.strip_prefix(' '))
            .map(|line| line.split(' ').map(|word| word.parse().unwrap()).collect())
            .collect()
    }

    /// Values that step forward `steps` times by `rate` (`value = rate + value`, f32) to `last`: the particle state
    /// of an earlier update, searched around the exact inverse (the capture holds only the Present record).
    fn earlier_states(last: f32, rate: f32, steps: u32) -> Vec<f32> {
        let start = (last - rate * steps as f32).to_bits() as i64;
        (-16..=16)
            .map(|offset| f32::from_bits((start + offset) as u32))
            .filter(|&candidate| {
                let mut value = candidate;
                for _ in 0..steps {
                    value += rate;
                }
                value == last
            })
            .collect()
    }

    /// Each captured smoke world matrix is `S(size, size, 1) * Rz(angle) * B * T(position)` with `B` the shortest-arc
    /// rotation of `(0, 0, 1)` onto the direction to the eye, to within the last bits that the original's `RSQRTSS`
    /// leaves (`openosaka_testkit::ORIGINAL_ULPS`). The pass pairs the draws with the
    /// particle state of its first callback (update 99), three updates before the Present record, so the state is
    /// stepped back from that record; the draw's translation and c78 alpha are exact in the capture. The previous
    /// composition `diag(s, s, s) * Rz * T` differs from every captured matrix by about one percent.
    #[test]
    fn smoke_world_matrices_are_the_captured_camera_billboards() {
        let view: [f32; 16] =
            rows("view")[0].iter().map(|&word| f32::from_bits(word)).collect::<Vec<_>>().try_into().unwrap();
        let inverse_view = math::inverse(&view).unwrap();
        let eye = [inverse_view[12], inverse_view[13], inverse_view[14]];
        let particles: Vec<Vec<f32>> =
            rows("particle").iter().map(|record| record.iter().map(|&word| f32::from_bits(word)).collect()).collect();
        let draws = rows("draw");
        assert_eq!((draws.len(), particles.len()), (64, 64));

        for (index, draw) in draws.iter().enumerate() {
            let translation = [f32::from_bits(draw[12]), f32::from_bits(draw[13]), f32::from_bits(draw[14])];
            let p = &particles[particle_index(&particles, translation)];
            let ages: Vec<f32> = earlier_states(p[6], p[7], 3)
                .into_iter()
                .filter(|&age| ((LIFETIME - age) * 0.1).to_bits() == draw[16])
                .collect();
            let rotations = earlier_states(p[8], p[9], 3);
            let exact = ages.iter().any(|&age| {
                rotations.iter().any(|&rotation| {
                    let puff = SmokePuff {
                        translation,
                        size: if age > 0.0 { age } else { HIDDEN_SIZE },
                        angle: rotation * DEG_TO_RAD,
                        alpha: (LIFETIME - age) * 0.1,
                    };
                    // The node is the identity here: the capture's world matrix is `... * T(position)`.
                    let world = puff_world(&puff, &math::IDENTITY, eye);
                    openosaka_testkit::words_close_at_unit_scale(
                        &world.map(f32::to_bits),
                        &draw[..16],
                        openosaka_testkit::Layout::Matrix4,
                    )
                })
            });
            assert!(
                exact,
                "draw {index}: no state ({} ages, {} rotations) reproduces the captured world matrix bits",
                ages.len(),
                rotations.len()
            );
        }
    }

    /// The 64 draws of the capture are in the main context's transparent bucket order: ascending
    /// `trunc(z / (far / 1024)) + 1024` of the view-space depth (`far` 10000, 1024 buckets, queue-inputs rows), FIFO
    /// (particle order) within a bucket. They are contiguous in the frame between the nearer-to-camera room draws.
    #[test]
    fn smoke_draw_order_is_the_captured_depth_bucket_order() {
        let view: [f32; 16] =
            rows("view")[0].iter().map(|&word| f32::from_bits(word)).collect::<Vec<_>>().try_into().unwrap();
        let particles: Vec<Vec<f32>> =
            rows("particle").iter().map(|record| record.iter().map(|&word| f32::from_bits(word)).collect()).collect();
        let keys: Vec<(u32, usize)> = rows("draw")
            .iter()
            .map(|draw| {
                let world: [f32; 16] = std::array::from_fn(|i| f32::from_bits(draw[i]));
                let depth = math::multiply(&world, &view)[14];
                let bucket = depth_bucket(depth, 10_000.0, 1024, QueuePass::Secondary).unwrap();
                (bucket, particle_index(&particles, [world[12], world[13], world[14]]))
            })
            .collect();
        assert!(
            keys.windows(2).all(|pair| pair[0] < pair[1]),
            "captured order is not (bucket, particle) ascending: {keys:?}"
        );
        assert!(keys.first().unwrap().0 < keys.last().unwrap().0);
    }
}
