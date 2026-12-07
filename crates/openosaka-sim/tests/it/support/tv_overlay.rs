//! Shared scene setup and preparation for TV overlay tests.
use super::imported::store;
use openosaka_content::ContentStore;
use openosaka_scene::{
    camera::CameraInput,
    overlay::shop::{CandidateDisplay, ShopClips, ShopOverlay, shop_models, tv_item_texture},
    scene::{
        AutonomousScene, CameraProjection, PreparedDraw, SceneAssets, SceneSetup, ShaderFamily, autonomous_models,
    },
};
use openosaka_sim::shop::ShopRoots;
/// Main camera projection of the autonomous scene (`PROJECTION` in openosaka-app).
pub(crate) const PROJECTION: CameraProjection = CameraProjection {
    fov_factor: openosaka_scene::scene::FOV_FACTOR,
    aspect: 4.0 / 3.0,
    near: openosaka_scene::scene::NEAR_PLANE,
    far: openosaka_scene::scene::FAR_PLANE,
};

pub(crate) fn load_source() -> &'static ContentStore {
    store()
}

pub(crate) fn shop_clips(store: &ContentStore) -> ShopClips {
    ShopClips::load(store).unwrap()
}

pub(crate) fn overlay(
    viewport: (u32, u32),
    card: &str,
    display: CandidateDisplay,
    updates: u32,
    tv: f32,
    animate: f32,
) -> ShopOverlay {
    ShopOverlay {
        viewport,
        tv_root: ShopRoots::new(viewport).tv(updates),
        balloon_root: ShopRoots::new(viewport).balloon(updates),
        card: tv_item_texture(card),
        ending_offer: false,
        display,
        dial_positions: [0.0; 8],
        updates,
        spin: 0.01 * updates.saturating_sub(3) as f32,
        tv_query: tv,
        animate_query: animate,
    }
}

pub(crate) fn is_overlay(draw: &PreparedDraw<'_, '_>) -> bool {
    matches!(draw.shader_family, ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat)
        && draw.source_transform_name != "money_dial"
}
pub(crate) fn scene_overlay_draws(overlay: ShopOverlay) -> Vec<(String, String, [f32; 16])> {
    let source = load_source();
    let names: Vec<&str> = autonomous_models().iter().chain(shop_models()).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let clips = shop_clips(source);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    scene.set_shop(Some(overlay)).unwrap();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let pose = osaka.transforms.iter().map(|transform| {
        openosaka_scene::scene::PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)
    });
    scene
        .update(
            pose,
            &[("osaka_face", 1.0)],
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            0.0,
            CameraInput::default(),
            static_source!(osaka),
        )
        .unwrap();
    scene.advance_pass(16.666666, PROJECTION).unwrap();
    scene.finish_pass();
    let prepared = scene.prepare().unwrap();
    prepared
        .draws
        .iter()
        .filter(|draw| !draw.generated && draw.light_index != 0)
        .map(|draw| (assets.assets[draw.asset_index].name.to_string(), draw.geometry.name.to_string(), draw.world))
        .collect()
}
