use std::{fs, path::Path};

use super::fixtures::source_fixtures;
use crate::support::{builtin_catalog, store};
use openosaka_core::math::Mat4;
use openosaka_scene::{
    animation::{CachedClip, CachedTarget, Channel, PoseState, TargetKind},
    debug::{ReferenceInputs, SceneState, load_reference_clips, prepare_reference},
    scene::PreparedScene,
};
use openosaka_scene::{
    camera::CameraInput,
    scene::{AutonomousScene, CameraProjection, PoseWrite, SceneAssets, SceneSetup},
};
use std::collections::HashMap;

/// Authoritative source for fixtures whose presented pose really is the static HGM pose at the origin instance.
macro_rules! static_source {
    ($model:expr) => {
        &openosaka_scene::scene::model_source($model)
    };
}

fn rows(path: &Path) -> Vec<Vec<String>> {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

fn camera_projection(fixture: &Path, inputs: &[Vec<String>], phase: &str) -> CameraProjection {
    let provider_sequence = inputs
        .iter()
        .find(|row| row[0] == "provider" && row[2] == "main" && row[3] == phase)
        .unwrap_or_else(|| panic!("{phase}: main camera provider is missing"))[1]
        .parse::<u64>()
        .unwrap();
    let projection_rows = rows(&fixture.join("projection-inputs.tsv"));
    let projection = projection_rows
        .iter()
        .filter(|row| row[1] == phase && row[0].parse::<u64>().unwrap() < provider_sequence)
        .max_by_key(|row| row[0].parse::<u64>().unwrap())
        .unwrap_or_else(|| panic!("{phase}: projection callback before main provider is missing"));
    let owner_value = |index: usize| f32::from_bits(projection[index].parse().unwrap());
    let (aspect, near, far) = match projection[3].as_str() {
        "0x409e45" => (owner_value(13), owner_value(16), owner_value(19)),
        "0x409d57" => (owner_value(5), owner_value(6), owner_value(7)),
        other => panic!("{phase}: unsupported projection caller {other}"),
    };
    CameraProjection { fov_factor: owner_value(10), aspect, near, far }
}

fn f32_words<const N: usize>(raw: &str) -> [f32; N] {
    let words: Vec<u32> = raw.split(',').map(|word| word.parse().unwrap()).collect();
    assert_eq!(words.len(), N);
    std::array::from_fn(|index| f32::from_bits(words[index]))
}

fn assert_f32_bits(actual: &[f32], expected: &[f32], context: &str) {
    assert_eq!(
        actual.iter().map(|value| value.to_bits()).collect::<Vec<_>>(),
        expected.iter().map(|value| value.to_bits()).collect::<Vec<_>>(),
        "{context}"
    );
}

fn assert_matrix_bits(actual: &Mat4, expected: &Mat4, context: &str) {
    assert_f32_bits(actual, expected, context);
}

fn assert_prepared_bits(actual: &PreparedScene<'_, '_>, expected: &PreparedScene<'_, '_>) {
    assert_matrix_bits(&actual.camera.view, &expected.camera.view, "camera view");
    assert_matrix_bits(&actual.camera.projection, &expected.camera.projection, "camera projection");
    assert_f32_bits(
        &actual.projection_rows.iter().flatten().copied().collect::<Vec<_>>(),
        &expected.projection_rows.iter().flatten().copied().collect::<Vec<_>>(),
        "projection rows",
    );
    assert_f32_bits(
        &actual.pv_rows.iter().flatten().copied().collect::<Vec<_>>(),
        &expected.pv_rows.iter().flatten().copied().collect::<Vec<_>>(),
        "view-projection rows",
    );
    assert_eq!(actual.clear_rgba.map(f32::to_bits), expected.clear_rgba.map(f32::to_bits));
    assert_eq!(actual.clear_depth.to_bits(), expected.clear_depth.to_bits());
    assert_eq!(actual.ambient.map(f32::to_bits), expected.ambient.map(f32::to_bits));
    assert_eq!(actual.draws.len(), expected.draws.len(), "draw count");
    assert_eq!(actual.palette_rows.len(), expected.palette_rows.len(), "palette row count");
    for (index, (draw, source)) in actual.draws.iter().zip(&expected.draws).enumerate() {
        // Autonomous IDs are owner-order ordinals, not replay callback sequence numbers.
        let context = format!("{} draw {index} {} / {}", expected.phase, draw.source_mesh_name, draw.material.name);
        assert_eq!(draw.source_mesh_name, source.source_mesh_name, "{context} queue order mesh");
        assert_eq!(draw.source_transform_name, source.source_transform_name, "{context} queue order transform");
        assert_eq!(draw.context_slot, source.context_slot, "{context} context");
        assert_eq!(draw.pass, source.pass, "{context} pass");
        assert_eq!(draw.bucket, source.bucket, "{context} depth bucket");
        assert_eq!(draw.material.name, source.material.name, "{context} material");
        assert_eq!(draw.geometry.name, source.geometry.name, "{context} geometry");
        assert_eq!(draw.shader_family, source.shader_family, "{context} shader family");
        assert_eq!(draw.depth_write, source.depth_write, "{context} depth write");
        assert_eq!(draw.texture_resource_name, source.texture_resource_name, "{context} texture");
        assert_eq!(draw.texture_frame, source.texture_frame, "{context} texture frame");
        assert_eq!(draw.texture_frame_id, source.texture_frame_id, "{context} texture frame id");
        assert_eq!(draw.matrix_register_base, source.matrix_register_base, "{context} matrix register");
        assert_eq!(draw.light_index, source.light_index, "{context} light slot");
        assert_matrix_bits(&draw.world, &source.world, &format!("{context} world matrix"));
        assert_f32_bits(
            &draw.matrix_rows.iter().flatten().copied().collect::<Vec<_>>(),
            &source.matrix_rows.iter().flatten().copied().collect::<Vec<_>>(),
            &format!("{context} draw matrix"),
        );
        assert_eq!(draw.palette_rows.len(), source.palette_rows.len(), "{context} palette span");
        let palette = &actual.palette_rows[draw.palette_rows.clone()];
        let source_palette = &expected.palette_rows[source.palette_rows.clone()];
        assert_eq!(palette.len(), source_palette.len(), "{context} palette size");
        for (matrix_index, (matrix, source_matrix)) in palette.iter().zip(source_palette).enumerate() {
            assert_f32_bits(
                &matrix.iter().flatten().copied().collect::<Vec<_>>(),
                &source_matrix.iter().flatten().copied().collect::<Vec<_>>(),
                &format!("{context} palette matrix {matrix_index}"),
            );
        }
        // `+0x40` of the skinned clones is uninitialised in the Wine capture (debug-heap fill `0xBAADF00D`, alpha
        // 1 - fill); the native owner has no such value and uses alpha 1.0.
        let mut expected_rgba = source.material_rgba.map(f32::to_bits);
        if expected_rgba[3] == (1.0 - f32::from_bits(0xBAAD_F00D)).to_bits() {
            expected_rgba[3] = 1.0_f32.to_bits();
        }
        assert_eq!(draw.material_rgba.map(f32::to_bits), expected_rgba, "{context} material constants");
        assert_eq!(
            draw.material_extra.map(|extra| extra.map(f32::to_bits)),
            source.material_extra.map(|extra| extra.map(f32::to_bits)),
            "{context} extra constants"
        );
        assert_eq!(draw.source_flags, source.source_flags, "{context} material flags");
        assert_eq!(draw.ambient.map(f32::to_bits), source.ambient.map(f32::to_bits), "{context} ambient");
        assert_eq!(
            draw.uv_rows.map(|row| row.map(f32::to_bits)),
            source.uv_rows.map(|row| row.map(f32::to_bits)),
            "{context} UV constants"
        );
        assert_eq!(
            draw.object_light_position.map(f32::to_bits),
            source.object_light_position.map(f32::to_bits),
            "{context} object light"
        );
    }
    let light = actual.lights.first().expect("autonomous point light");
    assert_eq!(actual.lights.len(), 1, "autonomous unique light owner snapshot");
    assert!(!expected.lights.is_empty(), "reference point light");
    for source in &expected.lights {
        assert_eq!(light.source_transform_name, source.source_transform_name);
        assert_eq!(light.rgba.map(f32::to_bits), source.rgba.map(f32::to_bits));
        assert_eq!(light.world_position.map(f32::to_bits), source.world_position.map(f32::to_bits));
        assert_eq!(light.view_position.map(f32::to_bits), source.view_position.map(f32::to_bits));
    }
    match (actual.cloths.first(), expected.cloths.first()) {
        (Some(cloth), Some(source)) => assert_eq!(cloth.output_vertices(), source.output_vertices(), "cloth output"),
        (None, None) => {}
        _ => panic!("autonomous/replay cloth presence differs"),
    }
}

fn fixture_time_of_day(fixture: &Path) -> ([[f32; 4]; 4], [f32; 6]) {
    let lights = rows(&fixture.join("light-inputs.tsv"));
    let light = &lights[0];
    let vectors = [f32_words(&light[1]), f32_words(&light[0]), [0.0; 4], [0.0; 4]];
    let gate_names = [
        "skyCilinderDay",
        "skyCilinderEvening",
        "skyCilinderNight",
        "room_mado1_Day",
        "room_mado2_evening",
        "room_mado0_Night",
    ];
    let material_pairs = [
        ["skyCilinderDay_m0", "skyCilinderDay_m1"],
        ["skyCilinderEvening_m0", "skyCilinderEvening_m1"],
        ["skyCilinderNight_m0", "skyCilinderNight_m1"],
        ["room_mado1_Day_m0", "room_mado1_Day_m1"],
        ["room_mado2_evening_m0", "room_mado2_evening_m1"],
        ["room_mado0_Night_m0", "room_mado0_Night_m1"],
    ];
    let gates = rows(&fixture.join("render-gate-inputs.tsv"));
    let materials = rows(&fixture.join("material-inputs.tsv"));
    let mut fades = [0.0; 6];
    for (index, owner) in gate_names.into_iter().enumerate() {
        if let Some(row) = gates.iter().find(|row| row[1] == owner) {
            fades[index] = f32::from_bits(row[2].parse().unwrap());
        }
    }
    for (index, pair) in material_pairs.iter().enumerate() {
        if let Some(row) = materials.iter().find(|row| row[2] == pair[0] || row[2] == pair[1]) {
            fades[index] = 1.0 - f32::from_bits(row[9].parse().unwrap());
        }
    }
    (vectors, fades)
}

fn fixture_actor_gates_on(fixture: &Path) -> std::collections::HashSet<String> {
    rows(&fixture.join("render-gate-inputs.tsv"))
        .into_iter()
        .filter(|row| row[0] == "OSAKA")
        .map(|row| row[1].clone())
        .collect()
}

fn apply_fixture_props(scene: &mut AutonomousScene<'_>, fixture: &Path) {
    for row in rows(&fixture.join("environment-scalar-inputs.tsv")) {
        if row[0] != "OSAKA" && !row[1].ends_with("_root") {
            scene.set_prop(&row[1], Some(f32_words(&row[2])), None).unwrap();
        }
    }
}

fn run_autonomous_equivalence(profile: &str) {
    let fixture = source_fixtures().join(profile);
    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(store(), &catalog, catalog.selected_models()).unwrap();
    let inputs = ReferenceInputs::load(&fixture).unwrap();
    let setup = SceneSetup::source();
    let reference_clips = load_reference_clips(store()).unwrap();
    let mut replay = SceneState::new(&catalog, &reference_clips, &assets, &inputs).unwrap();
    let mut autonomous = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
    let mut no_present = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
    let camera_rows = rows(&fixture.join("camera-inputs.tsv"));
    let initial = camera_rows.iter().find(|row| row[0] == "initial").expect("captured initial camera");
    let [scalar, _, x, y, z, ..] = f32_words::<11>(&initial[1]);
    let committed = [scalar, x, y, z].map(f32::to_bits);
    // Stand-in for the simulation's construction pose (`openosaka-sim/tests/setup_environment.rs` proves it equals
    // these rows): the t=0 TRS of the 176 clip constructions, published to the scene props.
    for scene in [&mut autonomous, &mut no_present] {
        scene.load_committed_camera(committed).unwrap();
        apply_fixture_props(scene, &fixture);
    }
    let input_rows = rows(&fixture.join("inputs.tsv"));
    for row in rows(&fixture.join("material-inputs.tsv")) {
        if row[5] != "-" {
            let extra = f32_words::<4>(&row[5]);
            assert_eq!(extra[3].to_bits(), 1.0_f32.to_bits(), "{profile} {} material extra.w", row[2]);
        }
    }
    let scales: Vec<_> = input_rows
        .iter()
        .filter(|row| row[0] == "get" && row.len() == 7 && row[2] == "osakaRoot" && row[5] != "-")
        .map(|row| f32_words::<3>(&row[5]))
        .collect();
    assert!(!scales.is_empty(), "{profile}: captured OSAKA root scales");
    for scale in scales {
        assert_eq!(
            scale.map(f32::to_bits),
            openosaka_content::OSAKA_ROOT_SCALE.map(f32::to_bits),
            "{profile} root scale"
        );
    }
    let (time_vectors, time_fades) = fixture_time_of_day(&fixture);
    let updates: Vec<_> = camera_rows
        .iter()
        .filter(|row| row[0] == "update")
        .map(|row| (f32::from_bits(row[2].parse().unwrap()), row[3].parse::<i32>().unwrap()))
        .collect();

    let osaka_asset = assets.assets.iter().position(|asset| asset.name == "OSAKA").unwrap();
    let transforms = &assets.assets[osaka_asset].model.transforms;
    let root_scale = input_rows
        .iter()
        .find_map(|row| (row[0] == "get" && row[2] == "osakaRoot" && row[5] != "-").then(|| f32_words::<3>(&row[5])))
        .unwrap();
    let pose_template =
        PoseState::from_scene_assets(&assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], root_scale).unwrap();
    let clips: Vec<_> =
        reference_clips.iter().map(|clip| CachedClip::new(clip, &pose_template, osaka_asset).unwrap()).collect();
    // A `PoseWrite` per node (`written` since the previous update); every node starts written so the
    // first update installs the whole pose.
    // The captured scene had every wardrobe accessory and unworn garment gate off (appearance install);
    // the render-gate rows list exactly the OSAKA nodes that were on.
    let gates_on = fixture_actor_gates_on(&fixture);
    let mut actor_pose: Vec<_> = transforms
        .iter()
        .map(|transform| {
            PoseWrite::written(
                transform.scalars,
                if gates_on.contains(&transform.name) { transform.attribute as i32 as f32 } else { 0.0 },
            )
        })
        .collect();
    let mut held_texture_selector: HashMap<String, f32> = HashMap::new();
    let mut instance = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let mut update_index = 0;
    let mut integration_count = 0;
    let mut render_count = 0;

    for row in &input_rows {
        match row[0].as_str() {
            "pose" => {
                let query = f32::from_bits(row[3].parse().unwrap());
                for clip in &clips {
                    for (curve_index, curve) in clip.curves().iter().enumerate() {
                        if curve.name() != row[2] {
                            continue;
                        }
                        let value = curve.sample(query);
                        for control in clip.controls().iter().filter(|control| control.curve == curve_index) {
                            let target_index = |node| {
                                (0..transforms.len())
                                    .find(|index| {
                                        pose_template.node_for_transform(osaka_asset, *index).unwrap() == node
                                    })
                                    .unwrap_or_else(|| panic!("{} is not an OSAKA model04 transform", control.name))
                            };
                            match control.target {
                                CachedTarget::Scalar { node, component } => {
                                    let entry = &mut actor_pose[target_index(node)];
                                    entry.scalars[component] = value;
                                    entry.written = true;
                                }
                                CachedTarget::RenderGate { node } => actor_pose[target_index(node)].gate = value,
                                CachedTarget::Unsupported {
                                    target: "osaka_face",
                                    target_type: TargetKind::Texture,
                                    component: Channel::TextureSelector,
                                } => {
                                    held_texture_selector.insert("osaka_face".to_owned(), value);
                                }
                                CachedTarget::Unsupported { target, target_type, component } => panic!(
                                    "unexpected fixture animation target {target} type {target_type} component {component}"
                                ),
                            }
                        }
                    }
                }
            }
            "get" if row[2] == "osaka_mdl_root" && row[4] != "-" => {
                instance = f32_words(&row[4]);
            }
            "integrate" => {
                if integration_count % 5 == 0 {
                    let (dt, axis2) = updates[update_index];
                    let held: Vec<_> =
                        held_texture_selector.iter().map(|(name, value)| (name.as_str(), *value)).collect();
                    autonomous.set_time_of_day(time_vectors, time_fades).unwrap();
                    no_present.set_time_of_day(time_vectors, time_fades).unwrap();
                    // The fixture's animated actor pose is the source's own (authoritative) pose.
                    let source = openosaka_scene::scene::AuthoritativePose {
                        transforms: actor_pose.len(),
                        scalars: |index| actor_pose[index].scalars,
                        instance,
                        body: openosaka_scene::physics::BodyEvent::Authoritative,
                    };
                    autonomous
                        .update(
                            actor_pose.iter().copied(),
                            &held,
                            instance,
                            dt,
                            CameraInput { wheel: axis2, ..CameraInput::default() },
                            &source,
                        )
                        .unwrap();
                    no_present
                        .update(
                            actor_pose.iter().copied(),
                            &held,
                            instance,
                            dt,
                            CameraInput { wheel: axis2, ..CameraInput::default() },
                            &source,
                        )
                        .unwrap();
                    actor_pose.iter_mut().for_each(|entry| entry.written = false);
                    update_index += 1;
                }
                integration_count += 1;
            }
            "cloth" => {
                let phase = row[2].as_str();
                let elapsed_ms = f32::from_bits(row[3].parse().unwrap());
                let projection = camera_projection(&fixture, &input_rows, phase);
                autonomous.advance_pass(elapsed_ms, projection).unwrap();
                no_present.advance_pass(elapsed_ms, projection).unwrap();
                let actual = autonomous.prepare().unwrap();
                let repeated = autonomous.prepare().unwrap();
                assert_eq!(actual.producer_id, repeated.producer_id);
                assert_eq!(actual.revision, repeated.revision);
                assert_eq!(actual.phase, repeated.phase);
                assert_prepared_bits(&actual, &repeated);
                for (first, second) in actual.draws.iter().zip(&repeated.draws) {
                    assert_eq!(first.queue_sequence, second.queue_sequence);
                    assert_eq!(first.material_sequence, second.material_sequence);
                }
                let expected = prepare_reference(&mut replay, &inputs, phase).unwrap();
                assert_prepared_bits(&actual, expected);
                if render_count > 0 {
                    let next_pass_after_zero_prepares = no_present.prepare().unwrap();
                    assert_prepared_bits(&actual, &next_pass_after_zero_prepares);
                }
                render_count += 1;
                if phase == "marker" {
                    autonomous.finish_pass();
                    no_present.finish_pass();
                }
            }
            _ => {}
        }
    }
    // The reference pass has three catch-up actor updates after its cloth capture.
    autonomous.finish_pass();
    no_present.finish_pass();
    assert_eq!(integration_count, updates.len() * 5, "{profile} hair integration cadence");
    assert_eq!(update_index, updates.len(), "{profile} actor update count");
    assert_eq!(render_count, 2, "{profile} render count");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn autonomous_scene_matches_reference_phase_outputs_without_replaying_callbacks() {
    run_autonomous_equivalence("queue-v35");
    run_autonomous_equivalence("queue-v34");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn autonomous_scene_traverses_current_time_of_day_gates() {
    let fixture = source_fixtures().join("queue-v35");
    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(store(), &catalog, catalog.selected_models()).unwrap();
    let setup = SceneSetup::source();
    let mut autonomous = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
    let (vectors, fixture_fades) = fixture_time_of_day(&fixture);
    let input_rows = rows(&fixture.join("inputs.tsv"));
    let projection = camera_projection(&fixture, &input_rows, "reference");

    autonomous.set_time_of_day(vectors, fixture_fades).unwrap();
    let actor = assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap();
    let actor_pose = actor
        .model
        .transforms
        .iter()
        .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32))
        .collect::<Vec<_>>();
    autonomous
        .update(
            actor_pose.into_iter(),
            &[("osaka_face", 1.0)],
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            0.0,
            CameraInput::default(),
            static_source!(&actor.model),
        )
        .unwrap();

    autonomous.advance_pass(16.666666, projection).unwrap();
    autonomous.finish_pass();
    let night = autonomous.prepare().unwrap();
    let night_queue: Vec<_> = night
        .draws
        .iter()
        .map(|draw| {
            (
                draw.source_mesh_name,
                draw.source_transform_name,
                draw.material.name.as_str(),
                draw.geometry.name.as_str(),
                draw.context_slot,
                draw.pass,
                draw.bucket,
                draw.material_rgba.map(f32::to_bits),
                draw.source_flags,
            )
        })
        .collect();
    assert!(night_queue.iter().any(|draw| draw.1 == "skyCilinderNight"));
    assert!(night_queue.iter().any(|draw| draw.1 == "room_mado0_Night"));
    assert!(!night_queue.iter().any(|draw| draw.1 == "skyCilinderDay"));
    assert!(!night_queue.iter().any(|draw| draw.1 == "room_mado1_Day"));

    autonomous.set_time_of_day(vectors, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]).unwrap();
    autonomous.advance_pass(16.666666, projection).unwrap();
    autonomous.finish_pass();
    let day = autonomous.prepare().unwrap();
    assert!(day.draws.iter().any(|draw| draw.source_transform_name == "skyCilinderDay"));
    assert!(day.draws.iter().any(|draw| draw.source_transform_name == "room_mado1_Day"));
    assert!(!day.draws.iter().any(|draw| draw.source_transform_name == "skyCilinderNight"));
    assert!(!day.draws.iter().any(|draw| draw.source_transform_name == "room_mado0_Night"));

    autonomous.set_time_of_day(vectors, fixture_fades).unwrap();
    autonomous.advance_pass(16.666666, projection).unwrap();
    autonomous.finish_pass();
    let restored = autonomous.prepare().unwrap();
    let restored_queue: Vec<_> = restored
        .draws
        .iter()
        .map(|draw| {
            (
                draw.source_mesh_name,
                draw.source_transform_name,
                draw.material.name.as_str(),
                draw.geometry.name.as_str(),
                draw.context_slot,
                draw.pass,
                draw.bucket,
                draw.material_rgba.map(f32::to_bits),
                draw.source_flags,
            )
        })
        .collect();
    assert_eq!(restored_queue, night_queue);
}

