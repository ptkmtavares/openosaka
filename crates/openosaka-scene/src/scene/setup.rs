use super::{
    CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraMode, ModelAsset, PoseNodeId, PoseState,
    SceneError, contract,
};

pub(crate) use openosaka_content::contract::HAIR_NAMES;
pub(crate) const HAIR_ANCHORS: [usize; 7] = [0, 3, 6, 8, 10, 12, 14];
pub(crate) const HAIR_FREE: [usize; 7] = [2, 5, 7, 9, 11, 13, 15];
pub(crate) const HAIR_OVERRIDES: [usize; 9] = [0, 1, 3, 4, 6, 8, 10, 12, 14];
/// Squared-length floor for the source's SSE vector normalization. Source: `0048c77a`, constant `0052f014`.
pub(crate) const SOURCE_EPSILON: f32 = 1.4210855e-14;

pub(crate) fn strip_instance_suffix(name: &str) -> &str {
    name.strip_suffix("::the").unwrap_or(name)
}

#[derive(Clone)]
pub(crate) struct SceneMaterialOwner {
    pub(super) source_material: String,
    pub(super) source_geometry: String,
    pub(super) rgb: [f32; 3],
    pub(super) transparency: f32,
    pub(super) extra: Option<[f32; 4]>,
    pub(super) flags: [u8; 3],
    /// The slot of [`TIME_OF_DAY_MATERIAL_OWNERS`] that names this material: the time-of-day fade it follows. The names are
    /// fixed, so the match is made once, when the owner is built.
    pub(super) fade_slot: Option<usize>,
}

#[derive(Clone, Copy)]
struct CapturedAppearanceInput {
    texture: Option<&'static str>,
    uv: [f32; 5],
}

// CONFIRMED live: all 81 UV owners equal the 00467e50 constructor defaults.
const SOURCE_APPEARANCE_INPUTS: [CapturedAppearanceInput; 2] = [
    CapturedAppearanceInput { texture: None, uv: [0.0, 0.0, 0.0, 1.0, 1.0] },
    CapturedAppearanceInput { texture: Some("maruKage"), uv: [0.0, 0.0, 0.0, 1.0, 1.0] },
];

pub(crate) fn captured_texture_uv(texture: &str) -> [f32; 5] {
    SOURCE_APPEARANCE_INPUTS
        .iter()
        .find(|input| input.texture == Some(texture))
        .unwrap_or(&SOURCE_APPEARANCE_INPUTS[0])
        .uv
}
// Gate owners `+20..+34` of the world tick, in pointer order.
pub(crate) const TIME_OF_DAY_GATE_OWNERS: [&str; 6] = [
    "skyCilinderDay",
    "skyCilinderEvening",
    "skyCilinderNight",
    "room_mado1_Day",
    "room_mado2_evening",
    "room_mado0_Night",
];
pub(crate) const TIME_OF_DAY_MATERIAL_OWNERS: [[&str; 2]; 6] = [
    ["skyCilinderDay_m0", "skyCilinderDay_m1"],
    ["skyCilinderEvening_m0", "skyCilinderEvening_m1"],
    ["skyCilinderNight_m0", "skyCilinderNight_m1"],
    ["room_mado1_Day_m0", "room_mado1_Day_m1"],
    ["room_mado2_evening_m0", "room_mado2_evening_m1"],
    ["room_mado0_Night_m0", "room_mado0_Night_m1"],
];

/// Projection callback inputs supplied for one engine pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraProjection {
    /// Scalar multiplier applied to the camera controller's current field of view.
    pub fov_factor: f32,
    /// Projection aspect ratio from the render/window callback.
    pub aspect: f32,
    /// Projection near plane.
    pub near: f32,
    /// Projection far plane.
    pub far: f32,
}

/// Scene-owner constants for autonomous preparation (camera only; queue, instances, gates and materials
/// derive from the HGM assets and the world tick, see [`super::AutonomousScene`]).
pub struct SceneSetup {
    pub(super) camera_config: CameraConfig,
    pub(super) camera_initial: CameraInitialState,
}

