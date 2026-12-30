pub(crate) use crate::animation::{CachedClip, CachedTarget, Channel, PoseNodeId, PoseState, TargetKind};
pub(crate) use crate::error::contract;
use crate::overlay::{ending, shop};
use crate::overlay::{
    ending::EndingScene,
    shop::{ShopClips, ShopScene},
};
use crate::physics::modern_hair::{ModernHair, StrandClearance, derive_strand_clearance};
use crate::physics::{BodyMesh, BodyWitness, GarmentCost, Penetration, SecondaryStats, colliders::ColliderWorld};
pub(crate) use crate::{SceneError, camera::CameraMatrices, overlay::shop::OverlayCamera, physics::PreparedCloth};
use crate::{
    camera::{CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraInput, CameraMode},
    physics::{
        BodyEvent, CLOTH_TYPE6, CLOTH_TYPE7, ClothFrame, ColliderParents, DynamicCloth, FNV_OFFSET_BASIS, FNV_PRIME,
        HAIR_SUBSTEPS, Hair,
    },
};
pub(crate) use openosaka_content::{
    ClipGroup, ContentError, ContentStore, GeometryDef, MaterialDef, MeshDef, ModelAsset, NodeReference,
    OSAKA_ROOT_SCALE, PrimitiveMode, SubmeshDef, TextureImage,
};
pub(crate) use openosaka_core::math::{self, Mat4, Vec3};
pub(crate) use std::{
    collections::HashMap,
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) mod assets;
mod autonomous;
pub(crate) mod balloon;
pub(crate) mod frame_vec;
pub(crate) mod prepared;
pub(crate) mod queue;
pub(crate) mod setup;
use crate::debug::parse_value;
pub use assets::{Asset, BoneBinding, ModEffect, NamedTexture, SceneAssets, TextureResource};
pub(crate) use assets::{TextureLoader, primitive};
pub use autonomous::{AutonomousScene, ClothShape, ClothView, Hit, PropClip};
pub use balloon::{BALLOON_LINE_HEIGHT, BALLOON_TEXT_SIZE, CLOUD_BUMP, TextBalloon};
pub use frame_vec::FrameVec;
pub(crate) use frame_vec::{FramePool, IN_FLIGHT};
pub(crate) use prepared::{
    BALLOON_VERTEX_BYTES, DRAWS_PER_QUEUED_HINT, GENERATED_VERTEX_STRIDE, GeneratedModel, IDENTITY_UV,
    NEXT_SCENE_PRODUCER_ID, PALETTE_ROWS_PER_QUEUED_HINT, POSITION_BYTES, PRIMITIVE_TRIANGLE_LIST,
    PRIMITIVE_TRIANGLE_STRIP, RetainedUi, SpeechAnchor, UV_BYTES, UiKind, shader_family, shader_rows,
};
pub use prepared::{
    BlendQueueId, CanvasPlace, MAX_MOD_LIGHTS, ModLights, PreparedCard, PreparedDraw, PreparedLight, PreparedModLight,
    PreparedScene, PreparedScreen, QueuePass, Reprojection, ShaderFamily, UiLayout, VertexSource,
};
pub(crate) use queue::{
    ResolvedSceneQueue, append_actor_scene_queues, append_asset_scene_queues, argb_rgba, depth_bucket,
    resolve_mesh_asset, resolve_pose_node, resolve_queue_submeshes, resolve_skin_consumer_nodes,
    resolve_time_of_day_gate, sequence_list, source_name_matches,
};
pub use setup::{
    AuthoritativePose, CAMERA_EYE, CONSTRUCTOR_CAMERA_WORDS, CameraProjection, FAR_PLANE, FOV_FACTOR, NEAR_PLANE,
    PoseWrite, SceneSetup, model_source,
};
pub(crate) use setup::{
    CLEAR_ARGB, CLEAR_DEPTH, CLEAR_FLAGS, HAIR_ANCHORS, HAIR_FREE, HAIR_NAMES, HAIR_OVERRIDES, QUEUE_BUCKET_COUNT,
    QUEUE_CONTEXT_SLOT, SOURCE_EPSILON, SceneMaterialOwner, camera_chain, strip_instance_suffix,
};

#[cfg(test)]
pub(crate) fn test_store() -> openosaka_content::ContentStore {
    let dir = openosaka_testkit::content();
    openosaka_content::ContentStore::open(&dir)
        .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
}

