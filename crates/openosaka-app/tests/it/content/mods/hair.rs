//! The hair-mesh example mod: a hair with more vertices than the base, the numbers the wardrobe scene produces with it
//! (hair guides and skinned vertices over 600 passes), and the negative control with an outlier vertex.
use super::{Env, Example, PASSES, base_bytes, join_glb, run_game, split_glb};
use crate::support::sim::catalog;
use openosaka_content::{ContentStore, OSAKA_ROOT_SCALE, Origin, vertex_layout};
use openosaka_scene::animation::{CachedClip, PoseState};
use openosaka_scene::camera::CameraInput;
use openosaka_scene::debug::load_reference_clips;
use openosaka_scene::scene::{
    AuthoritativePose, AutonomousScene, CameraProjection, PreparedScene, SceneAssets, SceneSetup,
};
use serde_json::{Value, json};
use std::fmt::Write as _;

const HAIR_FACTOR: usize = 3;
/// Copy `k` of the hair vertices is scaled by `1 + k * HAIR_GROW` (a few percent), so the new positions differ.
const HAIR_GROW: f32 = 0.04;
const HAIR_OUTLIER: f32 = 5000.0;

const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// `(elements, count)` of accessor `accessor`: tightly packed 32-bit or 16-bit components.
fn accessor_elements(json: &Value, bin: &[u8], accessor: usize) -> (Vec<u8>, usize) {
    let acc = &json["accessors"][accessor];
    let components = match acc["type"].as_str().expect("type") {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        other => panic!("accessor type {other}"),
    };
    let width = match acc["componentType"].as_u64().expect("componentType") {
        5123 => 2,
        5126 => 4,
        other => panic!("component type {other}"),
    };
    let size = components * width;
    let view = &json["bufferViews"][acc["bufferView"].as_u64().expect("bufferView") as usize];
    let stride = view["byteStride"].as_u64().map_or(size, |s| s as usize);
    let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = acc["count"].as_u64().expect("count") as usize;
    let mut out = Vec::with_capacity(count * size);
    for index in 0..count {
        out.extend_from_slice(&bin[start + index * stride..start + index * stride + size]);
    }
    (out, count)
}

const HAIR_MESH: &str = "osaka2003EHairShape";

/// What a mod author would ship to replace OSAKA's hair: `osaka_glb` reduced to the `osaka2003EHairShape` mesh (the
/// skin, nodes and materials stay) with each vertex attribute repeated `factor` times, so the mesh has `factor` times
/// the vertices of the base (the indices unchanged). Copy `k` of the positions is scaled by `1 + k * grow` about the
/// mesh origin, so the extra vertices sit at other places than the base's; `outlier` moves one vertex of the first
/// extra copy that many units along x.
fn hair_patch_glb(osaka_glb: &[u8], factor: usize, grow: f32, outlier: Option<f32>) -> Vec<u8> {
    let (mut json, mut bin) = split_glb(osaka_glb);
    let meshes = json["meshes"].as_array().expect("meshes").clone();
    let hair = meshes.iter().position(|m| m["name"] == HAIR_MESH).expect("hair mesh");
    let mut mesh = meshes[hair].clone();
    for node in json["nodes"].as_array_mut().expect("nodes") {
        match node.get("mesh").and_then(Value::as_u64) {
            Some(index) if index as usize == hair => node["mesh"] = json!(0),
            Some(_) => {
                node.as_object_mut().expect("node").remove("mesh");
            }
            None => {}
        }
    }
    let mut outlier = outlier;
    for primitive in mesh["primitives"].as_array_mut().expect("primitives") {
        let attributes = primitive["attributes"].as_object().expect("attributes").clone();
        for (name, accessor) in attributes {
            let accessor = accessor.as_u64().expect("accessor") as usize;
            let (elements, count) = accessor_elements(&json, &bin, accessor);
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            let offset = bin.len();
            for copy in 0..factor {
                let mut data = elements.clone();
                if name == "POSITION" {
                    let scale = 1.0 + copy as f32 * grow;
                    for chunk in data.as_chunks_mut::<4>().0 {
                        let value = f32::from_le_bytes(*chunk) * scale;
                        chunk.copy_from_slice(&value.to_le_bytes());
                    }
                    if copy == 1
                        && let Some(distance) = outlier.take()
                    {
                        let moved = f32::from_le_bytes(data[..4].try_into().expect("f32")) + distance;
                        data[..4].copy_from_slice(&moved.to_le_bytes());
                    }
                }
                bin.extend_from_slice(&data);
            }
            let view = json["bufferViews"].as_array().expect("views").len();
            json["bufferViews"]
                .as_array_mut()
                .expect("views")
                .push(json!({ "buffer": 0, "byteOffset": offset, "byteLength": elements.len() * factor }));
            let mut grown = json["accessors"][accessor].clone();
            grown["bufferView"] = json!(view);
            grown["count"] = json!(count * factor);
            grown.as_object_mut().expect("accessor").remove("byteOffset");
            for key in ["min", "max"] {
                grown.as_object_mut().expect("accessor").remove(key);
            }
            let index = json["accessors"].as_array().expect("accessors").len();
            json["accessors"].as_array_mut().expect("accessors").push(grown);
            primitive["attributes"][name] = json!(index);
        }
    }
    json["buffers"][0]["byteLength"] = json!(bin.len());
    json["meshes"] = json!([mesh]);
    join_glb(&json, &bin)
}

