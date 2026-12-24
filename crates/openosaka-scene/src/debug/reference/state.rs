use super::{
    CLOTH_TYPE7, CachedClip, CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraMatrices, CameraMode,
    ClipGroup, ContentStore, DynamicCloth, HAIR_NAMES, Hair, HashMap, Mat4, NEXT_SCENE_PRODUCER_ID, Ordering,
    PoseNodeId, PoseState, PreparedLight, PreparedScene, ReferenceInputs, SceneAssets, SceneError, Vec3, contract,
    math, parse_float_array, parse_value, parse_word_array, resolve_queue_submeshes, resolve_skin_consumer_nodes,
    same_vec3_words,
};
use crate::Catalog;

/// Scalars of a `camera-inputs.tsv` config row: the eleven `f32` fields of `CameraConfig`, as bit words.
const CAMERA_CONFIG_SCALARS: usize = 11;
/// Values of a `camera-inputs.tsv` initial row: scalar, timer, then the target, previous mean and mean vectors.
const CAMERA_INITIAL_VALUES: usize = 11;
/// Phases the replay prepares scenes for: `marker` and `reference`.
const REFERENCE_PHASES: usize = 2;
/// Capacity hint for the camera pose and camera provider caches.
const CAMERA_CACHE_HINT: usize = 4;
/// Capacity hint: source getter results (world matrices and epochs) kept per replay.
const GETTER_HINT: usize = 512;
/// Capacity hint: type-7 cloth palettes kept per replay.
const TYPE7_PALETTE_HINT: usize = 64;

#[derive(Clone, Copy)]
pub(crate) struct CameraUpdateInput {
    pub(super) index: usize,
    pub(super) dt: f32,
    pub(super) axis: i32,
    pub(super) candidate: Option<[f32; 3]>,
}

/// One source enqueue of the replay: the queue row it joins to, with the world and camera its callbacks consumed.
#[derive(Clone, Copy)]
pub(crate) struct QueuedSceneEntry {
    pub(super) queue_index: usize,
    pub(super) asset_index: usize,
    pub(super) mesh_index: usize,
    pub(super) world: Mat4,
    pub(super) camera: CameraMatrices,
    pub(super) signed_depth: f32,
}

pub(super) struct CachedAnimation<'source> {
    pub(super) clip: CachedClip<'source>,
}

/// Replay state of the original source fixtures: pose, cameras, cloth and queue progress across the `marker` and `reference` phases.
pub struct SceneState<'source> {
    pub(super) assets: &'source SceneAssets,
    pub(super) inputs: &'source ReferenceInputs,
    pub(super) producer_id: u64,
    pub(super) pose: PoseState<'source>,
    pub(super) animations: Vec<CachedAnimation<'source>>,
    pub(super) osaka_asset: usize,
    pub(super) actor_root: PoseNodeId,
    pub(super) osaka_root: PoseNodeId,
    pub(super) hair_nodes: [PoseNodeId; 16],
    pub(super) hair_rest: [Vec3; 16],
    pub(super) hair: Option<Hair>,
    pub(super) secondary_force: Vec3,
    pub(super) hair_anchors: [Vec3; 7],
    pub(super) hair_head: Mat4,
    pub(super) hair_overrides: Option<[Mat4; 9]>,
    pub(super) cloth_updated: bool,
    pub(super) hair_integrations: u32,
    // Per-getter B*(G*V) values stay tied to their exact source draw consumer.
    pub(super) skin_palette: HashMap<(u64, &'static str), Mat4>,
    pub(super) cloth: Option<DynamicCloth>,
    pub(super) skin_consumer_nodes: Vec<PoseNodeId>,
    pub(super) queue_submeshes: Vec<Vec<usize>>,
    pub(super) camera: CameraController,
    pub(super) camera_config: CameraConfig,
    pub(super) camera_updates: Vec<CameraUpdateInput>,
    pub(super) camera_bootstraps: HashMap<u64, (f32, Vec3)>,
    pub(super) camera_update_index: usize,
    pub(super) camera_poses: HashMap<String, Mat4>,
    pub(super) camera_providers: HashMap<String, CameraMatrices>,
    pub(super) current_projection: Option<Mat4>,
    pub(super) current_camera: Option<CameraMatrices>,
    pub(super) current_ambient: Option<[f32; 4]>,
    pub(super) phase_queues: Vec<QueuedSceneEntry>,
    pub(super) pending_queue: Option<(usize, usize, usize, CameraMatrices)>,
    pub(super) phase_lights: Vec<PreparedLight<'source>>,
    pub(super) phase_material_used: Vec<bool>,
    pub(super) phase_index: usize,
    pub(super) callback_cursor: usize,
    pub(super) next_revision: u64,
    pub(super) prepared_scenes: Vec<PreparedScene<'source, 'source>>,
    pub(super) get_globals: HashMap<u64, Mat4>,
    pub(super) get_epochs: HashMap<u64, u64>,
    pub(super) latest_epoch: u64,
    pub(super) type7_palettes: HashMap<u64, Mat4>,
    // The SDK outer cloth callback consumes its recursively produced palettes.
    pub(super) pending_cloth: Option<(usize, u64, String)>,
    pub(super) cloth_palette_scratch: Vec<Mat4>,
    pub(super) palette_scratch: Vec<Mat4>,
    pub(super) face_selector: Option<f32>,
}

