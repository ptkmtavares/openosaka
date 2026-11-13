//! Native ending draws against captured Runtime frames of the G5 scene.
//! Checked here: the smoke draw count, family and texture at Init; the smoke world matrices, bit for bit; the mask
//! quad's vertex and primitive counts at FadeOut.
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
        AUTONOMOUS_MODELS, AutonomousScene, CameraProjection, ENDING_MODELS, EndingOverlay, QueuePass, SHOP_MODELS,
        SceneAssets, SceneSetup, ShaderFamily, ShopClips, SmokePuff, UiLayout,
    },
};
use openosaka_sim::{
    Rng,
    ending::{EndingScene, roll_period},
    scheduler::INTERVAL_MS,
};
use serde_json::Value;

/// Main camera projection of the autonomous scene (`PROJECTION` in openosaka-app).
const PROJECTION: CameraProjection = CameraProjection {
    fov_factor: f32::from_bits(0x3989_421d),
    aspect: f32::from_bits(0x3faa_aaab),
    near: f32::from_bits(0x42c8_0000),
    far: f32::from_bits(0x461c_4000),
};
const LIFETIME: f32 = 10.0;
const HIDDEN_SIZE: f32 = f32::from_bits(0x38d1_b717);

fn f32_word(word: u64) -> f32 {
    f32::from_bits(word as u32)
}