/// (3) A hair mesh with `HAIR_FACTOR` times the vertices of the base hair, the copies grown by `HAIR_GROW` each.
pub(super) fn hair_mesh() -> Example {
    let glb = hair_patch_glb(&base_bytes("models/OSAKA.glb"), HAIR_FACTOR, HAIR_GROW, None);
    Example { id: "hair-mesh", files: vec![("models/OSAKA.meshes.glb".to_owned(), glb)] }
}

/// The negative control of (3): the same hair with one vertex `HAIR_OUTLIER` units away.
fn hair_mesh_with_outlier() -> Example {
    let glb = hair_patch_glb(&base_bytes("models/OSAKA.glb"), HAIR_FACTOR, HAIR_GROW, Some(HAIR_OUTLIER));
    Example { id: "hair-outlier", files: vec![("models/OSAKA.meshes.glb".to_owned(), glb)] }
}

/// A free hair guide must travel at least this far (head-local units) over the run to count as moving.
const GUIDE_EPSILON: f32 = 1e-3;

#[derive(Debug)]
struct SceneStats {
    /// Per free hair guide (head local): the farthest it got from its position in the first pass.
    guide_motion: [f32; 7],
    /// The hair mesh's own skinned vertices (palette applied, world space): the largest distance of a vertex from the
    /// centroid of the hair's vertices of that pass, over the run. It does not depend on where the actor stands.
    hair_spread: f32,
    /// Matrix-skinned vertices checked per pass (all models).
    skinned_vertices: usize,
    /// Vertices of the geometries `osaka2003EHairShape` draws.
    hair_vertices: u32,
}

fn dot(row: [f32; 4], point: [f32; 4]) -> f32 {
    row.iter().zip(point).map(|(a, b)| a * b).sum()
}

