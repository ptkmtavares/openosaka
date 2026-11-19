use super::*;
use crate::camera::CameraInput;
use crate::scene::assets::AUTONOMOUS_MODELS;
use crate::scene::prepared::UiLayout;
use crate::scene::setup::{CameraProjection, PoseWrite, SceneSetup};

fn words<const N: usize>(text: &str) -> [u32; N] {
    let mut parts = text.split(',');
    let output = std::array::from_fn(|_| u32::from_str_radix(parts.next().unwrap(), 16).unwrap());
    assert!(parts.next().is_none());
    output
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn balloon_refresh_keeps_callback_one_draw_camera_but_uses_callback_last_projection() {
    let fixture = std::fs::read_to_string(
        openosaka_testkit::runtime().join("bodyblade-balloon-20261011-01/balloon-refresh-fixture.tsv"),
    )
    .unwrap();
    let snapshots: Vec<_> = fixture
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split('\t');
            let update = fields.next().unwrap().parse::<u32>().unwrap();
            let target = words::<3>(fields.next().unwrap()).map(f32::from_bits);
            let scalar = f32::from_bits(u32::from_str_radix(fields.next().unwrap(), 16).unwrap());
            let tip = words::<2>(fields.next().unwrap());
            let product = words::<16>(fields.next().unwrap()).map(f32::from_bits);
            assert!(fields.next().is_none());
            (update, target, scalar, tip, product)
        })
        .collect();
    assert_eq!(snapshots.len(), 2);
    let first = snapshots[0];
    let last = snapshots[1];
    assert_ne!(first.3, last.3, "captured callbacks must cross an integer pixel boundary");
    let store = crate::test_content::store();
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
        updates: first.0,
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
    scene.set_shop(Some(overlay.clone())).unwrap();
    // Seed only the existing real setter's committed inputs reconstructed from captured P/VP.
    // This regression tests consumption/phase separation, not the separately verified camera FSM.
    scene.camera.bootstrap(first.2, first.1);
    scene
        .advance_pass(
            16.666666,
            CameraProjection {
                fov_factor: f32::from_bits(0x3989_421d),
                aspect: f32::from_bits(0x3faa_aaab),
                near: 100.0,
                far: 10000.0,
            },
        )
        .unwrap();
    scene.finish_pass();
    let mut prepared = scene.prepare().unwrap();
    let retained_camera = prepared.camera;
    let captured_first = overlay.projected_balloon_tip(&first.4).map(f32::to_bits);
    assert_eq!(captured_first, first.3);
    let tip = prepared
        .draws
        .iter()
        .find(|draw| draw.source_transform_name == "TvBalloon")
        .unwrap()
        .balloon_tip
        .unwrap()
        .map(f32::to_bits);
    assert_eq!(tip, first.3, "callback-one setter reproduces exact measured tip words");

    overlay.updates = last.0;
    scene.set_shop(Some(overlay.clone())).unwrap();
    scene.camera.bootstrap(last.2, last.1);
    scene.refresh_shop_balloon(&mut prepared).unwrap();
    assert_eq!(prepared.camera.view, retained_camera.view);
    assert_eq!(prepared.camera.projection, retained_camera.projection);
    assert_eq!(overlay.projected_balloon_tip(&last.4).map(f32::to_bits), last.3);
    let draw = prepared.draws.iter().find(|draw| draw.source_transform_name == "TvBalloon").unwrap();
    assert_eq!(
        draw.balloon_tip.unwrap().map(f32::to_bits),
        last.3,
        "callback-last actual snapshot replaces the first tip without replacing its queued camera"
    );
    let mut scratch = [0u8; 60];
    let bytes = draw.generated_vertex_bytes(&mut scratch).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), last.3[0]);
    assert_eq!(u32::from_le_bytes(bytes[44..48].try_into().unwrap()), last.3[1]);
}

/// A retained frame keeps the FOV it was captured with when the canvas changes, although the live camera's zoom
/// has moved on since (later catch-up callbacks): only `P[0]` follows the new aspect, to the bits of a fresh
/// projection with the captured scalar. Rows 1..3 of the perspective draws are untouched; skins take `P` exactly.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn reprojection_keeps_the_captured_fov_while_the_live_zoom_moves() {
    let store = crate::test_content::store();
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
        fov_factor: f32::from_bits(0x3989_421d),
        aspect: f32::from_bits(0x3faa_aaab),
        near: 100.0,
        far: 10000.0,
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
    assert_eq!(shown.camera.projection.map(f32::to_bits), fresh.map(f32::to_bits), "projection of the captured scalar");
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
