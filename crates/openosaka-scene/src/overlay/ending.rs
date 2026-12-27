//! Ending scene draws (`engine+0x230`, G5): the end-roll credits and the black mask in the indicator
//! pass, and the smoke particles in the main pass during Init and FadeOut. The gates, mask alpha, roll cursor and
//! particles come from the simulation (`openosaka_sim::ending`); the runtime converts them to
//! [`EndingOverlay`].

use super::shop as tv_overlay;
use crate::Catalog;
use crate::scene::BlendQueueId;
use crate::scene::{
    AutonomousScene, CachedClip, CameraMatrices, CanvasPlace, ClipGroup, FAR_PLANE, GENERATED_VERTEX_STRIDE,
    GeneratedModel, Mat4, NodeReference, OverlayCamera, PoseState, PreparedDraw, PreparedScene, QUEUE_BUCKET_COUNT,
    QueuePass, SOURCE_EPSILON, SceneAssets, SceneError, ShaderFamily, TextureLoader, UV_BYTES, Vec3, contract,
    depth_bucket, math,
};
use openosaka_content::{ScalarTrack, TargetKind};
use std::sync::LazyLock;

/// Initial capacity of the scratch that holds the `ENDROLL` group's material transparency samples (a size hint only).
const ROLL_TRANSPARENCY_HINT: usize = 14;
/// Smoke puffs the ending presents at most: the particle array of the ending in `openosaka_sim` (`PARTICLES`). Each puff
/// draws the smoke model once.
const SMOKE_PUFFS: usize = 64;
/// Credits root scale: `window height * 0.2083333` in x and y, `500` in z (EndRoll.update).
const CREDITS_SCALE_PER_PIXEL: f32 = 0.2083333;
/// Credits root depth scale (EndRoll.update).
const CREDITS_DEPTH: f32 = 500.0;
/// Far plane of the indicator queue (`00452f2b` / `00470a66`), shared by the credits and mask.
const INDICATOR_FAR: f32 = 100_000.0;
/// Bucket count of the indicator queue, the same as every other queue.
const INDICATOR_BUCKETS: usize = QUEUE_BUCKET_COUNT;
/// Half width of the mask quad (`endingMaskGeometry`: `(±80000, ±60000, -1000)`).
const MASK_HALF_WIDTH: f32 = 80_000.0;
/// Half height of the mask quad (`endingMaskGeometry`).
const MASK_HALF_HEIGHT: f32 = 60_000.0;
/// Depth of the mask quad (`endingMaskGeometry`), UV `(0, 0)`.
const MASK_DEPTH: f32 = -1000.0;
/// Vertices of the mask quad (a strip of two triangles).
const MASK_VERTICES: usize = 4;
/// Node name of the generated mask draw.
const MASK_NODE: &str = "endingMask";
/// The credit material whose `byte[+0x60]` transparent marker is set from the start (live census: only the two
/// `gradUpperShape`/`gradBottomShape` nodes; LIKELY written by `0041b4f0` through `00469cb0`).
const STATIC_TRANSPARENT_MATERIAL: &str = "gradation";

/// Mesh node of the black quad behind the credits; it is as large as the canvas.
const BACKDROP_NODE: &str = "backgroundEndRollShape";
/// Half the height of the canvas in the credits' units. Source: the quad of `backgroundEndRollShape`, 640 by 480.
const CANVAS_HALF_HEIGHT: f32 = 240.0;
/// Height of a line of the credits in their units. Lines with no more than one blank line between them stay together.
/// Source: the line quads of the `ENDROLL` model.
const LINE_HEIGHT: f32 = 32.0;
/// Transform component of the translation in Y, in the scalars of a node and in the clip.
const TRANSLATION_Y: usize = 1;

/// Loads the four end images (`model/texture03.bin`, the textures the credits materials rebind to). The gradation is
/// sampled clamped: it goes from transparent to nearly black, and repeated it would blend its dark edge into the
/// transparent one, a dark line across the text where the fade starts.
pub(crate) fn load_end_textures(catalog: &Catalog<'_>, textures: &mut TextureLoader<'_, '_>) -> Result<(), SceneError> {
    for &name in catalog.end_textures() {
        let index = textures.load(name)?;
        if catalog.end_texture(STATIC_TRANSPARENT_MATERIAL) == Some(name) {
            textures.clamp_edges(index);
        }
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
    /// Indicator root `E`: when off, the credits and the mask are hidden.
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
    roll_nodes: Vec<RollNode<'source>>,
    smoke_nodes: Vec<tv_overlay::MeshNode<'source>>,
    smoke_globals: Vec<Mat4>,
    pub(crate) main: Vec<PreparedDraw<'source, 'source>>,
    pub(crate) indicator: Vec<PreparedDraw<'source, 'source>>,
}

/// A mesh node of the credits and how it follows a window taller than the canvas.
struct RollNode<'source> {
    node: tv_overlay::MeshNode<'source>,
    /// What the height of the node, as a fraction of half the canvas, lacks to its [`CanvasPlace::Anchored`] height;
    /// `None` for the backdrop, which covers the window.
    anchor: Option<f32>,
}

