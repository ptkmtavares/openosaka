//! TV shop overlay. The overlay draws the `TSU_HANTV`,
//! `TVANIMATETEXTURE` and `MONEYDIAL` pose under the TV root, plus the candidate display of
//! `00426090`, with its own orthographic camera (100 HGM units per client pixel) after the room.
use crate::scene::{
    Asset, AutonomousScene, BALLOON_VERTEX_BYTES, CachedClip, ClipGroup, ContentStore, GeneratedModel, IDENTITY_UV,
    Mat4, ModelAsset, NodeReference, PoseState, PreparedDraw, PreparedLight, PreparedScene, QueuePass, SceneAssets,
    SceneError, ShaderFamily, TextureLoader, UV_BYTES, UiKind, VertexSource, math, primitive, shader_rows,
};
use crate::{Catalog, PreparedCard, ShopCardFace};
use openosaka_rules::tables::OverlayLightDef;

mod catalog;
mod draw;
mod present;
mod stage;

pub(crate) use catalog::load_shop_textures;
pub use catalog::{candidate_display, shop_card};
pub(crate) use draw::{push_mesh_draws, texture_index};
pub(crate) use stage::{mesh_nodes, object_light, overlay_light, overlay_projection, overlay_view};

/// Clip groups of the TV shop (`anims/<group>.glb`).
pub struct ShopClips<'r> {
    /// Group `tsu_hanTV` (source member `TSU_HANTV`): the normal offer pose.
    pub tv: ClipGroup,
    /// Group `tsu_hanTVEnding` (member `TSU_HANTVENDING`): the pose of the open frame at `t = 0`.
    pub ending: ClipGroup,
    /// Group `TVAnimateTexture` (member `TVANIMATETEXTURE`): the sale-board UV channels.
    pub animate: ClipGroup,
    /// Group `endRoll` (member `ENDROLL` of `animation/animation03.bin`): the ending credits clip
    /// (`ending_overlay`). Used only when the `ENDROLL` model is attached.
    pub roll: ClipGroup,
    /// Item handle clips ([`Catalog::item_handle_groups`]): the model name and its handle group.
    pub items: Vec<(&'r str, ClipGroup)>,
}

impl<'r> ShopClips<'r> {
    /// Loads the shop, ending and item clip groups `catalog` names from `store`.
    pub fn load(store: &ContentStore, catalog: &Catalog<'r>) -> Result<Self, SceneError> {
        let load = |group: &str| store.load_anim(group).map_err(|source| SceneError::content("clip", group, source));
        Ok(Self {
            tv: load(catalog.tv_group())?,
            ending: load(catalog.ending_group())?,
            animate: load(catalog.animate_group())?,
            roll: load(catalog.roll_group())?,
            items: catalog
                .item_handle_groups()
                .iter()
                .map(|&(model, group)| Ok((model, load(group)?)))
                .collect::<Result<Vec<_>, SceneError>>()?,
        })
    }
}