/// Applies every matrix-skinned draw's palette to its vertices (the vertex shader's `skin_vertex`, positions only),
/// calls `visit(mesh name, position)` for each and returns how many there were; every position must be finite.
fn skinned_positions(prepared: &PreparedScene<'_, '_>, context: &str, mut visit: impl FnMut(&str, [f32; 3])) -> usize {
    let mut count = 0;
    for draw in prepared.draws.iter().filter(|draw| draw.cloth_index.is_none()) {
        let geometry = draw.geometry;
        let Some(layout) = vertex_layout(geometry.mask, geometry.stride as usize) else { continue };
        let (Some((weights_at, lanes)), Some(selectors_at)) = (layout.weights, layout.selectors) else { continue };
        let palette = prepared
            .palette_rows
            .get(draw.palette_rows.clone())
            .unwrap_or_else(|| panic!("{context}: draw {} palette range", draw.source_mesh_name));
        for (index, vertex) in geometry.vertex_bytes.chunks_exact(layout.stride).enumerate() {
            let float = |at: usize| f32::from_le_bytes(vertex[at..at + 4].try_into().expect("f32"));
            let point = [float(layout.position), float(layout.position + 4), float(layout.position + 8), 1.0];
            let mut out = [0.0f32; 3];
            for lane in 0..usize::from(lanes) {
                let weight = float(weights_at + 4 * lane);
                if weight == 0.0 {
                    continue;
                }
                let slot = float(selectors_at + 4 * lane) as usize / 3;
                let rows = palette.get(slot).unwrap_or_else(|| {
                    panic!(
                        "{context}: {} vertex {index}: palette slot {slot} of {}",
                        draw.source_mesh_name,
                        palette.len()
                    )
                });
                for axis in 0..3 {
                    out[axis] += weight * dot(rows[axis], point);
                }
            }
            assert!(
                out.iter().all(|value| value.is_finite()),
                "{context}: {} vertex {index}: {out:?}",
                draw.source_mesh_name
            );
            visit(draw.source_mesh_name, out);
            count += 1;
        }
    }
    count
}

/// `passes` wardrobe-scene updates posed by the walk clip (the sway of the cloth/hair scenario of the cutover), on
/// `store`: the hair guides and every skinned vertex stay finite; the guides' motion and the hair mesh's spread are
/// recorded.
fn scene_run(store: &ContentStore, passes: usize) -> SceneStats {
    let assets = SceneAssets::resolve(store, catalog(), catalog().autonomous_models()).expect("scene assets");
    let clips = load_reference_clips(store).expect("reference clips");
    let walk_period = clips[2].period;
    let setup = SceneSetup::source();
    let osaka = assets.assets.iter().position(|asset| asset.name == "OSAKA").expect("OSAKA asset");
    let mut actor = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).expect("actor pose");
    let walk = CachedClip::new(&clips[2], &actor, osaka).expect("walk clip");
    let mut scene = AutonomousScene::new_with_wardrobe(catalog(), &assets, &setup).expect("wardrobe scene");
    let projection = CameraProjection {
        fov_factor: openosaka_scene::scene::FOV_FACTOR,
        aspect: 4.0 / 3.0,
        near: openosaka_scene::scene::NEAR_PLANE,
        far: openosaka_scene::scene::FAR_PLANE,
    };
    let transforms = assets.assets[osaka].model.transforms.len();
    let mut stats = SceneStats { guide_motion: [0.0; 7], hair_spread: 0.0, skinned_vertices: 0, hair_vertices: 0 };
    let mut first_guides: Option<[[f32; 3]; 7]> = None;
    for frame in 0..passes {
        let query = (frame as f32 / 60.0) % walk_period;
        walk.apply_supported_group(&mut actor, "osakaWalk04", query).expect("walk pose");
        let scalars: Vec<[f32; 9]> = (0..transforms)
            .map(|index| actor.local_scalars(actor.node_for_transform(osaka, index).expect("node")).expect("scalars"))
            .collect();
        let t = frame as f32 / 60.0;
        let instance =
            [300.0 * (t * 1.3).sin(), 0.0, 200.0 * (t * 0.7).cos(), 0.0, 0.8 * (t * 0.9).sin(), 0.0, 1.0, 1.0, 1.0];
        scene
            .update(
                scalars.iter().map(|&scalars| openosaka_scene::scene::PoseWrite::written(scalars, 1.0)),
                &[("osaka_face", 1.0)],
                instance,
                1.0 / 60.0,
                CameraInput::default(),
                &AuthoritativePose {
                    transforms,
                    scalars: |index| scalars[index],
                    instance,
                    body: openosaka_scene::physics::BodyEvent::Authoritative,
                },
            )
            .expect("scene update");
        scene.advance_pass(1000.0 / 60.0, projection).expect("advance pass");
        scene.finish_pass();
        let prepared = scene.prepare().expect("prepare");
        let context = format!("pass {frame}");
        let mut hair: Vec<[f32; 3]> = Vec::new();
        stats.skinned_vertices = skinned_positions(&prepared, &context, |mesh, position| {
            if mesh == HAIR_MESH {
                hair.push(position);
            }
        });
        if frame == 0 {
            let mut geometries: Vec<(usize, usize)> = prepared
                .draws
                .iter()
                .filter(|draw| draw.source_mesh_name == HAIR_MESH)
                .map(|draw| (draw.asset_index, draw.geometry_index))
                .collect();
            geometries.sort_unstable();
            geometries.dedup();
            stats.hair_vertices = geometries
                .iter()
                .map(|&(asset, geometry)| assets.assets[asset].model.geometries[geometry].vertex_count)
                .sum();
        }
        assert!(!hair.is_empty(), "{context}: the hair mesh is drawn");
        let centroid: [f32; 3] =
            std::array::from_fn(|axis| hair.iter().map(|point| point[axis]).sum::<f32>() / hair.len() as f32);
        for point in &hair {
            let distance = (0..3).map(|axis| (point[axis] - centroid[axis]).powi(2)).sum::<f32>().sqrt();
            stats.hair_spread = stats.hair_spread.max(distance);
        }
        let guides = scene.hair_free_guides_head_local().expect("hair guides");
        for point in &guides {
            assert!(point.iter().all(|value| value.is_finite()), "{context}: hair guide {point:?}");
        }
        let first = *first_guides.get_or_insert(guides);
        for (motion, (point, start)) in stats.guide_motion.iter_mut().zip(guides.iter().zip(&first)) {
            let distance = (0..3).map(|axis| (point[axis] - start[axis]).powi(2)).sum::<f32>().sqrt();
            *motion = motion.max(distance);
        }
    }
    stats
}

