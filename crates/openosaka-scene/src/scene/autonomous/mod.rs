use super::*;

mod observe;
mod pass;
mod prepare;
mod templates;
pub use observe::{ClothShape, ClothView};
use templates::*;

/// Capacity hint for the appearance texture overrides (one per garment or body material).
const APPEARANCE_TEXTURES_HINT: usize = 16;
/// Height added to the actor's world origin to form the camera's tracked candidate (`00445762`).
const CAMERA_CANDIDATE_LIFT: f32 = 30.0;
/// The nine hair guides the solver moves (all but the seven anchored roots), in guide order.
const HAIR_GUIDES_OBSERVED: [usize; 9] = [1, 2, 4, 5, 7, 9, 11, 13, 15];

pub(super) struct AutonomousCloth {
    pub(super) asset_index: usize,
    pub(super) geometry_index: usize,
    pub(super) solver: DynamicCloth,
    bones: Vec<PoseNodeId>,
    palette_scratch: Vec<Mat4>,
}

/// Stateful pose-driven scene preparation that does not replay fixture callbacks.
///
/// `setup` contains measured stable owner state. Each [`update`](Self::update)
/// applies simulation inputs, [`advance_pass`](Self::advance_pass) advances
/// camera/cloth preparation on callback one, and [`prepare`](Self::prepare)
/// builds repeatable draw data without advancing those solvers. Call
/// [`finish_pass`](Self::finish_pass) only after all catch-up callbacks.
pub struct AutonomousScene<'source> {
    pub(super) assets: &'source SceneAssets,
    producer_id: u64,
    revision: u64,
    pub(super) epoch: u64,
    pub(super) pose: PoseState<'source>,
    pub(super) osaka_asset: usize,
    actor_root: PoseNodeId,
    osaka_root: PoseNodeId,
    /// OSAKA transform indices from koshi up through every animated ancestor, and the static node above them.
    camera_chain: Vec<usize>,
    camera_tail: Option<PoseNodeId>,
    pub(super) head: PoseNodeId,
    pub(super) hair_nodes: [PoseNodeId; 16],
    pub(super) hair: Hair,
    pub(super) secondary_force: Vec3,
    pub(super) camera: CameraController,
    previous_camera_candidate: Option<Vec3>,
    held_type14: HashMap<&'source str, f32>,
    appearance_textures: HashMap<&'source str, &'source str>,
    /// The texture overrides before the latest [`Self::set_appearance`], to tell whether it changed them.
    appearance_previous: HashMap<&'source str, &'source str>,
    /// What `prepare` keeps between passes; see [`PrepareCache`].
    cache: PrepareCache<'source>,
    /// The pose nodes each wardrobe gate name of [`Self::set_appearance`] resolves to, in the order the gates arrive, with the
    /// name they were resolved for: the names are `'static`, so a gate comes as the same slice every update and is looked up
    /// by name (a hash of the string in every asset) once.
    appearance_nodes: Vec<(&'static str, Vec<PoseNodeId>)>,
    pub(super) current_camera: Option<CameraMatrices>,
    /// Camera of the ending smoke for the current pass and the one captured before the latest camera update.
    smoke_camera: Option<CameraMatrices>,
    pre_update_camera: Option<CameraMatrices>,
    has_update: bool,
    pub(super) queue: Vec<ResolvedSceneQueue<'source>>,
    pub(super) time_of_day_vectors: [[f32; 4]; 4],
    fade_gate_nodes: [Option<PoseNodeId>; 6],
    item_gate_nodes: [Option<PoseNodeId>; ITEM_MODELS.len()],
    queued: Vec<QueuedSceneEntry>,
    light_node: PoseNodeId,
    pub(super) cloths: Vec<AutonomousCloth>,
    cloth_parents: [PoseNodeId; 3],
    /// How the presented pose of the latest `update` relates to the authoritative one: what every cloth update of that pose
    /// is told ([`BodyEvent`]).
    body: BodyEvent,
    pub(super) shop: Option<ShopScene<'source>>,
    pub(super) ending: Option<EndingScene<'source>>,
    palette_scratch: Vec<Mat4>,
    /// Collider world and the modern hair of `secondary_physics`; `None` = off (the Original secondary motion,
    /// bit-identical).
    #[cfg(feature = "modern-physics")]
    secondary: Option<(ColliderWorld, ModernHair)>,
    hair_override_at_consume: [bool; 7],
    /// Head world of the last `update`, for the read-only head-local guide view.
    hair_head_world: Mat4,
    /// Every hair guide at construction, in the frame of the head: the rest pose of the modern hair.
    #[cfg(feature = "modern-physics")]
    hair_rest_in_head: [Vec3; 16],
    /// Parent-chain memo of one `update`'s head/hair-anchor forward kinematics.
    fk_memo: Vec<(usize, Mat4)>,
}

impl<'source> AutonomousScene<'source> {
    /// Creates the selected-model scene used by fixture replay tests.
    pub fn new(assets: &'source SceneAssets, setup: &'source SceneSetup) -> Result<Self, SceneError> {
        Self::new_with_garments(assets, setup, &["DYNAMICSCLOTHPINK"], None)
    }

    /// Creates the autonomous scene with every appearance model attached to the actor.
    pub fn new_with_wardrobe(assets: &'source SceneAssets, setup: &'source SceneSetup) -> Result<Self, SceneError> {
        Self::new_with_garments(assets, setup, AUTONOMOUS_GARMENT_MODELS, None)
    }

    /// [`new_with_wardrobe`](Self::new_with_wardrobe) with the TV shop overlay driven by its clips.
    pub fn new_with_shop(
        assets: &'source SceneAssets,
        setup: &'source SceneSetup,
        shop: &'source ShopClips,
    ) -> Result<Self, SceneError> {
        Self::new_with_garments(assets, setup, AUTONOMOUS_GARMENT_MODELS, Some(shop))
    }