/// Light-point transform owner (`00452d30`): attached under `renderRootMain`, translation Y literal `0x43960000`
/// at `0045313d`, no model roots.
pub(crate) const LIGHT_TRANSFORM: &str = "renderPntLightTransRoom";
pub(crate) const LIGHT_ROOT_SCALARS: [f32; 9] = [0.0, 300.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// Enqueue policy literals at the scene-context call site `00452d99`/`00452da6` (`00470a20` arguments).
pub(crate) const QUEUE_CONTEXT_SLOT: u32 = 0;
pub(crate) const QUEUE_BUCKET_COUNT: usize = 1024;
/// Far plane of the steady main camera, also used for queue depth. Source: `.data 0x50d2a0`; camera caller `00409e45`.
pub const FAR_PLANE: f32 = 10_000.0;
/// Near plane of the steady main camera. Source: camera caller `00409e45`, owner field `+298`.
pub const NEAR_PLANE: f32 = 100.0;
/// Vertical field-of-view factor of the main camera. Source: camera caller `00409e45`, owner field `+2c8`.
pub const FOV_FACTOR: f32 = 0.00026179935;
/// `Clear(0, 0, 3, 0xAARRGGBB, z, 0)` at `0x4664a6`; colour/depth are engine `+0xf8/+0xfc`, stored
/// as literals at `00465246/50`.
pub(crate) const CLEAR_ARGB: u32 = 0xFF00_00FF;
pub(crate) const CLEAR_DEPTH: f32 = 1.0;
/// D3D clear flags of the engine's clear: target and depth buffer (`0x1 | 0x2`).
pub(crate) const CLEAR_FLAGS: u32 = 3;
/// Authoritative (unpresented) simulation pose behind the camera candidate: `scalars(index)` is the TRS of OSAKA
/// transform `index` in HGM transform order (the order of `update`'s `pose`), `transforms` their count, plus the
/// gameplay instance and how the presented `pose` relates to it. Fixtures with a static pose use [`model_source`];
/// animated callers index the sim's own words, never base values. Borrowed, so no per-callback copy of the pose.
pub struct AuthoritativePose<F: Fn(usize) -> [f32; 9]> {
    /// Number of OSAKA transforms `scalars` can be asked for.
    pub transforms: usize,
    /// Translation, rotation and scale scalars (9) of OSAKA transform `index`.
    pub scalars: F,
    /// Translation, rotation and scale scalars (9) of the gameplay instance above the model.
    pub instance: [f32; 9],
    /// How the presented pose of this update relates to this one: the cloth reads the presented pose only, and this.
    pub body: crate::physics::BodyEvent,
}

/// One OSAKA transform as the presentation writes it to the scene (`AutonomousScene::update` and `initial_frame` take one per
/// transform, in HGM transform order).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseWrite {
    /// Translation, rotation and scale scalars (9) as presented.
    pub scalars: [f32; 9],
    /// The render gate of the transform.
    pub gate: f32,
    /// The type-14 value of the transform, when it has one.
    pub texture_selector: Option<f32>,
    /// The transform's TRS was written this update (a hair override is cleared by it; a node left alone keeps it).
    pub written: bool,
}

impl PoseWrite {
    /// A transform with no type-14 value, written this update.
    pub const fn written(scalars: [f32; 9], gate: f32) -> Self {
        Self { scalars, gate, texture_selector: None, written: true }
    }
}

/// The model's rest scalars as the authoritative pose (identity instance), for callers whose pose really is the
/// static rest pose.
pub fn model_source(model: &ModelAsset) -> AuthoritativePose<impl Fn(usize) -> [f32; 9] + '_> {
    AuthoritativePose {
        transforms: model.transforms.len(),
        scalars: move |index| model.transforms[index].scalars,
        instance: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        body: crate::physics::BodyEvent::Authoritative,
    }
}