pub(super) fn parse_f32_word(raw: &str, context: &str) -> Result<f32, SceneError> {
    let word: u32 = parse_value(raw, context)?;
    let value = f32::from_bits(word);
    if !value.is_finite() {
        return Err(contract(format!("{context}: non-finite source float word 0x{word:08x}")));
    }
    Ok(value)
}

#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
pub(crate) fn parse_camera_rows(
    rows: &[Vec<String>],
) -> Result<
    (CameraConfig, CameraInitialState, Vec<CameraUpdateInput>, HashMap<u64, (f32, Vec3)>, Option<(Vec3, Vec3, Vec3)>),
    SceneError,
> {
    let mut config = None;
    let mut initial = None;
    let mut updates = Vec::new();
    let mut bootstraps = HashMap::new();
    let mut auxiliary = None;
    for (line, row) in rows.iter().enumerate() {
        let context = format!("camera-inputs.tsv:{}", line + 1);
        match row.first().map(String::as_str) {
            Some("config") if row.len() == 2 => {
                if config.is_some() {
                    return Err(contract(format!("{context}: duplicate camera config")));
                }
                let words = parse_word_array::<CAMERA_CONFIG_SCALARS>(&row[1], &context)?;
                let values = words.map(f32::from_bits);
                if values.iter().any(|value| !value.is_finite()) {
                    return Err(contract(format!("{context}: non-finite camera config")));
                }
                config = Some(CameraConfig {
                    eye_x: values[0],
                    eye_z: values[1],
                    minimum_radial_distance: values[2],
                    eye_height_numerator: values[3],
                    eye_height_offset: values[4],
                    fov_factor: values[5],
                    aspect: values[6],
                    near: values[7],
                    far: values[8],
                    wheel_timeout: values[9],
                    normalization_epsilon: values[10],
                    // Every reference controller row requires automatic camera operation to be enabled.
                    auto_enabled: true,
                });
            }
            Some("initial") if row.len() == 4 => {
                if initial.is_some() {
                    return Err(contract(format!("{context}: duplicate initial camera state")));
                }
                let values = parse_float_array::<CAMERA_INITIAL_VALUES>(&row[1], &context)?;
                let mode_raw: u32 = parse_value(&row[2], &context)?;
                let fsm_raw: u32 = parse_value(&row[3], &context)?;
                let mode = match mode_raw {
                    0 => CameraMode::Manual,
                    1 => CameraMode::Automatic,
                    u32::MAX => CameraMode::Initial,
                    _ => {
                        return Err(contract(format!("{context}: unsupported source camera mode 0x{mode_raw:08x}")));
                    }
                };
                let fsm = match fsm_raw {
                    0 => CameraFsm::Track,
                    2 => CameraFsm::Overlook,
                    _ => {
                        return Err(contract(format!("{context}: unsupported source camera FSM {fsm_raw}")));
                    }
                };
                initial = Some(CameraInitialState {
                    scalar: values[0],
                    timer: values[1],
                    target: [values[2], values[3], values[4]],
                    previous_mean: [values[5], values[6], values[7]],
                    mean: [values[8], values[9], values[10]],
                    mode,
                    fsm,
                });
            }
            Some("bootstrap") if row.len() == 4 => {
                let sequence = parse_value(&row[1], &context)?;
                let scalar = parse_f32_word(&row[2], &context)?;
                let target = parse_float_array::<3>(&row[3], &context)?;
                if !scalar.is_finite()
                    || target.iter().any(|value| !value.is_finite())
                    || bootstraps.insert(sequence, (scalar, target)).is_some()
                {
                    return Err(contract(format!("{context}: invalid or duplicate source bootstrap setter")));
                }
            }
            Some("update") if row.len() == 5 => {
                let index: usize = parse_value(&row[1], &context)?;
                let dt = parse_f32_word(&row[2], &context)?;
                let axis = parse_value(&row[3], &context)?;
                let candidate = if row[4] == "-" { None } else { Some(parse_float_array::<3>(&row[4], &context)?) };
                if updates.len() != index {
                    return Err(contract(format!(
                        "{context}: expected source camera update index {}, found {index}",
                        updates.len()
                    )));
                }
                updates.push(CameraUpdateInput { index, dt, axis, candidate });
            }
            Some("auxiliary") if row.len() == 4 => {
                if auxiliary.is_some() {
                    return Err(contract(format!("{context}: duplicate auxiliary camera")));
                }
                auxiliary = Some((
                    parse_float_array(&row[1], &context)?,
                    parse_float_array(&row[2], &context)?,
                    parse_float_array(&row[3], &context)?,
                ));
            }
            Some("setter" | "provider" | "draw") => {}
            Some(kind) => {
                return Err(contract(format!(
                    "{context}: unsupported camera input row {kind:?} with {} columns",
                    row.len()
                )));
            }
            None => return Err(contract(format!("{context}: empty camera input row"))),
        }
    }
    Ok((
        config.ok_or_else(|| contract("camera-inputs.tsv: missing source config row".into()))?,
        initial.ok_or_else(|| contract("camera-inputs.tsv: missing source initial row".into()))?,
        updates,
        bootstraps,
        auxiliary,
    ))
}
/// Actor clip groups of the reference replay (`anims/<group>.glb`; source members `OSAKASTAND01`, `OSAKAHIJI00`,
/// `OSAKAWALK04` of `animation/animation00.bin`), in this order.
pub const REFERENCE_CLIP_GROUPS: [&str; 3] = ["osakaStand01", "osakaHiji00", "osakaWalk04"];