/// `roomOut out/in` (`0044db20`) toggles the actor instance element gate: the traversal guard hides
/// the whole actor subtree (OSAKA and its garment) and restores it.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn actor_gate_hides_and_restores_the_actor_subtree() {
    let fixture = source_fixtures().join("queue-v35");
    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(store(), &catalog, catalog.selected_models()).unwrap();
    let setup = SceneSetup::source();
    let mut autonomous = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
    let (vectors, fades) = fixture_time_of_day(&fixture);
    let projection = camera_projection(&fixture, &rows(&fixture.join("inputs.tsv")), "reference");
    autonomous.set_time_of_day(vectors, fades).unwrap();
    let actor_assets: Vec<usize> = ["OSAKA", "DYNAMICSCLOTHPINK"]
        .iter()
        .map(|name| assets.assets.iter().position(|asset| asset.name == *name).unwrap())
        .collect();
    let osaka = &assets.assets[actor_assets[0]].model;
    let mut actor_draws = |gate: f32| {
        autonomous.set_actor_gate(gate).unwrap();
        let pose = osaka
            .transforms
            .iter()
            .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32));
        autonomous
            .update(
                pose,
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                static_source!(osaka),
            )
            .unwrap();
        autonomous.advance_pass(16.666666, projection).unwrap();
        autonomous.finish_pass();
        let prepared = autonomous.prepare().unwrap();
        (prepared.draws.iter().filter(|draw| actor_assets.contains(&draw.asset_index)).count(), prepared.draws.len())
    };
    let (visible, total) = actor_draws(1.0);
    assert!(visible > 0);
    assert_eq!(actor_draws(0.0), (0, total - visible));
    assert_eq!(actor_draws(1.0), (visible, total));
}