/// The base content alone.
fn base_stats(store: &ContentStore) -> SceneStats {
    let base = store.base_only().expect("open base content");
    scene_run(&base, PASSES)
}

/// The hair is shown to move: every free guide travels farther than `GUIDE_EPSILON` from its first position.
fn hair_moves(stats: &SceneStats) -> Result<(), String> {
    match stats.guide_motion.iter().position(|motion| !motion.is_finite() || *motion <= GUIDE_EPSILON) {
        Some(guide) => {
            Err(format!("hair guide {guide} never moved more than {GUIDE_EPSILON}: {:?}", stats.guide_motion))
        }
        None => Ok(()),
    }
}

/// The hair mesh's spread (distance of its skinned vertices from their centroid, over the run) is finite and at
/// most ten times the base hair's.
fn hair_inside_ten_times_the_base_box(observed: &SceneStats, base: &SceneStats) -> Result<(), String> {
    if !base.hair_spread.is_finite() || base.hair_spread <= 0.0 || !observed.hair_spread.is_finite() {
        return Err(format!("hair vertex spread {} against the base's {}", observed.hair_spread, base.hair_spread));
    }
    if observed.hair_spread > 10.0 * base.hair_spread {
        return Err(format!(
            "hair vertex spread {} is beyond ten times the base's {}",
            observed.hair_spread, base.hair_spread
        ));
    }
    Ok(())
}

