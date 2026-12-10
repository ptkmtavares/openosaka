//! Ending overlays on imported content.
use crate::support::ending::{PROJECTION, ending_clips, ending_source};
use crate::support::{scene_catalog, tables};
use openosaka_scene::{
    camera::CameraInput,
    overlay::ending::{EndingOverlay, SmokePuff},
    scene::{AutonomousScene, CameraProjection, SceneAssets, SceneSetup, ShaderFamily, UiLayout},
};
use openosaka_sim::{
    Rng,
    ending::{EndingScene, roll_period},
    scheduler::INTERVAL_MS,
};
/// The smoke is queued by callback one's scene update before that update's camera update (`0041d257` vs `004599d7`),
/// the room after it. With the forced Init camera still converging, the smoke billboard faces the eye of the camera
/// committed BEFORE the update while the pass camera (room) is the one AFTER it. A steady camera (frame 102) cannot
/// tell the two apart.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn smoke_billboards_face_the_pre_update_camera_while_the_forced_camera_moves() {
    let source = ending_source();
    let catalog = scene_catalog();
    let clips = ending_clips(source, &catalog);
    let names: Vec<&str> = catalog
        .autonomous_models()
        .iter()
        .chain(catalog.shop_models())
        .chain(catalog.ending_models())
        .copied()
        .collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let puff = SmokePuff { translation: [0.0, 90.0, -150.0], size: 1.0, angle: 0.0, alpha: 0.5 };

    // Same inputs from the same start; `updates` camera updates run, the last being callback one of the pass.
    // Returns the pass camera eye and the direction the smoke faces (row 2 of its world matrix).
    let run = |updates: usize| {
        let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
        scene.set_camera_override(Some(([0.0, 100.0, -100.0], 1000.0)));
        scene
            .set_ending(Some(EndingOverlay {
                viewport: (640, 480),
                root: true,
                credits: false,
                mask: false,
                mask_alpha: 0.0,
                roll_cursor: None,
                roll_pose_cursor: None,
                smoke: vec![puff],
            }))
            .unwrap();
        for _ in 0..updates {
            scene
                .update(
                    osaka.transforms.iter().map(|transform| {
                        openosaka_scene::scene::PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)
                    }),
                    &[("osaka_face", 1.0)],
                    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    INTERVAL_MS,
                    CameraInput::default(),
                    static_source!(osaka),
                )
                .unwrap();
        }
        scene.advance_pass(16.666666, PROJECTION).unwrap();
        scene.finish_pass();
        let prepared = scene.prepare().unwrap();
        let view = prepared.camera.view.map(f64::from);
        let eye: Vec<f64> =
            (0..3).map(|axis| -(0..3).map(|k| view[12 + k] * view[axis * 4 + k]).sum::<f64>()).collect();
        let draw =
            prepared.draws.iter().find(|draw| draw.source_mesh_name.to_ascii_lowercase().contains("smoke")).unwrap();
        let facing: Vec<f64> = (0..3).map(|axis| f64::from(draw.world[8 + axis])).collect();
        (eye, facing)
    };
    let direction = |eye: &[f64]| -> Vec<f64> {
        let d: Vec<f64> = (0..3).map(|axis| eye[axis] - f64::from(puff.translation[axis])).collect();
        let length = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        d.iter().map(|v| v / length).collect()
    };

    let (before_eye, _) = run(4); // the camera committed before the 5th update
    let (after_eye, facing) = run(5); // the pass camera after the 5th update
    let gap = before_eye.iter().zip(&after_eye).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(gap > 1.0e-3, "the forced camera must still move between updates 4 and 5 (gap {gap})");
    let distance = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(distance(&facing, &direction(&before_eye)) < 1.0e-5, "smoke faces the pre-update eye {before_eye:?}");
    assert!(
        distance(&facing, &direction(&after_eye)) > distance(&facing, &direction(&before_eye)),
        "smoke does not face the post-update (room) eye"
    );
}
/// The credits and mask of a pass retained across a canvas change (UI viewport and aspect, chained twice) equal the
/// fresh preparation of the same pass on the new canvas, up to the rounding of one world rescale: the credits root
/// follows the viewport height, the mask and the overlay camera the viewport.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn retained_credits_follow_a_new_canvas_like_a_fresh_one() {
    let source = ending_source();
    let catalog = scene_catalog();
    let clips = ending_clips(source, &catalog);
    let names: Vec<&str> = catalog
        .autonomous_models()
        .iter()
        .chain(catalog.shop_models())
        .chain(catalog.ending_models())
        .copied()
        .collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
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
    let mut endroll = EndingScene::new(&tables(), roll_period(&tables(), source).unwrap());
    let mut rng = Rng::new(1_791_478_514);
    let overlay = |endroll: &EndingScene, viewport| {
        let gates = endroll.gates();
        EndingOverlay {
            viewport,
            root: gates.root,
            credits: gates.credits,
            mask: gates.mask,
            mask_alpha: endroll.mask_alpha(),
            roll_cursor: endroll.roll_alpha_cursor(),
            roll_pose_cursor: endroll.roll_cursor(),
            smoke: Vec::new(),
        }
    };
    // Callback one of passes 1866 (first to traverse the credits) and 1870 (all 49 credits and no mask draw).
    let mut simulated = 0;
    for first_callback in [1863u64, 1867] {
        while simulated < first_callback {
            endroll.update(INTERVAL_MS, &mut rng, &mut Vec::new());
            simulated += 1;
        }
        scene.set_ending(Some(overlay(&endroll, (640, 480)))).unwrap();
        scene.advance_pass(16.666666, PROJECTION).unwrap();
        scene.finish_pass();
    }
    let mut retained = scene.prepare().unwrap();
    let near = |a: f32, b: f32| (a - b).abs() <= 2e-5 * a.abs().max(b.abs()).max(1.0);
    for (viewport, aspect) in [((600, 480), 1.25), ((800, 600), PROJECTION.aspect)] {
        let layout = UiLayout { viewport, tv_open: [0.0; 2], tv_live: [0.0; 2] };
        let to = scene.reprojection(aspect, layout).unwrap();
        retained.reproject(&to);
        scene.set_ending(Some(overlay(&endroll, viewport))).unwrap();
        scene.advance_pass(16.666666, CameraProjection { aspect, ..PROJECTION }).unwrap();
        scene.finish_pass();
        let fresh = scene.prepare().unwrap();

        assert_eq!(retained.overlay, fresh.overlay, "{viewport:?}: overlay camera");
        assert_eq!(retained.camera.projection, fresh.camera.projection, "{viewport:?}: main projection");
        assert_eq!(retained.draws.len(), fresh.draws.len(), "{viewport:?}: draw count");
        assert!(
            retained.draws.iter().filter(|draw| draw.shader_family == ShaderFamily::OverlayStatic).count() > 0,
            "credits drawn"
        );
        for (kept, other) in retained.draws.iter().zip(&fresh.draws) {
            let context = format!("{viewport:?}: {}", kept.source_transform_name);
            assert_eq!(kept.source_transform_name, other.source_transform_name, "{context}: draw order");
            assert_eq!(kept.material_rgba, other.material_rgba, "{context}: colour");
            assert!(kept.world.iter().zip(&other.world).all(|(a, b)| near(*a, *b)), "{context}: world");
            assert!(
                kept.object_light_position.iter().zip(&other.object_light_position).all(|(a, b)| near(*a, *b)),
                "{context}: object light"
            );
            assert!(
                kept.matrix_rows.iter().flatten().zip(other.matrix_rows.iter().flatten()).all(|(a, b)| near(*a, *b)),
                "{context}: matrix {:?} vs {:?}",
                kept.matrix_rows,
                other.matrix_rows
            );
        }
    }
}