#[cfg(test)]
pub(crate) fn test_catalog() -> crate::Catalog<'static> {
    crate::Catalog::of(openosaka_rules::Ruleset::builtin())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::body_skin::derive_capsule_radii;

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn original_secondary_force_reaches_catchup_hair_until_engine_flush() {
        check_secondary_force_pass(false, false);
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn original_secondary_force_reaches_hair_with_all_type7_garments_hidden() {
        check_secondary_force_pass(true, false);
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn original_hidden_actor_does_not_produce_secondary_force() {
        check_secondary_force_pass(true, true);
    }

    /// Out of the room the modern hair stands still, wherever she goes there; back in it, the first frame shows it hanging.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn the_hair_waits_out_of_the_room_and_hangs_when_she_is_back() {
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.selected_models()).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
        scene.set_secondary_physics(true).unwrap();
        let osaka = &assets.assets[scene.osaka_asset].model;
        // Her head hangs on her shoulder: the hair has to come to lie on it.
        let bent = |transform: usize| {
            let mut scalars = osaka.transforms[transform].scalars;
            if osaka.transforms[transform].name == "head" {
                scalars[5] += 0.7;
            }
            scalars
        };
        // One update with her at `x`, turned by `yaw`; returns where the guides are.
        let stand = |scene: &mut AutonomousScene<'_>, x: f32, yaw: f32| {
            let instance = [x, 0.0, 0.0, 0.0, yaw, 0.0, 1.0, 1.0, 1.0];
            let source = AuthoritativePose {
                transforms: osaka.transforms.len(),
                scalars: bent,
                instance,
                body: crate::physics::BodyEvent::Authoritative,
            };
            let input = CameraInput::default();
            let pose = osaka
                .transforms
                .iter()
                .enumerate()
                .map(|(index, transform)| PoseWrite::written(bent(index), transform.attribute as i32 as f32));
            scene.update(pose, &[], instance, 1000.0 / 60.0, input, &source).unwrap();
            *scene.hair_state.hair.points()
        };
        let mut seen = stand(&mut scene, 0.0, 0.0);
        for _ in 0..5 {
            seen = stand(&mut scene, 0.0, 0.0);
        }
        scene.set_actor_gate(0.0).unwrap();
        for update in 0..5 {
            assert_eq!(stand(&mut scene, 30.0 * update as f32, 0.5 * update as f32), seen, "hidden update {update}");
        }
        scene.set_actor_gate(1.0).unwrap();
        let back = stand(&mut scene, 40.0, 2.0);
        assert_ne!(back, seen, "the hair is where she is");
        let mut last = back;
        for update in 1..=30 {
            let now = stand(&mut scene, 40.0, 2.0);
            let moved = now.iter().zip(&last).map(|(a, b)| math::length(math::sub(*a, *b))).fold(0.0, f32::max);
            assert!(moved <= 0.02, "update {update} after she is back: the hair moves {moved} units");
            last = now;
        }
    }

    fn check_secondary_force_pass(hide_cloth: bool, hide_actor: bool) {
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.selected_models()).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
        let rest = scene.hair_state.hair_nodes.map(|node| {
            let local = scene.pose.local_scalars(node).unwrap();
            [local[0], local[1], local[2]]
        });
        let mut expected = Hair::new(*scene.hair_state.hair.points(), rest).unwrap();
        let mut prematurely_flushed = Hair::new(*scene.hair_state.hair.points(), rest).unwrap();
        let osaka = &assets.assets[scene.osaka_asset].model;
        // Invert the real rig to exercise the flagged positive-Y helper path in
        // three callbacks, not thousands of simulation passes.
        let instance = [0.0, 500.0, 0.0, 0.0, 0.0, std::f32::consts::PI, 1.0, 1.0, 1.0];
        let projection =
            CameraProjection { fov_factor: FOV_FACTOR, aspect: 4.0 / 3.0, near: NEAR_PLANE, far: FAR_PLANE };
        let identity = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        scene
            .initial_frame(
                osaka
                    .transforms
                    .iter()
                    .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                &[("osaka_face", 1.0)],
                identity,
                projection,
            )
            .unwrap();
        let cloth_history: Vec<_> = scene
            .garments
            .cloths
            .iter()
            .map(|cloth| {
                (
                    cloth.solver.current_points().to_vec(),
                    cloth.solver.previous_points().to_vec(),
                    cloth.solver.output_vertices().to_vec(),
                )
            })
            .collect();
        assert!(!cloth_history.is_empty());
        if hide_cloth {
            for cloth in &scene.garments.cloths {
                for &root in &assets.assets[cloth.asset_index].model.roots {
                    let node = scene.pose.node_for_transform(cloth.asset_index, root).unwrap();
                    scene.pose.set_render_gate(node, 0.0).unwrap();
                }
            }
        }
        if hide_actor {
            scene.set_actor_gate(0.0).unwrap();
        }
        let mut produced = crate::physics::DEFAULT_FORCE;
        for callback in 0..3 {
            scene
                .update(
                    osaka
                        .transforms
                        .iter()
                        .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                    &[],
                    instance,
                    1000.0 / 60.0,
                    CameraInput::default(),
                    &AuthoritativePose {
                        transforms: osaka.transforms.len(),
                        scalars: |index| osaka.transforms[index].scalars,
                        instance,
                        body: crate::physics::BodyEvent::Authoritative,
                    },
                )
                .unwrap();
            let anchors = HAIR_ANCHORS.map(|index| {
                let world = scene.pose.fresh_actor_fk(scene.hair_state.hair_nodes[index]).unwrap();
                [world[12], world[13], world[14]]
            });
            let force = if callback == 1 { produced } else { crate::physics::DEFAULT_FORCE };
            for _ in 0..5 {
                expected.integrate_step(anchors, force);
                expected.constrain_pairs();
                prematurely_flushed.integrate_step(anchors, crate::physics::DEFAULT_FORCE);
                prematurely_flushed.constrain_pairs();
            }
            assert_eq!(scene.hair_state.hair.points(), expected.points(), "callback {callback} guide trajectory");
            assert_eq!(
                scene.hair_state.hair.previous_points(),
                expected.previous_points(),
                "callback {callback} previous trajectory"
            );
            if callback == 0 {
                scene.advance_pass(50.0, projection).unwrap();
                produced = scene.hair_state.secondary_force;
                if hide_actor {
                    assert_eq!(produced, crate::physics::DEFAULT_FORCE, "actor gate suppresses helper callbacks");
                } else {
                    assert_ne!(
                        produced,
                        crate::physics::DEFAULT_FORCE,
                        "inverted visible actor's legs must qualify independently of garments"
                    );
                    assert_eq!(produced[1].to_bits(), 0xbe8b_60b6);
                }
            } else if callback == 1 {
                if !hide_actor {
                    assert_ne!(
                        scene.hair_state.hair.points(),
                        prematurely_flushed.points(),
                        "resetting at preparation loses catch-up force"
                    );
                }
                scene.finish_pass();
            }
            if hide_cloth {
                for (cloth, (points, previous, output)) in scene.garments.cloths.iter().zip(&cloth_history) {
                    assert_eq!(cloth.solver.current_points(), points, "hidden cloth current history");
                    assert_eq!(cloth.solver.previous_points(), previous, "hidden cloth previous history");
                    assert_eq!(cloth.solver.output_vertices(), output, "hidden cloth output");
                }
            }
        }
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn original_hair_continues_swing_across_animation_boundary_with_fresh_anchors() {
        let store = test_store();
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&store, &catalog, catalog.selected_models()).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
        let asset = assets.assets.iter().position(|asset| asset.name == "OSAKA").unwrap();
        let identity = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        // Separate, uncached actor FK supplies the oracle; never replay the scene's solver output.
        let mut actor = PoseState::from_scene_assets(&assets, identity, OSAKA_ROOT_SCALE).unwrap();
        let nodes = HAIR_NAMES.map(|name| actor.find_node(asset, name).unwrap());
        let head = actor.find_node(asset, "head").unwrap();
        let initial = nodes.map(|node| {
            let world = actor.fresh_actor_fk(node).unwrap();
            [world[12], world[13], world[14]]
        });
        let rest = nodes.map(|node| {
            let local = actor.local_scalars(node).unwrap();
            [local[0], local[1], local[2]]
        });
        let mut continued = Hair::new(initial, rest).unwrap();
        let mut stale = Hair::new(initial, rest).unwrap();
        let clips = ["osakaStand01", "osakaHiji00", "osakaWalk04"].map(|group| store.load_anim(group).unwrap());
        let walk = CachedClip::new(&clips[2], &actor, asset).unwrap();
        let hiji = CachedClip::new(&clips[1], &actor, asset).unwrap();
        let advance = |hair: &mut Hair, anchors| {
            for _ in 0..5 {
                hair.integrate_step(anchors, crate::physics::DEFAULT_FORCE);
                hair.constrain_pairs();
            }
        };
        const BOUNDARY: usize = 24;
        for frame in 0..BOUNDARY + 4 {
            // Exercise an early consumer of this update's epoch before the new animation pose lands.
            // The SDK cache deliberately retains these values; hair must consume current actor FK.
            let cached_boundary = (frame == BOUNDARY).then(|| {
                assert_ne!(continued.points(), continued.previous_points(), "warm swing history");
                let epoch = scene.epoch + 1;
                let head = scene.pose.global_at(scene.hair_state.head, epoch).unwrap();
                let anchors = HAIR_ANCHORS.map(|index| {
                    let world = scene.pose.global_at(scene.hair_state.hair_nodes[index], epoch).unwrap();
                    [world[12], world[13], world[14]]
                });
                (head, anchors)
            });
            for node in nodes {
                actor.clear_local_override(node).unwrap();
            }
            let (clip, group, query) = if frame < BOUNDARY {
                (&walk, "osakaWalk04", frame as f32 / 60.0)
            } else {
                (&hiji, "osakaHiji00", (frame - BOUNDARY) as f32 / 60.0)
            };
            clip.apply_supported_group(&mut actor, group, query).unwrap();
            let head_world = actor.fresh_actor_fk(head).unwrap();
            let anchors = HAIR_ANCHORS.map(|index| {
                let world = actor.fresh_actor_fk(nodes[index]).unwrap();
                [world[12], world[13], world[14]]
            });
            let scalars: Vec<_> = (0..assets.assets[asset].model.transforms.len())
                .map(|index| actor.local_scalars(actor.node_for_transform(asset, index).unwrap()).unwrap())
                .collect();
            scene
                .update(
                    scalars.iter().copied().map(|scalars| PoseWrite::written(scalars, 1.0)),
                    &[],
                    identity,
                    1000.0 / 60.0,
                    CameraInput::default(),
                    &AuthoritativePose {
                        transforms: scalars.len(),
                        scalars: |index| scalars[index],
                        instance: identity,
                        body: crate::physics::BodyEvent::Authoritative,
                    },
                )
                .unwrap();
            advance(&mut continued, anchors);
            let overrides = continued.overrides_at(continued.points(), &head_world).unwrap();
            if let Some((cached_head, cached_anchors)) = cached_boundary {
                assert_ne!(head_world, cached_head, "real clip boundary must move the head");
                for slot in 0..7 {
                    assert_ne!(anchors[slot], cached_anchors[slot], "anchor {slot} must move");
                }
                advance(&mut stale, cached_anchors);
                assert_ne!(
                    overrides,
                    stale.overrides_at(stale.points(), &cached_head).unwrap(),
                    "this boundary must distinguish stale epoch FK from continued swing",
                );
                let cold_initial = nodes.map(|node| {
                    let world = actor.fresh_actor_fk(node).unwrap();
                    [world[12], world[13], world[14]]
                });
                let mut cold = Hair::new(cold_initial, rest).unwrap();
                advance(&mut cold, anchors);
                assert_ne!(
                    overrides,
                    cold.overrides_at(cold.points(), &head_world).unwrap(),
                    "this boundary must distinguish a cold reseed from continued swing",
                );
            } else if frame < BOUNDARY {
                advance(&mut stale, anchors);
            }
            assert_eq!(scene.hair_state.hair.points(), continued.points(), "guide points at frame {frame}");
            assert_eq!(
                scene.hair_state.hair.previous_points(),
                continued.previous_points(),
                "history at frame {frame}"
            );
            // Check all nine installed hair transforms, not merely the solver buffers. The source Hair
            // oracle keeps its seven anchors, serialized pairs and asymmetric override construction.
            for (slot, index) in HAIR_OVERRIDES.into_iter().enumerate() {
                actor.set_local_override(nodes[index], overrides[slot]).unwrap();
            }
            for index in HAIR_OVERRIDES {
                assert_eq!(
                    scene.pose.fresh_actor_fk(scene.hair_state.hair_nodes[index]).unwrap().map(f32::to_bits),
                    actor.fresh_actor_fk(nodes[index]).unwrap().map(f32::to_bits),
                    "{} emitted override at frame {frame}",
                    HAIR_NAMES[index],
                );
            }
        }
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn the_imported_front_locks_are_thinner_toward_the_head() {
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.selected_models()).unwrap();
        let setup = SceneSetup::source();
        let scene = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
        let head = scene.hair_state.head;
        let clearance = derive_strand_clearance(&assets, &scene.pose, scene.osaka_asset, head).unwrap();
        assert!(clearance.has_thinner_front_contacts(
            &scene.hair_state.hair_rest_in_head,
            &scene.pose.fresh_actor_fk(head).unwrap()
        ));
    }

    /// Units: the capsule radius derived from the skin may differ from the table's by this much per capsule (0.35, so that the
    /// left forearm, 0.3124 over, derives like its right twin).
    const CAPSULE_PARITY_TOLERANCE: f32 = 0.35;

    /// The capsules of the base descriptor measured on the imported OSAKA: bone, bone, radius (the 90th percentile of the
    /// skin distance in the T-pose, the hands the median plus the thumb).
    const MEASURED_CAPSULES: [(&str, &str, f32); 15] = [
        ("sholderL1", "udeL1", 5.7),
        ("udeL1", "udeL2", 4.8),
        ("udeL2", "teL", 3.7),
        ("teL", "yubiL2", 5.5),
        ("sholderR1", "udeR1", 5.7),
        ("udeR1", "udeR2", 4.8),
        ("udeR2", "teR", 3.7),
        ("teR", "yubiR2", 5.5),
        ("koshi", "spine1", 9.4),
        ("spine1", "spine2", 8.3),
        ("spine2", "neck", 11.3),
        ("LegL2", "ashiL1", 5.1),
        ("LegR2", "ashiR1", 5.1),
        ("ashiL1", "ashiL2", 6.0),
        ("ashiR1", "ashiR2", 6.0),
    ];

    /// The 15 radii derived from the skin of the imported OSAKA against the measured table. Each derived radius stays
    /// within [`CAPSULE_PARITY_TOLERANCE`] of the table, and the base descriptor carries a radius literal only for a
    /// capsule outside it (a per-capsule override: the hands are "the median plus the thumb" and the pelvis is not the
    /// 90th percentile of its skin, so the plain rule overshoots them), and keeps the table's value then.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn derived_capsule_radii_match_the_base_descriptor() {
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.selected_models()).unwrap();
        let setup = SceneSetup::source();
        let scene = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
        let node = |name: &str| scene.pose.find_node(scene.osaka_asset, name).unwrap();
        let ends: Vec<_> = MEASURED_CAPSULES.iter().map(|&(from, to, _)| (node(from), node(to))).collect();
        let derived = derive_capsule_radii(
            &assets,
            &scene.pose,
            scene.osaka_asset,
            openosaka_content::physics::effective(&assets.assets[scene.osaka_asset].model).body_mesh.as_deref(),
            &ends,
        )
        .unwrap();
        let descriptor = openosaka_content::physics::effective(&assets.assets[scene.osaka_asset].model);
        assert_eq!(descriptor.capsules.len(), MEASURED_CAPSULES.len());
        for ((&(from, to, table), derived), capsule) in MEASURED_CAPSULES.iter().zip(&derived).zip(&descriptor.capsules)
        {
            let derived = derived.unwrap();
            let within = (derived - table).abs() <= CAPSULE_PARITY_TOLERANCE;
            println!(
                "capsule {from}->{to}: derived {derived:.4}, table {table:.4}, difference {:+.4}, {}",
                derived - table,
                if capsule.radius.is_some() { "literal kept" } else { "literal deleted" }
            );
            assert_eq!((&*capsule.from, &*capsule.to), (from, to));
            match capsule.radius {
                None => assert!(within, "{from}->{to}: derived {derived} is outside the tolerance of {table}"),
                Some(kept) => {
                    assert_eq!(kept, table, "{from}->{to}: a kept literal is the old table's");
                    assert!(
                        !within,
                        "{from}->{to}: the derivation matches ({derived} against {table}); delete the literal"
                    );
                }
            }
        }
    }

    /// Updates of the dress parity run: two seconds standing (`osakaStand01`), then four of walking (`osakaWalk04`), at the 20 Hz
    /// of the simulation.
    const DRESS_RUN_STAND: usize = 40;
    const DRESS_RUN_TICKS: usize = 120;

    /// One garment's loose points, update by update.
    struct GarmentRun {
        name: String,
        links: std::collections::BTreeSet<(usize, usize)>,
        loose: Vec<bool>,
        trail: Vec<Vec<Vec3>>,
        /// The body capsules the garment was pinned in at its first update, see `AutonomousScene::pin_exclusions`.
        pinned_in: Option<u32>,
        /// The reference lengths at the end of the run: the garment's, the actor's, the hair's (0 with the original solver).
        references: [f32; 3],
    }

    /// Runs every garment of the wardrobe through a standing and a walking pose, with the links of its source `groups`
    /// (`derived == false`) or with its groups stripped, so the solver derives them from the triangles (`derived`), and with the
    /// secondary physics `modern` or the original solver.
    fn garment_runs(assets: &SceneAssets, derived: bool, modern: bool) -> Vec<GarmentRun> {
        let store = test_store();
        let catalog = test_catalog();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_wardrobe(&catalog, assets, &setup).unwrap();
        if derived {
            for cloth in &mut scene.garments.cloths {
                let asset = &assets.assets[cloth.asset_index];
                let submesh = asset
                    .model
                    .meshes
                    .iter()
                    .flat_map(|mesh| &mesh.submeshes)
                    .find(|s| s.geometry_index == cloth.geometry_index);
                let material = &asset.model.materials[submesh.unwrap().material_index];
                let mut stripped = material.clone();
                stripped.cloth.as_mut().unwrap().groups.clear();
                let profile = openosaka_content::physics::effective(&asset.model).profile(&material.name);
                cloth.solver = crate::physics::DynamicCloth::new(
                    &asset.model.geometries[cloth.geometry_index],
                    &stripped,
                    &profile,
                )
                .unwrap();
            }
        }
        if modern {
            scene.set_secondary_physics(true).unwrap();
        }
        let identity = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let projection =
            CameraProjection { fov_factor: FOV_FACTOR, aspect: 4.0 / 3.0, near: NEAR_PLANE, far: FAR_PLANE };
        let osaka = &assets.assets[scene.osaka_asset].model;
        scene
            .initial_frame(
                osaka
                    .transforms
                    .iter()
                    .map(|transform| PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)),
                &[("osaka_face", 1.0)],
                identity,
                projection,
            )
            .unwrap();
        let mut actor = PoseState::from_scene_assets(assets, identity, OSAKA_ROOT_SCALE).unwrap();
        let clips = ["osakaStand01", "osakaWalk04"].map(|group| store.load_anim(group).unwrap());
        let cached = clips.each_ref().map(|clip| CachedClip::new(clip, &actor, scene.osaka_asset).unwrap());
        let mut runs: Vec<GarmentRun> = scene
            .garments
            .cloths
            .iter()
            .map(|cloth| GarmentRun {
                name: format!("{}/{}", assets.assets[cloth.asset_index].name, cloth.geometry_index),
                links: cloth.solver.undirected_links(),
                loose: cloth.solver.loose().to_vec(),
                trail: Vec::new(),
                pinned_in: None,
                references: [0.0; 3],
            })
            .collect();
        for tick in 0..DRESS_RUN_TICKS {
            let (clip, group, since) = if tick < DRESS_RUN_STAND {
                (0, "osakaStand01", tick)
            } else {
                (1, "osakaWalk04", tick - DRESS_RUN_STAND)
            };
            cached[clip].apply_supported_group(&mut actor, group, since as f32 / 20.0).unwrap();
            let scalars: Vec<_> = (0..osaka.transforms.len())
                .map(|index| actor.local_scalars(actor.node_for_transform(scene.osaka_asset, index).unwrap()).unwrap())
                .collect();
            scene
                .update(
                    scalars.iter().copied().map(|scalars| PoseWrite::written(scalars, 1.0)),
                    &[],
                    identity,
                    1.0 / 20.0,
                    CameraInput::default(),
                    &AuthoritativePose {
                        transforms: scalars.len(),
                        scalars: |index| scalars[index],
                        instance: identity,
                        body: crate::physics::BodyEvent::Authoritative,
                    },
                )
                .unwrap();
            scene.advance_pass(50.0, projection).unwrap();
            scene.finish_pass();
            for (run, cloth) in runs.iter_mut().zip(&scene.garments.cloths) {
                let loose = run.loose.iter().zip(cloth.solver.current_points()).filter(|(loose, _)| **loose);
                run.trail.push(loose.map(|(_, point)| *point).collect());
            }
        }
        if let Some((actor, hair)) = scene.reference_lengths() {
            for (run, cloth) in runs.iter_mut().zip(&scene.garments.cloths) {
                run.references = [cloth.solver.reference_length(), actor, hair];
            }
        }
        if let Some(sets) = scene.pin_exclusions() {
            for (run, set) in runs.iter_mut().zip(sets) {
                run.pinned_in = set;
            }
        }
        runs
    }

    /// Units: the farthest a loose point of a garment on derived links may be from the same point on the source's own links, in
    /// any update of the run, with the original solver and with the modern one. The gate of
    /// `the_modern_dress_keeps_the_drape_of_the_original` (`DRAPE`), which the dress on derived links has to meet too.
    const DERIVED_LINKS_TOLERANCE: f32 = 6.0;

    /// The links the solver derives from the triangles of a base garment (its `groups` stripped) drive it like the source's own
    /// links. The derived set is the source's exactly for four of the six garments of the wardrobe (the
    /// triangles' edges plus the welds); CHUCHU and ETONADRESS have four links each that are neither an edge of a triangle nor a
    /// weld, so no derivation from the mesh yields them: they are reported, not gated. For the garments with equal link sets the
    /// same loose points stay within [`DERIVED_LINKS_TOLERANCE`] in every update, standing and walking, under the original solver
    /// and the modern one (what is left is the order the links are relaxed in). The base content keeps its `groups` either way.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn derived_links_drive_a_dress_like_the_source_links() {
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.autonomous_models()).unwrap();
        let modes: &[(&str, bool)] = &[("original", false), ("modern", true)];
        for &(mode, modern) in modes {
            let source = garment_runs(&assets, false, modern);
            let derived = garment_runs(&assets, true, modern);
            assert_eq!(source.len(), derived.len());
            let (mut moved, mut checked, mut outside) = (0, 0, Vec::new());
            for (source, derived) in source.iter().zip(&derived) {
                assert_eq!(source.loose, derived.loose, "{}: the same points are loose", source.name);
                let distance = |a: &Vec3, b: &Vec3| math::length([a[0] - b[0], a[1] - b[1], a[2] - b[2]]);
                let drift: Vec<f32> = source
                    .trail
                    .iter()
                    .zip(&derived.trail)
                    .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| distance(a, b)))
                    .collect();
                let worst = drift.iter().copied().fold(0.0, f32::max);
                let mean = drift.iter().sum::<f32>() / drift.len().max(1) as f32;
                let travel = source
                    .trail
                    .iter()
                    .flat_map(|points| points.iter().zip(&source.trail[0]).map(|(a, b)| distance(a, b)))
                    .fold(0.0, f32::max);
                moved += usize::from(travel > 1.0);
                println!(
                    "{mode} {}: links {} source, {} derived ({} in both); {} loose points; largest drift {worst:.2} u, mean {mean:.3} u (the points travel {travel:.1} u)",
                    source.name,
                    source.links.len(),
                    derived.links.len(),
                    source.links.intersection(&derived.links).count(),
                    source.trail[0].len(),
                );
                if source.links == derived.links {
                    checked += 1;
                    if worst > DERIVED_LINKS_TOLERANCE {
                        outside.push(format!("{mode} {}: {worst:.2} u", source.name));
                    }
                }
            }
            assert!(outside.is_empty(), "derived links drift past {DERIVED_LINKS_TOLERANCE} u: {outside:?}");
            assert!(moved > 0, "{mode}: the run moved no garment, so it proves nothing");
            assert!(checked >= 2, "{mode}: only {checked} garments derive the source's own links");
        }
    }

    /// The non-arm body capsules the dress does not meet, as `from->to`: the
    /// pelvis, whose `meets` has no `dress` (the skirt hangs from it). The arms are not pin-derived: their `meets` and `ignore_skin`
    /// stay data (hands cross a skirt).
    const MEASURED_DRESS_EXCLUDED: [&str; 1] = ["koshi->spine1"];

    /// The capsules each garment of the wardrobe holds a pinned point in (the body capsule inflated by its radius, at the pose the
    /// garment was first seeded in) against the non-arm capsules the base descriptor keeps the dress out of.
    /// The `meets` literal of the pelvis could leave the base only if they were equal for every garment: the test ties the two, so a
    /// literal that is kept is one the derivation does not match, and none is kept that it would have matched. Prints the sets per
    /// garment.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn derived_pin_exclusion_matches_the_base_meets() {
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.autonomous_models()).unwrap();
        let runs = garment_runs(&assets, false, true);
        let setup = SceneSetup::source();
        let osaka_asset = AutonomousScene::new(&catalog, &assets, &setup).unwrap().osaka_asset;
        let descriptor = openosaka_content::physics::effective(&assets.assets[osaka_asset].model);
        let named = |set: u32, arms: bool| -> Vec<String> {
            let wanted = descriptor
                .capsules
                .iter()
                .enumerate()
                .filter(|(slot, capsule)| set >> slot & 1 == 1 && capsule.ignore_skin == arms);
            wanted.map(|(_, capsule)| format!("{}->{}", capsule.from, capsule.to)).collect()
        };
        let table: Vec<String> = MEASURED_DRESS_EXCLUDED.iter().map(ToString::to_string).collect();
        let (mut equal, mut seeded) = (true, 0);
        for run in &runs {
            let Some(set) = run.pinned_in else {
                println!("{}: never updated, so no set", run.name);
                continue;
            };
            let (body, arms) = (named(set, false), named(set, true));
            println!("{}: derived body {body:?}, derived arms {arms:?}; table {table:?}", run.name);
            equal &= body == table;
            seeded += 1;
        }
        assert!(seeded >= 2, "only {seeded} garments were updated, which proves nothing");
        let literal = descriptor.capsules.iter().any(|capsule| {
            !capsule.ignore_skin
                && capsule.meets.is_some_and(|meets| !meets.has(openosaka_content::physics::Meets::DRESS))
        });
        assert_eq!(
            equal, !literal,
            "the derivation equals the table for every garment: {equal}; the base keeps a `meets` without `dress` on a non-arm capsule: {literal}"
        );
    }

    /// The dress ignores the skin of the whole arm, hand and fingers of the base actor, and of nothing else:
    /// the bones below the roots of the arm capsules in the skeleton, not only the bones the capsules name. Neither the neck nor the
    /// spine (the shoulders hang from them) is among them.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn the_dress_ignores_the_skin_of_the_arms_down_to_the_fingers_and_nothing_else() {
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.autonomous_models()).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new(&catalog, &assets, &setup).unwrap();
        scene.set_secondary_physics(true).unwrap();
        let mut ignored = scene.ignored_skin_bones().unwrap();
        ignored.sort();
        println!("ignored: {ignored:?}");
        // The shoulder, the upper arm, the forearm, the hand, the fingers and the thumb; the end bones of the hand and the thumb
        // (`te{}_e`, `oya{}_e`) are below them too, where the mesh binds them (they carry no vertex).
        let side = |s: &str| {
            ["sholder{}1", "ude{}1", "ude{}2", "te{}", "yubi{}1", "yubi{}2", "oya{}"].map(|name| name.replace("{}", s))
        };
        let arms: Vec<String> = side("L").into_iter().chain(side("R")).collect();
        let missing: Vec<_> = arms.iter().filter(|bone| !ignored.contains(bone)).collect();
        let others: Vec<_> = ignored.iter().filter(|bone| !arms.contains(bone) && !bone.ends_with("_e")).collect();
        assert!(missing.is_empty(), "arm bones whose skin the dress does not ignore: {missing:?}");
        assert!(others.is_empty(), "bones other than the arms whose skin the dress ignores: {others:?}");
    }

    /// The reference lengths the constants of `colliders.rs` were derived from: the actor's (the sum of the
    /// segment lengths of its body capsules in the bind pose), each base garment's (the mean rest length of its links that are not seam
    /// welds, at the cold seed) and the hair's (the mean rest length of its nine strand segments). The base dress `DYNAMICSCLOTHPINK`
    /// is the one the dress constants were tuned on. Prints every value; the test pins the three constants to them (relative 1e-3).
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn the_references_of_the_base_content_are_the_constants() {
        use crate::physics::colliders::{BASE_ACTOR_REFERENCE, BASE_GARMENT_REFERENCE, BASE_HAIR_REFERENCE};
        let catalog = test_catalog();
        let assets = SceneAssets::resolve(&test_store(), &catalog, catalog.autonomous_models()).unwrap();
        let runs = garment_runs(&assets, false, true);
        let [_, actor, hair] = runs[0].references;
        for run in &runs {
            println!("garment {}: reference {:?}", run.name, run.references[0]);
        }
        println!("actor reference {actor:?}, hair reference {hair:?}");
        let close = |a: f32, b: f32| (a - b).abs() <= 1e-3 * b;
        assert!(close(BASE_ACTOR_REFERENCE, actor), "BASE_ACTOR_REFERENCE is {BASE_ACTOR_REFERENCE}, measured {actor}");
        assert!(close(BASE_HAIR_REFERENCE, hair), "BASE_HAIR_REFERENCE is {BASE_HAIR_REFERENCE}, measured {hair}");
        let dress = runs.iter().find(|run| run.name.starts_with("DYNAMICSCLOTHPINK")).unwrap().references[0];
        assert!(
            close(BASE_GARMENT_REFERENCE, dress),
            "BASE_GARMENT_REFERENCE is {BASE_GARMENT_REFERENCE}, measured {dress}"
        );
    }
}