/// Item element gates (`00422390` writes `[receiver+2c]+134`, the receiver's `<key>Root` model
/// root): an owned furniture model is drawn, an unowned one is hidden and restored, and a key with
/// no loaded model changes nothing.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn item_element_gate_draws_only_owned_furniture() {
    let fixture = source_fixtures().join("queue-v35");
    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(store(), &catalog, catalog.selected_models()).unwrap();
    let setup = SceneSetup::source();
    let mut autonomous = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
    let (vectors, fades) = fixture_time_of_day(&fixture);
    let projection = camera_projection(&fixture, &rows(&fixture.join("inputs.tsv")), "reference");
    autonomous.set_time_of_day(vectors, fades).unwrap();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let door = assets.assets.iter().position(|asset| asset.name == "DOOR").unwrap();
    let mut door_draws = |gates: &[(&str, bool)]| {
        autonomous.set_item_gates(gates.iter().copied()).unwrap();
        let pose = osaka
            .transforms
            .iter()
            .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32));
        autonomous
            .update(
                pose,
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                static_source!(osaka),
            )
            .unwrap();
        autonomous.advance_pass(16.666666, projection).unwrap();
        autonomous.finish_pass();
        let prepared = autonomous.prepare().unwrap();
        (prepared.draws.iter().filter(|draw| draw.asset_index == door).count(), prepared.draws.len())
    };
    let (owned, total) = door_draws(&[("door", true)]);
    assert!(owned > 0, "owned door model is drawn");
    assert_eq!(door_draws(&[("door", false)]), (0, total - owned));
    assert_eq!(door_draws(&[("door", true), ("segway", true)]), (owned, total));
    assert_eq!(door_draws(&[("door", true)]), (owned, total));
}

