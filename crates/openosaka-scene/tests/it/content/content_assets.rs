//! The content path (`ContentStore`: imported GLB models, clips and KTX2 textures) drives the autonomous scene with
//! every dynamic outfit simulated, and OSAKA's scene contract is enforced on the loaded model.
//! Parity with the original packs is checked once, at import time, by `openosaka-import`'s tests.
use openosaka_content::contract::validate_osaka_model;
use openosaka_content::{ModelAsset, OSAKA_ROOT_SCALE};
use openosaka_scene::{
    animation::{CachedClip, PoseState},
    camera::CameraInput,
    scene::{
        AUTONOMOUS_GARMENT_MODELS, AUTONOMOUS_MODELS, AuthoritativePose, AutonomousScene, CameraProjection,
        SceneAssets, SceneSetup,
    },
};

use crate::support::store;

const UPDATES: usize = 600;
const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn content_scene_loads_every_outfit_and_simulates_its_cloth() {
    let assets = SceneAssets::resolve(store(), AUTONOMOUS_MODELS).unwrap();
    for texture in &assets.textures {
        let chain = texture.image.decode(openosaka_content::TextureLevels::Chain).unwrap();
        assert!(!chain.mips.is_empty(), "{}: content keeps its mip chain", texture.name);
    }

    // Every type6/type7 outfit is loaded and simulated.
    let dynamic_types = |model: &ModelAsset| {
        model
            .materials
            .iter()
            .filter(|material| matches!(material.source_type, 6 | 7))
            .map(|material| material.source_type)
            .collect::<Vec<_>>()
    };
    let outfits: Vec<_> = assets
        .assets
        .iter()
        .filter(|asset| AUTONOMOUS_GARMENT_MODELS.contains(&asset.name.as_str()))
        .flat_map(|asset| dynamic_types(&asset.model))
        .collect();
    assert!(outfits.contains(&6) && outfits.contains(&7), "type6 and type7 outfits: {outfits:?}");

    let clips = ["osakaStand01", "osakaHiji00", "osakaWalk04"].map(|group| store().load_anim(group).unwrap());
    let walk_period = clips[2].period;
    let setup = SceneSetup::source();
    let osaka = assets.assets.iter().position(|asset| asset.name == "OSAKA").unwrap();
    let mut actor = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).unwrap();
    let walk = CachedClip::new(&clips[2], &actor, osaka).unwrap();
    let mut scene = AutonomousScene::new_with_wardrobe(&assets, &setup).unwrap();
    let projection = CameraProjection {
        fov_factor: openosaka_scene::scene::FOV_FACTOR,
        aspect: 4.0 / 3.0,
        near: openosaka_scene::scene::NEAR_PLANE,
        far: openosaka_scene::scene::FAR_PLANE,
    };
    let initial: Vec<Vec<[f32; 3]>> = scene.cloth_states().map(|(points, _)| points.to_vec()).collect();
    assert_eq!(initial.len(), outfits.len(), "one solver per dynamic outfit material");
    let transforms = assets.assets[osaka].model.transforms.len();
    for frame in 0..UPDATES {
        let query = (frame as f32 / 60.0) % walk_period;
        walk.apply_supported_group(&mut actor, "osakaWalk04", query).unwrap();
        let scalars: Vec<[f32; 9]> = (0..transforms)
            .map(|index| actor.local_scalars(actor.node_for_transform(osaka, index).unwrap()).unwrap())
            .collect();
        // A swaying, turning walk so every garment's cloth keeps reacting.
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
            .unwrap();
        scene.advance_pass(1000.0 / 60.0, projection).unwrap();
        scene.finish_pass();
        let prepared = scene.prepare().unwrap();
        assert!(!prepared.draws.is_empty(), "frame {frame}: draws");
    }
    for (index, ((points, _), start)) in scene.cloth_states().zip(&initial).enumerate() {
        let moved = points
            .iter()
            .zip(start)
            .map(|(point, start)| (0..3).map(|axis| (point[axis] - start[axis]).abs()).fold(0.0f32, f32::max))
            .fold(0.0f32, f32::max);
        assert!(
            points.iter().flatten().all(|value| value.is_finite() && value.abs() < 1.0e5),
            "cloth {index} exploded"
        );
        assert!(moved > 0.0, "cloth {index} was never simulated");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn rejects_osaka_model_missing_required_contract_node() {
    let osaka = store().load_model("OSAKA").unwrap();
    validate_osaka_model(&osaka).unwrap();
    for required in ["osakaRoot", "DynamicsBone", "hairBackRBe"] {
        let mut broken = osaka.clone();
        for node in broken.nodes.iter_mut().filter(|node| node.name == required) {
            node.name = format!("{required}Renamed");
        }
        let error = validate_osaka_model(&broken).unwrap_err().to_string();
        assert!(error.contains(required), "{required}: {error}");
        assert!(error.contains("OSAKA"), "{required}: {error}");
    }
}
