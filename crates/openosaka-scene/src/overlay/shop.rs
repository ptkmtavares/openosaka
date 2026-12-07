//! TV shop overlay. The overlay draws the `TSU_HANTV`,
//! `TVANIMATETEXTURE` and `MONEYDIAL` pose under the TV root, plus the candidate display of
//! `00426090`, with its own orthographic camera (100 HGM units per client pixel) after the room.
use super::ending as ending_overlay;
use crate::scene::{
    Asset, AutonomousScene, BALLOON_VERTEX_BYTES, CachedClip, ClipGroup, ContentStore, GeneratedModel, ITEM_MODELS,
    Mat4, ModelAsset, NodeReference, PRIMITIVE_TRIANGLE_STRIP, PoseState, PreparedDraw, PreparedLight, PreparedScene,
    QueuePass, SceneAssets, SceneError, ShaderFamily, TextureLoader, UV_BYTES, UiKind, Vec3, VertexSource, math,
    primitive, shader_rows,
};

mod catalog;
mod draw;
mod present;
mod stage;

pub(crate) use catalog::load_shop_textures;
pub use catalog::{CLOTHING_SPRITES, ITEM_HANDLE_GROUPS, candidate_display, tv_item_texture};
pub(crate) use draw::{push_mesh_draws, texture_index};
pub(crate) use stage::{mesh_nodes, object_light, overlay_light, overlay_projection, overlay_view};

/// Shop models attached to the autonomous scene (catalog `model/model01.bin`).
pub const SHOP_MODELS: &[&str] = &["TSU_HANTV", "TVANIMATETEXTURE", "MONEYDIAL"];
pub(super) const TV_GROUP: &str = "tsu_hanTV";
pub(super) const ENDING_GROUP: &str = "tsu_hanTVEnding";
pub(super) const ANIMATE_GROUP: &str = "TVAnimateTexture";