/// The smoke is drawn under its own captured (pre-update) camera: a new canvas aspect changes only its clip-X row;
/// its FOV (clip-Y/Z/W rows) is never replaced by the main camera's, and the main FOV is kept.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn retained_smoke_keeps_its_own_fov_under_a_new_aspect() {
    let source = ending_source();
    let catalog = scene_catalog();
    let clips = ending_clips(source, &catalog);
    let names: Vec<&str> = catalog
        .autonomous_models()
        .iter()
        .chain(catalog.shop_models())
        .chain(catalog.ending_models())
        .copied()
        .collect();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let mut scene = AutonomousScene::new_with_shop(&catalog, &assets, &setup, &clips).unwrap();
    scene.set_camera_override(Some(([0.0, 100.0, -100.0], 1000.0)));
    scene
        .set_ending(Some(EndingOverlay {
            viewport: (640, 480),
            root: true,
            credits: false,
            mask: false,
            mask_alpha: 0.0,
            roll_cursor: None,
            roll_pose_cursor: None,
            smoke: vec![SmokePuff { translation: [0.0, 90.0, -150.0], size: 1.0, angle: 0.0, alpha: 0.5 }],
        }))
        .unwrap();
    for _ in 0..5 {
        scene
            .update(
                osaka.transforms.iter().map(|transform| {
                    openosaka_scene::scene::PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)
                }),
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                INTERVAL_MS,
                CameraInput::default(),
                static_source!(osaka),
            )
            .unwrap();
    }
    scene.advance_pass(16.666666, PROJECTION).unwrap();
    scene.finish_pass();
    let mut retained = scene.prepare().unwrap();
    let is_smoke = |draw: &&openosaka_scene::scene::PreparedDraw<'_, '_>| {
        draw.source_mesh_name.to_ascii_lowercase().contains("smoke")
    };
    let before: Vec<_> = retained.draws.iter().filter(is_smoke).map(|draw| draw.matrix_rows).collect();
    assert!(!before.is_empty(), "the smoke is drawn");
    let main = retained.camera.projection;

    let layout = UiLayout { viewport: (600, 480), tv_open: [0.0; 2], tv_live: [0.0; 2] };
    let to = scene.reprojection(1.25, layout).unwrap();
    retained.reproject(&to);
    let scale = retained.camera.projection[0] / main[0];
    assert_eq!(retained.camera.projection[5].to_bits(), main[5].to_bits(), "main FOV kept");
    let after: Vec<_> = retained.draws.iter().filter(is_smoke).map(|draw| draw.matrix_rows).collect();
    assert_eq!(after.len(), before.len());
    for (after, before) in after.iter().zip(&before) {
        assert_eq!(after[1..], before[1..], "the smoke keeps its own FOV rows");
        assert!(
            after[0].iter().zip(&before[0]).all(|(a, b)| a.to_bits() == (b * scale).to_bits()),
            "clip-X row rescaled"
        );
    }
}