/// Loads [`REFERENCE_CLIP_GROUPS`] from `store`.
pub fn load_reference_clips(store: &ContentStore) -> Result<Vec<ClipGroup>, SceneError> {
    REFERENCE_CLIP_GROUPS
        .iter()
        .map(|group| store.load_anim(group).map_err(|error| contract(format!("clip {group}: {error}"))))
        .collect()
}

impl<'source> SceneState<'source> {
    /// `clips` are the [`REFERENCE_CLIP_GROUPS`] in order.
    pub fn new(
        catalog: &Catalog<'_>,
        clips: &'source [ClipGroup],
        assets: &'source SceneAssets,
        inputs: &'source ReferenceInputs,
    ) -> Result<Self, SceneError> {
        if clips.len() != REFERENCE_CLIP_GROUPS.len()
            || clips.iter().zip(REFERENCE_CLIP_GROUPS).any(|(clip, name)| clip.name != name)
        {
            return Err(contract(format!("reference replay requires the clips {REFERENCE_CLIP_GROUPS:?} in order")));
        }
        let osaka_asset = assets
            .assets
            .iter()
            .position(|asset| asset.name == catalog.actor_model())
            .ok_or_else(|| contract("selected source scene requires OSAKA".into()))?;
        let (actor_scalars, instance_scale) = reference_actor_scalars(inputs)?;
        let mut pose = PoseState::from_scene_assets(assets, actor_scalars, instance_scale)?;
        let actor_root = pose
            .find_node(osaka_asset, "osaka_mdl_root")
            .ok_or_else(|| contract("OSAKA/osaka_mdl_root: synthesized source actor root is missing".into()))?;
        let osaka_root = pose
            .find_node(osaka_asset, "osakaRoot")
            .ok_or_else(|| contract("OSAKA/osakaRoot: source instance-scale transform is missing".into()))?;
        configure_reference_pose(catalog, &mut pose, assets, inputs, osaka_asset, actor_root)?;
        let queue_submeshes = resolve_queue_submeshes(assets, &pose, inputs)?;
        let skin_consumer_nodes = resolve_skin_consumer_nodes(assets, &pose, inputs, &queue_submeshes)?;

        let (hair_nodes, hair_rest) = reference_hair_rest(&pose, osaka_asset)?;
        let (camera, camera_config, camera_updates, camera_bootstraps) = reference_camera(inputs)?;
        let (cloth, cloth_palette_scratch, palette_scratch) = reference_cloth(assets)?;

        let mut animations = Vec::with_capacity(REFERENCE_CLIP_GROUPS.len());
        for clip in clips {
            let clip = CachedClip::new(clip, &pose, osaka_asset)
                .map_err(|error| contract(format!("clip {}: {error}", clip.name)))?;
            animations.push(CachedAnimation { clip });
        }
        let producer_id = NEXT_SCENE_PRODUCER_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| current.checked_add(1))
            .map_err(|_| SceneError::Exhausted("prepared scene producer identity"))?;
        let phase_capacity = inputs.queue.len();
        Ok(Self {
            assets,
            inputs,
            producer_id,
            pose,
            animations,
            osaka_asset,
            actor_root,
            osaka_root,
            hair_nodes,
            hair_rest,
            hair: None,
            secondary_force: crate::physics::DEFAULT_FORCE,
            hair_anchors: [[0.0; 3]; 7],
            hair_head: math::IDENTITY,
            hair_overrides: None,
            cloth_updated: false,
            hair_integrations: 0,
            skin_palette: HashMap::with_capacity(inputs.skin_consumers.len()),
            skin_consumer_nodes,
            queue_submeshes,
            cloth,
            camera,
            camera_config,
            camera_updates,
            camera_bootstraps,
            camera_update_index: 0,
            camera_poses: HashMap::with_capacity(CAMERA_CACHE_HINT),
            camera_providers: HashMap::with_capacity(CAMERA_CACHE_HINT),
            current_projection: None,
            current_camera: None,
            current_ambient: None,
            phase_queues: Vec::with_capacity(phase_capacity),
            pending_queue: None,
            phase_lights: Vec::with_capacity(inputs.lights.len()),
            phase_material_used: vec![false; inputs.materials.len()],
            phase_index: 0,
            callback_cursor: 0,
            next_revision: 1,
            prepared_scenes: Vec::with_capacity(REFERENCE_PHASES),
            get_globals: HashMap::with_capacity(GETTER_HINT),
            get_epochs: HashMap::with_capacity(GETTER_HINT),
            latest_epoch: 0,
            type7_palettes: HashMap::with_capacity(TYPE7_PALETTE_HINT),
            pending_cloth: None,
            cloth_palette_scratch,
            palette_scratch,
            face_selector: None,
        })
    }

    /// The most recently prepared phase scene; fails before any phase was prepared.
    pub fn prepared_scene(&self) -> Result<&PreparedScene<'source, 'source>, SceneError> {
        self.prepared_scenes
            .last()
            .ok_or_else(|| contract("prepared source scene requested before a source phase was prepared".into()))
    }
}