/// Clip groups of the TV shop (`anims/<group>.glb`).
pub struct ShopClips {
    /// Group `tsu_hanTV` (source member `TSU_HANTV`): the normal offer pose.
    pub tv: ClipGroup,
    /// Group `tsu_hanTVEnding` (member `TSU_HANTVENDING`): the pose of the open frame at `t = 0`.
    pub ending: ClipGroup,
    /// Group `TVAnimateTexture` (member `TVANIMATETEXTURE`): the sale-board UV channels.
    pub animate: ClipGroup,
    /// Group `endRoll` (member `ENDROLL` of `animation/animation03.bin`): the ending credits clip
    /// (`ending_overlay`). Used only when the `ENDROLL` model is attached.
    pub roll: ClipGroup,
    /// Item handle clips (`ITEM_HANDLE_GROUPS`): the model name and its handle group.
    pub items: Vec<(&'static str, ClipGroup)>,
}

impl ShopClips {
    /// Loads the shop, ending and item clip groups from `store`.
    pub fn load(store: &ContentStore) -> Result<Self, SceneError> {
        let load = |group: &str| store.load_anim(group).map_err(|source| SceneError::content("clip", group, source));
        Ok(Self {
            tv: load(TV_GROUP)?,
            ending: load(ENDING_GROUP)?,
            animate: load(ANIMATE_GROUP)?,
            roll: load(ending_overlay::ROLL_GROUP)?,
            items: ITEM_HANDLE_GROUPS
                .iter()
                .map(|&(model, group)| Ok((model, load(group)?)))
                .collect::<Result<Vec<_>, SceneError>>()?,
        })
    }
}

/// What the candidate display shows for the current candidate (`00426090`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateDisplay {
    /// Card plate only (no 3D item): the item plate and the sale board.
    Card,
    /// Accessory receiver's constructor-backed OSAKA group, placed by the item bounds law.
    Accessory(&'static str),
    /// Clothing: the `clothSpriteImage` plane shows this `CLOTHR_*` texture (no 3D item).
    Clothing(&'static str),
    /// A `004e550c` item receiver (`ITEM_MODELS`): its model (name) under the `*Handling` group, placed by the
    /// derived item law (`00426090`); the handle clip, when the model has one, is held at its first frame.
    Item(&'static str),
}

/// Shop presentation state for one engine pass, derived from the simulation's `ShopView`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShopOverlay {
    /// Client viewport in pixels; the overlay camera is `(w*100) x (h*100)`.
    pub viewport: (u32, u32),
    /// TV root node translation (`[S+64]+0x5c`, `+0x74`) of this draw: the open writer's value on the open frame,
    /// the live root once the first shop pass has run (`openosaka_sim::shop::ShopRoots::tv`).
    pub tv_root: [f32; 2],
    /// Root word read by the balloon vertex stores (`00425b2d`/`00425b42`) of the latest shop call: the open
    /// writer's value in the first call (before the clip setter changes the root), the live root afterwards
    /// (`openosaka_sim::shop::ShopRoots::balloon`).
    pub balloon_root: [f32; 2],
    /// Candidate card texture (catalog `TV_ITEM…`) on `itemNamePlate`.
    pub card: Option<&'static str>,
    /// Ending receiver (`v0c`): keep `tsu_hanTVEnding` active for this offer.
    pub ending_offer: bool,
    /// Candidate display for this pass.
    pub display: CandidateDisplay,
    /// Returned rotation positions from the eight `(value, rate)` controllers, index 0 = whole amount.
    pub dial_positions: [f32; DIAL_WHEELS],
    /// Active updates since the shop opened; `0` is the open frame.
    pub updates: u32,
    /// Item spin angle (`0.01` per update) retained from callback one of the engine pass.
    pub spin: f32,
    /// Selected TV clip time retained from callback one of the engine pass.
    pub tv_query: f32,
    /// `TVAnimateTexture` clip time: integer part of the cursor (not lagged).
    pub animate_query: f32,
}

/// `00466780` projects the fixed `(0,75,-145)` anchor to client pixels; `0045bcb0` truncates them, then
/// `004267e0/00426820` convert them to vertex 2 in TV-root space (`root` is the balloon root word pair).
pub(crate) fn balloon_tip(viewport: (u32, u32), root: [f32; 2], view_projection: &Mat4) -> [f32; 2] {
    let clip = math::transform_point4(BALLOON_ANCHOR, view_projection);
    let px = ((clip[0] / clip[3] + 1.0) * viewport.0 as f32 * 0.5).trunc();
    let py = ((1.0 - clip[1] / clip[3]) * viewport.1 as f32 * 0.5).trunc();
    [
        (px - (viewport.0 / 2) as f32) * UNITS_PER_PIXEL - root[0],
        ((viewport.1 / 2) as f32 - py) * UNITS_PER_PIXEL - root[1],
    ]
}

impl ShopOverlay {
    /// Balloon vertex 2 XY in TV-root space for the main camera's `view_projection`, from this overlay's viewport and balloon root.
    pub fn projected_balloon_tip(&self, view_projection: &Mat4) -> [f32; 2] {
        balloon_tip(self.viewport, self.balloon_root, view_projection)
    }
}

/// Overlay constants captured on every overlay draw (`vs_c74_c84`). Their source in
/// the shop or room lighting state is UNKNOWN, so they are held as measured values
/// (identical at noon and at the late clock).
/// Ambient colour of the overlay draws (`c74`), as measured.
const AMBIENT: [f32; 4] = [0.35, 0.35, 0.35, 2.0];
/// Diffuse colour of the overlay draws (`c75`), as measured.
const DIFFUSE: [f32; 4] = [0.8, 0.8, 0.8, 1.0];
/// World light direction, `c84.xyz`; `c82` is derived per draw from it (see `object_light`).
const LIGHT_DIRECTION: [f32; 3] = [0.5, 0.707_106_65, 0.500_000_2];
/// Fixed point the speech balloon's tip is projected from, in world units (`00466780`).
const BALLOON_ANCHOR: Vec3 = [0.0, 75.0, -145.0];
/// Material type code of the overlay's skinned parts (the Skin3 family).
const OVERLAY_SKIN_TYPE: u32 = 3;
/// Money dial wheels: one per digit position of `ShopOverlay::dial_positions`.
const DIAL_WHEELS: usize = 8;
/// `100` HGM units per client pixel (`004267e0`/`00426820` scale; the overlay camera size follows it).
const UNITS_PER_PIXEL: f32 = 100.0;
/// Z of the overlay view: the eye looks at the stage from this distance along the view axis.
const VIEW_DEPTH: f32 = -50_000.0;
/// Near plane of the overlay's orthographic projection.
const ORTHO_NEAR: f32 = 100.0;
/// Far plane of the overlay's orthographic projection.
const ORTHO_FAR: f32 = 100_000.0;
/// Wheel `k` origin relative to the TV root: `(-14500 - 1500 k, -4000, 0)`.
const WHEEL_ORIGIN: [f32; 2] = [-14_500.0, -4_000.0];
/// Distance between two money-dial wheels along X.
const WHEEL_SPACING: f32 = 1_500.0;
/// `00425f10` multiplies the returned digit position by `4e5648` (`0.6283185f` radians).
const RADIANS_PER_DIGIT: f32 = 0.6283185;
/// `00426090` item transform: `T(-c) * S * Rz(tilt) * Ry(spin) * T(p)`, with
/// `S = 7000 / w` (`w` the bounds half-extent), `c` the bounds centre and `p = (root.x - 11300, root.y + 14000,
/// 10000)`. The tilt is the f32 `0x3f060a8b` (pi/6). Verified against greenCap, lightSaber and door rows.
const ITEM_NUMERATOR: f32 = 7000.0;
/// Tilt of the displayed item about Z, radians (pi/6).
const ITEM_TILT: f32 = 0.5235984;
/// Item origin relative to the TV root `(x, y)`.
const ITEM_ORIGIN: [f32; 2] = [-11_300.0, 14_000.0];
/// Item origin depth.
const ITEM_DEPTH: f32 = 10_000.0;
/// Scene nodes whose draws need an explicit depth or texture choice.
const ITEM_PLATE_NODE: &str = "itemNamePlateShape";
/// Scene node of the money box.
const MONEY_BOX_NODE: &str = "money_boxShape";
/// Scene node of the clothing sprite plane.
const CLOTH_SPRITE_NODE: &str = "clothSpriteImageShape";
/// Scene node of the clothing sprite's shadow.
const CLOTH_SHADOW_NODE: &str = "clothShadowShape1";
/// Parts absent from every captured frame of the non-clothing candidates (`ArrowShape`).
const ALWAYS_HIDDEN_NODES: [&str; 1] = ["ArrowShape"];
/// UV transform rows of an untransformed texture.
const IDENTITY_UV: [[f32; 4]; 2] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];

/// Overlay camera rows: `c4..c7` = `V*P` and `c8..c11` = `P` (row-vector memory layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayCamera {
    /// View-times-projection rows (`c4..c7`).
    pub pv_rows: [[f32; 4]; 4],
    /// Projection rows (`c8..c11`).
    pub projection_rows: [[f32; 4]; 4],
}