/// Wearing an accessory (`00421740`: `+3c` gate 1.0) must draw its OSAKA subtree; the fixture has
/// no owner rows for accessory meshes, so the wardrobe scene uses the captured source defaults.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn worn_accessory_subtree_is_drawn_in_the_wardrobe_scene() {
    let fixture = source_fixtures().join("queue-v35");
    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(store(), &catalog, catalog.autonomous_models()).unwrap();
    let setup = SceneSetup::source();
    let mut autonomous = AutonomousScene::new_with_wardrobe(&catalog, &assets, &setup).unwrap();
    let (vectors, fades) = fixture_time_of_day(&fixture);
    let projection = camera_projection(&fixture, &rows(&fixture.join("inputs.tsv")), "reference");
    autonomous.set_time_of_day(vectors, fades).unwrap();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let mut cap_draws = |gate: f32| {
        let pose = osaka.transforms.iter().map(|transform| {
            let attribute = transform.attribute as i32 as f32;
            PoseWrite::written(transform.scalars, if transform.name == "cap_Mugiwara" { gate } else { attribute })
        });
        autonomous
            .update(
                pose,
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                static_source!(osaka),
            )
            .unwrap();
        autonomous.advance_pass(16.666666, projection).unwrap();
        autonomous.finish_pass();
        let prepared = autonomous.prepare().unwrap();
        prepared.draws.iter().filter(|draw| draw.material.name.starts_with("cap_Mugiwara")).count()
    };
    assert_eq!(cap_draws(0.0), 0);
    assert!(cap_draws(1.0) > 0);
}