fn reference_actor_scalars(inputs: &ReferenceInputs) -> Result<([f32; 9], [f32; 3]), SceneError> {
    let mut actor_scalars = None;
    let mut instance_scale = None;
    for call in &inputs.calls {
        if call.kind == "get" && call.fields.len() == 7 {
            match call.fields[2].as_str() {
                "osaka_mdl_root" if call.fields[4] != "-" && actor_scalars.is_none() => {
                    actor_scalars = Some(parse_float_array(&call.fields[4], "source actor root input")?)
                }
                "osakaRoot" if call.fields[5] != "-" && instance_scale.is_none() => {
                    instance_scale = Some(parse_float_array(&call.fields[5], "source Osaka instance scale")?)
                }
                _ => {}
            }
        }
    }
    let actor_scalars = actor_scalars
        .ok_or_else(|| contract("inputs.tsv: source actor-root scalars are required before queued draws".into()))?;
    let instance_scale = instance_scale
        .ok_or_else(|| contract("inputs.tsv: source osakaRoot scale is required before queued draws".into()))?;
    Ok((actor_scalars, instance_scale))
}

fn reference_hair_rest(pose: &PoseState, osaka_asset: usize) -> Result<([PoseNodeId; 16], [[f32; 3]; 16]), SceneError> {
    let hair_nodes_vec = HAIR_NAMES
        .iter()
        .map(|name| {
            pose.find_node(osaka_asset, name)
                .ok_or_else(|| contract(format!("OSAKA/{name}: required source hair transform is missing")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let hair_nodes: [PoseNodeId; 16] =
        hair_nodes_vec.try_into().map_err(|_| contract("OSAKA: source hair transform count is not sixteen".into()))?;
    let mut hair_rest = [[0.0; 3]; 16];
    for (index, node) in hair_nodes.iter().copied().enumerate() {
        let scalars =
            pose.local_scalars(node).map_err(|error| contract(format!("OSAKA/{}: {error}", HAIR_NAMES[index])))?;
        hair_rest[index] = [scalars[0], scalars[1], scalars[2]];
    }
    Ok((hair_nodes, hair_rest))
}

fn configure_reference_pose<'source>(
    catalog: &Catalog<'_>,
    pose: &mut PoseState<'source>,
    assets: &SceneAssets,
    inputs: &'source ReferenceInputs,
    osaka_asset: usize,
    actor_root: PoseNodeId,
) -> Result<(), SceneError> {
    let render_root = pose
        .find_node(osaka_asset, "renderRootMain")
        .ok_or_else(|| contract("OSAKA/renderRootMain: synthesized source render root is missing".into()))?;
    for instance in &inputs.instances {
        let asset = assets.assets.iter().position(|candidate| candidate.name == instance.asset).ok_or_else(|| {
            contract(format!("instance-inputs.tsv: asset {:?} is not in the selected HGM source set", instance.asset))
        })?;
        let root = pose
            .add_instance_root(asset, &instance.name, instance.scalars, render_root)
            .map_err(|error| contract(format!("instance-inputs.tsv {}/{}: {error}", instance.asset, instance.name)))?;
        if instance.attach_model_roots {
            for &scene_root in &assets.assets[asset].model.roots {
                pose.attach_model_root(asset, scene_root, root).map_err(|error| {
                    contract(format!("instance-inputs.tsv {}/{}: {error}", instance.asset, instance.name))
                })?;
            }
        }
    }
    let garment_asset_for_pose = assets
        .assets
        .iter()
        .position(|candidate| candidate.name == "DYNAMICSCLOTHPINK")
        .ok_or_else(|| contract("selected source scene requires DYNAMICSCLOTHPINK".into()))?;
    for &root in &assets.assets[garment_asset_for_pose].model.roots {
        pose.attach_model_root(garment_asset_for_pose, root, actor_root)
            .map_err(|error| contract(format!("DYNAMICSCLOTHPINK actor attachment: {error}")))?;
    }
    for input in &inputs.render_gates {
        let asset = assets
            .assets
            .iter()
            .position(|candidate| candidate.name == input.asset)
            .ok_or_else(|| contract(format!("render-gate-inputs.tsv: asset {:?} is not selected", input.asset)))?;
        let node = pose.find_node(asset, &input.node).ok_or_else(|| {
            contract(format!("render-gate-inputs.tsv: source node {}/{} is missing", input.asset, input.node))
        })?;
        pose.set_render_gate(node, input.value)?;
    }
    for (asset_name, name, scalars) in &inputs.environment_scalars {
        let asset =
            assets.assets.iter().position(|candidate| candidate.name == *asset_name).ok_or_else(|| {
                contract(format!("environment-scalar-inputs.tsv: asset {asset_name:?} is not selected"))
            })?;
        if asset == osaka_asset && name != &catalog.light_owner().transform {
            return Err(contract(format!(
                "environment-scalar-inputs.tsv: actor pose {asset_name}/{name} must come from source animation"
            )));
        }
        let node = pose.find_node(asset, name).ok_or_else(|| {
            contract(format!("environment-scalar-inputs.tsv: source node {asset_name}/{name} is missing"))
        })?;
        pose.set_scalars(node, *scalars)?;
    }
    Ok(())
}

#[expect(clippy::type_complexity, reason = "camera fixture components are consumed separately by replay state")]
fn reference_camera(
    inputs: &ReferenceInputs,
) -> Result<(CameraController, CameraConfig, Vec<CameraUpdateInput>, HashMap<u64, (f32, Vec3)>), SceneError> {
    let (camera_config, camera_initial, camera_updates, camera_bootstraps, camera_auxiliary) =
        parse_camera_rows(&inputs.camera_rows)?;
    if let Some((eye, target, up)) = camera_auxiliary {
        let auxiliary = inputs
            .calls
            .iter()
            .find(|call| call.kind == "camera" && call.fields.get(5).map(String::as_str) == Some("indi"))
            .ok_or_else(|| {
                contract(
                    "camera-inputs.tsv: auxiliary source scalar owner has no matching ordered camera setter".into(),
                )
            })?;
        if !same_vec3_words(eye, parse_float_array(&auxiliary.fields[2], "auxiliary camera Eye")?)
            || !same_vec3_words(target, parse_float_array(&auxiliary.fields[3], "auxiliary camera Target")?)
            || !same_vec3_words(up, parse_float_array(&auxiliary.fields[4], "auxiliary camera Up")?)
        {
            return Err(contract(
                "camera-inputs.tsv: auxiliary source scalar owner differs from ordered setter inputs".into(),
            ));
        }
    }
    if camera_updates.len() != inputs.camera_controllers.len() {
        return Err(contract(format!(
            "camera input has {} updates but {} ordered controller source hooks",
            camera_updates.len(),
            inputs.camera_controllers.len()
        )));
    }
    let first_controller = inputs
        .camera_controllers
        .first()
        .ok_or_else(|| contract("camera-controller-inputs.tsv: missing initial source controller callback".into()))?;
    for (&sequence, &(_, target)) in &camera_bootstraps {
        let setter = inputs
            .calls
            .iter()
            .find(|call| {
                call.sequence == sequence
                    && call.kind == "camera"
                    && call.fields.get(5).map(String::as_str) == Some("main")
            })
            .ok_or_else(|| {
                contract(format!("camera-inputs bootstrap {sequence}: matching main source setter is missing"))
            })?;
        if sequence >= first_controller.sequence
            || !same_vec3_words(target, parse_float_array(&setter.fields[3], "bootstrap Target")?)
        {
            return Err(contract(format!(
                "camera-inputs bootstrap {sequence}: source Target differs or setter follows controller initialization"
            )));
        }
    }
    let config_words = [
        camera_config.fov_factor.to_bits(),
        camera_config.aspect.to_bits(),
        camera_config.near.to_bits(),
        camera_config.far.to_bits(),
    ];
    for (projection_index, projection) in inputs.projections.iter().enumerate() {
        for (index, field) in ["0x2c8", "0x28c", "0x298", "0x29c"].iter().enumerate() {
            let scalar = &projection.scalars[index];
            if scalar.owner != projection.camera_object
                || scalar.field != *field
                || (projection_index == 0 && scalar.word != config_words[index])
            {
                return Err(contract(format!(
                    "projection-inputs sequence {} {}:{} differs from its source owner/field or initial camera config",
                    projection.sequence, scalar.owner, scalar.field
                )));
            }
        }
    }
    let camera = CameraController::new(camera_config, camera_initial);
    Ok((camera, camera_config, camera_updates, camera_bootstraps))
}

type ReferenceCloth = (Option<DynamicCloth>, Vec<Mat4>, Vec<Mat4>);

fn reference_cloth(assets: &SceneAssets) -> Result<ReferenceCloth, SceneError> {
    let garment_asset = assets
        .assets
        .iter()
        .position(|asset| asset.name == "DYNAMICSCLOTHPINK")
        .ok_or_else(|| contract("selected source scene requires DYNAMICSCLOTHPINK".into()))?;
    let garment = &assets.assets[garment_asset].model;
    let type7_materials: Vec<_> =
        garment.materials.iter().enumerate().filter(|(_, material)| material.source_type == CLOTH_TYPE7).collect();
    if type7_materials.len() != 1 {
        return Err(contract(format!(
            "DYNAMICSCLOTHPINK: expected one required type-7 source material, found {}",
            type7_materials.len()
        )));
    }
    let (cloth_material_index, cloth_material) = type7_materials[0];
    let cloth_submesh = garment
        .meshes
        .iter()
        .flat_map(|mesh| mesh.submeshes.iter())
        .find(|submesh| submesh.material_index == cloth_material_index)
        .ok_or_else(|| contract("DYNAMICSCLOTHPINK: required type-7 submesh is missing".into()))?;
    let profile = openosaka_content::physics::ClothProfile::skirt();
    let cloth = Some(DynamicCloth::new(&garment.geometries[cloth_submesh.geometry_index], cloth_material, &profile)?);
    let cloth_palette_scratch = vec![math::IDENTITY; cloth_material.bone_names.len()];
    let palette_capacity =
        assets.assets.iter().flat_map(|asset| asset.material_bones.iter().map(Vec::len)).max().unwrap_or(0);
    let palette_scratch = vec![math::IDENTITY; palette_capacity];
    Ok((cloth, cloth_palette_scratch, palette_scratch))
}
