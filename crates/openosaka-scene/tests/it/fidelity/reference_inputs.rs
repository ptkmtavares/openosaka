use super::fixtures::source_fixtures;
use crate::support::{builtin_catalog, store};
use openosaka_content::{OSAKA_ROOT_SCALE, contract::HAIR_NAMES};
use openosaka_core::{
    curve::CachedCurve,
    math::{self, Mat4, Vec3},
};
use openosaka_scene::{
    animation::PoseState,
    debug::{ReferenceInputs, SceneState, load_reference_clips, prepare_reference},
    physics::{ClothFrame, ColliderParents, DynamicCloth, Hair},
    scene::{PreparedScene, QueuePass, SceneAssets, ShaderFamily, VertexSource},
};
use openosaka_testkit::Layout;
use std::collections::{HashMap, VecDeque};

const ANCHORS: [usize; 7] = [0, 3, 6, 8, 10, 12, 14];
const OVERRIDES: [usize; 9] = [0, 1, 3, 4, 6, 8, 10, 12, 14];
const EPSILON: f32 = 1.4210855e-14;

fn word_list(text: &str) -> Vec<u32> {
    text.split(',').map(|word| word.parse().expect("qualified fixture word")).collect()
}

fn scalar_array<const N: usize>(text: &str) -> [f32; N] {
    let words = word_list(text);
    assert_eq!(words.len(), N, "qualified scalar input width");
    std::array::from_fn(|i| f32::from_bits(words[i]))
}

fn word_of(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().expect("a word is four bytes"))
}

/// The first difference between a cloth's output vertices and the original's, if any. A vertex is 15 words and lanes
/// 0..3 are its position, which the original's reciprocal estimate leaves a few ulps away and a persistent cloth adds
/// up; every other lane is exact.
fn cloth_vertices_differ(native: &[u8], original: &[u8]) -> Option<String> {
    if native.len() != original.len() {
        return Some(format!("has {} bytes, the original's {}", native.len(), original.len()));
    }
    native.chunks(4).zip(original.chunks(4)).enumerate().find_map(|(index, (a, b))| {
        let (lane, vertex) = (index % 15, index / 15);
        let (native_word, original_word) = (word_of(a), word_of(b));
        let same = if lane < 3 {
            openosaka_testkit::close_at_unit_scale(f32::from_bits(native_word), f32::from_bits(original_word))
        } else {
            native_word == original_word
        };
        (!same)
            .then(|| format!("vertex{vertex}, lane{lane}: native {native_word:#010x}, original {original_word:#010x}"))
    })
}

fn compare(values: &[f32], words: &str, layout: Layout, context: &str) {
    let actual: Vec<u32> = values.iter().map(|value| value.to_bits()).collect();
    openosaka_testkit::assert_words_close_at_unit_scale(&actual, &word_list(words), layout, context);
}

fn flattened(points: &[Vec3; 16]) -> Vec<f32> {
    points.iter().flat_map(|point| point.iter().copied()).collect()
}