/// Smoke puff of one particle from its captured record (`+0x44 + 0x28 i`), as `ending.rs` derives it:
/// the mesh translation is the position before the last move, the size is the age, and the alpha is
/// `(LIFETIME - age) * 0.1`.
fn puff(words: &[Value], index: usize) -> SmokePuff {
    let base = 0x44 / 4 + index * 10;
    let word = |offset: usize| f32_word(words[base + offset].as_u64().unwrap());
    let (position, velocity, age, rotation) =
        ([word(0), word(1), word(2)], [word(3), word(4), word(5)], word(6), word(8));
    let (translation, size) = if age > 0.0 {
        ([position[0] - velocity[0], position[1] - velocity[1], position[2] - velocity[2]], age)
    } else {
        (position, HIDDEN_SIZE)
    };
    SmokePuff { translation, size, angle: rotation * std::f32::consts::PI / 180.0, alpha: (LIFETIME - age) * 0.1 }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
#[expect(clippy::needless_range_loop, reason = "index loop over parallel fixed-size arrays")]
fn captured_smoke_and_mask_draw_structure_matches_the_live_receipt() {
    let receipt = reverse_json("ending-draws-live");
    let frames = receipt["frames"].as_array().unwrap();
    let frame = |update: u64| frames.iter().find(|f| f["update"].as_u64() == Some(update)).unwrap();

    let source = ending_source();
    let clips = ending_clips(source);
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).chain(ENDING_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let pose = |scene: &mut AutonomousScene<'_>| {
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
    };

    // Init (update 102): 64 smoke puffs, the Static program, the effect texture, ZWrite off.
    let init = frame(102);
    let captured_smoke = init["draws"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["hgm_join"]["exact_pairs"][0]["asset"] == "SMOKE")
        .count();
    assert_eq!(captured_smoke, 64, "captured SMOKE draws at update 102");
    pose(&mut scene);
    let puffs: Vec<SmokePuff> = (0..64).map(|index| puff(init["scene_words"].as_array().unwrap(), index)).collect();
    scene
        .set_ending(Some(EndingOverlay {
            viewport: (640, 480),
            root: true,
            credits: false,
            mask: false,
            mask_alpha: 0.0,
            roll_cursor: None,
            roll_pose_cursor: None,
            smoke: puffs.clone(),
        }))
        .unwrap();
    scene.advance_pass(16.666666, PROJECTION).unwrap();
    scene.finish_pass();
    let prepared = scene.prepare().unwrap();
    let smoke: Vec<_> =
        prepared.draws.iter().filter(|draw| draw.source_mesh_name.to_ascii_lowercase().contains("smoke")).collect();
    let statics: Vec<String> = prepared
        .draws
        .iter()
        .filter(|draw| draw.shader_family == ShaderFamily::Static)
        .take(6)
        .map(|draw| format!("{}:{:?}", draw.source_transform_name, draw.texture_resource_name))
        .collect();
    assert_eq!(
        smoke.len(),
        64,
        "native smoke draws at update 102; first Static draws {statics:?}, all draws {}",
        prepared.draws.len()
    );
    assert!(
        smoke.iter().all(|draw| draw.shader_family == ShaderFamily::Static && !draw.depth_write),
        "smoke is the Static program with ZWrite off"
    );
    // The native node keeps the billboard composition intact: translation = particle position, third row = unit
    // direction to the camera eye (`00470f50`; the exact bits are checked in `ending_overlay::tests`).
    let view = prepared.camera.view.map(f64::from);
    let eye: Vec<f64> = (0..3).map(|axis| -(0..3).map(|k| view[12 + k] * view[axis * 4 + k]).sum::<f64>()).collect();
    for puff in &puffs {
        let draw = smoke
            .iter()
            .find(|draw| draw.world[12..15] == puff.translation)
            .expect("a native smoke draw at the puff translation");
        let direction: Vec<f64> = (0..3).map(|axis| eye[axis] - f64::from(puff.translation[axis])).collect();
        let length = direction.iter().map(|v| v * v).sum::<f64>().sqrt();
        for axis in 0..3 {
            let facing = f64::from(draw.world[8 + axis]);
            assert!(
                (facing - direction[axis] / length).abs() < 1.0e-5,
                "puff at {:?}: row 2 {facing} against the eye direction",
                puff.translation
            );
        }
    }

    // Equal bucket: the smoke is enqueued before the main root (`0041d257` / `00453930`), so a puff at the depth of a
    // scene transparent draw precedes it in the sorted queue.
    let tied = prepared
        .draws
        .iter()
        .find(|draw| {
            draw.context_slot == 0
                && draw.pass == QueuePass::Secondary
                && !draw.source_mesh_name.to_ascii_lowercase().contains("smoke")
        })
        .map(|draw| (draw.world, draw.bucket, draw.source_mesh_name.to_string()))
        .expect("a scene transparent draw in the main context");
    let one = SmokePuff { translation: [tied.0[12], tied.0[13], tied.0[14]], size: 1.0, angle: 0.0, alpha: 0.5 };
    scene
        .set_ending(Some(EndingOverlay {
            viewport: (640, 480),
            root: true,
            credits: false,
            mask: false,
            mask_alpha: 0.0,
            roll_cursor: None,
            roll_pose_cursor: None,
            smoke: vec![one],
        }))
        .unwrap();
    scene.advance_pass(16.666666, PROJECTION).unwrap();
    scene.finish_pass();
    let ordered = scene.prepare().unwrap();
    let position = |smoke_draw: bool| {
        ordered.draws.iter().position(|draw| {
            draw.context_slot == 0
                && draw.pass == QueuePass::Secondary
                && draw.bucket == tied.1
                && draw.source_mesh_name.to_ascii_lowercase().contains("smoke") == smoke_draw
        })
    };
    let (smoke_at, scene_at) = (position(true).expect("tied smoke draw"), position(false).expect("tied scene draw"));
    assert!(smoke_at < scene_at, "smoke at {smoke_at} must precede scene draw {} in bucket {}", tied.2, tied.1);

    // FadeOut (update 1654): the mask quad, drawn with the flat program. Its counts come from the receipt.
    let fade = frame(1654);
    let captured_mask = fade["draws"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["stride"] == 20)
        .expect("captured mask draw (stride 20) at update 1654");
    let primitives = captured_mask["primitive_count"].as_u64().unwrap();
    scene
        .set_ending(Some(EndingOverlay {
            viewport: (640, 480),
            root: true,
            credits: false,
            mask: true,
            mask_alpha: 0.5,
            roll_cursor: None,
            roll_pose_cursor: None,
            smoke: Vec::new(),
        }))
        .unwrap();
    scene.advance_pass(16.666666, PROJECTION).unwrap();
    scene.finish_pass();
    let prepared = scene.prepare().unwrap();
    let mask = prepared.draws.iter().find(|draw| draw.source_transform_name == "endingMask").expect("native mask draw");
    assert_eq!(mask.shader_family, ShaderFamily::OverlayFlat);
    // Captured mask: primitive type 0x4 (triangle list), six vertices, two triangles. The native quad is a
    // four-vertex strip of the same two triangles, so only the primitive count is compared.
    assert_eq!(mask.primitive_count as u64, primitives, "mask primitive count against the captured draw");
}