impl<'source> RollNode<'source> {
    /// The mesh nodes of the credits in model order. `clip` moves them.
    fn all(assets: &'source SceneAssets, asset: usize, clip: &ClipGroup) -> Result<Vec<Self>, SceneError> {
        let model = &assets.assets[asset].model;
        let mut nodes = Vec::new();
        let mut lines = Vec::new();
        for (index, node) in tv_overlay::mesh_nodes(assets, asset).into_iter().enumerate() {
            let (scene_index, name, mesh) = node;
            let mut own_y = 0.0;
            let mut group = scene_index;
            while let Some(parent) = model.nodes[group].parent {
                if let NodeReference::Transform(transform) = model.nodes[group].reference {
                    own_y += model.transforms[transform].scalars[TRANSLATION_Y];
                }
                group = parent;
            }
            let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
            let mut gradation = false;
            for submesh in &model.meshes[mesh].submeshes {
                gradation |= model.materials[submesh.material_index].name == STATIC_TRANSPARENT_MATERIAL;
                let geometry = &model.geometries[submesh.geometry_index];
                for vertex in geometry.vertex_bytes.chunks_exact(geometry.stride as usize) {
                    let Some(&y) = vertex.get(4..).and_then(|bytes| bytes.first_chunk()) else {
                        return Err(contract(format!("ENDROLL/{name} has vertices without a position")));
                    };
                    let y = f32::from_le_bytes(y);
                    (low, high) = (low.min(y), high.max(y));
                }
            }
            let (low, high) = (low + own_y, high + own_y);
            // The gradations fade the text in and out at the window's edges.
            let anchor = gradation.then(|| (low + high).signum() - own_y / CANVAS_HALF_HEIGHT);
            if !gradation && name != BACKDROP_NODE {
                lines.push(CreditLine { index, group, own_y, low, high });
            }
            nodes.push(Self { node, anchor });
        }
        let end_of = |group: usize| {
            let moves = |track: &&ScalarTrack| {
                track.target_kind == TargetKind::Node
                    && track.component as usize == TRANSLATION_Y
                    && track.target == model.nodes[group].name
            };
            let last = clip.tracks.iter().find(moves).and_then(|track| track.segments.last());
            last.map_or(0.0, |segment| segment.base + segment.delta)
        };
        anchor_lines(&mut lines, end_of, |line, anchor| nodes[line].anchor = Some(anchor));
        Ok(nodes)
    }
}

/// A line of the credits, in the units of the group that carries it.
struct CreditLine {
    /// Its place among the credits' nodes.
    index: usize,
    /// The root node the clip moves it with.
    group: usize,
    /// Height of the line's own node in the group.
    own_y: f32,
    low: f32,
    high: f32,
}

/// Gives `anchor` what each line's node height lacks to the height its block is anchored at ([`RollNode::anchor`]).
/// The lines of a block share it, so that they keep their distances. It is zero, the middle of the window, where the
/// block comes to rest: a group with a single block rests at its own height, one that rolls several with its lowest at
/// the clip's end, where `end_of` tells the group's height.
fn anchor_lines(lines: &mut [CreditLine], end_of: impl Fn(usize) -> f32, mut anchor: impl FnMut(usize, f32)) {
    lines.sort_unstable_by(|a, b| a.group.cmp(&b.group).then(a.low.total_cmp(&b.low)));
    for group in lines.chunk_by(|a, b| a.group == b.group) {
        let mut rest = None;
        let mut start = 0;
        while start < group.len() {
            let (low, mut high, mut end) = (group[start].low, group[start].high, start + 1);
            while let Some(line) = group.get(end).filter(|line| line.low - high <= LINE_HEIGHT) {
                high = high.max(line.high);
                end += 1;
            }
            let middle = (low + high) / 2.0;
            let alone = start == 0 && end == group.len();
            let rest = *rest.get_or_insert_with(|| if alone { middle } else { middle + end_of(group[0].group) });
            for line in &group[start..end] {
                anchor(line.index, (middle - rest - line.own_y) / CANVAS_HALF_HEIGHT);
            }
            start = end;
        }
    }
}