/// Shop state of the overlay models attached to a scene.
pub(crate) struct ShopScene<'source> {
    tv_asset: usize,
    animate_asset: usize,
    dial_asset: usize,
    osaka_asset: usize,
    tv: CachedClip<'source>,
    ending: CachedClip<'source>,
    animate: CachedClip<'source>,
    items: Vec<(&'static str, &'source str, CachedClip<'source>)>,
    overlay: Option<ShopOverlay>,
    /// The nodes and buffers the overlay's pass works with.
    pub(crate) work: ShopWorkspace<'source>,
}

/// What the shop's pass reads and refills at every pass: the mesh nodes of its models (fixed, found once) and the buffers
/// it writes into (emptied at the start of a pass, never freed), so that a pass allocates nothing once they have grown.
#[derive(Default)]
pub(crate) struct ShopWorkspace<'source> {
    tv_nodes: Vec<MeshNode<'source>>,
    dial_node: Option<MeshNode<'source>>,
    animate_nodes: Vec<MeshNode<'source>>,
    samples: Vec<(&'source str, u32, f32)>,
    channels: Vec<(&'source str, [f32; 5])>,
    locals: Vec<(Mat4, bool)>,
    pieces: Vec<(usize, &'source str, Mat4)>,
    boxes: Vec<([f32; 3], f32)>,
    /// The overlay draws of the pass, in the order the source draws them, and the skin palettes they refer to.
    pub(crate) draws: Vec<PreparedDraw<'source, 'source>>,
    pub(crate) palette_rows: Vec<[[f32; 4]; 3]>,
}

/// Overlay camera, light and stage for one engine pass; its draws and palettes are in the scene's [`ShopWorkspace`].
pub(crate) struct ShopFrame<'source> {
    /// Overlay camera of the pass.
    pub camera: OverlayCamera,
    /// Light of the TV and candidate draws.
    pub light: PreparedLight<'source>,
    /// Light of the skinned candidate draws, when one is drawn.
    pub skin_light: Option<PreparedLight<'source>>,
    /// The UI viewport and shop stage the draws were prepared for.
    pub viewport: (u32, u32),
    /// The shop stage the draws were prepared for.
    pub ui: UiKind,
}

/// One scene node that references a mesh: scene index, scene name, mesh index.
pub(crate) type MeshNode<'source> = (usize, &'source str, usize);