    fn new_with_garments(
        assets: &'source SceneAssets,
        setup: &'source SceneSetup,
        garment_models: &[&str],
        shop: Option<&'source ShopClips>,
    ) -> Result<Self, SceneError> {
        let osaka_asset = assets
            .assets
            .iter()
            .position(|asset| asset.name == "OSAKA")
            .ok_or_else(|| SceneError("selected source scene requires OSAKA".into()))?;
        let garment_assets = garment_models
            .iter()
            .map(|name| {
                assets
                    .assets
                    .iter()
                    .position(|asset| asset.name == *name)
                    .ok_or_else(|| SceneError(format!("autonomous source scene requires garment model {name}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut pose =
            PoseState::from_scene_assets(assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], OSAKA_ROOT_SCALE)?;
        let actor_root = pose
            .find_node(osaka_asset, "osaka_mdl_root")
            .ok_or_else(|| SceneError("OSAKA/osaka_mdl_root: synthesized actor root is missing".into()))?;
        let osaka_root = pose
            .find_node(osaka_asset, "osakaRoot")
            .ok_or_else(|| SceneError("OSAKA/osakaRoot: source instance-scale transform is missing".into()))?;
        let render_root = pose
            .find_node(osaka_asset, "renderRootMain")
            .ok_or_else(|| SceneError("OSAKA/renderRootMain: synthesized source render root is missing".into()))?;

        // Instance roots `<key>_root` (identity TRS, parent `renderRootMain`, HGM roots attached): the room
        // (`0045af90`) then the 23 item receivers in construction order (`00421ea0`).
        // The original builds all of them; models absent from `assets` are skipped. Queue order is creation
        // order: room, actor with its garments, then the receivers.
        let mut queue = Vec::new();
        let identity = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let room = assets.assets.iter().position(|candidate| candidate.name == ROOM_INSTANCE.0);
        let mut receivers = Vec::with_capacity(ITEM_MODELS.len() + 1);
        let mut roots = vec![ROOM_INSTANCE];
        roots.extend(ITEM_MODELS.iter().map(|&(_, model, instance)| (model, instance)));
        for (model, instance) in roots {
            let Some(asset) = assets.assets.iter().position(|candidate| candidate.name == model) else {
                continue;
            };
            let root = pose
                .add_instance_root(asset, instance, identity, render_root)
                .map_err(|error| SceneError(format!("instance {model}/{instance}: {error}")))?;
            for &scene_root in &assets.assets[asset].model.roots {
                pose.attach_model_root(asset, scene_root, root)
                    .map_err(|error| SceneError(format!("instance {model}/{instance}: {error}")))?;
            }
            receivers.push(asset);
        }
        for &garment_asset in &garment_assets {
            for &root in &assets.assets[garment_asset].model.roots {
                pose.attach_model_root(garment_asset, root, actor_root).map_err(|error| {
                    SceneError(format!("{}/actor attachment: {error}", assets.assets[garment_asset].name))
                })?;
            }
        }
        // Light-point transform root (`00452d30`): under `renderRootMain`, no model roots.
        pose.add_instance_root(osaka_asset, LIGHT_TRANSFORM, LIGHT_ROOT_SCALARS, render_root)?;

        if let Some(room) = room {
            append_asset_scene_queues(assets, &pose, room, &mut queue)?;
        }
        append_actor_scene_queues(assets, &pose, osaka_asset, &mut queue)?;
        for &garment_asset in &garment_assets {
            append_asset_scene_queues(assets, &pose, garment_asset, &mut queue)?;
        }
        for &asset in receivers.iter().filter(|&&asset| Some(asset) != room) {
            append_asset_scene_queues(assets, &pose, asset, &mut queue)?;
        }
        let item_gate_nodes = std::array::from_fn(|i| {
            let (_, _, instance) = ITEM_MODELS[i];
            (0..assets.assets.len())
                .filter(|&asset| asset != osaka_asset)
                .find_map(|asset| pose.find_node(asset, instance))
        });
        let queue_capacity = queue.len();
        let fade_gate_nodes = std::array::from_fn(|index| {
            resolve_time_of_day_gate(assets, &pose, &queue, TIME_OF_DAY_GATE_OWNERS[index])
        });

        let hair_nodes_vec = HAIR_NAMES
            .iter()
            .map(|name| {
                pose.find_node(osaka_asset, name)
                    .ok_or_else(|| SceneError(format!("OSAKA/{name}: required source hair transform is missing")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let hair_nodes: [PoseNodeId; 16] = hair_nodes_vec
            .try_into()
            .map_err(|_| SceneError("OSAKA: source hair transform count is not sixteen".into()))?;
        let mut hair_rest = [[0.0; 3]; 16];
        for (index, node) in hair_nodes.iter().copied().enumerate() {
            let scalars = pose
                .local_scalars(node)
                .map_err(|error| SceneError(format!("OSAKA/{}: {error}", HAIR_NAMES[index])))?;
            hair_rest[index] = [scalars[0], scalars[1], scalars[2]];
        }
        let mut hair_initial = [[0.0; 3]; 16];
        for (index, node) in hair_nodes.iter().copied().enumerate() {
            let world = pose.fresh_actor_fk(node)?;
            hair_initial[index] = [world[12], world[13], world[14]];
        }
        let hair = Hair::new(hair_initial, hair_rest)?;
        let koshi = pose
            .find_node(osaka_asset, "koshi")
            .ok_or_else(|| SceneError("OSAKA/koshi: actor chain origin is missing".into()))?;
        let (camera_chain, camera_tail) =
            camera_chain(&pose, osaka_asset, assets.assets[osaka_asset].model.transforms.len(), koshi)?;
        let head = pose
            .find_node(osaka_asset, "head")
            .ok_or_else(|| SceneError("OSAKA/head: source hair head transform is missing".into()))?;
        // Where the head carries every guide: its construction position in the frame of the head (the actor is placed in
        // the room afterwards, so the first positions of a running hair are not in this frame).
        #[cfg(feature = "modern-physics")]
        let hair_rest_in_head = {
            let inverse = math::inverse(&pose.fresh_actor_fk(head)?)?;
            // The back hair hangs by its weight: each back guide straight down from its root, a rod's length away (the
            // construction pose splays the strands out and up). The front locks keep the construction pose.
            let mut rest = hair_initial;
            let lengths = hair.rest_lengths();
            for (&(root, tip), length) in
                crate::secondary::HAIR_TOPOLOGY.iter().zip(lengths).skip(crate::secondary::HAIR_BACK_FIRST)
            {
                rest[tip] = [hair_initial[root][0], hair_initial[root][1] - length, hair_initial[root][2]];
            }
            rest.map(|point| math::transform_position(point, &inverse))
        };

        let pink_asset = assets
            .assets
            .iter()
            .position(|asset| asset.name == "DYNAMICSCLOTHPINK")
            .ok_or_else(|| SceneError("selected source scene requires DYNAMICSCLOTHPINK".into()))?;
        let pink_type7_count = assets.assets[pink_asset]
            .model
            .materials
            .iter()
            .filter(|material| material.source_type == CLOTH_TYPE7)
            .count();
        if pink_type7_count != 1 {
            return Err(SceneError(format!(
                "DYNAMICSCLOTHPINK: expected one required type-7 source material, found {pink_type7_count}"
            )));
        }
        let cloth_parents = [
            pose.find_node(osaka_asset, "koshi")
                .ok_or_else(|| SceneError("OSAKA/koshi: cloth parent is missing".into()))?,
            pose.find_node(osaka_asset, "legL1")
                .ok_or_else(|| SceneError("OSAKA/legL1: cloth parent is missing".into()))?,
            pose.find_node(osaka_asset, "legR1")
                .ok_or_else(|| SceneError("OSAKA/legR1: cloth parent is missing".into()))?,
        ];
        let mut cloths = Vec::with_capacity(garment_assets.len());
        for asset_index in garment_assets.iter().copied() {
            let asset = &assets.assets[asset_index];
            for (material_index, material) in asset
                .model
                .materials
                .iter()
                .enumerate()
                .filter(|(_, material)| matches!(material.source_type, CLOTH_TYPE6 | CLOTH_TYPE7))
            {
                let submesh = asset
                    .model
                    .meshes
                    .iter()
                    .flat_map(|mesh| mesh.submeshes.iter())
                    .find(|submesh| submesh.material_index == material_index)
                    .ok_or_else(|| {
                        SceneError(format!("{}/{}: dynamic source material has no submesh", asset.name, material.name))
                    })?;
                let geometry_index = submesh.geometry_index;
                if cloths.iter().any(|cloth: &AutonomousCloth| {
                    cloth.asset_index == asset_index && cloth.geometry_index == geometry_index
                }) {
                    return Err(SceneError(format!(
                        "{}/{}: multiple dynamic materials share one source geometry",
                        asset.name, asset.model.geometries[geometry_index].name
                    )));
                }
                let profile = openosaka_content::physics::effective(&asset.model).profile(&material.name);
                let solver = DynamicCloth::new(&asset.model.geometries[geometry_index], material, &profile)
                    .map_err(|error| SceneError(format!("{}/{} dynamic cloth: {error}", asset.name, material.name)))?;
                let material_bones = asset.material_bones.get(material_index).ok_or_else(|| {
                    SceneError(format!("{}/{}: dynamic material bone bindings are absent", asset.name, material.name))
                })?;
                let bones = material_bones
                    .iter()
                    .map(|binding| pose.node_for_transform(binding.asset, binding.transform))
                    .collect::<Result<Vec<_>, _>>()?;
                let palette_scratch = vec![math::identity(); material.bone_names.len()];
                cloths.push(AutonomousCloth { asset_index, geometry_index, solver, bones, palette_scratch });
            }
        }
        let palette_capacity =
            assets.assets.iter().flat_map(|asset| asset.material_bones.iter().map(Vec::len)).max().unwrap_or(0);
        let palette_scratch = vec![math::identity(); palette_capacity];
        let ending = shop
            .filter(|_| assets.assets.iter().any(|asset| asset.name == "ENDROLL"))
            .map(|clips| EndingScene::new(assets, &pose, &clips.roll))
            .transpose()?;
        let shop = shop.map(|clips| ShopScene::new(assets, &pose, clips)).transpose()?;
        let light_node = resolve_pose_node(assets, &pose, LIGHT_TRANSFORM, Some(osaka_asset))
            .map_err(|error| SceneError(format!("light owner transform {LIGHT_TRANSFORM:?}: {error}")))?;
        let producer_id = NEXT_SCENE_PRODUCER_ID
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| current.checked_add(1))
            .map_err(|_| SceneError("prepared scene producer identity space exhausted".into()))?;
        let held_type14 = HashMap::with_capacity(assets.assets[osaka_asset].model.textures.len());
        // Render constructor `00452d30` sets both owners to (1,1,1,1); the world tick replaces them before the
        // first draw (`AutonomousScene::set_time_of_day`).
        let time_of_day_vectors = [[1.0; 4]; 4];
        Ok(Self {
            assets,
            producer_id,
            revision: 0,
            epoch: 0,
            pose,
            osaka_asset,
            actor_root,
            osaka_root,
            camera_chain,
            camera_tail,
            head,
            hair_nodes,
            hair,
            secondary_force: crate::secondary::DEFAULT_FORCE,
            camera: CameraController::new(setup.camera_config, setup.camera_initial),
            previous_camera_candidate: None,
            current_camera: None,
            held_type14,
            appearance_textures: HashMap::with_capacity(APPEARANCE_TEXTURES_HINT),
            appearance_previous: HashMap::with_capacity(APPEARANCE_TEXTURES_HINT),
            cache: PrepareCache::default(),
            appearance_nodes: Vec::new(),
            has_update: false,
            smoke_camera: None,
            pre_update_camera: None,
            queue,
            queued: Vec::with_capacity(queue_capacity),
            time_of_day_vectors,
            fade_gate_nodes,
            item_gate_nodes,
            light_node,
            cloths,
            cloth_parents,
            body: BodyEvent::Authoritative,
            palette_scratch,
            shop,
            ending,
            #[cfg(feature = "modern-physics")]
            secondary: None,
            hair_override_at_consume: [false; 7],
            hair_head_world: math::identity(),
            #[cfg(feature = "modern-physics")]
            hair_rest_in_head,
            fk_memo: Vec::new(),
        })
    }

    /// Applies the `secondary_physics` setting at any time: builds (or drops) the collider world from the current pose
    /// and queue and the modern hair, so a change while running restarts their state (the garments' cost and solver too).
    /// With it the shared modern solver drives the hair (and the dress); without it the original solvers run untouched.
    /// Fails with a `SceneError` when a target of a base model's physics descriptor is missing. A collider a mod model's
    /// descriptor names and the model lacks is skipped; the returned lines (`warning: <layer>/<model>: collider <what>
    /// skipped: <reason>`, one per skipped collider, empty when off) are for the caller to print once per world it keeps, on
    /// stderr (stdout belongs to the MCP server).
    #[cfg(feature = "modern-physics")]
    pub fn set_secondary_physics(&mut self, on: bool) -> Result<Vec<String>, SceneError> {
        let mut lines = Vec::new();
        self.secondary = if on {
            let (world, skipped) = ColliderWorld::new(self.assets, &self.pose, &self.queue, self.osaka_asset)?;
            lines = skipped.iter().map(ToString::to_string).collect();
            let actor = &self.assets.assets[self.osaka_asset];
            let radii =
                match openosaka_content::physics::effective(&actor.model).hair.and_then(|hair| hair.strand_radii) {
                    Some(radii) => radii,
                    None => {
                        let radii = derive_strand_radii(self.assets, &self.pose, self.osaka_asset)?;
                        if radii.iter().all(|&radius| radius == 0.0) {
                            // No strand carries a strip vertex: the hair would have no clearance at all.
                            let reason =
                                "no skinned hair vertex was found to derive the strand half-widths from".to_string();
                            if actor.is_base() {
                                return Err(SceneError(format!("hair: {reason}")));
                            }
                            lines.push(format!(
                                "warning: {}/{}: hair strand radii are 0: {reason}",
                                actor.layer, actor.name
                            ));
                        }
                        radii
                    }
                };
            let hair = ModernHair::new(&self.hair, self.hair_rest_in_head, &radii, world.reference_length());
            Some((world, hair))
        } else {
            None
        };
        for cloth in &mut self.cloths {
            cloth.solver.restart_modern();
        }
        Ok(lines)
    }

    /// The reference lengths of the collider world (the actor's) and of the hair, `None` while `secondary_physics` is off.
    #[cfg(test)]
    #[cfg(feature = "modern-physics")]
    pub(super) fn reference_lengths(&self) -> Option<(f32, f32)> {
        let (world, hair) = self.secondary.as_ref()?;
        Some((world.reference_length(), hair.reference_length()))
    }

    /// Read-only witness: per `HAIR_ANCHORS` root, whether it still carried the solver override when this update
    /// consumed its global (a cleared override renders the root from rest scalars).
    pub fn hair_override_at_consume(&self) -> [bool; 7] {
        self.hair_override_at_consume
    }

    /// Read-only witness: the seven free-end guides (`HAIR_FREE`) in the local space of the head as of the last `update`.
    pub fn hair_free_guides_head_local(&self) -> Result<[Vec3; 7], SceneError> {
        let inverse = math::inverse(&self.hair_head_world)?;
        Ok(HAIR_FREE.map(|index| math::transform_position(self.hair.points()[index], &inverse)))
    }

    /// Read-only witness: the skinned vertices of the actor's body mesh as `(position, normal)`, as of the last update,
    /// and its triangles (indices into them), for measuring how far a garment is inside the body (empty while the secondary physics is off). Never changes the
    /// simulation.
    #[cfg(feature = "modern-physics")]
    pub fn body_skin(&mut self) -> Result<BodyMesh, SceneError> {
        let Some((world, _)) = self.secondary.as_mut() else { return Ok(BodyMesh::default()) };
        world.refresh_skin(&mut self.pose, self.epoch)?;
        Ok(world.body_skin())
    }

    /// Read-only witness: the seven anchored roots (`HAIR_ANCHORS`) in the frame of the head, in world units like
    /// [`hair_guides_head_local`](Self::hair_guides_head_local): what the strands hang from.
    pub fn hair_roots_head_local(&self) -> Result<[Vec3; 7], SceneError> {
        let inverse = math::inverse(&self.hair_head_world)?;
        let head = &self.hair_head_world;
        let scale = (head[0] * head[0] + head[1] * head[1] + head[2] * head[2]).sqrt();
        Ok(crate::secondary::HAIR_ANCHORS
            .map(|index| math::transform_position(self.hair.points()[index], &inverse).map(|value| value * scale)))
    }

    /// Read-only witness: the nine free guides (every guide but the seven anchored roots) in the frame of the head as of
    /// the last `update`, in guide order and in world units (the head's own scale is applied back, so a unit is a unit
    /// of the room). They fix the drawn strands, which only depend on guide directions.
    pub fn hair_guides_head_local(&self) -> Result<[Vec3; 9], SceneError> {
        let inverse = math::inverse(&self.hair_head_world)?;
        let head = &self.hair_head_world;
        let scale = (head[0] * head[0] + head[1] * head[1] + head[2] * head[2]).sqrt();
        Ok(HAIR_GUIDES_OBSERVED
            .map(|index| math::transform_position(self.hair.points()[index], &inverse).map(|value| value * scale)))
    }

    /// How far the hair (guides and segment middles, with the strand's half-width) is inside the room and the body
    /// shapes it collides with, as of the last update (`None` while `secondary_physics` is off). Never changes the
    /// simulation.
    #[cfg(feature = "modern-physics")]
    pub fn hair_penetration(&mut self) -> Option<Penetration> {
        let (world, hair) = self.secondary.as_mut()?;
        Some(hair.penetration(&self.hair, world))
    }

    /// How far each garment's loose points are inside the room and the body shapes of the dress, in scene order (`None`
    /// while `secondary_physics` is off).
    #[cfg(feature = "modern-physics")]
    pub fn cloth_penetrations(&self) -> Option<Vec<Penetration>> {
        let (world, _) = self.secondary.as_ref()?;
        Some(self.cloths.iter().map(|cloth| cloth.solver.penetration(world)).collect())
    }

    /// Per garment in scene order, the body capsules (bit `i` = the `i`-th capsule of the actor's descriptor) that hold a pinned
    /// point of the garment at its first update; `None` for a garment that has not been updated yet (and the whole list while
    /// `secondary_physics` is off). Which of them the garment does not collide with is up to the capsules' `meets`.
    #[cfg(test)]
    #[cfg(feature = "modern-physics")]
    pub(crate) fn pin_exclusions(&self) -> Option<Vec<Option<u32>>> {
        self.secondary.as_ref()?;
        Some(self.cloths.iter().map(|cloth| cloth.solver.pinned()).collect())
    }

    /// The bones whose skin the dress ignores (`None` while `secondary_physics` is off).
    #[cfg(test)]
    #[cfg(feature = "modern-physics")]
    pub(crate) fn ignored_skin_bones(&self) -> Option<Vec<String>> {
        let (world, _) = self.secondary.as_ref()?;
        Some(world.ignored_skin_bones(&self.pose))
    }

    /// How many room volumes the collider world holds (`None` while `secondary_physics` is off).
    #[cfg(feature = "modern-physics")]
    pub fn secondary_volumes(&self) -> Option<usize> {
        self.secondary.as_ref().map(|(world, _)| world.volume_count())
    }

    /// What each garment's modern stages cost so far, in cloth order (`None` while `secondary_physics` is off).
    #[cfg(feature = "modern-physics")]
    pub fn cloth_costs(&self) -> Option<Vec<GarmentCost>> {
        self.secondary.as_ref()?;
        Some(self.cloths.iter().map(|cloth| cloth.solver.cost()).collect())
    }

    /// What the collider world did so far (`None` while `secondary_physics` is off).
    #[cfg(feature = "modern-physics")]
    pub fn secondary_stats(&self) -> Option<SecondaryStats> {
        self.secondary.as_ref().map(|(world, _)| world.stats())
    }

    /// Replaces time-of-day owner values for the next engine pass.
    ///
    /// `vectors` are ordered as point-light (`render+238`, consumed as the light's
    /// rgba), ambient (`+44c`, consumed as `PreparedScene::ambient` and each draw's
    /// ambient), item-light (`+498`) and item-light (`+6ac`). The selected scene
    /// has no item-light consumer, so the last two entries are accepted in the
    /// documented order but do not affect `PreparedScene`. Slot `i` of `fades`
    /// drives gate `TIME_OF_DAY_GATE_OWNERS[i]` and material pair
    /// `TIME_OF_DAY_MATERIAL_OWNERS[i]`, as the original world tick does.
    /// Owners absent from the selected scene are skipped.
    pub fn set_time_of_day(&mut self, vectors: [[f32; 4]; 4], fades: [f32; 6]) -> Result<(), SceneError> {
        if vectors.iter().flatten().any(|value| !value.is_finite()) || fades.iter().any(|value| !value.is_finite()) {
            return Err(SceneError("time-of-day owner values must be finite".into()));
        }
        self.time_of_day_vectors = vectors;
        self.current_camera = None;
        for (index, fade) in fades.into_iter().enumerate() {
            if let Some(node) = self.fade_gate_nodes[index] {
                self.pose.set_render_gate(node, if fade > 0.0 { 1.0 } else { 0.0 })?;
            }
        }
        for material in self.queue.iter_mut().flat_map(|queue| &mut queue.materials) {
            if let Some(slot) = material.fade_slot {
                let fade = fades[slot];
                material.rgb = [1.0; 3];
                material.transparency = 1.0 - fade;
                material.flags[1] = u8::from(fade != 1.0);
            }
        }
        Ok(())
    }

    /// Applies name-based wardrobe node gates and material texture assignments.
    pub fn set_appearance(
        &mut self,
        node_gates: impl IntoIterator<Item = (&'static str, f32)>,
        texture_overrides: impl IntoIterator<Item = (&'static str, &'static str)>,
    ) -> Result<(), SceneError> {
        for (slot, (name, gate)) in node_gates.into_iter().enumerate() {
            if !self.appearance_nodes.get(slot).is_some_and(|(known, _)| std::ptr::eq(*known, name)) {
                let stripped = strip_instance_suffix(name);
                let nodes: Vec<PoseNodeId> =
                    (0..self.assets.assets.len()).filter_map(|asset| self.pose.find_node(asset, stripped)).collect();
                if nodes.is_empty() {
                    return Err(SceneError(format!("appearance node {stripped:?} is absent from source assets")));
                }
                self.appearance_nodes.truncate(slot);
                self.appearance_nodes.push((name, nodes));
            }
            for &node in &self.appearance_nodes[slot].1 {
                self.pose.set_render_gate(node, gate)?;
            }
        }
        // The overrides of the last call, swapped aside so that a change shows without allocating.
        std::mem::swap(&mut self.appearance_textures, &mut self.appearance_previous);
        self.appearance_textures.clear();
        for (material, texture) in texture_overrides {
            self.appearance_textures.insert(material, texture);
        }
        if self.appearance_textures != self.appearance_previous {
            self.cache.invalidate();
        }
        self.current_camera = None;
        Ok(())
    }
    /// Actor instance element render gate (`[actor+94]+0x134`, element `+124`), written by the
    /// `roomOut` callback (`0044db20`: `in` 1.0, `out` 0.0). The traversal guard `00472180` then
    /// hides the actor subtree and `0044574b..00445762` stops camera candidates.
    pub fn set_actor_gate(&mut self, gate: f32) -> Result<(), SceneError> {
        self.pose.set_render_gate(self.actor_root, gate)
    }

    /// Item element gates (`[receiver+2c]+134`, written by `00422390`). The element is the receiver's
    /// instance root `<key>_root`: the traversal guard hides its whole model
    /// subtree at 0.0. A receiver whose model is not loaded has no element and changes nothing.
    pub fn set_item_gates<'k>(&mut self, gates: impl IntoIterator<Item = (&'k str, bool)>) -> Result<(), SceneError> {
        for (key, owned) in gates {
            let Some(index) = ITEM_MODELS.iter().position(|(name, _, _)| *name == key) else {
                continue;
            };
            if let Some(node) = self.item_gate_nodes[index] {
                self.pose.set_render_gate(node, if owned { 1.0 } else { 0.0 })?;
            }
        }
        Ok(())
    }

    /// Writes an actor-animated scene prop transform (e.g. `conga`, `chair`, `doorLocator`): HGA
    /// groups of OSAKA actions also target transforms of other loaded models by name. The first
    /// non-OSAKA asset owning `name` is used; names absent from the scene are ignored. Only the
    /// written parts (TRS, gate) are applied.
    pub fn set_prop(&mut self, name: &str, scalars: Option<[f32; 9]>, gate: Option<f32>) -> Result<(), SceneError> {
        let node = (0..self.assets.assets.len())
            .filter(|&asset| asset != self.osaka_asset)
            .find_map(|asset| self.pose.find_node(asset, name));
        if let Some(node) = node {
            if let Some(scalars) = scalars {
                self.pose.set_scalars(node, scalars)?;
            }
            if let Some(gate) = gate {
                self.pose.set_render_gate(node, gate)?;
            }
        }
        Ok(())
    }

    /// Live re-parent of an actor-animated scene prop (`AddChild`, `00462fe0`): `child` is the first non-OSAKA
    /// transform named `child`, `parent` the first transform of any model named `parent` (a held prop's parent is
    /// an OSAKA hand node, its release parent the prop model's own `*Init`). Names absent from the scene are ignored.
    /// `AddChild` appends the child to the parent's child list, so the traversal that enqueues meshes (`00470f50`,
    /// insertion order) now reaches the moved subtree after everything already under the
    /// parent: its queue entries move behind the last entry of the parent's HGM subtree (also for the same parent).
    pub fn set_prop_parent(&mut self, child: &str, parent_name: &str) -> Result<(), SceneError> {
        let child = (0..self.assets.assets.len())
            .filter(|&asset| asset != self.osaka_asset)
            .find_map(|asset| self.pose.find_node(asset, child));
        let parent = (0..self.assets.assets.len())
            .find_map(|asset| self.pose.find_node(asset, parent_name).map(|node| (asset, node)));
        let (Some(child), Some((parent_asset, parent))) = (child, parent) else {
            return Ok(());
        };
        self.pose.reparent(child, parent)?;
        let pose = &self.pose;
        let source_parent = self.pose.source_parent(child)?;
        let (mut moved, mut kept): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.queue).into_iter().partition(|entry| pose.is_within(entry.transform_node, child));
        if moved.is_empty() {
            self.queue = kept;
            return Ok(());
        }
        // Pre-order interval of the parent's HGM subtree among its model's scene nodes.
        let model = &self.assets.assets[parent_asset].model;
        let (mut order, mut stack) = (vec![0; model.nodes.len()], Vec::new());
        let mut end = vec![0; model.nodes.len()];
        let mut next = 0;
        for &root in model.roots.iter().rev() {
            stack.push((root, false));
        }
        while let Some((node, leaving)) = stack.pop() {
            if leaving {
                end[node] = next;
                continue;
            }
            order[node] = next;
            next += 1;
            stack.push((node, true));
            stack.extend(model.nodes[node].children.iter().rev().map(|&child| (child, false)));
        }
        let node_of = |name: &str| {
            model
                .nodes
                .iter()
                .position(|node| matches!(node.reference, NodeReference::Transform(_)) && node.name == name)
        };
        let parent_end = node_of(pose.node_name(parent)?).map(|node| end[node]);
        // Behind the parent's HGM-order predecessors and behind every entry already attached under it (earlier props).
        let after = kept.iter().rposition(|entry| {
            pose.is_within(entry.transform_node, parent)
                || entry.asset_index == parent_asset
                    && parent_end.is_some_and(|parent_end| {
                        pose.node_name(entry.transform_node)
                            .ok()
                            .and_then(node_of)
                            .is_some_and(|node| order[node] < parent_end)
                    })
        });
        let at = after.map(|index| index + 1).unwrap_or_else(|| {
            // No entry of the parent's model precedes its subtree end: back to the construction traversal position,
            // before the first entry still queued there (entries held elsewhere do not mark it).
            let home = moved.last().map_or(0, |entry| entry.home);
            kept.iter().position(|entry| entry.home > home && !entry.displaced).unwrap_or(kept.len())
        });
        moved.iter_mut().for_each(|entry| entry.displaced = source_parent != Some(parent));
        kept.splice(at..at, moved);
        self.queue = kept;
        // The rows moved: a template belongs to the row at its place.
        self.cache.invalidate();
        Ok(())
    }

    /// Actor-attached global (`G`, no epoch cache) of the first transform of any model named `name`.
    pub fn node_global(&self, name: &str) -> Option<Mat4> {
        let node = (0..self.assets.assets.len()).find_map(|asset| self.pose.find_node(asset, name))?;
        self.pose.fresh_actor_fk(node).ok()
    }

    /// Ending-scene camera override (`cam+0x37c`); `None` clears it. See [`CameraController::set_forced`].
    pub fn set_camera_override(&mut self, forced: Option<(Vec3, f32)>) {
        self.camera.set_forced(forced);
    }

    /// Menu `CameraMode` setter: enables or disables the Automatic camera. See [`CameraController::set_auto_enabled`].
    pub fn set_camera_auto(&mut self, enabled: bool) {
        self.camera.set_auto_enabled(enabled);
    }

    /// Restores the saved committed camera words (scalar, targetXYZ) through the verified setter math;
    /// the constructor FSM is untouched. See [`CameraController::load_committed`].
    pub fn load_committed_camera(&mut self, words: [u32; 4]) -> Result<(), SceneError> {
        self.camera.load_committed(words)
    }

    /// The committed camera words as the source save writer reads them (`0040d410`).
    pub fn committed_camera_words(&self) -> [u32; 4] {
        self.camera.committed_words()
    }

    /// Applies one complete OSAKA pose and actor-instance update.
    ///
    /// `pose` must yield exactly one `(TRS, render gate, type-14 value)` tuple
    /// per OSAKA model04 HGM transform, in HGM transform order. `held_type14`
    /// carries current texture-target type-14 values such as `osaka_face`.
    /// Candidate positions are queued for the next automatic camera update,
    /// matching the source Initial transition that consumes no candidate.
    fn install_pose(
        &mut self,
        pose: impl ExactSizeIterator<Item = PoseWrite>,
        held_type14: &[(&str, f32)],
        instance: [f32; 9],
        camera_dt: f32,
    ) -> Result<(), SceneError> {
        let expected = self.assets.assets[self.osaka_asset].model.transforms.len();
        if pose.len() != expected {
            return Err(SceneError(format!(
                "autonomous OSAKA pose has {} transforms, expected model04 HGM order count {expected}",
                pose.len()
            )));
        }
        if !camera_dt.is_finite() || camera_dt < 0.0 {
            return Err(SceneError("autonomous camera dt must be finite and non-negative".into()));
        }
        for (target, _) in held_type14 {
            if !self.assets.assets[self.osaka_asset].model.textures.iter().any(|texture| texture.name == *target) {
                return Err(SceneError(format!(
                    "autonomous held type-14 target {target:?} is not an OSAKA HGM texture"
                )));
            }
        }
        self.epoch =
            self.epoch.checked_add(1).ok_or_else(|| SceneError("autonomous pose epoch space exhausted".into()))?;

        for (index, write) in pose.enumerate() {
            let PoseWrite { mut scalars, gate, type14, written } = write;
            let node = self.pose.node_for_transform(self.osaka_asset, index)?;
            if node == self.osaka_root {
                scalars[6..9].copy_from_slice(&OSAKA_ROOT_SCALE);
            }
            // Source curve/get property writes (`set_component`) clear a hair override; nodes
            // the simulation did not write this update keep it.
            if written {
                self.pose.set_scalars(node, scalars)?;
            }
            self.pose.set_render_gate(node, gate)?;
            self.pose.set_type14(node, type14)?;
        }
        self.pose.set_scalars(self.actor_root, instance)?;

        for &(target, value) in held_type14 {
            let texture = self.assets.assets[self.osaka_asset]
                .model
                .textures
                .iter()
                .find(|texture| texture.name == target)
                .ok_or_else(|| {
                    SceneError(format!("autonomous held type-14 target {target:?} is not an OSAKA HGM texture"))
                })?;
            self.held_type14.insert(texture.name.as_str(), value);
        }
        Ok(())
    }

    /// `source` is the authoritative simulation pose: the camera candidate (and so the camera controller and the
    /// committed save words) consumes it, never `pose`, which may be a presentation of it; its `body` is how that
    /// presentation relates to it, which the cloth updates of this pose read.
    pub fn update(
        &mut self,
        pose: impl ExactSizeIterator<Item = PoseWrite>,
        held_type14: &[(&str, f32)],
        instance: [f32; 9],
        camera_dt: f32,
        camera_input: CameraInput,
        source: &AuthoritativePose<impl Fn(usize) -> [f32; 9]>,
    ) -> Result<(), SceneError> {
        let expected = self.assets.assets[self.osaka_asset].model.transforms.len();
        if source.transforms != expected {
            return Err(SceneError(format!(
                "authoritative OSAKA pose has {} transforms, expected model04 HGM order count {expected}",
                source.transforms
            )));
        }
        self.install_pose(pose, held_type14, instance, camera_dt)?;
        self.body = source.body;

        let epoch = self.epoch;

        self.pose.update_marukage_shadow(self.osaka_asset)?;
        // `fresh_fk(koshi)` with the animated OSAKA ancestors taken from the source; the static remainder is shared.
        let mut chain = match self.camera_tail {
            Some(tail) => self.pose.fresh_fk(tail)?,
            None => math::identity(),
        };
        for &index in self.camera_chain.iter().rev() {
            let mut scalars = (source.scalars)(index);
            if self.pose.node_for_transform(self.osaka_asset, index)? == self.osaka_root {
                scalars[6..9].copy_from_slice(&OSAKA_ROOT_SCALE);
            }
            chain = math::multiply(&math::local_matrix(&scalars), &chain);
        }
        let chain_origin = math::transform_position([0.0; 3], &chain);
        // `0044574b..00445762`: candidates only while the instance element gate is positive.
        let candidate = if self.pose.render_gate(self.actor_root)? > 0.0 {
            let instance_matrix = math::local_matrix(&source.instance);
            let mut candidate = math::transform_position(chain_origin, &instance_matrix);
            candidate[1] += CAMERA_CANDIDATE_LIFT;
            Some(candidate)
        } else {
            None
        };
        let previous_candidate = self.previous_camera_candidate;
        let candidates: &[Vec3] = match &previous_candidate {
            Some(previous) => std::slice::from_ref(previous),
            None => &[],
        };
        let candidates = if self.camera.state().mode == CameraMode::Initial { &[] } else { candidates };
        // Smoke consumes the camera as of before this update's camera update (`0041d257`).
        self.pre_update_camera = self.camera.committed_matrices().ok();
        self.camera.update(camera_dt, camera_input, candidates)?;
        self.previous_camera_candidate = candidate;

        let _ = self.pose.global_at(self.head, epoch)?;
        // The head and all anchors share parent chains: one memo for this update (locals do not change here).
        self.fk_memo.clear();
        let head_world = self.pose.fresh_actor_fk_memo(self.head, &mut self.fk_memo)?;
        let mut anchors = [[0.0; 3]; 7];
        for (slot, index) in HAIR_ANCHORS.iter().copied().enumerate() {
            let node = self.hair_nodes[index];
            self.hair_override_at_consume[slot] = self.pose.has_local_override(node);
            let _ = self.pose.global_at(node, epoch)?;
            let world = self.pose.fresh_actor_fk_memo(node, &mut self.fk_memo)?;
            anchors[slot] = [world[12], world[13], world[14]];
        }
        // The modern hair (`secondary_physics`) replaces the original integration; without it the source solver runs.
        #[cfg(feature = "modern-physics")]
        let modern = match self.secondary.as_mut() {
            Some((world, hair)) => {
                let started = std::time::Instant::now();
                let drawn = self.pose.render_enabled(self.actor_root)?;
                if drawn {
                    world.begin_tick(&self.pose, epoch, &mut self.fk_memo)?;
                }
                hair.step(&mut self.hair, anchors, &head_world, drawn.then_some(&mut *world));
                world.record(started.elapsed(), true);
                true
            }
            None => false,
        };
        #[cfg(not(feature = "modern-physics"))]
        let modern = false;
        if !modern {
            for _ in 0..HAIR_SUBSTEPS {
                self.hair.integrate_step(anchors, self.secondary_force);
                self.hair.constrain_pairs();
            }
        }
        self.hair_head_world = head_world;
        let overrides = self.hair.overrides_at(self.hair.points(), &head_world)?;
        for (slot, index) in HAIR_OVERRIDES.iter().copied().enumerate() {
            self.pose.set_local_override(self.hair_nodes[index], overrides[slot])?;
        }
        self.current_camera = None;
        self.has_update = true;
        Ok(())
    }

    /// Installs construction pose and real render data without advancing camera, hair or cloth time.
    pub fn initial_frame(
        &mut self,
        pose: impl ExactSizeIterator<Item = PoseWrite>,
        held_type14: &[(&str, f32)],
        instance: [f32; 9],
        projection: CameraProjection,
    ) -> Result<PreparedScene<'source, 'source>, SceneError> {
        self.install_pose(pose, held_type14, instance, 0.0)?;
        self.pose.update_marukage_shadow(self.osaka_asset)?;
        self.camera.set()?;
        self.camera.project(projection.fov_factor, projection.aspect, projection.near, projection.far)?;
        self.current_camera = Some(self.camera.provider_matrices()?);
        for cloth in &mut self.cloths {
            for (slot, &node) in cloth.bones.iter().enumerate() {
                cloth.palette_scratch[slot] = self.pose.dynamic_palette(node, self.epoch)?;
            }
            cloth.solver.initialize(&cloth.palette_scratch)?;
        }
        self.has_update = true;
        self.prepare()
    }

    /// Secondary physics of one logical callback: actor-leg helper force and colliders, then every drawn
    /// garment's cloth. `emit == false` advances state only and leaves the shown cloth bytes untouched
    /// (catch-up callbacks under Modern pacing).
    pub fn step_secondary(&mut self, cloth_elapsed_ms: f32, emit: bool) -> Result<(), SceneError> {
        if !self.has_update {
            return Err(SceneError("autonomous scene advanced before its first actor update".into()));
        }
        let epoch = self.epoch;
        for cloth in &mut self.cloths {
            for (slot, node) in cloth.bones.iter().copied().enumerate() {
                cloth.palette_scratch[slot] = self.pose.dynamic_palette(node, epoch)?;
            }
        }
        let parents = ColliderParents {
            koshi: self.pose.global_at(self.cloth_parents[0], epoch)?,
            leg_l1: self.pose.global_at(self.cloth_parents[1], epoch)?,
            leg_r1: self.pose.global_at(self.cloth_parents[2], epoch)?,
        };
        // Actor-leg helper callbacks run independently of type-7 material visibility:
        // `00462f80` ancestor traversal -> `00464dc0` -> helper `00452530`.
        let force_helpers =
            [self.pose.render_enabled(self.cloth_parents[1])?, self.pose.render_enabled(self.cloth_parents[2])?];
        let colliders = if self.pose.render_enabled(self.actor_root)? {
            Some(crate::secondary::source_colliders(parents, &mut self.secondary_force, force_helpers))
        } else {
            None
        };
        // LIKELY: the original advances type-7 cloth (`0046ec90`) from draw preparation of the
        // type-7 material (`00460979`), which only nodes enqueued by the gate-guarded traversal
        // `00472180` reach; a hidden garment's cloth keeps its last state.
        // The dress is held outside the skin of the body as drawn: the palettes of the body mesh in this pose.
        #[cfg(feature = "modern-physics")]
        if let Some((world, _)) = self.secondary.as_mut() {
            let started = std::time::Instant::now();
            world.refresh_skin(&mut self.pose, epoch)?;
            world.record(started.elapsed(), false);
        }
        let (queue, pose, assets) = (&self.queue, &self.pose, self.assets);
        #[cfg(feature = "modern-physics")]
        let mut world = self.secondary.as_mut().map(|(world, _)| world);
        #[cfg(feature = "modern-physics")]
        if let (Some(world), true) = (world.as_deref_mut(), colliders.is_some()) {
            world.begin_tick(pose, epoch, &mut self.fk_memo)?;
        }
        for cloth in &mut self.cloths {
            let mut drawn = false;
            for entry in queue.iter().filter(|entry| entry.asset_index == cloth.asset_index) {
                let mesh = &assets.assets[entry.asset_index].model.meshes[entry.mesh_index];
                if entry.submeshes.iter().any(|&submesh| mesh.submeshes[submesh].geometry_index == cloth.geometry_index)
                    && pose.render_enabled(entry.transform_node)?
                {
                    drawn = true;
                    break;
                }
            }
            if !drawn {
                continue;
            }
            let Some(colliders) = colliders.as_ref() else { continue };
            let frame = ClothFrame { palettes: &cloth.palette_scratch, parents, elapsed_ms: cloth_elapsed_ms };
            // A collider world (`secondary_physics`) means the modern dress; without one the original dress runs untouched.
            #[cfg(feature = "modern-physics")]
            if let Some(world) = world.as_deref_mut() {
                cloth.solver.update_modern(frame, self.body, self.secondary_force, colliders, emit, world)?;
                continue;
            }
            cloth.solver.update_source(frame, self.body, self.secondary_force, colliders, emit)?;
        }
        Ok(())
    }

    /// Determinism observation: FNV of Hair points/previous and the shared force, then one state digest per
    /// cloth (hidden history included, emitted bytes excluded).
    pub fn secondary_digest(&self) -> Vec<u64> {
        let mut hash = FNV_OFFSET_BASIS;
        let words =
            self.hair.points().iter().chain(self.hair.previous_points()).chain([&self.secondary_force]).flatten();
        for byte in words.flat_map(|value| value.to_bits().to_le_bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
        }
        std::iter::once(hash).chain(self.cloths.iter().map(|cloth| cloth.solver.state_digest())).collect()
    }

    /// Current solver points and the loose/pin mask of every cloth, in cloth order (receipts and tests).
    pub fn cloth_states(&self) -> impl Iterator<Item = (&[Vec3], &[bool])> {
        self.cloths.iter().map(|cloth| (cloth.solver.current_points(), cloth.solver.loose()))
    }

    /// The solver-owned emitted cloth bytes, in cloth order (identity checks against a shown frame's clones).
    pub fn cloth_outputs(&self) -> impl Iterator<Item = &[u8]> {
        self.cloths.iter().map(|cloth| cloth.solver.output_vertices())
    }

    /// Allocates the re-projection of an already shown pass for a new canvas (menu Resolution/Clip while paused):
    /// a fresh revision, the new aspect and the UI layout. Nothing of this scene's own (possibly further advanced)
    /// state is read or presented; whoever holds the shown frame applies it with [`PreparedScene::reproject`], which
    /// keeps that frame's own FOV.
    pub fn reprojection(&mut self, aspect: f32, ui: UiLayout) -> Result<Reprojection, SceneError> {
        if !(aspect.is_finite() && aspect > 0.0) {
            return Err(SceneError(format!("reprojection aspect {aspect} is not a positive finite ratio")));
        }
        self.revision =
            self.revision.checked_add(1).ok_or_else(|| SceneError("prepared scene revision space exhausted".into()))?;
        Ok(Reprojection { aspect, revision: self.revision, ui })
    }
}