/// Walks the source parents of koshi: the OSAKA transforms are the animated chain; the first non-OSAKA node starts the
/// static remainder, above which nothing may be an OSAKA transform (so no animated node is ever read from the pose).
pub(crate) fn camera_chain(
    pose: &PoseState<'_>,
    asset: usize,
    transform_count: usize,
    koshi: PoseNodeId,
) -> Result<(Vec<usize>, Option<PoseNodeId>), SceneError> {
    let nodes =
        (0..transform_count).map(|index| pose.node_for_transform(asset, index)).collect::<Result<Vec<_>, _>>()?;
    let mut chain = Vec::new();
    let mut node = Some(koshi);
    while let Some(id) = node {
        let Some(index) = nodes.iter().position(|&candidate| candidate == id) else { break };
        chain.push(index);
        node = pose.source_parent(id)?;
    }
    let tail = node;
    let mut above = tail;
    while let Some(id) = above {
        if nodes.contains(&id) {
            return Err(contract("OSAKA/koshi: an animated ancestor sits above a static source node".into()));
        }
        above = pose.source_parent(id)?;
    }
    Ok((chain, tail))
}
/// Committed camera words (scalar, then the target XYZ) of the original's camera owner before any save is read: the
/// constructor pair (1200.0, 0). A run with no `tsu_han.dat`, or with `ClearMode = 1`, keeps them, so they are also the
/// fresh start's words; a save's committed words replace them before the first update (`0040aa00` copies them into the
/// owner outputs `B+0x48/+0x4c`), which native does through `load_committed_camera`. Source: `00409ae0` and two
/// `ClearMode = 1` startups of the original.
pub const CONSTRUCTOR_CAMERA_WORDS: [u32; 4] = [1200.0f32.to_bits(), 0, 0, 0];

/// Camera scene constants: S constructor `00409ae0` literals, wrapper constructor `0040d1f9`, element
/// defaults `00408da0` (aspect/near/far, replaced by the projection callback) and the SSE normalize
/// epsilon `0x52f014`.
pub(super) fn source_camera_config() -> CameraConfig {
    CameraConfig {
        eye_x: 950.0,
        eye_z: 850.0,
        minimum_radial_distance: 500.0,
        eye_height_numerator: 650_000.0,
        eye_height_offset: -50.0,
        fov_factor: FOV_FACTOR,
        aspect: 1.0,
        near: 1.0,
        far: 100.0,
        wheel_timeout: 3_000.0,
        normalization_epsilon: 1.4210855e-14,
        auto_enabled: true,
    }
}

pub(super) fn source_camera_initial() -> CameraInitialState {
    let [scalar, x, y, z] = CONSTRUCTOR_CAMERA_WORDS.map(f32::from_bits);
    CameraInitialState {
        scalar,
        timer: 0.0,
        target: [x, y, z],
        previous_mean: [0.0; 3],
        mean: [0.0; 3],
        mode: CameraMode::Initial,
        fsm: CameraFsm::Track,
    }
}

impl SceneSetup {
    /// Applies `tsu_han.cfg` CameraMode (value index 8, `p`): true selects Automatic with the return timer
    /// after input, false Manual only. The reference fixtures always use true.
    pub fn with_camera_mode(mut self, auto_enabled: bool) -> Self {
        self.camera_config.auto_enabled = auto_enabled;
        self
    }

    /// Owner aspect (`+28c`) before the first projection callback replaces it: the canvas W/H the
    /// steady projection uses. The reference fixtures were measured at 800x600 (4:3).
    pub fn with_camera_aspect(mut self, aspect: f32) -> Self {
        self.camera_config.aspect = aspect;
        self
    }

    /// Checks saved committed camera words against this setup's setter math without building a scene.
    pub fn validate_committed_camera(&self, words: [u32; 4]) -> Result<(), SceneError> {
        CameraController::new(self.camera_config, self.camera_initial).load_committed(words)
    }

    /// The original scene-owner state: every value is an executable constant or derives from the assets and
    /// the ported simulation; no capture is read.
    pub fn source() -> Self {
        Self { camera_config: source_camera_config(), camera_initial: source_camera_initial() }
    }
}
