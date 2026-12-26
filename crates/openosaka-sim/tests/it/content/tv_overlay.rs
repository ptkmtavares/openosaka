//! Native TV overlay draws against captured shop frames.
//! - `controlled-06` open frame at 640x480.
//! - Sale-board UV channels at update 8 and the cap orbit.
use crate::support::imported::store;
use crate::support::tv_overlay::{PROJECTION, is_overlay, load_source, overlay, scene_overlay_draws, shop_clips};
use crate::support::{scene_catalog, tables};
use openosaka_scene::{
    camera::CameraInput,
    overlay::shop::{CandidateDisplay, ShopOverlay, candidate_display, shop_card},
    scene::{AutonomousScene, CameraProjection, SceneAssets, SceneSetup, ShaderFamily, UiLayout},
};
use openosaka_sim::shop::ShopRoots;

/// A shop frame retained across a canvas change (UI viewport 640x480 -> 600x480, aspect 4:3 -> 1.25, the roots of the
/// new viewport) equals the fresh preparation of the same pass on the new canvas: overlay camera, skin matrices and
/// balloon tip exactly, the rest up to the rounding of one translation or rescale. Open frame, first call and later.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn retained_shop_frame_follows_a_new_canvas_like_a_fresh_one() {
    let source = load_source();
    let catalog = scene_catalog();
    let names: Vec<&str> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let clips = shop_clips(source, &catalog);
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let (old, new) = ((640, 480), (600, 480));
    let wide = CameraProjection { aspect: 1.25, ..PROJECTION };
    let near = |a: f32, b: f32| (a - b).abs() <= 2e-5 * a.abs().max(b.abs()).max(1.0);
    for updates in [0, 1, 5] {
        let shop = |viewport| overlay(viewport, "bodyBlade", CandidateDisplay::Item("BODYBLADE"), updates, 4.0, 4.0);
        let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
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
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn cap_orbit_reproduces_the_captured_world_rows() {
    // The frame label u5 ends a four-callback batch; its matrix uses first-callback spin 0.05 (shop update 5), not the later global 0.08.
    let source = load_source();
    let catalog = scene_catalog();
    let names: Vec<&str> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let clips = shop_clips(source, &catalog);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
    scene
        .set_shop(Some(ShopOverlay {
            viewport: (640, 480),
            tv_root: ShopRoots::new((640, 480)).tv(5),
            balloon_root: ShopRoots::new((640, 480)).balloon(5),
            card: shop_card(&scene_catalog(), "greenCap"),
            price: 0,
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
    let catalog = scene_catalog();
    let names: Vec<&str> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let clips = shop_clips(source, &catalog);
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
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
    assert_eq!(candidate_display(&scene_catalog(), "jazi", true, None), CandidateDisplay::Clothing("CLOTHR_JAZIRED"));
    assert_eq!(candidate_display(&scene_catalog(), "jazi", false, None), CandidateDisplay::Card);
    let sprites = store().list_prefix("textures/CLOTHR_");
    let catalog = scene_catalog();
    for &(key, sprite) in catalog.clothing_sprites() {
        assert!(sprites.contains(&format!("textures/{sprite}").as_str()), "{key}: {sprite} missing from the content");
    }
}

/// Draws of one shop candidate display at update 4 (spin 0.01) on the 640x480 root: the item overlay
/// draws only, as `(geometry name, world matrix)`.
fn candidate_draws(display: CandidateDisplay) -> Vec<(String, [f32; 16])> {
    candidate_draws_with_shop(candidate_overlay(display))
}

/// The shop showing `display` at update 4 (spin 0.01) on the 640x480 root.
fn candidate_overlay(display: CandidateDisplay) -> ShopOverlay {
    ShopOverlay {
        viewport: (640, 480),
        tv_root: ShopRoots::new((640, 480)).tv(4),
        balloon_root: ShopRoots::new((640, 480)).balloon(4),
        card: None,
        price: 0,
        display,
        ending_offer: false,
        dial_positions: [0.0; 8],
        updates: 4,
        spin: 0.01,
        tv_query: 4.0,
        animate_query: 4.0,
    }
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

/// The model's displayed vertices must stay within the TV rectangle, regardless of the model's local origin and scale.
fn check_item_in_tv(model: &'static str) {
    let asset = store().load_model(model).unwrap();
    let root = ShopRoots::new((640, 480)).tv(4);
    let draws = candidate_draws(CandidateDisplay::Item(model));
    assert!(!draws.is_empty(), "{model}: no item geometry");
    for (name, world) in draws {
        let geometry = asset.geometries.iter().find(|geometry| geometry.name == name).unwrap();
        for (index, vertex) in geometry.vertex_bytes.chunks_exact(geometry.stride as usize).enumerate() {
            let xyz =
                std::array::from_fn(|axis| f32::from_le_bytes(vertex[axis * 4..axis * 4 + 4].try_into().unwrap()));
            let position = openosaka_core::math::transform_position(xyz, &world);
            assert!(
                (root[0] - 32_000.0..=root[0]).contains(&position[0])
                    && (root[1]..=root[1] + 24_000.0).contains(&position[1]),
                "{model}/{name} vertex {index} is outside the TV: {position:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn advertised_items_fit_inside_the_tv() {
    for model in ["LIGHTSABER", "DOOR"] {
        check_item_in_tv(model);
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_backdrop_is_drawn_before_the_transparent_guard_of_the_fan_and_after_its_opaque_parts() {
    let fan = store().load_model("SENPUKI").unwrap();
    let guard: Vec<&str> = fan
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.submeshes)
        .filter(|submesh| fan.materials[submesh.material_index].rgba[3] < 1.0)
        .map(|submesh| fan.geometries[submesh.geometry_index].name.as_str())
        .collect();
    assert_eq!(guard.len(), 1, "{guard:?}");
    let drawn = scene_overlay_draws(candidate_overlay(CandidateDisplay::Item("SENPUKI")));
    let backdrop = drawn.iter().position(|(_, geometry, _)| geometry == "backPlaneShape_000").expect("the backdrop");
    for (at, (_, geometry, _)) in drawn.iter().enumerate().filter(|(_, (asset, ..))| asset == "SENPUKI") {
        assert_eq!(at > backdrop, geometry == guard[0], "{geometry} is draw {at}, the backdrop {backdrop}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_item_model_places_its_receiver_groups() {
    // BODYBLADE's receiver also submits its constructor-backed `bodyBlade` group: its Handling group is a
    // skeleton, while the visible mesh is a sibling. No blade visibility gate is forced.
    let catalog = scene_catalog();
    for &(key, model, _) in catalog.item_models() {
        let draws = candidate_draws(CandidateDisplay::Item(model));
        assert!(!draws.is_empty(), "{key}: model {model} draws no item meshes");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn chiyocap_uses_its_constructor_backed_osaka_node() {
    let tables = tables();
    for &(key, node) in tables.accessory_nodes() {
        assert_eq!(
            candidate_display(&scene_catalog(), key, false, Some(node)),
            CandidateDisplay::Accessory(node),
            "{key}"
        );
    }
    let node = tables.accessory_nodes().iter().find(|(key, _)| *key == "chiyoCap").unwrap().1;
    let display = candidate_display(&scene_catalog(), "chiyoCap", false, Some(node));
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
        card: shop_card(&scene_catalog(), "ending"),
        price: 0,
        display: candidate_display(&scene_catalog(), "ending", false, None),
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
    for geometry in ["MoneyBoxWakuShape_060", "TVwakuShape_060", "backPlaneShape_000"] {
        let matrix =
            |draws: &[(String, String, [f32; 16])]| draws.iter().find(|(_, name, _)| name == geometry).unwrap().2;
        let normal = matrix(&normal_draws);
        let ending = matrix(&ending_draws);
        assert_eq!(ending.map(f32::to_bits), normal.map(f32::to_bits), "{geometry}");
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