/// What the candidate display shows for the current candidate (`00426090`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateDisplay<'r> {
    /// Card plate only (no 3D item): the item plate and the sale board.
    Card,
    /// Accessory receiver's constructor-backed OSAKA group, placed by the item bounds law.
    Accessory(&'r str),
    /// Clothing: the `clothSpriteImage` plane shows this `CLOTHR_*` texture (no 3D item).
    Clothing(&'r str),
    /// A `004e550c` item receiver ([`Catalog::item_models`]): its model (name) under the `*Handling` group, placed by the
    /// derived item law (`00426090`); the handle clip, when the model has one, is held at its first frame.
    Item(&'r str),
}

/// Shop presentation state for one engine pass, derived from the simulation's `ShopView`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShopOverlay<'r> {
    /// Client viewport in pixels; the overlay camera is `(w*100) x (h*100)`.
    pub viewport: (u32, u32),
    /// TV root node translation (`[S+64]+0x5c`, `+0x74`) of this draw: the open writer's value on the open frame,
    /// the live root once the first shop pass has run (`openosaka_sim::shop::ShopRoots::tv`).
    pub tv_root: [f32; 2],
    /// Root word read by the balloon vertex stores (`00425b2d`/`00425b42`) of the latest shop call: the open
    /// writer's value in the first call (before the clip setter changes the root), the live root afterwards
    /// (`openosaka_sim::shop::ShopRoots::balloon`).
    pub balloon_root: [f32; 2],
    /// The candidate's card on `itemNamePlate`; `None` keeps the model's own texture.
    pub card: Option<&'r ShopCardFace>,
    /// What the candidate costs, which a composed card writes.
    pub price: u32,
    /// Ending receiver (`v0c`): keep `tsu_hanTVEnding` active for this offer.
    pub ending_offer: bool,
    /// Candidate display for this pass.
    pub display: CandidateDisplay<'r>,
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
pub(crate) fn balloon_tip(
    constants: &OverlayLightDef,
    viewport: (u32, u32),
    root: [f32; 2],
    view_projection: &Mat4,
) -> [f32; 2] {
    let clip = math::transform_point4(constants.balloon_anchor, view_projection);
    let px = ((clip[0] / clip[3] + 1.0) * viewport.0 as f32 * 0.5).trunc();
    let py = ((1.0 - clip[1] / clip[3]) * viewport.1 as f32 * 0.5).trunc();
    [
        (px - (viewport.0 / 2) as f32) * UNITS_PER_PIXEL - root[0],
        ((viewport.1 / 2) as f32 - py) * UNITS_PER_PIXEL - root[1],
    ]
}

impl ShopOverlay<'_> {
    /// Balloon vertex 2 XY in TV-root space for the main camera's `view_projection`, from this overlay's viewport and balloon root.
    pub fn projected_balloon_tip(&self, catalog: &Catalog<'_>, view_projection: &Mat4) -> [f32; 2] {
        balloon_tip(&catalog.overlay_constants(), self.viewport, self.balloon_root, view_projection)
    }
}

/// Money dial wheels: one per digit position of `ShopOverlay::dial_positions`.
const DIAL_WHEELS: usize = 8;
/// `100` HGM units per client pixel (`004267e0`/`00426820` scale; the overlay camera size follows it).
pub(crate) const UNITS_PER_PIXEL: f32 = 100.0;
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

/// Overlay camera rows: `c4..c7` = `V*P` and `c8..c11` = `P` (row-vector memory layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayCamera {
    /// View-times-projection rows (`c4..c7`).
    pub pv_rows: [[f32; 4]; 4],
    /// Projection rows (`c8..c11`).
    pub projection_rows: [[f32; 4]; 4],
}

impl OverlayCamera {
    /// The overlay camera of a canvas of `viewport` UI pixels.
    pub(crate) fn of(viewport: (u32, u32)) -> Self {
        let projection = overlay_projection(viewport);
        Self {
            pv_rows: shader_rows(&math::multiply(&overlay_view(), &projection)),
            projection_rows: shader_rows(&projection),
        }
    }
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
    items: Vec<(&'source str, &'source str, CachedClip<'source>)>,
    overlay: Option<ShopOverlay<'source>>,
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
    /// The card to compose for the name plate, when the plate shows one.
    pub card: Option<PreparedCard<'source>>,
}

/// One scene node that references a mesh: scene index, scene name, mesh index.
pub(crate) type MeshNode<'source> = (usize, &'source str, usize);