/// (3) A hair mesh with more vertices than the base, at other positions (copies grown by `HAIR_GROW` per copy): 600
/// passes of the scene and of the game keep the hair guides moving and the hair's own vertices finite and inside ten
/// times the base hair's spread; the same check rejects a patch with one vertex thousands of units away.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn hair_mesh_with_more_vertices_stays_finite_and_inside_ten_times_the_base_box() {
    let env = Env::new("hair");
    env.install(&hair_mesh());
    let store = env.store();
    assert_eq!(store.origin("models/OSAKA.meshes"), Some(Origin::Mod("hair-mesh")));
    let (base, modded) = (base_stats(&store), scene_run(&store, PASSES));
    assert_eq!(modded.hair_vertices, base.hair_vertices * HAIR_FACTOR as u32, "the new hair mesh is the one drawn");
    assert!(modded.skinned_vertices > base.skinned_vertices, "{modded:?} vs {base:?}");
    hair_moves(&base).expect("the base hair moves");
    hair_moves(&modded).expect("the modded hair moves");
    // The new vertices really sit elsewhere: the hair is wider than the base's (by the growth), not a copy of it.
    assert!(modded.hair_spread > base.hair_spread * 1.02, "{modded:?} vs {base:?}");
    hair_inside_ten_times_the_base_box(&modded, &base).expect("the hair stays inside the box");
    // The same 600 passes through the whole game (simulation, scene, overlays).
    run_game(&store, PASSES as u64);

    // Negative control: the same check must reject a patch with one vertex thousands of units off.
    let control = Env::new("hair-outlier");
    control.install(&hair_mesh_with_outlier());
    let far = scene_run(&control.store(), 60);
    let error = hair_inside_ten_times_the_base_box(&far, &base).expect_err("an outlier vertex must be caught");
    assert!(error.contains("beyond ten times"), "{error}");
}

/// Two strands of four joints beside the head, clear of the body: `hung*` rests as under an upright head, `held*` as the
/// head carries it.
fn two_strands() -> Example {
    let mut rig = String::new();
    for (name, side, hang) in [("hung", 8.0, 1.0), ("held", -8.0, 0.0)] {
        for joint in 1..=4 {
            let (parent, position) = match joint {
                1 => ("head".to_owned(), [side, 0.0, 0.0]),
                _ => (format!("{name}{}", joint - 1), [0.0, -1.0, 0.0]),
            };
            writeln!(rig, "[[joint]]\nname = \"{name}{joint}\"\nparent = \"{parent}\"\nposition = {position:?}")
                .expect("fmt");
        }
        writeln!(
            rig,
            "[[physics.hair.strands]]\njoints = [\"{name}1\", \"{name}2\", \"{name}3\", \"{name}4\"]\n\
             radius = 0.0\nhang = {hang:?}"
        )
        .expect("fmt");
    }
    Example { id: "two-strands", files: vec![("models/OSAKA.rig.toml".to_owned(), rig.into_bytes())] }
}

/// Poses her as she stands under `instance` of each update with the installed strands, and gives `seen` the scene after it.
fn hold(
    store: &ContentStore,
    secondary: bool,
    instances: impl Iterator<Item = [f32; 9]>,
    mut seen: impl FnMut(&AutonomousScene<'_>),
) {
    let assets = SceneAssets::resolve(store, catalog(), catalog().autonomous_models()).expect("scene assets");
    let osaka = assets.assets.iter().position(|asset| asset.name == "OSAKA").expect("OSAKA asset");
    let actor = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).expect("actor pose");
    let transforms = assets.assets[osaka].model.transforms.len();
    let scalars: Vec<[f32; 9]> = (0..transforms)
        .map(|index| actor.local_scalars(actor.node_for_transform(osaka, index).expect("node")).expect("scalars"))
        .collect();
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_wardrobe(catalog(), &assets, &setup).expect("scene");
    let skipped = scene.set_secondary_physics(secondary).expect("the strands build");
    assert_eq!(skipped, [""; 0]);
    for instance in instances {
        let pose = scalars.iter().map(|&scalars| openosaka_scene::scene::PoseWrite::written(scalars, 1.0));
        let source = AuthoritativePose {
            transforms,
            scalars: |index: usize| scalars[index],
            instance,
            body: openosaka_scene::physics::BodyEvent::Authoritative,
        };
        scene
            .update(pose, &[("osaka_face", 1.0)], instance, 1.0 / 60.0, CameraInput::default(), &source)
            .expect("scene update");
        seen(&scene);
    }
}

