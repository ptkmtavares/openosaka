//! Native TV overlay draws against captured shop frames.
//! - `controlled-06` open frame at 640x480.
//! - Sale-board UV channels at update 8 and the cap orbit.
/// Authoritative source for tests whose presented pose really is the static HGM pose at the origin instance.
macro_rules! static_source {
    ($model:expr) => {
        &openosaka_scene::scene::model_source($model)
    };
}

use crate::common::{reverse_json, store};
use openosaka_content::ContentStore;
use openosaka_scene::{
    camera::CameraInput,
    scene::{
        AUTONOMOUS_MODELS, AutonomousScene, CLOTHING_SPRITES, CameraProjection, CandidateDisplay, PreparedDraw,
        SHOP_MODELS, SceneAssets, SceneSetup, ShaderFamily, ShopClips, ShopOverlay, UiLayout, candidate_display,
        tv_item_texture,
    },
};
use openosaka_sim::{
    items::ACCESSORY_NODES,
    shop::{Shop, ShopInput, ShopRoots},
};
use serde_json::Value;

/// Main camera projection of the autonomous scene (`PROJECTION` in openosaka-app).
const PROJECTION: CameraProjection = CameraProjection {
    fov_factor: f32::from_bits(0x3989_421d),
    aspect: f32::from_bits(0x3faa_aaab),
    near: f32::from_bits(0x42c8_0000),
    far: f32::from_bits(0x461c_4000),
};

fn load_source() -> &'static ContentStore {
    store()
}

fn shop_clips(store: &ContentStore) -> ShopClips {
    ShopClips::load(store).unwrap()
}