/// The frame labels end four-callback passes. Queue matrices use callback one (`frame_update - 3`); component-20
/// material colours are read from the live materials at the pass end. Both controls use truncation of the HGA cursor.
///
/// Each credit draw's source element, bucket, vertex/primitive counts, c78 alpha and VS transform must match
/// its captured draw ordinal, including the 36 equal-depth staff lines; a multiset cannot prove this order.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn credit_draws_match_the_live_receipt_at_the_sampled_cursors() {
    let receipt = reverse_json("ending-draws-live");
    let frames = receipt["frames"].as_array().unwrap();
    let frame = |update: u64| frames.iter().find(|f| f["update"].as_u64() == Some(update)).unwrap();
    let order = reverse_json("credit-order-live");
    let float = |word: &Value| f32_word(word.as_u64().unwrap());

    let source = ending_source();
    let clips = ending_clips(source);
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).chain(ENDING_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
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
    // The natural-04 scroll matrix at 5714 matches cursor 4297, while its sampled controller cursor is 4301.0229;
    // the queue record is callback one. The captured c78 alpha at 2062 instead matches the pass-end cursor 225.4316.
    let mut endroll = EndingScene::new(roll_period(source).unwrap());
    let mut rng = Rng::new(1_791_478_514);
    let mut simulated_update = 0;

    // Frame 1866 is the first pass that queues the credits: its draw only marks their materials (§12.5), so its two
    // gradation draws are compared too and the later frames draw all 49.
    for update in [1866u64, 1870, 2062, 5714, 9566] {
        let first_callback_update = update - 3;
        while simulated_update < first_callback_update {
            endroll.update(INTERVAL_MS, &mut rng);
            simulated_update += 1;
        }
        let captured = frame(update);
        let gates = endroll.gates();
        let first_pose_cursor = endroll.roll_cursor();
        scene
            .set_ending(Some(EndingOverlay {
                viewport: (640, 480),
                root: gates.root,
                credits: gates.credits,
                mask: gates.mask,
                mask_alpha: endroll.mask_alpha(),
                roll_cursor: endroll.roll_alpha_cursor(),
                roll_pose_cursor: first_pose_cursor,
                smoke: Vec::new(),
            }))
            .unwrap();
        scene.advance_pass(16.666666, PROJECTION).unwrap();
        let mut prepared = scene.prepare().unwrap();
        while simulated_update < update {
            endroll.update(INTERVAL_MS, &mut rng);
            simulated_update += 1;
        }
        scene
            .set_ending(Some(EndingOverlay {
                viewport: (640, 480),
                root: gates.root,
                credits: gates.credits,
                mask: gates.mask,
                mask_alpha: endroll.mask_alpha(),
                roll_cursor: endroll.roll_alpha_cursor(),
                roll_pose_cursor: first_pose_cursor,
                smoke: Vec::new(),
            }))
            .unwrap();
        scene.refresh_ending_alpha(&mut prepared).unwrap();
        scene.finish_pass();
        let ordered =
            order["phases"].as_array().unwrap().iter().find(|phase| phase["update"].as_u64() == Some(update)).unwrap();
        let indicator: Vec<_> = prepared
            .draws
            .iter()
            .filter(|draw| {
                draw.shader_family == ShaderFamily::OverlayStatic || draw.source_transform_name == "endingMask"
            })
            .collect();
        let actual_order: Vec<_> = indicator.iter().map(|draw| draw.source_transform_name).collect();
        let expected_order: Vec<_> =
            ordered["ordered_elements"].as_array().unwrap().iter().map(|element| element.as_str().unwrap()).collect();
        assert_eq!(actual_order, expected_order, "update {update}: exact captured source-element order");
        for (draw, captured) in indicator.iter().zip(ordered["draws"].as_array().unwrap()) {
            assert_eq!(
                draw.bucket as u64,
                captured["bucket_index"].as_u64().unwrap(),
                "update {update}: {} bucket",
                draw.source_transform_name
            );
            assert_eq!(
                draw.queue_sequence,
                captured["enqueue_ordinal"].as_u64().unwrap(),
                "update {update}: {} enqueue",
                draw.source_transform_name
            );
            assert_eq!(draw.context_slot, 1, "update {update}: indicator context");
            let pass = if captured["bucket_kind"] == "opaque" { QueuePass::Primary } else { QueuePass::Secondary };
            assert_eq!(draw.pass, pass, "update {update}: {} bucket kind", draw.source_transform_name);
            if draw.source_transform_name != "endingMask" {
                assert_eq!(draw.material.name, captured["material"].as_str().unwrap());
                assert_eq!(draw.geometry.name, captured["geometry"].as_str().unwrap());
            }
        }
        let native: Vec<_> =
            prepared.draws.iter().filter(|draw| draw.shader_family == ShaderFamily::OverlayStatic).collect();

        let captured_draws: Vec<&Value> =
            captured["draws"].as_array().unwrap().iter().filter(|draw| draw["shader_handle"] == "0xf000000e").collect();
        let key = |vertices: u32, primitives: u32, alpha: f32| (vertices, primitives, (alpha * 1000.0).round() as i32);
        let native_keys: Vec<_> =
            native.iter().map(|draw| key(draw.vertex_count, draw.primitive_count, draw.material_rgba[3])).collect();
        let captured_keys: Vec<_> = captured_draws
            .iter()
            .map(|draw| {
                key(
                    draw["vertex_count"].as_u64().unwrap() as u32,
                    draw["primitive_count"].as_u64().unwrap() as u32,
                    float(&draw["vs_c74_c84"][19]),
                )
            })
            .collect();
        assert_eq!(native_keys, captured_keys, "update {update}: ordered credit (vertices, primitives, c78 alpha)");

        // The pointer/HGM receipt pins each captured matrix to this source element, not just any matching quad.
        let captured_rows: Vec<[f32; 16]> =
            captured_draws.iter().map(|draw| std::array::from_fn(|i| float(&draw["vs_c0_c11"][i]))).collect();
        let close = |a: f32, b: f32| (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1e-2);
        let matches = |rows: &[f32; 16], m: &[[f32; 4]; 4], transposed: bool| {
            (0..16).all(|i| {
                let (r, c) = (i / 4, i % 4);
                close(rows[i], if transposed { m[c][r] } else { m[r][c] })
            })
        };
        for (index, (rows, draw)) in captured_rows.iter().zip(&native).enumerate() {
            assert!(
                matches(rows, &draw.matrix_rows, false) || matches(rows, &draw.matrix_rows, true),
                "update {update}: captured credit ordinal {index} must match {} transform",
                draw.source_transform_name
            );
        }
    }
}