/// The unit direction from the joint `from` to the joint `to`.
fn direction(scene: &AutonomousScene<'_>, from: &str, to: &str) -> [f32; 3] {
    let [from, to] = [from, to].map(|joint| scene.node_global(joint).expect("the joint"));
    let along = [to[12] - from[12], to[13] - from[13], to[14] - from[14]];
    let length = along.iter().map(|value| value * value).sum::<f32>().sqrt();
    along.map(|value| value / length)
}

/// The directions, root to tip, of the strands of [`two_strands`] once she has held still under `instance` for `passes`
/// updates.
fn strand_directions(store: &ContentStore, instance: [f32; 9], secondary: bool, passes: usize) -> [[f32; 3]; 2] {
    let mut last = [[0.0; 3]; 2];
    hold(store, secondary, std::iter::repeat_n(instance, passes), |scene| {
        last = [("hung1", "hung4"), ("held1", "held4")].map(|(root, tip)| direction(scene, root, tip));
    });
    last
}

/// A tail that starts on the side of the head and hangs close to it does not shake while she walks and her head bobs: its
/// first joint turns smoothly from one update to the next.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_strand_that_starts_on_the_head_does_not_shake_while_she_walks() {
    let mut rig = String::new();
    for (joint, parent, position) in [
        (1, "head", [0.75, 1.1, 0.0]),
        (2, "tail1", [0.35, -1.0, -0.3]),
        (3, "tail2", [0.3, -1.0, -0.2]),
        (4, "tail3", [0.1, -1.0, 0.0]),
    ] {
        writeln!(rig, "[[joint]]\nname = \"tail{joint}\"\nparent = \"{parent}\"\nposition = {position:?}")
            .expect("fmt");
    }
    rig.push_str(
        "[[physics.hair.strands]]\njoints = [\"tail1\", \"tail2\", \"tail3\", \"tail4\"]\nradius = 6.0\nhang = 0.3\n",
    );
    let env = Env::new("tail");
    env.install(&Example { id: "tail", files: vec![("models/OSAKA.rig.toml".to_owned(), rig.into_bytes())] });
    // One unit forward an update, and a step every 30 of them.
    let walk = (0..240).map(|update| {
        let step = update as f32 * std::f32::consts::TAU / 30.0;
        [0.0, 400.0 + step.sin(), update as f32, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
    });
    let mut turns = Vec::new();
    hold(&env.store(), true, walk, |scene| turns.push(direction(scene, "tail1", "tail2")));
    let shake = turns[60..].windows(3).map(|of| {
        let bend: [f32; 3] = std::array::from_fn(|i| of[1][i] - (of[0][i] + of[2][i]) / 2.0);
        bend.iter().map(|value| value * value).sum::<f32>().sqrt()
    });
    let worst = shake.fold(0.0_f32, f32::max);
    assert!(worst < 0.004, "the first joint jumps by {worst} radians between two updates");
}

/// She lies on her back: the strand that hangs points where it did while she stood, the other one lies with her head, and
/// without the secondary physics both do.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_strand_a_mod_adds_hangs_from_a_head_that_lies_down() {
    let env = Env::new("strands");
    env.install(&two_strands());
    let store = env.store();
    let standing = [0.0, 400.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let mut lying = standing;
    lying[3] = -std::f32::consts::FRAC_PI_2;
    let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02);
    let upright = strand_directions(&store, standing, true, 2);
    let tilted = upright.map(|[x, y, z]| [x, z, -y]);
    assert!(!close(upright[0], tilted[0]), "the turn moves a strand: {upright:?}");

    let [hung, held] = strand_directions(&store, lying, true, 240);
    assert!(close(hung, upright[0]), "{hung:?}, standing {:?}", upright[0]);
    assert!(close(held, tilted[1]), "{held:?}, carried {:?}", tilted[1]);

    let [hung, held] = strand_directions(&store, lying, false, 240);
    assert!(close(hung, tilted[0]) && close(held, tilted[1]), "modelled pose: {hung:?} {held:?}");
}