/// Asset indices of the ending's models and the credit queue state of the pass.
struct EndingAssets {
    roll: usize,
    smoke: usize,
    credits_opaque: bool,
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

/// What a shown ending adds, at most, to a frame that already holds one of each model, as `(draws, skin palette rows)`:
/// the other puffs of smoke and the mask.
pub(crate) fn extra_demand(catalog: &Catalog<'_>, assets: &SceneAssets) -> (usize, usize) {
    let Some(smoke) = assets.index_of(catalog.smoke_model()) else { return (0, 0) };
    ((SMOKE_PUFFS - 1) * assets.demand(smoke).0 + 1, 0)
}

impl<'source> EndingScene<'source> {
    pub(crate) fn new(
        catalog: &Catalog<'_>,
        assets: &'source SceneAssets,
        pose: &PoseState<'source>,
        clip: &'source ClipGroup,
    ) -> Result<Self, SceneError> {
        let asset = |name: &str| assets.require(name, "ending scene");
        let roll_asset = asset(catalog.roll_model())?;
        let smoke_asset = asset(catalog.smoke_model())?;
        // The main pass draws every puff with the whole smoke model at most; the indicator pass the credits' meshes and the
        // mask.
        let work = EndingWorkspace {
            roll_nodes: RollNode::all(assets, roll_asset, clip)?,
            smoke_nodes: tv_overlay::mesh_nodes(assets, smoke_asset),
            smoke_globals: Vec::new(),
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
        catalog: &Catalog<'_>,
        draws: &mut [PreparedDraw<'_, 'source>],
        cursor: Option<f32>,
    ) -> Result<(), SceneError> {
        let Some(cursor) = cursor else { return Ok(()) };
        self.roll.material_transparency_into(catalog.roll_group(), cursor.trunc(), &mut self.transparency_scratch)?;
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
/// 64 captured world matrices of ending frame 102 fix the composition.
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
/// the x87 body; `D3DXMatrixRotationQuaternion` layout). When `d` is exactly opposite `a` the quaternion is
/// undefined (the x87 body divides by zero); the half turn about the x axis is taken then, which is a valid
/// rotation for the only caller (`a = (0, 0, 1)`) instead of a NaN matrix.
fn shortest_arc_rotation(a: Vec3, d: Vec3) -> Mat4 {
    let cross = [d[2] * a[1] - a[2] * d[1], a[2] * d[0] - d[2] * a[0], a[0] * d[1] - d[0] * a[1]];
    let dot = ((a[2] * d[2]) + (a[1] * d[1])) + (a[0] * d[0]);
    let sum = dot + 1.0;
    let (x, y, z, w) = if sum > 0.0 {
        let root = (sum + sum).sqrt();
        (cross[0] / root, cross[1] / root, cross[2] / root, root * 0.5)
    } else {
        (1.0, 0.0, 0.0, 0.0)
    };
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
        let Some(ending) = self.overlays.ending.as_mut() else {
            return if overlay.is_some() {
                Err(contract("ending overlay requires the ENDROLL model and clip".into()))
            } else {
                Ok(())
            };
        };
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

    /// The installed ending overlay's smoke buffer, emptied, so the next overlay can refill its capacity. Before an
    /// overlay is installed it is the buffer the ending keeps for that purpose.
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
        let catalog = self.catalog;
        let Some(ending) = self.overlays.ending.as_mut() else { return Ok(()) };
        let Some(overlay) = ending.overlay.as_ref() else { return Ok(()) };
        let (cursor, mask_alpha) = (overlay.roll_cursor, overlay.mask_alpha);
        if cursor.is_some() {
            ending.refresh_alpha(catalog, prepared.draws.make_mut(), cursor)?;
        }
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
        ending.roll.apply_supported_group(&mut self.pose, self.catalog.roll_group(), cursor.trunc())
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
    /// [`EndingWorkspace`], which the caller drains. `pass_camera` is the main camera of the pass.
    pub(crate) fn ending_frame(&mut self, pass_camera: CameraMatrices) -> Result<Option<EndingFrame>, SceneError> {
        let catalog = self.catalog;
        let Some(ending) = self.overlays.ending.as_mut() else { return Ok(None) };
        let Some(overlay) = ending.overlay.take() else { return Ok(None) };
        // The overlay and the workspace leave the ending for the pass, so that the pass can use the scene as a whole,
        // and go back whatever the outcome.
        let mut work = std::mem::take(&mut ending.work);
        let assets =
            EndingAssets { roll: ending.roll_asset, smoke: ending.smoke_asset, credits_opaque: ending.credits_opaque };
        let sampled = match overlay.roll_cursor {
            Some(cursor) => ending.roll.material_transparency_into(
                catalog.roll_group(),
                cursor.trunc(),
                &mut ending.transparency_scratch,
            ),
            None => {
                ending.transparency_scratch.clear();
                Ok(())
            }
        };
        let frame = sampled.and_then(|()| self.ending_frame_in(pass_camera, &overlay, assets, &mut work));
        if let Some(ending) = self.overlays.ending.as_mut() {
            ending.overlay = Some(overlay);
            ending.work = work;
        }
        frame
    }

    /// [`ending_frame`](Self::ending_frame) for `overlay` in `work`, with the roll's material transparency already
    /// sampled; `ending_assets` holds the asset indices of the ending's models and its queue state.
    fn ending_frame_in(
        &mut self,
        pass_camera: CameraMatrices,
        overlay: &EndingOverlay,
        ending_assets: EndingAssets,
        work: &mut EndingWorkspace<'source>,
    ) -> Result<Option<EndingFrame>, SceneError> {
        let EndingAssets { roll: roll_asset, smoke: smoke_asset, credits_opaque } = ending_assets;
        work.main.clear();
        work.indicator.clear();
        let transparency =
            self.overlays.ending.as_ref().map_or(&[][..], |ending| ending.transparency_scratch.as_slice());
        let assets = self.assets;
        let catalog = self.catalog;
        let epoch = self.epoch;
        let view = tv_overlay::overlay_view();
        let projection = tv_overlay::overlay_projection(overlay.viewport);
        let camera = OverlayCamera::of(overlay.viewport);
        let mut queued_credits = 0_u64;

        // Smoke (main pass): one SMOKE mesh draw per particle under the smoke camera, the camera as it stood when callback
        // one's scene update queued it (before that update's camera update). `00470f50` queues each into the main
        // context's transparent buckets by its view-space depth, so `prepare` sorts them with the scene draws.
        if !overlay.smoke.is_empty() {
            let before_update = self.overlays.smoke_camera.and_then(|camera| camera.matrices().ok());
            let smoke_camera = before_update.unwrap_or(pass_camera);
            let inverse_view = math::inverse(&smoke_camera.view)?;
            let eye = [inverse_view[12], inverse_view[13], inverse_view[14]];
            // Source order: the ending scene update enqueues the smoke (`0041d257`) before the main root (`00453930`),
            // so on an equal bucket smoke precedes the scene's rows; `prepare` shifts those rows behind these ordinals.
            // The smoke nodes do not depend on the puff: resolve their globals once.
            work.smoke_globals.clear();
            for &(scene_index, _, _) in &work.smoke_nodes {
                let node_id = self.pose.node_for_scene_node(smoke_asset, scene_index)?;
                work.smoke_globals.push(self.pose.global_at(node_id, epoch)?);
            }
            for (ordinal, puff) in overlay.smoke.iter().enumerate() {
                for (&(_, name, mesh), node) in work.smoke_nodes.iter().zip(&work.smoke_globals) {
                    // The factory enables the smoke mesh (`smokeShape+0x50 = 1`), so no render gate applies.
                    let world = puff_world(puff, node, eye);
                    let bucket = depth_bucket(
                        math::multiply(&world, &smoke_camera.view)[14],
                        FAR_PLANE,
                        QUEUE_BUCKET_COUNT,
                        QueuePass::Secondary,
                    )?;
                    let start = work.main.len();
                    tv_overlay::push_mesh_draws(
                        catalog,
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
                        draw.queue_sequence = ordinal as u64;
                        draw.blend_queue_id = Some(BlendQueueId::Smoke(ordinal));
                    }
                }
            }
        }

        // Indicator pass: the credits (X), each mesh with its end image, under the overlay camera.
        // E hides its whole subtree (the mask included) when its gate is off (FadeIn exit).
        if overlay.root && overlay.credits {
            let root = credits_root(overlay.viewport.1);
            for &RollNode { node: (scene_index, name, mesh), anchor } in &work.roll_nodes {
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
                    catalog,
                    assets,
                    roll_asset,
                    mesh,
                    name,
                    world,
                    &view,
                    &projection,
                    catalog.end_texture(material),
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
                let place = anchor.map_or(CanvasPlace::Cover, |anchor| {
                    CanvasPlace::Anchored(world[12 + TRANSLATION_Y] * projection[5] + anchor)
                });
                for draw in &mut work.indicator[start..] {
                    draw.place = place;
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
            push_mask(assets, &view, &projection, overlay.mask_alpha, queued_credits, &mut work.indicator)?;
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
    queue_sequence: u64,
    draws: &mut Vec<PreparedDraw<'source, 'source>>,
) -> Result<(), SceneError> {
    let world = math::IDENTITY;
    let matrix = math::multiply(&math::multiply(&world, view), projection);
    let (_, white) = tv_overlay::texture_index(assets, "WHITETEX")?;
    let pass = if alpha == 1.0 { QueuePass::Primary } else { QueuePass::Secondary };
    draws.push(PreparedDraw {
        queue_sequence,
        context_slot: 1,
        pass,
        bucket: depth_bucket(view[14], INDICATOR_FAR, INDICATOR_BUCKETS, pass)?,
        material_rgba: [0.0, 0.0, 0.0, alpha],
        light_index: 1,
        generated: true,
        place: CanvasPlace::Cover,
        ..MASK.draw(MASK_NODE, world, &matrix, white)
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_faces_camera_with_scale_spin_and_translation() {
        let cases = [
            (
                "front",
                [1.0, 2.0, 8.0],
                0.0,
                [2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 2.0, 3.0, 1.0],
            ),
            (
                "spin",
                [1.0, 2.0, 8.0],
                std::f32::consts::FRAC_PI_2,
                [0.0, 2.0, 0.0, 0.0, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 2.0, 3.0, 1.0],
            ),
            (
                "side",
                [6.0, 2.0, 3.0],
                0.0,
                [0.0, 0.0, -2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 1.0],
            ),
        ];
        for (name, eye, angle, expected) in cases {
            let puff = SmokePuff { translation: [1.0, 2.0, 3.0], size: 2.0, angle, alpha: 0.5 };
            let world = puff_world(&puff, &math::IDENTITY, eye);
            for (index, (actual, expected)) in world.into_iter().zip(expected).enumerate() {
                assert!((actual - expected).abs() < 1.0e-5, "{name} matrix element {index}: {actual} != {expected}");
            }
        }
    }

    #[test]
    fn blocks_keep_their_lines_together_and_rest_in_the_middle() {
        const TITLE: usize = 0;
        const ROLL: usize = 7;
        // (group, own height, low, high): a title whose second line hangs from a raised node, and a roll of a two-line
        // block and a last one that the clip leaves 24 units below the middle.
        let shapes = [
            (ROLL, 0.0, -32.0, 0.0),
            (TITLE, 0.0, -36.0, 28.0),
            (ROLL, 0.0, -1016.0, -984.0),
            (TITLE, 40.0, 54.0, 84.0),
            (ROLL, 0.0, -64.0, -32.0),
        ];
        let mut lines: Vec<_> = shapes
            .iter()
            .enumerate()
            .map(|(index, &(group, own_y, low, high))| CreditLine { index, group, own_y, low, high })
            .collect();
        let mut anchors = [f32::NAN; 5];
        let end_of = |group| if group == ROLL { 976.0 } else { 300.0 };
        anchor_lines(&mut lines, end_of, |line, anchor| anchors[line] = anchor);
        // Where each line is anchored, in units, with its group at a height.
        let height = |line: usize, group_y: f32| (group_y + shapes[line].1) + anchors[line] * CANVAS_HALF_HEIGHT;
        for (name, line, group_y, expected) in [
            ("title at rest", 1, 0.0, 0.0),
            ("raised title line at rest", 3, 0.0, 0.0),
            ("title parked above the canvas", 3, 300.0, 300.0),
            ("last block at the clip's end", 2, 976.0, 0.0),
            ("last block before", 2, 776.0, -200.0),
            ("first line of the first block", 0, 0.0, -8.0),
            ("second line of the first block", 4, 0.0, -8.0),
        ] {
            let actual = height(line, group_y);
            assert!((actual - expected).abs() < 1.0e-3, "{name}: {actual} != {expected}");
        }
    }

    #[test]
    fn smoke_opposite_to_the_eye_is_a_finite_half_turn() {
        let puff = SmokePuff { translation: [1.0, 2.0, 3.0], size: 1.0, angle: 0.0, alpha: 1.0 };
        let world = puff_world(&puff, &math::IDENTITY, [1.0, 2.0, -5.0]);
        assert!(world.iter().all(|value| value.is_finite()), "{world:?}");
        assert!((world[10] + 1.0).abs() < 1.0e-6 && (world[5] + 1.0).abs() < 1.0e-6, "{world:?}");
    }
}