/// Owned item models draw through their element instance root (`set_item_gates`) and their own HGM
/// placement: an owned LIGHTSABER is drawn, while an owned MILK stays hidden because its meshes sit under
/// the attribute-0 `milkInit` node.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn owned_item_models_draw_through_their_element_gate() {
    let fixture = source_fixtures().join("queue-v35");
    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(store(), &catalog, catalog.autonomous_models()).unwrap();
    let setup = SceneSetup::source();
    let mut autonomous = AutonomousScene::new_with_wardrobe(&catalog, &assets, &setup).unwrap();
    let (vectors, fades) = fixture_time_of_day(&fixture);
    let projection = camera_projection(&fixture, &rows(&fixture.join("inputs.tsv")), "reference");
    autonomous.set_time_of_day(vectors, fades).unwrap();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    let lightsaber = assets.assets.iter().position(|asset| asset.name == "LIGHTSABER").unwrap();
    let milk = assets.assets.iter().position(|asset| asset.name == "MILK").unwrap();
    let mut draws_of = |gates: &[(&str, bool)]| {
        autonomous.set_item_gates(gates.iter().copied()).unwrap();
        let pose = osaka
            .transforms
            .iter()
            .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32));
        autonomous
            .update(
                pose,
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                static_source!(osaka),
            )
            .unwrap();
        autonomous.advance_pass(16.666666, projection).unwrap();
        autonomous.finish_pass();
        let prepared = autonomous.prepare().unwrap();
        let count = |asset: usize| prepared.draws.iter().filter(|draw| draw.asset_index == asset).count();
        (count(lightsaber), count(milk))
    };
    assert_eq!(draws_of(&[("lightSaber", false), ("milk", true)]), (0, 0), "unowned LIGHTSABER is hidden");
    assert!(draws_of(&[("lightSaber", true)]).0 > 0, "owned LIGHTSABER is drawn");
    assert_eq!(
        draws_of(&[("lightSaber", true), ("milk", true)]).1,
        0,
        "owned MILK stays hidden (milkInit attribute 0)"
    );
}