// Assertion files are read only by the comparison side. No expected matrix,
// palette or solver point can enter the native generation APIs below.
fn run_profile(profile: &str) {
    let fixtures = source_fixtures().join(profile);
    let input_text = std::fs::read_to_string(fixtures.join("inputs.tsv"))
        .expect("required qualified source-input fixture; missing corpus is not a skipped acceptance");
    let comparand_text =
        std::fs::read_to_string(fixtures.join("comparands.tsv")).expect("required separate captured assertion fixture");
    let comparands: HashMap<(&str, u64), Vec<&str>> = comparand_text
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            ((fields[0], fields[1].parse().unwrap()), fields)
        })
        .collect();
    let catalog = builtin_catalog();
    let scene = SceneAssets::resolve(store(), &catalog, catalog.selected_models()).unwrap();
    let osaka = scene.assets.iter().position(|asset| asset.name == "OSAKA").unwrap();
    let garment = &scene.assets.iter().find(|asset| asset.name == "DYNAMICSCLOTHPINK").unwrap().model;
    let material_index = garment.materials.iter().position(|material| material.source_type == 7).unwrap();
    let submesh = garment
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.submeshes)
        .find(|submesh| submesh.material_index == material_index)
        .unwrap();
    let skirt = openosaka_content::physics::ClothProfile::skirt();
    let mut cloth =
        DynamicCloth::new(&garment.geometries[submesh.geometry_index], &garment.materials[material_index], &skirt)
            .unwrap();
    let clips = load_reference_clips(store()).unwrap();
    let mut curves = HashMap::new();
    for track in clips.iter().flat_map(|clip| &clip.tracks) {
        let segments = track.segments.iter().map(|segment| (segment.duration, segment.delta, segment.base));
        curves.insert(
            track.curve_name.as_str(),
            (CachedCurve::from_segments(&track.curve_name, segments).unwrap(), track),
        );
    }
    let cache_text = std::fs::read_to_string(fixtures.join("cache-comparands.tsv")).unwrap();
    let mut cache_count = 0;
    for line in cache_text.lines() {
        let (name, expected) = line.split_once('\t').unwrap();
        let cached = &curves[name].0;
        let values: Vec<f32> = cached
            .segments()
            .iter()
            .flat_map(|segment| [segment.start, segment.duration, segment.delta, segment.base])
            .collect();
        compare(&values, expected, Layout::Scalars, &format!("{profile} cache {name}"));
        cache_count += 1;
    }
    assert_eq!(cache_count, 358);
    if profile == "v33" {
        assert_eq!(curves["osakaWalk04_ashiL2_rx"].0.sample(2.0).to_bits(), 0xb77ba882);
    }
    let identity_scalars = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let mut pose = PoseState::from_scene_assets(&scene, identity_scalars, OSAKA_ROOT_SCALE).unwrap();
    let actor = pose.find_node(osaka, "osaka_mdl_root").unwrap();
    let main_root = pose.find_node(osaka, "renderRootMain").unwrap();
    let instance_seeds = std::fs::read_to_string(fixtures.join("instance-inputs.tsv")).unwrap();
    for line in instance_seeds.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 4, "qualified instance seed and explicit attachment policy");
        let asset = scene.assets.iter().position(|asset| asset.name == fields[0]).unwrap();
        let instance_root = pose.add_instance_root(asset, fields[1], scalar_array(fields[2]), main_root).unwrap();
        let attach_models = match fields[3] {
            "1" => true,
            "0" => false,
            _ => panic!("invalid qualified model-root attachment flag"),
        };
        if attach_models {
            for root in &scene.assets[asset].model.roots {
                pose.attach_model_root(asset, *root, instance_root).unwrap();
            }
        }
    }
    let garment_asset = scene.assets.iter().position(|asset| asset.name == "DYNAMICSCLOTHPINK").unwrap();
    for root in &scene.assets[garment_asset].model.roots {
        pose.attach_model_root(garment_asset, *root, actor).unwrap();
    }
    let instance = pose.find_node(osaka, "osakaRoot").unwrap();
    let hair_nodes: Vec<_> = HAIR_NAMES.iter().map(|name| pose.find_node(osaka, name).unwrap()).collect();
    let rest: [Vec3; 16] = std::array::from_fn(|i| {
        let scalars = pose.local_scalars(hair_nodes[i]).unwrap();
        [scalars[0], scalars[1], scalars[2]]
    });
    let mut hair: Option<Hair> = None;
    let mut secondary_force = openosaka_scene::physics::DEFAULT_FORCE;
    let mut anchors = [[0.0; 3]; 7];
    let mut head = math::IDENTITY;
    let mut camera_poses: HashMap<&str, Mat4> = HashMap::new();
    let mut views: HashMap<&str, Mat4> = HashMap::new();
    let mut globals: HashMap<u64, Mat4> = HashMap::new();
    let mut global_epochs: HashMap<u64, u64> = HashMap::new();
    let mut latest_globals: HashMap<&str, Mat4> = HashMap::new();
    let mut override_matrices: Option<[Mat4; 9]> = None;
    let mut cloth_palettes: HashMap<u64, Mat4> = HashMap::new();
    let mut solved_arrays = 0;
    let mut cloth_updates = 0;
    let mut environment_globals = 0;
    let mut counts = [0usize; 8];
    let mut binds = 0;
    for line in input_text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let sequence: u64 = fields[1].parse().unwrap();
        let expected = &comparands[&(fields[0], sequence)];
        let context = format!("{profile} {} sequence {sequence}", fields[0]);
        match fields[0] {
            "pose" => {
                let (curve, control) = &curves[fields[2]];
                let value = curve.sample(f32::from_bits(fields[3].parse().unwrap()));
                compare(&[value], expected[2], Layout::Scalars, &context);
                if control.component < 9 {
                    let node = pose.find_node(osaka, &control.target).unwrap();
                    pose.set_component(node, control.component as usize, value).unwrap();
                }
                counts[0] += 1;
            }
            "getasset" => {
                let asset = scene.assets.iter().position(|asset| asset.name == fields[2]).unwrap();
                let node = pose.find_node(asset, fields[3]).expect("required source instance node");
                if fields[5] != "-" {
                    pose.set_scalars(node, scalar_array(fields[5])).unwrap();
                }
                let global = pose.global_at(node, fields[4].parse().unwrap()).unwrap();
                compare(&global, expected[2], Layout::Matrix4, &context);
                environment_globals += 1;
            }
            "get" => {
                let node = pose.find_node(osaka, fields[2]).unwrap();
                if fields[4] != "-" {
                    pose.set_scalars(actor, scalar_array(fields[4])).unwrap();
                }
                if fields[5] != "-" {
                    for (i, scale) in scalar_array::<3>(fields[5]).into_iter().enumerate() {
                        pose.set_component(instance, i + 6, scale).unwrap();
                    }
                }
                if fields[2] == "maruKage" {
                    pose.update_marukage_shadow(osaka).unwrap();
                }
                let global = pose.global_at(node, fields[3].parse().unwrap()).unwrap();
                compare(&global, expected[2], Layout::Matrix4, &context);
                globals.insert(sequence, global);
                global_epochs.insert(sequence, fields[3].parse().unwrap());
                latest_globals.insert(fields[2], global);
                if expected[3] != "-" {
                    compare(pose.bind(node).unwrap(), expected[3], Layout::Matrix4, &format!("{context} bind"));
                    binds += 1;
                }
                if fields[6] == "1" {
                    let initial = std::array::from_fn(|i| {
                        let world = pose.fresh_actor_fk(hair_nodes[i]).unwrap();
                        [world[12], world[13], world[14]]
                    });
                    hair = Some(Hair::new(initial, rest).unwrap());
                    secondary_force = openosaka_scene::physics::DEFAULT_FORCE;
                    let cold = std::fs::read_to_string(fixtures.join("cold-comparands.tsv")).unwrap();
                    compare(
                        &flattened(hair.as_ref().unwrap().points()),
                        cold.lines().next().unwrap(),
                        Layout::Scalars,
                        &format!("{profile} cold source FK"),
                    );
                }
                if fields[2] == "head" {
                    head = pose.fresh_actor_fk(node).unwrap();
                }
                if let Some(i) = HAIR_NAMES.iter().position(|name| *name == fields[2])
                    && let Some(anchor) = ANCHORS.iter().position(|index| *index == i)
                {
                    let world = pose.fresh_actor_fk(node).unwrap();
                    anchors[anchor] = [world[12], world[13], world[14]];
                }
                counts[1] += 1;
            }
            "integrate" => {
                let solver = hair.as_mut().expect("source cold initialization must precede integration");
                let mut reset_current = *solver.points();
                for (slot, index) in ANCHORS.iter().enumerate() {
                    reset_current[*index] = anchors[slot];
                }
                compare(&flattened(&reset_current), expected[2], Layout::Scalars, &format!("{context} before"));
                compare(
                    &flattened(solver.previous_points()),
                    expected[3],
                    Layout::Scalars,
                    &format!("{context} previous-before"),
                );
                solver.integrate_step(anchors, secondary_force);
                compare(&flattened(solver.points()), expected[4], Layout::Scalars, &format!("{context} after"));
                compare(
                    &flattened(solver.previous_points()),
                    expected[5],
                    Layout::Scalars,
                    &format!("{context} previous-after"),
                );
                solver.constrain_pairs();
                if counts[2] % 5 == 4 {
                    override_matrices = Some(solver.overrides_at(solver.points(), &head).unwrap());
                }
                counts[2] += 1;
            }
            "solved" => {
                compare(&flattened(hair.as_ref().unwrap().points()), expected[2], Layout::Scalars, &context);
                solved_arrays += 1;
            }
            "override" => {
                let index = HAIR_NAMES.iter().position(|name| *name == fields[2]).unwrap();
                let slot = OVERRIDES.iter().position(|i| *i == index).unwrap();
                let matrix = override_matrices.as_ref().unwrap()[slot];
                compare(&matrix, expected[2], Layout::Matrix4, &context);
                pose.set_local_override(hair_nodes[index], matrix).unwrap();
                counts[3] += 1;
            }
            "camera" => {
                let look = math::look_at_rh(
                    scalar_array(fields[2]),
                    scalar_array(fields[3]),
                    scalar_array(fields[4]),
                    EPSILON,
                );
                let local = math::inverse(&look).unwrap();
                compare(&local, expected[2], Layout::Matrix4, &context);
                camera_poses.insert(fields[5], local);
                counts[4] += 1;
            }
            "provider" => {
                let global = math::multiply(&camera_poses[fields[2]], &math::IDENTITY);
                let view = math::inverse(&global).unwrap();
                compare(&view, expected[2], Layout::Matrix4, &context);
                if fields[2] == "main" {
                    views.insert(fields[3], view);
                }
                counts[5] += 1;
            }
            "skin" => {
                let node = pose.find_node(osaka, fields[2]).unwrap();
                let matrix = math::multiply(
                    pose.bind(node).unwrap(),
                    &math::multiply(&latest_globals[fields[2]], &views[fields[3]]),
                );
                let values: Vec<f32> =
                    (0..3).flat_map(|row| (0..4).map(move |column| matrix[column * 4 + row])).collect();
                compare(&values, expected[2], Layout::Skin3x4, &context);
                counts[6] += 1;
            }
            "type7" => {
                let bone_slot =
                    garment.materials[material_index].bone_names.iter().position(|name| *name == fields[2]).unwrap();
                let garment_asset = scene.assets.iter().position(|asset| asset.name == "DYNAMICSCLOTHPINK").unwrap();
                let binding = scene.assets[garment_asset].material_bones[material_index][bone_slot];
                let node = pose.node_for_transform(binding.asset, binding.transform).unwrap();
                let matrix = pose.dynamic_palette(node, global_epochs[&fields[3].parse::<u64>().unwrap()]).unwrap();
                compare(&matrix, expected[2], Layout::Matrix4, &context);
                cloth_palettes.insert(sequence, matrix);
                counts[7] += 1;
            }
            "cloth" => {
                let palette_sequences = word_list(fields[4]);
                let palettes: Vec<Mat4> =
                    palette_sequences.iter().map(|sequence| cloth_palettes[&u64::from(*sequence)]).collect();
                let parents = word_list(fields[5]);
                let outcome = cloth
                    .update(
                        ClothFrame {
                            palettes: &palettes,
                            parents: ColliderParents {
                                koshi: globals[&u64::from(parents[0])],
                                leg_l1: globals[&u64::from(parents[1])],
                                leg_r1: globals[&u64::from(parents[2])],
                            },
                            elapsed_ms: f32::from_bits(fields[3].parse().unwrap()),
                        },
                        &mut secondary_force,
                    )
                    .unwrap();
                assert_eq!(outcome.temporal_stage_count, expected[3].parse::<usize>().unwrap(), "{context} stages");
                let original = std::fs::read(fixtures.join(expected[2])).unwrap();
                if let Some(difference) = cloth_vertices_differ(cloth.output_vertices(), &original) {
                    panic!("{context}: cloth {difference}");
                }
                assert_eq!(cloth.output_vertices().len(), original.len(), "{context} complete bytes");
                assert_eq!(outcome.reset, expected[6] == "1", "{context} reset outcome");
                let points: Vec<f32> = cloth.current_points().iter().flatten().copied().collect();
                let previous: Vec<f32> = cloth.previous_points().iter().flatten().copied().collect();
                compare(&points, expected[4], Layout::Scalars, &format!("{context} all current points"));
                compare(&previous, expected[5], Layout::Scalars, &format!("{context} all previous points"));
                cloth_updates += 1;
                if fields[2] == "marker" {
                    secondary_force = openosaka_scene::physics::DEFAULT_FORCE;
                }
            }
            kind => panic!("unsupported qualified source event {kind}"),
        }
    }
    assert_eq!(counts, [895, 451, 25, 45, 8, 4, 170, 4], "{profile} complete event coverage");
    assert_eq!(binds, 341, "{profile} complete bind comparisons");
    assert_eq!(solved_arrays, 5, "{profile} all post-constraint hair arrays");
    assert_eq!(cloth_updates, 2, "{profile} cold and persistent cloth");
    assert_eq!(environment_globals, 248, "{profile} complete selected environment/light globals");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn v32_source_rig_hair_and_consumed_palettes_match_original_words() {
    run_profile("v32");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn v33_inclusive_curves_rig_hair_and_consumed_palettes_match_original_words() {
    run_profile("v33");
}

#[test]
#[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
fn v33_camera_controller_and_queued_draws_match_source_trajectory() {
    use openosaka_scene::camera::{
        CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraInput, CameraMode,
    };
    let fixtures = source_fixtures().join("v33");
    let text = std::fs::read_to_string(fixtures.join("camera-inputs.tsv")).unwrap();
    let assertion_text = std::fs::read_to_string(fixtures.join("camera-comparands.tsv")).unwrap();
    let assertions: HashMap<(&str, usize), Vec<&str>> = assertion_text
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            ((fields[0], fields[1].parse().unwrap()), fields)
        })
        .collect();
    let rows: Vec<Vec<&str>> = text.lines().map(|line| line.split('\t').collect()).collect();
    let config_words = scalar_array::<11>(rows[0][1]);
    let config = CameraConfig {
        eye_x: config_words[0],
        eye_z: config_words[1],
        minimum_radial_distance: config_words[2],
        eye_height_numerator: config_words[3],
        eye_height_offset: config_words[4],
        fov_factor: config_words[5],
        aspect: config_words[6],
        near: config_words[7],
        far: config_words[8],
        wheel_timeout: config_words[9],
        normalization_epsilon: config_words[10],
        auto_enabled: true,
    };
    let decode_mode = |raw| match raw {
        "0" => CameraMode::Manual,
        "1" => CameraMode::Automatic,
        _ => panic!("unmeasured source camera mode"),
    };
    let decode_fsm = |raw| match raw {
        "0" => CameraFsm::Track,
        "2" => CameraFsm::Overlook,
        _ => panic!("unmeasured source camera FSM"),
    };
    let initial_words = scalar_array::<11>(rows[1][1]);
    let initial = CameraInitialState {
        scalar: initial_words[0],
        timer: initial_words[1],
        target: [initial_words[2], initial_words[3], initial_words[4]],
        previous_mean: [initial_words[5], initial_words[6], initial_words[7]],
        mean: [initial_words[8], initial_words[9], initial_words[10]],
        mode: decode_mode(rows[1][2]),
        fsm: decode_fsm(rows[1][3]),
    };
    let mut camera = CameraController::new(config, initial);
    let updates: Vec<_> = rows.iter().filter(|row| row[0] == "update").collect();
    let auxiliary = rows.iter().find(|row| row[0] == "auxiliary").unwrap();
    let auxiliary_local = math::inverse(&math::look_at_rh(
        scalar_array(auxiliary[1]),
        scalar_array(auxiliary[2]),
        scalar_array(auxiliary[3]),
        EPSILON,
    ))
    .unwrap();
    let auxiliary_global = math::multiply(&auxiliary_local, &math::IDENTITY);
    let auxiliary_view = math::inverse(&auxiliary_global).unwrap();
    let mut queue = VecDeque::with_capacity(1);
    let mut completed_updates = 0usize;
    let mut counters = [0usize; 3];
    let mut active_frame = None;
    let mut consumed = None;
    let mut frames = HashMap::<usize, usize>::new();
    for row in rows.iter().filter(|row| matches!(row[0], "setter" | "provider" | "draw")) {
        let event = row[1].parse::<usize>().unwrap();
        let update_index = row[2].parse::<usize>().unwrap();
        // Setters occur inside their zero-based update. Providers and draws
        // record completed-update counts, so their current setter may be older.
        let required = update_index + usize::from(row[0] == "setter");
        while completed_updates < required {
            let update = updates[completed_updates];
            let dt = f32::from_bits(update[2].parse().unwrap());
            let candidate = scalar_array::<3>(update[4]);
            camera
                .update(dt, CameraInput { wheel: update[3].parse().unwrap(), ..CameraInput::default() }, &[candidate])
                .unwrap();
            let state = camera.state();
            let expected = &assertions[&("update", completed_updates)];
            compare(
                &[
                    // The comparand scalar is the committed scalar `A+0x2b8`: Manual moves it on wheel and drag but
                    // leaves the owner `B+0x48` (CONFIRMED by the live Manual captures, run 08 cb 130-144).
                    camera.source_state().committed_scalar,
                    state.timer,
                    state.target[0],
                    state.target[1],
                    state.target[2],
                    state.previous_mean[0],
                    state.previous_mean[1],
                    state.previous_mean[2],
                    state.mean[0],
                    state.mean[1],
                    state.mean[2],
                ],
                expected[2],
                Layout::Scalars,
                &format!("v33 chained camera update {completed_updates}"),
            );
            assert_eq!(state.mode, decode_mode(expected[3]));
            assert_eq!(state.fsm, decode_fsm(expected[4]));
            completed_updates += 1;
        }
        let expected = &assertions[&(row[0], event)];
        let context = format!("v33 camera {} event {event}", row[0]);
        match row[0] {
            "setter" => {
                camera.set().unwrap();
                compare(camera.setter_local().unwrap(), expected[2], Layout::Matrix4, &context);
                counters[0] += 1;
            }
            "provider" => {
                if row[3] == "main" {
                    let prepared = camera.provider_matrices().unwrap();
                    queue.push_back(prepared);
                    compare(&prepared.view, expected[2], Layout::Matrix4, &context);
                    compare(camera.setter_local().unwrap(), expected[3], Layout::Matrix4, &format!("{context} local"));
                    let global = math::multiply(camera.setter_local().unwrap(), &math::IDENTITY);
                    compare(&global, expected[4], Layout::Matrix4, &format!("{context} global"));
                } else {
                    compare(&auxiliary_view, expected[2], Layout::Matrix4, &context);
                    compare(&auxiliary_local, expected[3], Layout::Matrix4, &format!("{context} auxiliary local"));
                    compare(&auxiliary_global, expected[4], Layout::Matrix4, &format!("{context} auxiliary global"));
                }
                counters[1] += 1;
            }
            "draw" => {
                let frame = row[3].parse::<usize>().unwrap();
                if active_frame != Some(frame) {
                    consumed = Some(queue.pop_front().expect("main provider precedes actual frame draws"));
                    active_frame = Some(frame);
                }
                let matrices = consumed.as_ref().unwrap();
                compare(&matrices.projection, expected[2], Layout::Matrix4, &format!("{context} queued P"));
                compare(&matrices.view, expected[3], Layout::Matrix4, &format!("{context} queued V"));
                let transpose: Vec<f32> =
                    (0..4).flat_map(|i| (0..4).map(move |j| matrices.projection[j * 4 + i])).collect();
                compare(&transpose, expected[4], Layout::Matrix4, &format!("{context} shader c8"));
                *frames.entry(frame).or_default() += 1;
                counters[2] += 1;
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(completed_updates, 196);
    assert_eq!(counters, [14, 98, 2989]);
    assert_eq!(frames.len(), 49);
    assert!(frames.values().all(|draws| *draws == 61));
    assert!(queue.is_empty());
}

fn source_name_matches_hgm(source: &str, hgm: &str) -> bool {
    source == hgm || source.strip_suffix("::the") == Some(hgm) || hgm.strip_suffix("::the") == Some(source)
}

fn json_u32_array(raw: &str, context: &str) -> Vec<u32> {
    let inner = raw
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or_else(|| panic!("{context}: source argument is not a JSON array: {raw:?}"));
    if inner.is_empty() {
        return Vec::new();
    }
    inner
        .split(',')
        .map(|value| value.trim().parse().unwrap_or_else(|_| panic!("{context}: invalid source argument {value:?}")))
        .collect()
}

#[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
fn assert_queue_scene(
    scene: &PreparedScene<'_, '_>,
    assets: &SceneAssets,
    draw_rows: &[Vec<String>],
    material_rows: &[Vec<String>],
    camera_rows: &[Vec<String>],
    byte_span_rows: &[Vec<String>],
    captured_buffers: &[u8],
    fixtures: &std::path::Path,
    phase: &str,
) {
    assert_eq!(scene.phase, phase);
    let mut source_rows: Vec<_> = draw_rows.iter().filter(|row| row[0] == phase).collect();
    source_rows.sort_by_key(|row| row[2].parse::<u64>().unwrap());
    assert_eq!(source_rows.len(), 61, "{phase} source draw coverage");
    assert_eq!(scene.draws.len(), source_rows.len(), "{phase} generated draw coverage");

    let mut cloth_checked = false;
    for (draw, source) in scene.draws.iter().zip(source_rows) {
        let draw_sequence: u64 = source[2].parse().unwrap();
        let context = format!("{phase} source draw {draw_sequence} queue {} material {}", source[3], source[4]);
        assert_eq!(draw.queue_sequence, source[3].parse::<u64>().unwrap(), "{context} queue");
        assert_eq!(draw.material_sequence, source[4].parse::<u64>().unwrap(), "{context} material");
        assert_eq!(draw.source_mesh_name, source[5], "{context} mesh");
        assert_eq!(draw.source_transform_name, source[6], "{context} transform");
        assert!(source_name_matches_hgm(&source[7], &draw.material.name), "{context} material name");
        assert!(source_name_matches_hgm(&source[8], &draw.geometry.name), "{context} geometry name");
        let material_input = material_rows
            .iter()
            .find(|row| row[0] == source[4] && row[1] == phase)
            .unwrap_or_else(|| panic!("{context}: exact source material snapshot is missing"));
        assert_eq!(material_input[2], source[7], "{context} source material join");
        assert_eq!(material_input[3], source[8], "{context} source geometry join");
        let source_flags: [u8; 3] = [
            material_input[6].parse().unwrap(),
            material_input[7].parse().unwrap(),
            material_input[8].parse().unwrap(),
        ];
        assert_eq!(draw.source_flags, source_flags, "{context} material predicate inputs");
        assert_eq!(
            draw.pass,
            if source_flags.iter().any(|flag| *flag != 0) { QueuePass::Secondary } else { QueuePass::Primary },
            "{context} source material/geometry queue predicate",
        );
        assert_eq!(draw.geometry.mask, source[14].parse::<u32>().unwrap(), "{context} geometry mask");
        assert_eq!(draw.geometry.stride, source[15].parse::<u32>().unwrap(), "{context} stride");
        assert_eq!(draw.vertex_count, source[16].parse::<u32>().unwrap(), "{context} vertex count");

        let shader_code = match draw.shader_family {
            ShaderFamily::Room => 0,
            ShaderFamily::Static => 1,
            ShaderFamily::Skin4 => 2,
            ShaderFamily::Skin3 => 3,
            ShaderFamily::Skin2 => 5,
            ShaderFamily::Dynamic => 4,
            ShaderFamily::OverlayStatic => 6,
            ShaderFamily::OverlayRoom => 7,
            ShaderFamily::OverlayFlat => 8,
        };
        assert_eq!(shader_code, source[11].parse::<i32>().unwrap(), "{context} shader family");
        assert_eq!(
            draw.shader_family.source_handle(),
            u32::from_str_radix(source[12].strip_prefix("0x").unwrap(), 16).unwrap(),
            "{context} shader handle"
        );

        let arguments = json_u32_array(&source[13], &context);
        assert_eq!(arguments.len(), 5, "{context} captured D3D arguments");
        assert_eq!(draw.primitive_type, 5, "{context} triangle-strip primitive type");
        assert_eq!(draw.primitive_type, arguments[0], "{context} source primitive type");
        assert_eq!(arguments[1], 0, "{context} source base vertex");
        assert_eq!(draw.vertex_count, arguments[2], "{context} source vertex count");
        assert_eq!(draw.first_index, 0, "{context} first index");
        assert_eq!(draw.first_index, arguments[3], "{context} source first index");
        assert_eq!(draw.index_count, draw.geometry.index_count, "{context} source index span");
        assert_eq!(draw.primitive_count, draw.index_count - 2, "{context} triangle-strip count");
        assert_eq!(draw.primitive_count, arguments[4], "{context} source primitive count");

        let spans = byte_span_rows
            .iter()
            .find(|row| row[0] == phase && row[1].parse::<u64>().unwrap() == draw_sequence)
            .unwrap_or_else(|| panic!("{context}: captured byte-span assertion is missing"));
        let offsets: [usize; 6] = std::array::from_fn(|index| spans[index + 2].parse().unwrap());
        let hgm_vertices = draw.geometry.vertex_bytes.as_slice();
        let consumed_vertices = match draw.vertex_source {
            VertexSource::Model => hgm_vertices,
            VertexSource::DynamicCloth => scene.cloth.as_ref().unwrap().output_vertices(),
            VertexSource::Speech => panic!("{context}: the original draws no speech balloon"),
        };
        for (kind, bytes, slot) in [
            ("source vertices", hgm_vertices, 0),
            ("consumed vertices", consumed_vertices, 2),
            ("indices", draw.geometry.index_bytes.as_slice(), 4),
        ] {
            let expected = &captured_buffers[offsets[slot]..offsets[slot] + offsets[slot + 1]];
            if kind == "consumed vertices" && draw.vertex_source == VertexSource::DynamicCloth {
                if let Some(difference) = cloth_vertices_differ(bytes, expected) {
                    panic!("{context} consumed cloth vertex span: {difference}");
                }
            } else {
                assert!(bytes == expected, "{context} exact {kind} byte span differs");
            }
        }
        let states = source[28].split_once("\"renderStates\":{").unwrap().1.split_once('}').unwrap().0;
        let depth_write: u32 =
            states.split(',').find_map(|field| field.strip_prefix("\"14\":")).unwrap().parse().unwrap();
        assert_eq!(draw.depth_write, depth_write != 0, "{context} captured depth-write state");

        assert_eq!(draw.texture_frame, source[10].parse::<usize>().unwrap(), "{context} selected texture frame");
        let asset = &assets.assets[draw.asset_index];
        if let Some(resource_index) = asset.material_resources[draw.material_index] {
            let resource = &asset.resources[resource_index];
            let texture = &asset.model.textures[resource_index];
            assert_eq!(draw.texture_resource_name, Some(resource.name.as_str()), "{context} HGM texture");
            assert_eq!(texture.filename, source[9], "{context} source texture filename");
            assert_eq!(draw.texture_frame_id, resource.frames[draw.texture_frame], "{context} shared texture frame ID");
        } else {
            assert!(draw.texture_resource_name.is_none(), "{context} no-texture resource");
            assert_eq!(source[9], "whiteTex.TGA", "{context} source white texture");
            assert_eq!(
                assets.textures[draw.texture_frame_id].name, "WHITETEX",
                "{context} resolved source white texture"
            );
        }
        assert_eq!(
            draw.vertex_source,
            if draw.material.source_type == 7 { VertexSource::DynamicCloth } else { VertexSource::Model },
            "{context} generated vertex source"
        );

        let matrix_field = match draw.matrix_register_base {
            0 => 21,
            4 => 22,
            8 => 23,
            other => panic!("{context}: unsupported matrix register base {other}"),
        };
        compare(
            &draw.matrix_rows.iter().flat_map(|row| row.iter().copied()).collect::<Vec<_>>(),
            &source[matrix_field],
            Layout::Matrix4,
            &format!("{context} c{} matrix", draw.matrix_register_base),
        );

        let palette = &scene.palette_rows[draw.palette_rows.clone()];
        if source[24].is_empty() {
            assert!(palette.is_empty(), "{context} unexpected palette");
        } else {
            let palette_values =
                palette.iter().flat_map(|matrix| matrix.iter().flat_map(|row| row.iter().copied())).collect::<Vec<_>>();
            compare(&palette_values, &source[24], Layout::Skin3x4, &format!("{context} generated palette"));
        }

        let mut lighting = vec![0.0, 0.5, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0];
        let extra = draw.material_extra.unwrap_or([0.0; 4]);
        let ambient: [f32; 4] = std::array::from_fn(|lane| draw.ambient[lane] + extra[lane]);
        let light = &scene.lights[draw.light_index];
        lighting.extend(ambient);
        lighting.extend(light.rgba);
        lighting.extend(draw.object_light_position);
        lighting.extend(light.view_position);
        lighting.extend(light.world_position);
        let captured_lighting = word_list(&source[25]);
        assert_eq!(captured_lighting.len(), lighting.len(), "{context} lighting register schema");
        if phase == "marker" {
            assert_eq!(
                &captured_lighting[8..11],
                &[1120403456, 3267887104, 3267887104],
                "{context} debugger-only marker c80.xyz"
            );
        }
        let light_lane_start = match draw.shader_family {
            ShaderFamily::Room | ShaderFamily::Static => 16,
            ShaderFamily::Skin4 | ShaderFamily::Skin3 | ShaderFamily::Skin2 => 20,
            ShaderFamily::Dynamic => 24,
            ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat => 0,
        };
        // A light position is transformed by matrices whose translation is in the thousands, so its error is at that
        // scale; the other lanes are colors and constants.
        let position_scale = captured_lighting.iter().map(|word| f32::from_bits(*word).abs()).fold(0.0, f32::max);
        for lane in
            [1, 2, 4, 5, 6, 7, 8, 9, 10, 12, 13, 14, 15].into_iter().chain(light_lane_start..light_lane_start + 3)
        {
            if phase == "marker" && (8..11).contains(&lane) {
                continue;
            }
            let scale = if lane >= light_lane_start { position_scale } else { 1.0 };
            assert!(
                openosaka_testkit::close_at_scale(lighting[lane], f32::from_bits(captured_lighting[lane]), scale),
                "{context} consumed lighting lane {lane}: {:#010x} vs captured {:#010x}",
                lighting[lane].to_bits(),
                captured_lighting[lane]
            );
        }

        let mut material_words = vec![1.0; 4];
        material_words.extend(draw.material_rgba);
        let captured_material = word_list(&source[26]);
        let first_lane = if matches!(draw.shader_family, ShaderFamily::Static | ShaderFamily::Dynamic) { 4 } else { 0 };
        for lane in first_lane..8 {
            assert_eq!(
                material_words[lane].to_bits(),
                captured_material[lane],
                "{context} consumed material lane {lane}"
            );
        }
        if draw.shader_family == ShaderFamily::Static {
            compare(
                &draw.uv_rows.iter().flat_map(|row| row.iter().copied()).collect::<Vec<_>>(),
                &source[27],
                Layout::Scalars,
                &format!("{context} UV constants"),
            );
        } else {
            assert!(source[27].is_empty(), "{context} unexpected UV constants");
        }

        let camera = camera_rows
            .iter()
            .find(|row| row[0] == "draw" && row[1].parse::<u64>().ok() == Some(draw_sequence))
            .unwrap_or_else(|| panic!("{context}: source camera comparand is missing"));
        compare(&scene.camera.projection, &camera[2], Layout::Matrix4, &format!("{context} scalar projection"));
        compare(&scene.camera.view, &camera[3], Layout::Matrix4, &format!("{context} frozen view"));
        compare(
            &scene.projection_rows.iter().flat_map(|row| row.iter().copied()).collect::<Vec<_>>(),
            &camera[4],
            Layout::Matrix4,
            &format!("{context} shader c8 projection"),
        );

        if source[29] != "-" {
            let expected_cloth = std::fs::read(fixtures.join(&source[29]))
                .unwrap_or_else(|error| panic!("{context}: missing assertion-only cloth output: {error}"));
            let actual_cloth = scene
                .cloth
                .as_ref()
                .unwrap_or_else(|| panic!("{context}: prepared scene omitted its complete cloth output"));
            if let Some(difference) = cloth_vertices_differ(actual_cloth.output_vertices(), &expected_cloth) {
                panic!("{context} complete cloth bytes: {difference}");
            }
            cloth_checked = true;
        }
    }
    assert!(cloth_checked, "{phase} prepared cloth output was not compared");
}

fn run_queue_scene_profile(profile: &str) {
    let fixtures = source_fixtures().join(profile);
    let draw_rows: Vec<Vec<String>> = std::fs::read_to_string(fixtures.join("draw-comparands.tsv"))
        .expect("qualified source draw assertions are required")
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect();
    assert!(draw_rows.iter().all(|row| row.len() == 30), "{profile} draw comparator schema");
    let material_rows: Vec<Vec<String>> = std::fs::read_to_string(fixtures.join("material-inputs.tsv"))
        .expect("qualified source material snapshots are required")
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect();
    assert_eq!(material_rows.len(), 122, "{profile} source material coverage");
    assert!(material_rows.iter().all(|row| row.len() == 10), "{profile} material snapshot schema");
    let camera_rows: Vec<Vec<String>> = std::fs::read_to_string(fixtures.join("camera-comparands.tsv"))
        .expect("qualified source camera assertions are required")
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect();
    let byte_span_rows: Vec<Vec<String>> = std::fs::read_to_string(fixtures.join("byte-span-comparands.tsv"))
        .expect("qualified exact captured byte spans are required")
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect();
    assert_eq!(byte_span_rows.len(), 122, "{profile} byte-span coverage");
    assert!(byte_span_rows.iter().all(|row| row.len() == 8), "{profile} byte-span schema");

    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(store(), &catalog, catalog.selected_models()).unwrap();
    let inputs = ReferenceInputs::load(&fixtures).unwrap();
    let clips = load_reference_clips(store()).unwrap();
    let mut state = SceneState::new(&builtin_catalog(), &clips, &assets, &inputs).unwrap();
    for phase in ["marker", "reference"] {
        let captured_buffers = std::fs::read(fixtures.join(phase).join("buffers.bin"))
            .expect("assertion-only captured source/staging/index bytes are required");
        let prepared = prepare_reference(&mut state, &inputs, phase).unwrap();
        assert_queue_scene(
            prepared,
            &assets,
            &draw_rows,
            &material_rows,
            &camera_rows,
            &byte_span_rows,
            &captured_buffers,
            &fixtures,
            phase,
        );
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn queue_v34_generates_and_matches_both_complete_source_scenes() {
    run_queue_scene_profile("queue-v34");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn queue_v35_generates_and_matches_both_complete_source_scenes() {
    run_queue_scene_profile("queue-v35");
}