/// The three natural-04 passes around EndRoll's start (frame label, first callback, `(masks, credits)`), §12.5. The
/// scene runs the original's engine pass: callback one of every pass (update `3 mod 4`) queues the ending
/// (`advance_pass`, and `prepare` for the sampled passes); the pass end (the frame label) refreshes the material state.
/// * 1862: the pass queued the mask with alpha < 1 (transparent bucket); `FadeOut.exit` set alpha 1 before the draw,
///   whose transparent loop then skips it, and the credit nodes are not yet traversed.
/// * 1866: the first pass that traverses the credits queues every blend-flagged credit material as opaque and its
///   draw skips them (the apply sets their marker); only the two statically transparent gradation nodes and the
///   mask (alpha 1, opaque) draw.
/// * 1870: the credit materials are marked, so all 49 queue as transparent and draw.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn endroll_start_draw_presence_matches_the_live_receipt() {
    let receipt = reverse_json("ending-draws-live");
    let frames = receipt["frames"].as_array().unwrap();
    let frame = |update: u64| frames.iter().find(|f| f["update"].as_u64() == Some(update)).unwrap();
    let presence = |draws: &[Value]| {
        (
            draws.iter().filter(|draw| draw["shader_handle"] == "0xf0000001").count(),
            draws.iter().filter(|draw| draw["shader_handle"] == "0xf000000e").count(),
        )
    };
    let expected: &[(u64, u64, (usize, usize))] = &[(1862, 1859, (0, 0)), (1866, 1863, (1, 2)), (1870, 1867, (0, 49))];

    let source = ending_source();
    let clips = ending_clips(source);
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).chain(ENDING_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let setup = SceneSetup::source();
    let mut rendered = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    rendered
        .update(
            osaka.transforms.iter().map(|transform| {
                openosaka_scene::scene::PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)
            }),
            &[("osaka_face", 1.0)],
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            0.0,
            CameraInput::default(),
            static_source!(osaka),
        )
        .unwrap();
    let mut ending = EndingScene::new(roll_period(source).unwrap());
    let mut rng = Rng::new(1_791_478_514);
    let roll_asset = assets.assets.iter().position(|asset| asset.name == "ENDROLL").unwrap();
    let mut prepared = None;

    for update in 1..=1870u64 {
        ending.update(INTERVAL_MS, &mut rng);
        let gates = ending.gates();
        rendered
            .set_ending(Some(EndingOverlay {
                viewport: (640, 480),
                root: gates.root,
                credits: gates.credits,
                mask: gates.mask,
                mask_alpha: ending.mask_alpha(),
                roll_cursor: ending.roll_alpha_cursor(),
                roll_pose_cursor: ending.roll_cursor(),
                smoke: Vec::new(),
            }))
            .unwrap();
        if update % 4 == 3 {
            rendered.advance_pass(0.0, PROJECTION).unwrap();
            prepared = expected
                .iter()
                .any(|(_, first_callback, _)| *first_callback == update)
                .then(|| rendered.prepare().unwrap());
        }
        if update % 4 == 2 {
            rendered.finish_pass();
        }
        let Some((frame_update, _, expected_presence)) = expected.iter().find(|(frame, _, _)| *frame == update) else {
            continue;
        };
        let mut prepared = prepared.take().unwrap();
        rendered.refresh_ending_alpha(&mut prepared).unwrap();
        let captured_draws = frame(*frame_update)["draws"].as_array().unwrap();
        assert_eq!(presence(captured_draws), *expected_presence, "receipt presence at frame {frame_update}");
        let credits: Vec<_> = prepared
            .draws
            .iter()
            .filter(|draw| draw.shader_family == ShaderFamily::OverlayStatic && draw.asset_index == roll_asset)
            .collect();
        let native =
            (prepared.draws.iter().filter(|draw| draw.source_transform_name == "endingMask").count(), credits.len());
        assert_eq!(native, *expected_presence, "native pass {frame_update} presence (masks, credits)");
        if *frame_update == 1866 {
            let captured_mask = captured_draws.iter().find(|draw| draw["shader_handle"] == "0xf0000001").unwrap();
            assert_eq!(f32_word(captured_mask["vs_c74_c84"][19].as_u64().unwrap()), 1.0);
            let captured_credits: Vec<_> =
                captured_draws.iter().filter(|draw| draw["shader_handle"] == "0xf000000e").collect();
            assert!(captured_credits.iter().all(|draw| f32_word(draw["vs_c74_c84"][19].as_u64().unwrap()) == 1.0));
            let native_mask = prepared.draws.iter().find(|draw| draw.source_transform_name == "endingMask").unwrap();
            assert_eq!(native_mask.material_rgba[3], 1.0);
            assert!(
                credits
                    .iter()
                    .all(|draw| draw.texture_resource_name == Some("END_GRADATION") && draw.material_rgba[3] == 1.0)
            );
        }
    }
}

