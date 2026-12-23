//! TV overlay comparisons with captured original frames.
use super::support::reverse_json;
use crate::support::scene_catalog;
use crate::support::tv_overlay::{PROJECTION, is_overlay, load_source, overlay, scene_overlay_draws, shop_clips};
use openosaka_scene::{
    camera::CameraInput,
    overlay::shop::{CandidateDisplay, ShopOverlay},
    scene::{AutonomousScene, PreparedDraw, SceneAssets, SceneSetup, ShaderFamily},
};
use openosaka_sim::shop::{Shop, ShopInput, ShopRoots};
use serde_json::Value;
fn close(native: f32, captured: f64) -> bool {
    let captured = captured as f32;
    (native - captured).abs() <= 2e-6 * captured.abs().max(1.0)
}

fn assert_rows(native: &[[f32; 4]; 4], captured: &Value, context: &str) {
    assert_eq!(captured.as_array().unwrap().len(), native.len(), "{context} row count");
    for (row, values) in captured.as_array().unwrap().iter().enumerate() {
        assert_eq!(values.as_array().unwrap().len(), native[row].len(), "{context} row {row} length");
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
    assert_eq!(captured.as_array().unwrap().len(), native.len(), "{context} length");
    for (lane, value) in captured.as_array().unwrap().iter().enumerate() {
        assert!(
            close(native[lane], value.as_f64().unwrap()),
            "{context}: lane {lane} native {} captured {value}",
            native[lane]
        );
    }
}
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn open_frame_reproduces_the_captured_overlay_draws() {
    let source = load_source();
    let catalog = scene_catalog();
    let names: Vec<&str> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let clips = shop_clips(source, &catalog);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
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
        let vs = captured.get("vs_c0_c11").unwrap_or_else(|| panic!("{context}: missing vertex constants"));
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
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn sale_board_uv_channels_match_the_captured_update_eight() {
    // The captured UV sample has TVAnimateTexture time floor(0.96 * 8) = 7; it is independent of wheel/controller pairing.
    let source = load_source();
    let catalog = scene_catalog();
    let names: Vec<&str> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let clips = shop_clips(source, &catalog);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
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
        .unwrap();
    for texture in ["shopping_table", "shopping_arrowA", "shopping_bubble", "shopping_arrowB"] {
        let draw = prepared
            .draws
            .iter()
            .find(|draw| {
                draw.texture_resource_name == Some(texture) && draw.shader_family == ShaderFamily::OverlayStatic
            })
            .unwrap_or_else(|| panic!("{texture} plane is drawn"));
        for (row, register) in ["c91", "c92"].iter().enumerate() {
            let captured = frame[texture][register].as_array().unwrap();
            assert_eq!(captured.len(), draw.uv_rows[row].len(), "{texture} {register} length");
            for (column, value) in captured.iter().enumerate() {
                let value = value.as_f64().unwrap() as f32;
                assert!(
                    (draw.uv_rows[row][column] - value).abs() <= 1e-5,
                    "{texture} {register} lane {column}: native {} captured {value}",
                    draw.uv_rows[row][column]
                );
            }
        }
    }
}
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn bodyblade_secondary_group_matches_live_skinned_draws_across_the_advertisement() {
    let evidence = reverse_json("bodyblade-visual-live");
    let source = load_source();
    let catalog = scene_catalog();
    let names: Vec<&str> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let clips = shop_clips(source, &catalog);
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let frames = evidence["draw_frames"].as_array().unwrap();
    assert!(!frames.is_empty(), "captured bodyBlade frames");
    for frame in frames {
        let update = frame["first_callback_update"].as_u64().unwrap() as u32;
        let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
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
        assert_eq!(expected.len(), blade.len(), "captured bodyBlade draw count at update {update}");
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
                assert_eq!(bone.len(), expected.as_array().unwrap().len(), "BODYBLADE bone row count");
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
        let tip = shop.projected_balloon_tip(&scene_catalog(), &projection);
        for (lane, value) in tip.iter().enumerate() {
            assert_eq!(value.to_bits(), sample["uploaded_words"][10 + lane].as_u64().unwrap() as u32);
        }
        assert_eq!(sample["after_words"], sample["uploaded_words"], "exact staging -> locked VB copy");
        for lane in (0..15).filter(|lane| *lane != 10 && *lane != 11) {
            assert_eq!(sample["source_words"][lane], sample["uploaded_words"][lane], "only v2.xy changes");
        }
    }
}
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn eased_wheel_three_matrix_matches_the_batched_capture() {
    let source = load_source();
    let mut shop = Shop::new(source, &crate::support::tables()).unwrap();
    let mut items = openosaka_sim::items::from_save(&crate::support::tables(), &[]);
    let mut balance = openosaka_sim::Money::new(7940);
    shop.open("lightSaber", 7800, false, balance.get());
    // Original frame 32 ends the batch whose draw record began at callback update 29.
    for update in 1..=29 {
        let input = if update == 17 {
            ShopInput { click: Some((68, 172)), viewport: (640, 480) }
        } else {
            ShopInput::default()
        };
        assert_eq!(shop.update(16.666666, input, &mut balance, &mut items), openosaka_sim::shop::ShopTick::Active);
    }
    let view = shop.view();
    let overlay = ShopOverlay {
        viewport: (640, 480),
        tv_root: ShopRoots::new((640, 480)).tv(view.updates),
        balloon_root: ShopRoots::new((640, 480)).balloon(view.updates),
        card: None,
        price: 0,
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
    let captured_angle = controller["angle_digits"].as_f64().unwrap();
    assert!((f64::from(view.dial_positions[3]) - captured_angle).abs() < 0.00001);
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
    assert_eq!(matrix["rotation_in_digits_36deg"], controller["angle_digits"]);
    let theta = matrix["rotation_about_x_degrees"].as_f64().unwrap().to_radians();
    assert!((f64::from(wheel[5]) - theta.cos()).abs() < 0.00001);
    assert!((f64::from(wheel[6]) - theta.sin()).abs() < 0.00001);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn item_placement_matches_live_captured_rows() {
    for (model, rows) in [
        (
            "LIGHTSABER",
            &[
                ("tsukaShape_001", [-8_791.413, 10_881.902, 10_055.231], 461.04988, 0.02),
                ("haShape_000", [-8_791.413, 10_881.902, 10_055.231], 71.134, 0.01),
            ][..],
        ),
        (
            "DOOR",
            &[
                ("doorRotShape_000", [-4_226.211, 8_298.504, 9_745.252], 66.666664, 0.01),
                ("doorRotShape_001", [-4_226.211, 8_298.504, 9_745.252], 66.666664, 0.01),
                ("doorFrameShape_002", [4_198.948, 13_298.5, -13_806.842], 66.666664, 0.01),
            ][..],
        ),
    ] {
        let mut shop = overlay((640, 480), "lightSaber", CandidateDisplay::Item(model), 4, 4.0, 4.0);
        shop.card = None;
        shop.spin = 0.01;
        let draws = scene_overlay_draws(shop);
        for &(geometry, translation, scale, tolerance) in rows {
            let (_, _, world) = draws
                .iter()
                .find(|(asset, name, _)| asset == model && name == geometry)
                .unwrap_or_else(|| panic!("{model}/{geometry} was not drawn"));
            for (actual, expected) in world[12..15].iter().zip(translation) {
                assert!((actual - expected).abs() <= 0.1, "{geometry}: translation {actual} != {expected}");
            }
            let actual = (world[0] * world[0] + world[1] * world[1] + world[2] * world[2]).sqrt();
            assert!((actual - scale).abs() <= tolerance, "{geometry}: scale {actual} != {scale}");
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn open_frame_placements_match_the_captured_800_by_600_rows() {
    // Original captures: s800-02 (normal) and ending800-02 (ending), first submissions.
    for (key, ending) in [("lightSaber", false), ("ending", true)] {
        let mut shop = overlay((800, 600), key, CandidateDisplay::Card, 0, 0.0, 0.0);
        shop.ending_offer = ending;
        let draws = scene_overlay_draws(shop);
        for (geometry, words) in [
            ("MoneyBoxWakuShape_060", [0xc6d1_6d6f, 0xc4d0_af40, 0x461c_4000]),
            ("TVwakuShape_060", [0xc69e_9800, 0x465e_f460, 0x461c_4000]),
            ("backPlaneShape_000", [0xc69e_9800, 0x4660_3800, 0]),
        ] {
            let (_, _, world) = draws.iter().find(|(_, name, _)| name == geometry).unwrap();
            assert_eq!([world[12], world[13], world[14]].map(f32::to_bits), words, "{key}/{geometry}");
        }
    }
}