impl<'source> ShopScene<'source> {
    pub(crate) fn new(
        catalog: &Catalog<'_>,
        assets: &'source SceneAssets,
        pose: &PoseState<'source>,
        clips: &'source ShopClips<'source>,
    ) -> Result<Self, SceneError> {
        let asset = |name: &str| assets.require(name, "shop overlay");
        let tv_asset = asset(catalog.tv_model())?;
        let animate_asset = asset(catalog.tv_animate_model())?;
        let dial_asset = asset(catalog.money_dial_model())?;
        let osaka_asset = asset(catalog.actor_model())?;
        let mut work = ShopWorkspace {
            tv_nodes: mesh_nodes(assets, tv_asset),
            dial_node: mesh_nodes(assets, dial_asset).first().copied(),
            animate_nodes: mesh_nodes(assets, animate_asset),
            ..ShopWorkspace::default()
        };
        // The overlay draws the TV, the animate texture, the dial and what `extra_demand` adds. A pass writes the pose of
        // every node of the model it shows, and a box for each of its submeshes.
        let (extra_draws, palette_rows) = extra_demand(catalog, assets);
        let overlay_draws =
            [tv_asset, animate_asset, dial_asset].iter().map(|&asset| assets.demand(asset).0).sum::<usize>();
        work.draws.reserve(overlay_draws + extra_draws);
        work.palette_rows.reserve(palette_rows);
        let mut items = Vec::with_capacity(clips.items.len());
        for (model, clip) in &clips.items {
            let asset = assets.require(model, "item clip")?;
            items.push((*model, clip.name.as_str(), CachedClip::new_supported(clip, pose, asset)?));
        }
        for asset in candidate_models(catalog, assets).chain([osaka_asset]) {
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

/// The item and bound accessory models the shop can show as its candidate.
fn candidate_models<'a>(catalog: &'a Catalog<'_>, assets: &'a SceneAssets) -> impl Iterator<Item = usize> + 'a {
    catalog
        .item_models()
        .iter()
        .map(|&(_, model, _)| model)
        .chain(catalog.bound_accessories().iter().map(|accessory| accessory.model))
        .filter_map(|model| assets.index_of(model))
}

/// What an open shop adds, at most, to a frame that already holds one of each model, as `(draws, skin palette rows)`: the
/// other dial wheels, the candidate (a second copy of an item or bound accessory, or a few meshes of the actor, which the
/// shop draws without palettes) and the balloon.
pub(crate) fn extra_demand(catalog: &Catalog<'_>, assets: &SceneAssets) -> (usize, usize) {
    let Some(dial) = assets.index_of(catalog.money_dial_model()) else { return (0, 0) };
    let actor = assets.index_of(catalog.actor_model()).map_or(0, |actor| assets.demand(actor).0);
    let (candidate, rows) = candidate_models(catalog, assets)
        .map(|asset| assets.demand(asset))
        .fold((actor, 0), |(draws, rows), (more_draws, more_rows)| (draws.max(more_draws), rows.max(more_rows)));
    ((DIAL_WHEELS - 1) * assets.demand(dial).0 + candidate + 1, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CameraInput;
    use crate::scene::{CameraProjection, PoseWrite, SceneSetup, UiLayout};

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn balloon_refresh_keeps_callback_one_draw_camera_but_uses_callback_last_projection() {
        let store = crate::scene::test_store();
        let catalog = crate::scene::test_catalog();
        let names: Vec<_> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
        let assets = SceneAssets::resolve(&store, &catalog, &names).unwrap();
        let clips = ShopClips::load(&store, &catalog).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
        let mut overlay = ShopOverlay {
            viewport: (640, 480),
            tv_root: [1600.0, -1550.0],
            balloon_root: [1600.0, -1550.0],
            card: None,
            price: 0,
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
        let first_tip = overlay
            .projected_balloon_tip(&catalog, &math::multiply(&retained_camera.view, &retained_camera.projection));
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
        let last_tip =
            overlay.projected_balloon_tip(&catalog, &math::multiply(&live_camera.view, &live_camera.projection));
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
        let catalog = crate::scene::test_catalog();
        let names: Vec<_> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
        let assets = SceneAssets::resolve(&store, &catalog, &names).unwrap();
        let clips = ShopClips::load(&store, &catalog).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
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