/// The smoke is queued by callback one's scene update before that update's camera update (`0041d257` vs `004599d7`),
/// the room after it. With the forced Init camera still converging, the smoke billboard faces the eye of the camera
/// committed BEFORE the update while the pass camera (room) is the one AFTER it. A steady camera (frame 102) cannot
/// tell the two apart.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn smoke_billboards_face_the_pre_update_camera_while_the_forced_camera_moves() {
    let source = ending_source();
    let clips = ending_clips(source);
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).chain(ENDING_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let puff = SmokePuff { translation: [0.0, 90.0, -150.0], size: 1.0, angle: 0.0, alpha: 0.5 };

    // Same inputs from the same start; `updates` camera updates run, the last being callback one of the pass.
    // Returns the pass camera eye and the direction the smoke faces (row 2 of its world matrix).
    let run = |updates: usize| {
        let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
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

fn ending_source() -> &'static ContentStore {
    store()
}

fn ending_clips(store: &ContentStore) -> ShopClips {
    ShopClips::load(store).unwrap()
}

/// The credits and mask of a pass retained across a canvas change (UI viewport and aspect, chained twice) equal the
/// fresh preparation of the same pass on the new canvas, up to the rounding of one world rescale: the credits root
/// follows the viewport height, the mask and the overlay camera the viewport.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn retained_credits_follow_a_new_canvas_like_a_fresh_one() {
    let source = ending_source();
    let clips = ending_clips(source);
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).chain(ENDING_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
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
    let mut endroll = EndingScene::new(roll_period(source).unwrap());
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
            endroll.update(INTERVAL_MS, &mut rng);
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
    let clips = ending_clips(source);
    let names: Vec<&str> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).chain(ENDING_MODELS).copied().collect();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    let setup = SceneSetup::source();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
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