impl<'source> ShopScene<'source> {
    pub(crate) fn new(
        assets: &'source SceneAssets,
        pose: &PoseState<'source>,
        clips: &'source ShopClips,
    ) -> Result<Self, SceneError> {
        let asset = |name: &str| assets.require(name, "shop overlay");
        let tv_asset = asset("TSU_HANTV")?;
        let animate_asset = asset("TVANIMATETEXTURE")?;
        let dial_asset = asset("MONEYDIAL")?;
        let osaka_asset = asset("OSAKA")?;
        let mut work = ShopWorkspace {
            tv_nodes: mesh_nodes(assets, tv_asset),
            dial_node: mesh_nodes(assets, dial_asset).first().copied(),
            animate_nodes: mesh_nodes(assets, animate_asset),
            ..ShopWorkspace::default()
        };
        // The overlay's draws are the TV's, the animate texture's and the dial's, the candidate's and the balloon: the most
        // the candidate adds is the largest of the item models (an accessory adds a few meshes of OSAKA). A pass writes the
        // pose of every node of the model it shows, and a box for each of its submeshes.
        let overlay_draws =
            [tv_asset, animate_asset, dial_asset].iter().map(|&asset| assets.demand(asset).0).sum::<usize>();
        let mut items = Vec::with_capacity(clips.items.len());
        for (model, clip) in &clips.items {
            let asset = assets.require(model, "item clip")?;
            items.push((*model, clip.name.as_str(), CachedClip::new_supported(clip, pose, asset)?));
        }
        let receivers = ITEM_MODELS
            .iter()
            .filter_map(|&(_, model, _)| assets.assets.iter().position(|asset| asset.name == model))
            .collect::<Vec<_>>();
        for &asset in &receivers {
            let (draws, palette_rows) = assets.demand(asset);
            work.draws.reserve(overlay_draws + draws + 1);
            work.palette_rows.reserve(palette_rows);
        }
        for asset in receivers.into_iter().chain([osaka_asset]) {
            work.locals.reserve(assets.assets[asset].model.nodes.len());
            work.pieces.reserve(mesh_nodes(assets, asset).len());
            work.boxes.reserve(assets.demand(asset).0);
        }
        let tv = CachedClip::new(&clips.tv, pose, tv_asset)?;
        let ending = CachedClip::new(&clips.ending, pose, tv_asset)?;
        let animate = CachedClip::new(&clips.animate, pose, animate_asset)?;
        // A pass samples the texture controls of one clip: at most all its controls.
        for clip in [&tv, &ending, &animate] {
            work.samples.reserve(clip.controls().len());
            work.channels.reserve(clip.controls().len());
        }
        draw::load_balloon();
        Ok(Self { tv_asset, animate_asset, dial_asset, osaka_asset, tv, ending, animate, items, overlay: None, work })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CameraInput;
    use crate::scene::{AUTONOMOUS_MODELS, CameraProjection, PoseWrite, SceneSetup, UiLayout};

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn balloon_refresh_keeps_callback_one_draw_camera_but_uses_callback_last_projection() {
        let store = crate::scene::test_store();
        let names: Vec<_> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
        let assets = SceneAssets::resolve(&store, &names).unwrap();
        let clips = ShopClips::load(&store).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
        let mut overlay = ShopOverlay {
            viewport: (640, 480),
            tv_root: [1600.0, -1550.0],
            balloon_root: [1600.0, -1550.0],
            card: None,
            display: CandidateDisplay::Card,
            ending_offer: false,
            dial_positions: [0.0; 8],
            updates: 1,
            spin: 0.0,
            tv_query: 0.0,
            animate_query: 0.0,
        };
        let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
        // The pose passed is the static HGM pose, so it is also the authoritative one.
        scene
            .update(
                osaka
                    .transforms
                    .iter()
                    .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                &crate::scene::model_source(osaka),
            )
            .unwrap();
        scene.set_shop(Some(overlay)).unwrap();
        // Seed two distinct synthetic camera inputs; camera FSM behavior is tested separately.
        scene.camera.bootstrap(1200.0, [0.0, 0.0, 0.0]);
        scene
            .advance_pass(
                16.666666,
                CameraProjection {
                    fov_factor: crate::scene::FOV_FACTOR,
                    aspect: 1.3333334,
                    near: crate::scene::NEAR_PLANE,
                    far: crate::scene::FAR_PLANE,
                },
            )
            .unwrap();
        scene.finish_pass();
        let mut prepared = scene.prepare().unwrap();
        let retained_camera = prepared.camera;
        let first_tip =
            overlay.projected_balloon_tip(&math::multiply(&retained_camera.view, &retained_camera.projection));
        let tip = prepared
            .draws
            .iter()
            .find(|draw| draw.source_transform_name == "TvBalloon")
            .unwrap()
            .balloon_tip
            .unwrap()
            .map(f32::to_bits);
        assert_eq!(tip, first_tip.map(f32::to_bits), "callback-one tip uses the queued camera");

        overlay.updates = 2;
        scene.set_shop(Some(overlay)).unwrap();
        scene.camera.bootstrap(1200.0, [300.0, 100.0, -200.0]);
        scene.camera.set().unwrap();
        let live_camera = scene.camera.provider_matrices().unwrap();
        let last_tip = overlay.projected_balloon_tip(&math::multiply(&live_camera.view, &live_camera.projection));
        assert_ne!(first_tip, last_tip, "the two cameras cross a pixel boundary");
        scene.refresh_shop_balloon(&mut prepared).unwrap();
        assert_eq!(prepared.camera.view, retained_camera.view);
        assert_eq!(prepared.camera.projection, retained_camera.projection);
        assert_ne!(live_camera.view, retained_camera.view);
        let draw = prepared.draws.iter().find(|draw| draw.source_transform_name == "TvBalloon").unwrap();
        assert_eq!(
            draw.balloon_tip.unwrap().map(f32::to_bits),
            last_tip.map(f32::to_bits),
            "callback-last tip replaces the first without replacing its queued camera"
        );
        let mut scratch = [0u8; 60];
        let bytes = draw.generated_vertex_bytes(&mut scratch).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), last_tip[0].to_bits());
        assert_eq!(u32::from_le_bytes(bytes[44..48].try_into().unwrap()), last_tip[1].to_bits());
    }

    /// A retained frame keeps the FOV it was captured with when the canvas changes, although the live camera's zoom
    /// has moved on since (later catch-up callbacks): only `P[0]` follows the new aspect, to the bits of a fresh
    /// projection with the captured scalar. Rows 1..3 of the perspective draws are untouched; skins take `P` exactly.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn reprojection_keeps_the_captured_fov_while_the_live_zoom_moves() {
        let store = crate::scene::test_store();
        let names: Vec<_> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
        let assets = SceneAssets::resolve(&store, &names).unwrap();
        let clips = ShopClips::load(&store).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
        let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
        scene
            .update(
                osaka
                    .transforms
                    .iter()
                    .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                &crate::scene::model_source(osaka),
            )
            .unwrap();
        let narrow = CameraProjection {
            fov_factor: crate::scene::FOV_FACTOR,
            aspect: 1.3333334,
            near: crate::scene::NEAR_PLANE,
            far: crate::scene::FAR_PLANE,
        };
        let wide = CameraProjection { aspect: 1.25, ..narrow };
        let target = [0.0, 100.0, -100.0];
        scene.camera.bootstrap(1000.0, target);
        scene.advance_pass(16.666666, narrow).unwrap();
        let mut shown = scene.prepare().unwrap();
        let shown_projection = shown.camera.projection;
        let before: Vec<_> = shown.draws.iter().map(|draw| draw.matrix_rows).collect();

        // Later callbacks of the pass move the live zoom on; the shown frame is still the first callback's.
        scene.camera.bootstrap(2000.0, target);
        scene.advance_pass(16.666666, narrow).unwrap();
        assert_ne!(scene.prepare().unwrap().camera.projection[5], shown_projection[5], "the live zoom moved");
        scene.finish_pass();

        let layout = UiLayout { viewport: (600, 480), tv_open: [0.0; 2], tv_live: [0.0; 2] };
        let to = scene.reprojection(wide.aspect, layout).unwrap();
        shown.reproject(&to);
        assert_eq!(shown.camera.projection[5].to_bits(), shown_projection[5].to_bits(), "captured FOV");
        let fresh = math::projection(1000.0 * wide.fov_factor, wide.aspect, wide.near, wide.far);
        assert_eq!(
            shown.camera.projection.map(f32::to_bits),
            fresh.map(f32::to_bits),
            "projection of the captured scalar"
        );
        assert_eq!(shown.projection_rows, shader_rows(&fresh));
        for (draw, before) in shown.draws.iter().zip(&before) {
            assert!(draw.perspective_projection);
            if matches!(draw.shader_family, ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2) {
                assert_eq!(draw.matrix_rows, shown.projection_rows);
            } else {
                assert_eq!(draw.matrix_rows[1..], before[1..], "only the clip-X row follows the aspect");
            }
        }
    }
}