fn overlay(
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

fn close(native: f32, captured: f64) -> bool {
    let captured = captured as f32;
    (native - captured).abs() <= 2e-6 * captured.abs().max(1.0)
}

fn assert_rows(native: &[[f32; 4]; 4], captured: &Value, context: &str) {
    for (row, values) in captured.as_array().unwrap().iter().enumerate() {
        for (column, value) in values.as_array().unwrap().iter().enumerate() {
            assert!(
                close(native[row][column], value.as_f64().unwrap()),
                "{context}: row {row} column {column} native {} captured {value}",
                native[row][column]
            );
        }
    }
}

fn assert_vec(native: [f32; 4], captured: &Value, context: &str) {
    for (lane, value) in captured.as_array().unwrap().iter().enumerate() {
        assert!(
            close(native[lane], value.as_f64().unwrap()),
            "{context}: lane {lane} native {} captured {value}",
            native[lane]
        );
    }
}

fn is_overlay(draw: &PreparedDraw<'_, '_>) -> bool {
    matches!(draw.shader_family, ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat)
        && draw.source_transform_name != "money_dial"
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn open_frame_reproduces_the_captured_overlay_draws() {
    let source = load_source();
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let clips = shop_clips(source);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    // The open frame: before the first update, candidate lightSaber (card only), no wheels.
    scene.set_shop(Some(overlay((640, 480), "lightSaber", CandidateDisplay::Card, 0, 0.0, 0.0))).unwrap();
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

    let camera = prepared.overlay.expect("overlay camera is present while the shop is open");
    let captured = reverse_json("shop-draws-live");
    let captured_draws = captured["frame_and_draws"]["draws"].as_array().unwrap();
    let native: Vec<&PreparedDraw<'_, '_>> = prepared.draws.iter().filter(|draw| is_overlay(draw)).collect();
    // Captured draws 61..74 (14), the balloon (draw 69) included.
    let expected: Vec<&Value> = (61..=74).map(|ordinal| &captured_draws[ordinal]).collect();
    assert_eq!(native.len(), expected.len(), "overlay draw count");
    assert!(native.iter().any(|draw| draw.generated), "the TvBalloon draw is generated");

    for (draw, captured) in native.iter().zip(expected) {
        let ordinal = captured["ordinal"].as_u64().unwrap();
        let context = format!("captured draw {ordinal} ({})", draw.source_transform_name);
        assert_eq!(
            format!("0x{:08x}", draw.shader_family.source_handle()),
            captured["shader_handle"].as_str().unwrap().to_ascii_lowercase(),
            "{context} shader handle"
        );
        assert_eq!(draw.vertex_count as u64, captured["vertex_count"].as_u64().unwrap(), "{context} vertices");
        assert_eq!(draw.primitive_count as u64, captured["primitive_count"].as_u64().unwrap(), "{context} primitives");
        let zwrite = captured["device_render_state"]["ZWriteEnable"].as_str().unwrap() == "0x1";
        assert_eq!(draw.depth_write, zwrite, "{context} ZWriteEnable");
        let texture = draw.texture_resource_name.unwrap_or("dummyTex");
        assert!(
            texture.eq_ignore_ascii_case(captured["texture"]["engine_name"].as_str().unwrap()),
            "{context} texture {texture}"
        );
        let Some(vs) = captured.get("vs_c0_c11") else { continue };
        let wvp: Vec<Value> = (0..4).map(|index| vs[format!("c{index}")].clone()).collect();
        assert_rows(&draw.matrix_rows, &Value::Array(wvp), &format!("{context} c0..c3"));
        let pv: Vec<Value> = (4..8).map(|index| vs[format!("c{index}")].clone()).collect();
        assert_rows(&camera.pv_rows, &Value::Array(pv), &format!("{context} c4..c7"));
        let p: Vec<Value> = (8..12).map(|index| vs[format!("c{index}")].clone()).collect();
        assert_rows(&camera.projection_rows, &Value::Array(p), &format!("{context} c8..c11"));

        let constants = &captured["vs_c74_c84"];
        assert_vec(draw.material_rgba, &constants["c78"], &format!("{context} c78"));
        assert_vec(draw.ambient, &constants["c80"], &format!("{context} c80"));
        let light = &prepared.lights[draw.light_index];
        assert_vec(light.rgba, &constants["c81"], &format!("{context} c81"));
        assert_vec(draw.object_light_position, &constants["c82"], &format!("{context} c82"));
        assert_vec(light.view_position, &constants["c83"], &format!("{context} c83"));
        assert_vec(light.world_position, &constants["c84"], &format!("{context} c84"));
    }
}

/// A shop frame retained across a canvas change (UI viewport 640x480 -> 600x480, aspect 4:3 -> 1.25, the roots of the
/// new viewport) equals the fresh preparation of the same pass on the new canvas: overlay camera, skin matrices and
/// balloon tip exactly, the rest up to the rounding of one translation or rescale. Open frame, first call and later.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn retained_shop_frame_follows_a_new_canvas_like_a_fresh_one() {
    let source = load_source();
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let clips = shop_clips(source);
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let (old, new) = ((640, 480), (600, 480));
    let wide = CameraProjection { aspect: 1.25, ..PROJECTION };
    let near = |a: f32, b: f32| (a - b).abs() <= 2e-5 * a.abs().max(b.abs()).max(1.0);
    for updates in [0, 1, 5] {
        let shop = |viewport| overlay(viewport, "bodyBlade", CandidateDisplay::Item("BODYBLADE"), updates, 4.0, 4.0);
        let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
        scene.set_shop(Some(shop(old))).unwrap();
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
        let mut retained = scene.prepare().unwrap();
        let layout = UiLayout { viewport: new, tv_open: ShopRoots::new(new).tv(0), tv_live: ShopRoots::new(new).tv(1) };
        let to = scene.reprojection(wide.aspect, layout).unwrap();
        retained.reproject(&to);

        scene.set_shop(Some(shop(new))).unwrap();
        scene.advance_pass(16.666666, wide).unwrap();
        scene.finish_pass();
        let fresh = scene.prepare().unwrap();

        assert_eq!(retained.overlay, fresh.overlay, "updates {updates}: overlay camera");
        assert_eq!(retained.camera.projection, fresh.camera.projection, "updates {updates}: main projection");
        assert_eq!(retained.pv_rows, fresh.pv_rows, "updates {updates}: main view projection");
        assert_eq!(retained.draws.len(), fresh.draws.len(), "updates {updates}: draw count");
        assert_eq!(retained.palette_rows.len(), fresh.palette_rows.len(), "updates {updates}: palette rows");
        if updates > 0 {
            assert!(!retained.palette_rows.is_empty(), "BODYBLADE skins carry palette rows");
        }
        for (kept, other) in retained.palette_rows.iter().zip(&fresh.palette_rows) {
            for (row, other_row) in kept.iter().zip(other) {
                assert!(
                    row.iter().zip(other_row).all(|(a, b)| near(*a, *b)),
                    "updates {updates}: palette {kept:?} vs {other:?}"
                );
            }
        }
        for (kept, other) in retained.draws.iter().zip(&fresh.draws) {
            let context = format!("updates {updates}: {}", kept.source_transform_name);
            assert_eq!(kept.source_transform_name, other.source_transform_name, "{context}: draw order");
            assert_eq!(kept.palette_rows, other.palette_rows, "{context}: palette range");
            assert_eq!(
                kept.balloon_tip.map(|tip| tip.map(f32::to_bits)),
                other.balloon_tip.map(|tip| tip.map(f32::to_bits)),
                "{context}: balloon tip"
            );
            assert!(kept.world.iter().zip(&other.world).all(|(a, b)| near(*a, *b)), "{context}: world");
            if kept.shader_family == ShaderFamily::Skin3 {
                assert_eq!(kept.matrix_rows, other.matrix_rows, "{context}: skin projection");
            } else {
                assert!(
                    kept.matrix_rows
                        .iter()
                        .flatten()
                        .zip(other.matrix_rows.iter().flatten())
                        .all(|(a, b)| near(*a, *b)),
                    "{context}: matrix {:?} vs {:?}",
                    kept.matrix_rows,
                    other.matrix_rows
                );
            }
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn sale_board_uv_channels_match_the_captured_update_eight() {
    // The captured UV sample has TVAnimateTexture time floor(0.96 * 8) = 7; it is independent of wheel/controller pairing.
    let source = load_source();
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let clips = shop_clips(source);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    scene.set_shop(Some(overlay((800, 600), "lightSaber", CandidateDisplay::Card, 8, 4.0, 7.0))).unwrap();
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

    let followup = reverse_json("followup-live");
    let frame = followup["q5_texture_channels"]["frames"]
        .as_array()
        .unwrap()
        .iter()
        .find(|frame| frame["frame"] == "u8")
        .unwrap()
        .clone();
    for (texture, c91, c92) in [
        ("shopping_table", [0.973_877, -0.227_076_22, 0.0, 0.12659961], [0.227_076_22, 0.973_877, 0.0, -0.100_476_62]),
        ("shopping_arrowA", [1.0, 0.0, 0.0, 0.428_920_33], [0.0, 1.0, 0.0, 0.0]),
        ("shopping_bubble", [1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 19.217_302]),
        ("shopping_arrowB", [1.0, 0.0, 0.0, -0.835_616], [0.0, 1.0, 0.0, 0.0]),
    ] {
        let draw = prepared
            .draws
            .iter()
            .find(|draw| {
                draw.texture_resource_name == Some(texture) && draw.shader_family == ShaderFamily::OverlayStatic
            })
            .unwrap_or_else(|| panic!("{texture} plane is drawn"));
        for (row, values) in [c91, c92].iter().enumerate() {
            for (column, value) in values.iter().enumerate() {
                assert!(
                    (draw.uv_rows[row][column] - value).abs() <= 1e-5,
                    "{texture} c{} lane {column}: native {} captured {value}",
                    91 + row,
                    draw.uv_rows[row][column]
                );
            }
        }
        assert!(frame[texture]["c91"].is_array(), "captured {texture} record present");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
#[expect(clippy::needless_range_loop, reason = "index loop over parallel fixed-size arrays")]
fn cap_orbit_reproduces_the_captured_world_rows() {
    // The frame label u5 ends a four-callback batch; its matrix uses first-callback spin 0.05 (shop update 5), not the later global 0.08.
    let source = load_source();
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let clips = shop_clips(source);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    scene
        .set_shop(Some(ShopOverlay {
            viewport: (640, 480),
            tv_root: ShopRoots::new((640, 480)).tv(5),
            balloon_root: ShopRoots::new((640, 480)).balloon(5),
            card: tv_item_texture("greenCap"),
            ending_offer: false,
            display: CandidateDisplay::Accessory("capGreenBeret"),
            dial_positions: [0.0; 8],
            updates: 5,
            spin: 0.05,
            tv_query: 4.0,
            animate_query: 4.0,
        }))
        .unwrap();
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

    let cap = prepared
        .draws
        .iter()
        .find(|draw| is_overlay(draw) && draw.geometry.name == "capGreenBeretShape_042")
        .expect("the cap is drawn");
    assert_eq!(cap.geometry.name, "capGreenBeretShape_042");
    assert_eq!(cap.shader_family, ShaderFamily::OverlayRoom);

    let expected: [[f32; 4]; 4] = [
        [329.480_74, 190.463_65, -16.487_78, 0.0],
        [-190.225_14, 329.893_04, 9.528_756, 0.0],
        [19.043_213, -0.008_274_249, 380.451_26, 0.0],
        [21_375.309, -37_041.59, 10316.502, 1.0],
    ];
    for row in 0..4 {
        for column in 0..4 {
            let tolerance = if row == 3 { 1.0 } else { 0.05 };
            assert!(
                (cap.world[row * 4 + column] - expected[row][column]).abs() <= tolerance,
                "cap world row {row} column {column}: native {} captured {}",
                cap.world[row * 4 + column],
                expected[row][column]
            );
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn overlay_draws_are_sorted_by_depth_as_captured() {
    // ZWrite-on draws by descending z, then the ZWrite-off planes by ascending z (live draw order).
    let source = load_source();
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let clips = shop_clips(source);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    scene
        .set_shop(Some(overlay((800, 600), "greenCap", CandidateDisplay::Accessory("capGreenBeret"), 80, 0.8, 76.0)))
        .unwrap();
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
    let overlay_draws: Vec<_> = prepared.draws.iter().filter(|draw| is_overlay(draw)).collect();
    let on: Vec<f32> = overlay_draws.iter().filter(|draw| draw.depth_write).map(|draw| draw.world[14]).collect();
    let off: Vec<f32> = overlay_draws.iter().filter(|draw| !draw.depth_write).map(|draw| draw.world[14]).collect();
    assert!(on.windows(2).all(|pair| pair[0] >= pair[1]), "ZWrite-on draws descend in z: {on:?}");
    assert!(off.windows(2).all(|pair| pair[0] <= pair[1]), "ZWrite-off planes ascend in z: {off:?}");
    let on_first = overlay_draws.iter().position(|draw| !draw.depth_write).unwrap();
    assert!(overlay_draws[..on_first].iter().all(|draw| draw.depth_write), "all ZWrite-on draws come first");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn clothing_sprites_follow_the_constructor_literals() {
    // `jazi` passes `clothR_jaziRed` (captured sprite); every clothing sprite is in the catalog.
    assert_eq!(candidate_display("jazi", true, None), CandidateDisplay::Clothing("CLOTHR_JAZIRED".to_string()));
    assert_eq!(candidate_display("jazi", false, None), CandidateDisplay::Card);
    assert_eq!(CLOTHING_SPRITES.len(), 22);
    let sprites = store().list_prefix("textures/CLOTHR_");
    for &(key, sprite) in CLOTHING_SPRITES {
        assert!(sprites.contains(&format!("textures/{sprite}").as_str()), "{key}: {sprite} missing from the content");
    }
}

/// Draws of one shop candidate display at update 4 (spin 0.01) on the 640x480 root: the item overlay
/// draws only, as `(geometry name, world matrix)`.
fn candidate_draws(display: CandidateDisplay) -> Vec<(String, [f32; 16])> {
    candidate_draws_with_shop(ShopOverlay {
        viewport: (640, 480),
        tv_root: ShopRoots::new((640, 480)).tv(4),
        balloon_root: ShopRoots::new((640, 480)).balloon(4),
        card: None,
        display,
        ending_offer: false,
        dial_positions: [0.0; 8],
        updates: 4,
        spin: 0.01,
        tv_query: 4.0,
        animate_query: 4.0,
    })
}

fn candidate_draws_with_shop(overlay: ShopOverlay) -> Vec<(String, [f32; 16])> {
    let candidate_asset = match &overlay.display {
        CandidateDisplay::Item(model) => Some(*model),
        CandidateDisplay::Accessory(_) => Some("OSAKA"),
        _ => None,
    };
    scene_overlay_draws(overlay)
        .into_iter()
        .filter(|(asset, _, _)| candidate_asset.is_none_or(|candidate| asset.as_str() == candidate))
        .map(|(_, geometry, world)| (geometry, world))
        .collect()
}

fn scene_overlay_draws(overlay: ShopOverlay) -> Vec<(String, String, [f32; 16])> {
    let source = load_source();
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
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

fn translation_of(world: &[f32; 16]) -> [f32; 3] {
    [world[12], world[13], world[14]]
}

fn scale_of(world: &[f32; 16]) -> f32 {
    (world[0] * world[0] + world[1] * world[1] + world[2] * world[2]).sqrt()
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn lightsaber_item_placement_reproduces_the_captured_rows() {
    // Live capture: `tsukaShape_001` (scale 461.05) and `haShape_000` at one translation, update 4.
    // The tsuka scale is 7000 / 15.1827 (the bounds half-extent is the tsuka radius; the ha box is scaled by 0.154).
    let draws = candidate_draws(CandidateDisplay::Item("LIGHTSABER"));
    let (_, tsuka) = draws.iter().find(|(name, _)| name == "tsukaShape_001").expect("tsuka is drawn");
    let captured = [-8_791.413, 10_881.902, 10_055.231];
    for (lane, value) in translation_of(tsuka).iter().zip(captured) {
        assert!((lane - value).abs() <= 0.1, "tsuka translation {lane} vs captured {value}");
    }
    assert!((scale_of(tsuka) - 461.04988).abs() <= 0.02, "tsuka scale {}", scale_of(tsuka));
    // ha is driven by the item clip (`OSAKALIGHTSABERHANDLE00`, constant `ha` scale 0.154287): 461.05 x 0.154287 = 71.134,
    // the captured world scale.
    let (_, ha) = draws.iter().find(|(name, _)| name == "haShape_000").expect("ha is drawn");
    assert!((scale_of(ha) - 71.134).abs() <= 0.01, "ha scale {}", scale_of(ha));
    for (lane, value) in translation_of(ha).iter().zip(captured) {
        assert!((lane - value).abs() <= 0.1, "ha translation {lane} vs captured {value}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn door_item_placement_reproduces_the_captured_rows() {
    // Live capture: `doorRotShape_000`, `doorRotShape_001` and `doorFrameShape_002`, scale 66.667 = 7000 / 105.
    let draws = candidate_draws(CandidateDisplay::Item("DOOR"));
    let rot = [-4_226.211, 8_298.504, 9_745.252];
    let frame = [4_198.948, 13298.5, -13_806.842];
    for name in ["doorRotShape_000", "doorRotShape_001"] {
        let (_, world) = draws.iter().find(|(geometry, _)| geometry == name).expect("door rot is drawn");
        for (lane, value) in translation_of(world).iter().zip(rot) {
            assert!((lane - value).abs() <= 0.1, "{name} translation {lane} vs captured {value}");
        }
        assert!((scale_of(world) - 66.666664).abs() <= 0.01, "{name} scale {}", scale_of(world));
    }
    let (_, world) = draws.iter().find(|(geometry, _)| geometry == "doorFrameShape_002").expect("door frame is drawn");
    for (lane, value) in translation_of(world).iter().zip(frame) {
        assert!((lane - value).abs() <= 0.1, "door frame translation {lane} vs captured {value}");
    }
    assert!((scale_of(world) - 66.666664).abs() <= 0.01, "door frame scale {}", scale_of(world));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_item_model_places_its_receiver_groups() {
    // BODYBLADE's receiver also submits its constructor-backed `bodyBlade` group: its Handling group is a
    // skeleton, while the visible mesh is a sibling. No blade visibility gate is forced.
    for &(key, model, _) in openosaka_scene::scene::ITEM_MODELS {
        let draws = candidate_draws(CandidateDisplay::Item(model));
        assert!(!draws.is_empty(), "{key}: model {model} draws no item meshes");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn bodyblade_secondary_group_matches_live_skinned_draws_across_the_advertisement() {
    let evidence = reverse_json("bodyblade-visual-live");
    let source = load_source();
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let clips = shop_clips(source);
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    for frame in evidence["draw_frames"].as_array().unwrap() {
        let update = frame["first_callback_update"].as_u64().unwrap() as u32;
        let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
        let mut shop = overlay((640, 480), "bodyBlade", CandidateDisplay::Item("BODYBLADE"), update, 0.0, 0.0);
        shop.spin = f32::from_bits(frame["spin_word"].as_u64().unwrap() as u32);
        scene.set_shop(Some(shop)).unwrap();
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
        let blade: Vec<_> = prepared
            .draws
            .iter()
            .filter(|draw| {
                draw.light_index == 2
                    && draw.source_mesh_name == "bodyBladeShape"
                    && draw.shader_family == ShaderFamily::Skin3
            })
            .collect();
        let expected = frame["draws"].as_array().unwrap();
        assert_eq!(blade.len(), 2, "both captured black/yellow submeshes are visible");
        for (draw, captured) in blade.iter().zip(expected) {
            assert_eq!(draw.geometry.name, captured["geometry"].as_str().unwrap());
            assert_eq!(draw.vertex_count, captured["vertex_count"].as_u64().unwrap() as u32);
            assert_eq!(draw.shader_family, ShaderFamily::Skin3);
            assert_eq!(draw.matrix_register_base, 8);
            assert_rows(&draw.matrix_rows, &captured["projection_rows"], "BODYBLADE overlay projection");
            let palette = &prepared.palette_rows[draw.palette_rows.clone()];
            let expected_palette = captured["palette_rows"].as_array().unwrap();
            assert_eq!(palette.len(), expected_palette.len());
            for (bone, expected) in palette.iter().zip(expected_palette) {
                for (row, expected) in bone.iter().zip(expected.as_array().unwrap()) {
                    assert_vec(*row, expected, "BODYBLADE live bone matrix");
                }
            }
        }
    }
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_REVERSE)"]
fn balloon_projected_tip_matches_live_upload_words_not_the_immutable_source() {
    let evidence = reverse_json("balloon-buffer-live");
    for sample in evidence["samples"].as_array().unwrap() {
        let mut shop = overlay((640, 480), "bodyBlade", CandidateDisplay::Item("BODYBLADE"), 1, 0.0, 0.0);
        shop.balloon_root =
            std::array::from_fn(|lane| f32::from_bits(sample["root_words"][lane].as_u64().unwrap() as u32));
        let projection: [f32; 16] =
            std::array::from_fn(|lane| f32::from_bits(sample["product_words"][lane].as_u64().unwrap() as u32));
        let tip = shop.projected_balloon_tip(&projection);
        for (lane, value) in tip.iter().enumerate() {
            assert_eq!(value.to_bits(), sample["uploaded_words"][10 + lane].as_u64().unwrap() as u32);
        }
        assert_eq!(sample["after_words"], sample["uploaded_words"], "exact staging -> locked VB copy");
        for lane in (0..15).filter(|lane| *lane != 10 && *lane != 11) {
            assert_eq!(sample["source_words"][lane], sample["uploaded_words"][lane], "only v2.xy changes");
        }
    }
}

/// 800x600: the original projects the balloon anchor to client pixel (509, 234) (output words `[509, 234]`).
/// Vertex 2 is `((509-400)*100 - root.x, (300-234)*100 - root.y)`;
/// the first shop call stores it with the open writer's root, every later call with the live root `0xc5865ffe`.
#[test]
fn balloon_tip_words_at_800x600_follow_the_first_call_root() {
    // Row-vector projection that maps the fixed anchor to clip (0.27375, 0.21833334, 0, 1): pixel (509.5, 234.5) truncates to (509, 234).
    let mut projection = [0.0f32; 16];
    projection[12] = 0.27375;
    projection[13] = 0.21833334;
    projection[15] = 1.0;
    let tip = |updates| {
        overlay((800, 600), "bodyBlade", CandidateDisplay::Item("BODYBLADE"), updates, 0.0, 0.0)
            .projected_balloon_tip(&projection)
            .map(f32::to_bits)
    };
    assert_eq!(tip(1), [15200.0f32.to_bits(), 4250.0f32.to_bits()], "first call: open writer root -4300.0");
    assert_eq!(tip(2), [15_199.999_f32.to_bits(), 4250.0f32.to_bits()], "later calls: live root c5865ffe");
    assert_eq!(tip(3), tip(2));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn chiyocap_uses_its_constructor_backed_osaka_node() {
    for &(key, node) in &ACCESSORY_NODES {
        assert_eq!(candidate_display(key, false, Some(node)), CandidateDisplay::Accessory(node), "{key}");
    }
    let node = ACCESSORY_NODES.iter().find(|(key, _)| *key == "chiyoCap").unwrap().1;
    let display = candidate_display("chiyoCap", false, Some(node));
    assert_eq!(display, CandidateDisplay::Accessory(node));
    assert!(!candidate_draws(display).is_empty(), "chiyoCap draws its OSAKA geometry");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn ending_offer_keeps_the_ending_clip_after_update_one() {
    let draws = candidate_draws_with_shop(ShopOverlay {
        viewport: (640, 480),
        tv_root: ShopRoots::new((640, 480)).tv(1),
        balloon_root: ShopRoots::new((640, 480)).balloon(1),
        card: tv_item_texture("ending"),
        display: candidate_display("ending", false, None),
        ending_offer: true,
        dial_positions: [0.0; 8],
        updates: 1,
        spin: 0.0,
        tv_query: 0.0,
        animate_query: 0.0,
    });
    let mascot: Vec<_> = draws.iter().filter(|(name, _)| name.starts_with("chiyoPapa_TV")).collect();
    assert!(!mascot.is_empty(), "ending pose draws a mascot variant");
    assert!(
        mascot.iter().all(|(_, world)| (world[12] + 14_400.0).abs() < 0.01),
        "update one keeps the tsu_hanTVEnding t=0 pose"
    );
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn ending_offer_omits_the_normal_item_card_without_resizing_the_tv() {
    // CONFIRMED: Runtime ending800-02 first/u8/u40 byte-joined submissions omit
    // itemNamePlateShape_061; normal s800-02 submits it. Both use the same
    // MoneyBoxWaku/TVwaku/backPlane world matrices at the open frame.
    let mut ending = overlay((800, 600), "ending", CandidateDisplay::Card, 0, 0.0, 0.0);
    ending.ending_offer = true;
    let ending_draws = scene_overlay_draws(ending);
    let normal_draws = scene_overlay_draws(overlay((800, 600), "lightSaber", CandidateDisplay::Card, 0, 0.0, 0.0));
    assert!(
        !ending_draws.iter().any(|(_, geometry, _)| geometry == "itemNamePlateShape_061"),
        "ending must not display the HGM's default kotatsu card"
    );
    assert!(normal_draws.iter().any(|(_, geometry, _)| geometry == "itemNamePlateShape_061"));
    for (geometry, words) in [
        ("MoneyBoxWakuShape_060", [0xc6d1_6d6f, 0xc4d0_af40, 0x461c_4000]),
        ("TVwakuShape_060", [0xc69e_9800, 0x465e_f460, 0x461c_4000]),
        ("backPlaneShape_000", [0xc69e_9800, 0x4660_3800, 0]),
    ] {
        let matrix =
            |draws: &[(String, String, [f32; 16])]| draws.iter().find(|(_, name, _)| name == geometry).unwrap().2;
        let normal = matrix(&normal_draws);
        let ending = matrix(&ending_draws);
        assert_eq!(ending.map(f32::to_bits), normal.map(f32::to_bits), "{geometry}");
        assert_eq!(
            [ending[12], ending[13], ending[14]].map(f32::to_bits),
            words,
            "independent Source open-frame translation for {geometry}"
        );
        assert_eq!([ending[0], ending[5], ending[10]], [1.0; 3], "{geometry} keeps the original unit scale");
    }
    for (update, tv, animate) in [(8, 4.0, 7.0), (40, 35.0, 38.0)] {
        let mut ending = overlay((800, 600), "ending", CandidateDisplay::Card, update, tv, animate);
        ending.ending_offer = true;
        assert!(
            !scene_overlay_draws(ending).iter().any(|(_, geometry, _)| geometry == "itemNamePlateShape_061"),
            "ending has no item card at captured update {update}"
        );
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn eased_wheel_three_matrix_matches_the_batched_capture() {
    let source = load_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("lightSaber", 7800, false, balance);
    // Original frame 32 ends the batch whose draw record began at callback update 29.
    for update in 1..=29 {
        let input = if update == 17 {
            ShopInput { click: Some((68, 172)), viewport: (640, 480) }
        } else {
            ShopInput::default()
        };
        assert!(shop.update(16.666666, input, &mut balance, &mut items));
    }
    let view = shop.view();
    assert_eq!(view.dial_positions[3], 5.2499948);
    let overlay = ShopOverlay {
        viewport: (640, 480),
        tv_root: ShopRoots::new((640, 480)).tv(view.updates),
        balloon_root: ShopRoots::new((640, 480)).balloon(view.updates),
        card: None,
        display: CandidateDisplay::Card,
        ending_offer: false,
        dial_positions: view.dial_positions,
        updates: view.updates,
        spin: view.spin,
        tv_query: view.tv_clip_time.trunc(),
        animate_query: view.animate_clip_time.trunc(),
    };
    let draws = scene_overlay_draws(overlay);
    let wheel = draws
        .iter()
        .find(|(asset, geometry, world)| {
            asset == "MONEYDIAL" && geometry == "money_dialShape_000" && world[12] == -17_400.0
        })
        .expect("wheel 3 is drawn")
        .2;
    let capture = reverse_json("shop-draws-live");
    let controller = capture["money_dial"]["submission_lag_search_controlled_06"]["wheel3_at_best_lag"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["update"] == 32)
        .unwrap();
    assert_eq!(controller["controller_update"], 29);
    assert_eq!(controller["controller_value"], 5.0);
    assert_eq!(controller["controller_rate"], 50.0);
    assert_eq!(controller["angle_digits"], 5.24999454);
    let matrix = capture["money_dial"]["controlled_06_samples_8_wheels_x_8_updates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|frame| frame["update"] == 32)
        .unwrap()["wheels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|wheel| wheel["wheel"] == 3)
        .unwrap();
    assert_eq!(matrix["rotation_in_digits_36deg"], 5.24999454);
    let theta = matrix["rotation_about_x_degrees"].as_f64().unwrap().to_radians();
    assert!((f64::from(wheel[5]) - theta.cos()).abs() < 0.00001);
    assert!((f64::from(wheel[6]) - theta.sin()).abs() < 0.00001);
}
