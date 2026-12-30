//! Construction of the autonomous scene: the constructors, and the resolution of the pose nodes, the queue, the hair,
//! the garment cloths and the overlays they need.
use super::{
    APPEARANCE_TEXTURES_HINT, AutonomousCloth, AutonomousScene, BodyEvent, CLOTH_TYPE6, CLOTH_TYPE7, CameraController,
    DynamicCloth, EndingScene, Fan, HAIR_NAMES, Hair, NEXT_SCENE_PRODUCER_ID, OSAKA_ROOT_SCALE, Ordering, PoseNodeId,
    PoseState, PrepareCache, SceneAssets, SceneError, SceneSetup, ShopClips, ShopScene, append_actor_scene_queues,
    append_asset_scene_queues, camera_chain, contract, math, resolve_pose_node, resolve_time_of_day_gate,
};
use crate::Catalog;
use crate::physics::wind::Wind;
use std::collections::HashMap;

/// Name of the root a bound accessory's model hangs under.
const BOUND_ROOT: &str = "__openosaka_bound";

impl<'source> AutonomousScene<'source> {
    /// Creates the selected-model scene used by fixture replay tests.
    pub fn new(
        catalog: &'source Catalog<'source>,
        assets: &'source SceneAssets,
        setup: &'source SceneSetup,
    ) -> Result<Self, SceneError> {
        Self::new_with_garments(catalog, assets, setup, &["DYNAMICSCLOTHPINK"], None)
    }

    /// Creates the autonomous scene with every appearance model attached to the actor.
    pub fn new_with_wardrobe(
        catalog: &'source Catalog<'source>,
        assets: &'source SceneAssets,
        setup: &'source SceneSetup,
    ) -> Result<Self, SceneError> {
        Self::new_with_garments(catalog, assets, setup, catalog.autonomous_garment_models(), None)
    }

    /// [`new_with_wardrobe`](Self::new_with_wardrobe) with the TV shop overlay driven by its clips.
    pub fn new_with_shop(
        catalog: &'source Catalog<'source>,
        assets: &'source SceneAssets,
        setup: &'source SceneSetup,
        shop: &'source ShopClips,
    ) -> Result<Self, SceneError> {
        Self::new_with_garments(catalog, assets, setup, catalog.autonomous_garment_models(), Some(shop))
    }

    fn new_with_garments(
        catalog: &'source Catalog<'source>,
        assets: &'source SceneAssets,
        setup: &'source SceneSetup,
        garment_models: &[&str],
        shop: Option<&'source ShopClips>,
    ) -> Result<Self, SceneError> {
        let osaka_asset = assets
            .assets
            .iter()
            .position(|asset| asset.name == catalog.actor_model())
            .ok_or_else(|| contract("selected source scene requires OSAKA".into()))?;
        let garment_assets = garment_models
            .iter()
            .map(|name| {
                assets
                    .assets
                    .iter()
                    .position(|asset| asset.name == *name)
                    .ok_or_else(|| contract(format!("autonomous source scene requires garment model {name}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut pose =
            PoseState::from_scene_assets(assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], OSAKA_ROOT_SCALE)?;
        let actor_root = pose
            .find_node(osaka_asset, "osaka_mdl_root")
            .ok_or_else(|| contract("OSAKA/osaka_mdl_root: synthesized actor root is missing".into()))?;
        let osaka_root = pose
            .find_node(osaka_asset, "osakaRoot")
            .ok_or_else(|| contract("OSAKA/osakaRoot: source instance-scale transform is missing".into()))?;
        let render_root = pose
            .find_node(osaka_asset, "renderRootMain")
            .ok_or_else(|| contract("OSAKA/renderRootMain: synthesized source render root is missing".into()))?;

        // Instance roots `<key>_root` (identity TRS, parent `renderRootMain`, HGM roots attached): the room
        // (`0045af90`) then the 23 item receivers in construction order (`00421ea0`).
        // The original builds all of them; models absent from `assets` are skipped. Queue order is creation
        // order: room, actor with its garments, then the receivers.
        let mut queue = Vec::new();
        let identity = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let room = assets
            .assets
            .iter()
            .take(assets.source_asset_count())
            .position(|candidate| candidate.name == catalog.room_instance().0);
        let mut receivers = Vec::with_capacity(catalog.item_models().len() + 1);
        let mut roots = vec![catalog.room_instance()];
        roots.extend(catalog.item_models().iter().map(|&(_, model, instance)| (model, instance)));
        for (model, instance) in roots {
            let Some(asset) =
                assets.assets.iter().take(assets.source_asset_count()).position(|candidate| candidate.name == model)
            else {
                continue;
            };
            let root = pose
                .add_instance_root(asset, instance, identity, render_root)
                .map_err(|error| SceneError::within(format!("instance {model}/{instance}"), error))?;
            for &scene_root in &assets.assets[asset].model.roots {
                pose.attach_model_root(asset, scene_root, root)
                    .map_err(|error| SceneError::within(format!("instance {model}/{instance}"), error))?;
            }
            receivers.push(asset);
        }
        for &garment_asset in &garment_assets {
            for &root in &assets.assets[garment_asset].model.roots {
                pose.attach_model_root(garment_asset, root, actor_root).map_err(|error| {
                    SceneError::within(format!("{}/actor attachment", assets.assets[garment_asset].name), error)
                })?;
            }
        }
        // A mod's prop is one more instance under `renderRootMain`, hidden until a script or a clip shows it. Its
        // element's gate hides the whole model, also a node a wrapper has moved away from it.
        let mut prop_roots = Vec::new();
        let mut prop_players = Vec::new();
        for (prop, &(model, element)) in catalog.props().iter().enumerate() {
            let asset = assets.require(model, "prop")?;
            let root = pose.add_instance_root(asset, element, identity, render_root)?;
            for &scene_root in &assets.assets[asset].model.roots {
                pose.attach_model_root(asset, scene_root, root)?;
            }
            pose.set_render_gate(root, 0.0)?;
            prop_roots.resize(prop_roots.len().max(asset + 1), None);
            prop_roots[asset] = Some(root);
            if let Some(clips) = assets.prop_clips.get(prop).filter(|clips| !clips.is_empty()) {
                prop_players.push(super::prop_clips::PropPlayer::new(prop, clips, &pose, asset)?);
            }
            receivers.push(asset);
        }
        // Light-point transform root (`00452d30`): under `renderRootMain`, no model roots.
        let light = catalog.light_owner();
        pose.add_instance_root(osaka_asset, &light.transform, light.root_scalars, render_root)?;

        if let Some(room) = room {
            append_asset_scene_queues(catalog, assets, &pose, room, &mut queue)?;
        }
        append_actor_scene_queues(catalog, assets, &pose, osaka_asset, &mut queue)?;
        for &garment_asset in &garment_assets {
            append_asset_scene_queues(catalog, assets, &pose, garment_asset, &mut queue)?;
        }
        for &asset in receivers.iter().filter(|&&asset| Some(asset) != room) {
            append_asset_scene_queues(catalog, assets, &pose, asset, &mut queue)?;
        }
        let mut mod_animations = Vec::new();
        let mut decor_roots = Vec::with_capacity(assets.decorations.len());
        for (offset, decor) in assets.decorations.iter().enumerate() {
            let asset = assets.source_asset_count() + offset;
            let [x, y, z] = decor.declaration.position;
            let root = pose.add_instance_root(
                asset,
                "__openosaka_decor",
                [x, y, z, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                render_root,
            )?;
            for &scene_root in &assets.assets[asset].model.roots {
                pose.attach_model_root(asset, scene_root, root)?;
            }
            append_asset_scene_queues(catalog, assets, &pose, asset, &mut queue)?;
            decor_roots.push((decor.declaration.id.as_str(), root));
            if let Some(cycle) = &decor.declaration.animation {
                mod_animations.push(super::ModAnimation::new(
                    &decor.declaration.id,
                    cycle,
                    &decor.clips,
                    &pose,
                    (asset, root),
                )?);
            }
        }
        let mut bound_accessories = Vec::with_capacity(catalog.bound_accessories().len());
        for accessory in catalog.bound_accessories() {
            let asset = assets.require(accessory.model, "bound accessory")?;
            let joint = pose
                .find_node(osaka_asset, accessory.joint)
                .ok_or_else(|| contract(format!("{}: the actor has no joint {:?}", accessory.key, accessory.joint)))?;
            let root = pose.add_instance_root(asset, BOUND_ROOT, accessory.transform, joint)?;
            for &scene_root in &assets.assets[asset].model.roots {
                pose.attach_model_root(asset, scene_root, root)?;
            }
            pose.set_render_gate(root, 0.0)?;
            append_asset_scene_queues(catalog, assets, &pose, asset, &mut queue)?;
            bound_accessories.push((accessory.key, root));
        }
        let item_gate_nodes = catalog
            .item_models()
            .iter()
            .map(|&(_, _, instance)| {
                (0..assets.source_asset_count())
                    .filter(|&asset| asset != osaka_asset)
                    .find_map(|asset| pose.find_node(asset, instance))
            })
            .collect();
        let fade_gate_nodes = std::array::from_fn(|index| {
            resolve_time_of_day_gate(assets, &pose, &queue, catalog.time_of_day_gate_owners()[index])
        });

        let hair_nodes_vec = HAIR_NAMES
            .iter()
            .map(|name| {
                pose.find_node(osaka_asset, name)
                    .ok_or_else(|| contract(format!("OSAKA/{name}: required source hair transform is missing")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let hair_nodes: [PoseNodeId; 16] = hair_nodes_vec
            .try_into()
            .map_err(|_| contract("OSAKA: source hair transform count is not sixteen".into()))?;
        let mut hair_rest = [[0.0; 3]; 16];
        for (index, node) in hair_nodes.iter().copied().enumerate() {
            let scalars = pose
                .local_scalars(node)
                .map_err(|error| SceneError::within(format!("OSAKA/{}", HAIR_NAMES[index]), error))?;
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
            .ok_or_else(|| contract("OSAKA/koshi: actor chain origin is missing".into()))?;
        let (camera_chain, camera_tail) =
            camera_chain(&pose, osaka_asset, assets.assets[osaka_asset].model.transforms.len(), koshi)?;
        let head = pose
            .find_node(osaka_asset, "head")
            .ok_or_else(|| contract("OSAKA/head: source hair head transform is missing".into()))?;
        // Where the head carries every guide: its construction position in the frame of the head (the actor is placed in
        // the room afterwards, so the first positions of a running hair are not in this frame).
        let hair_rest_in_head = {
            let inverse = math::inverse(&pose.fresh_actor_fk(head)?)?;
            // The back hair hangs by its weight: each back guide straight down from its root, a rod's length away (the
            // construction pose splays the strands out and up). The front locks keep the construction pose.
            let mut rest = hair_initial;
            let lengths = hair.rest_lengths();
            for (&(root, tip), length) in
                crate::physics::HAIR_TOPOLOGY.iter().zip(lengths).skip(crate::physics::HAIR_BACK_FIRST)
            {
                rest[tip] = [hair_initial[root][0], hair_initial[root][1] - length, hair_initial[root][2]];
            }
            rest.map(|point| math::transform_position(point, &inverse))
        };

        let pink_asset = assets
            .assets
            .iter()
            .position(|asset| asset.name == "DYNAMICSCLOTHPINK")
            .ok_or_else(|| contract("selected source scene requires DYNAMICSCLOTHPINK".into()))?;
        let pink_type7_count = assets.assets[pink_asset]
            .model
            .materials
            .iter()
            .filter(|material| material.source_type == CLOTH_TYPE7)
            .count();
        if pink_type7_count != 1 {
            return Err(contract(format!(
                "DYNAMICSCLOTHPINK: expected one required type-7 source material, found {pink_type7_count}"
            )));
        }
        let cloth_parents = [
            koshi,
            pose.find_node(osaka_asset, "legL1")
                .ok_or_else(|| contract("OSAKA/legL1: cloth parent is missing".into()))?,
            pose.find_node(osaka_asset, "legR1")
                .ok_or_else(|| contract("OSAKA/legR1: cloth parent is missing".into()))?,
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
                        contract(format!("{}/{}: dynamic source material has no submesh", asset.name, material.name))
                    })?;
                let geometry_index = submesh.geometry_index;
                if cloths.iter().any(|cloth: &AutonomousCloth| {
                    cloth.asset_index == asset_index && cloth.geometry_index == geometry_index
                }) {
                    return Err(contract(format!(
                        "{}/{}: multiple dynamic materials share one source geometry",
                        asset.name, asset.model.geometries[geometry_index].name
                    )));
                }
                let profile = openosaka_content::physics::effective(&asset.model).profile(&material.name);
                let solver = DynamicCloth::new(&asset.model.geometries[geometry_index], material, &profile).map_err(
                    |error| SceneError::within(format!("{}/{} dynamic cloth", asset.name, material.name), error),
                )?;
                let material_bones = asset.material_bones.get(material_index).ok_or_else(|| {
                    contract(format!("{}/{}: dynamic material bone bindings are absent", asset.name, material.name))
                })?;
                let bones = material_bones
                    .iter()
                    .map(|binding| pose.node_for_transform(binding.asset, binding.transform))
                    .collect::<Result<Vec<_>, _>>()?;
                let palette_scratch = vec![math::IDENTITY; material.bone_names.len()];
                cloths.push(AutonomousCloth { asset_index, geometry_index, solver, bones, palette_scratch });
            }
        }
        let palette_capacity =
            assets.assets.iter().flat_map(|asset| asset.material_bones.iter().map(Vec::len)).max().unwrap_or(0);
        let palette_scratch = vec![math::IDENTITY; palette_capacity];
        let ending = shop
            .filter(|_| assets.assets.iter().any(|asset| asset.name == catalog.roll_model()))
            .map(|clips| EndingScene::new(catalog, assets, &pose, &clips.roll))
            .transpose()?;
        let shop = shop.map(|clips| ShopScene::new(catalog, assets, &pose, clips)).transpose()?;
        let light_node = resolve_pose_node(assets, &pose, &catalog.light_owner().transform, Some(osaka_asset))
            .map_err(|error| {
                SceneError::within(format!("light owner transform {:?}", catalog.light_owner().transform), error)
            })?;
        let in_room = receivers
            .iter()
            .chain(&garment_assets)
            .copied()
            .chain([osaka_asset])
            .chain((0..assets.decorations.len()).map(|offset| assets.source_asset_count() + offset))
            .chain(catalog.bound_accessories().iter().filter_map(|accessory| assets.index_of(accessory.model)))
            .collect();
        let light_nodes = super::lights::light_nodes(assets, &pose, in_room)?;
        let producer_id = NEXT_SCENE_PRODUCER_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| current.checked_add(1))
            .map_err(|_| SceneError::Exhausted("prepared scene producer identity"))?;
        // Render constructor `00452d30` sets both owners to (1,1,1,1); the world tick replaces them before the
        // first draw (`AutonomousScene::set_time_of_day`).
        let time_of_day_vectors = [[1.0; 4]; 4];
        // The shop and the ending are never presented together: a frame holds the draws of the one that adds the most.
        let overlay_draws = shop
            .as_ref()
            .map_or(0, |shop| shop.work.draws.capacity())
            .max(ending.as_ref().map_or(0, |ending| ending.work.main.capacity() + ending.work.indicator.capacity()));
        let overlay_palette_rows = shop.as_ref().map_or(0, |shop| shop.work.palette_rows.capacity());
        let cache = PrepareCache::new(assets, &queue, cloths.len(), (overlay_draws, overlay_palette_rows));
        let fan = Fan::find(assets, &pose);
        Ok(Self {
            catalog,
            assets,
            producer_id,
            revision: 0,
            epoch: 0,
            pose,
            osaka_asset,
            mod_animations,
            prop_nodes: HashMap::new(),
            decor_roots,
            prop_roots,
            prop_players,
            speech: None,
            bound_accessories,
            actor_root,
            osaka_root,
            camera_chain,
            camera_tail,
            camera: CameraController::new(setup.camera_config, setup.camera_initial),
            previous_camera_candidate: None,
            current_camera: None,
            face_selector: None,
            appearance_textures: Vec::with_capacity(APPEARANCE_TEXTURES_HINT),
            cache,
            appearance_nodes: Vec::new(),
            has_update: false,
            queue,
            light_node,
            palette_scratch,
            secondary: None,
            hair_state: super::HairState {
                head,
                hair_nodes,
                hair,
                secondary_force: crate::physics::DEFAULT_FORCE,
                hair_override_at_consume: [false; 7],
                hair_head_world: math::IDENTITY,
                hair_rest_in_head,
                fk_memo: Vec::new(),
                strands: None,
                away: false,
                fan,
                winds: vec![Wind::CALM],
            },
            garments: super::GarmentState { cloths, cloth_parents, body: BodyEvent::Authoritative },
            overlays: super::Overlays { shop, ending, smoke_camera: None, pre_update_camera: None },
            gates: super::Gates { time_of_day_vectors, fade_gate_nodes, item_gate_nodes },
            fade: None,
            room_light: None,
            screen: None,
            shader_seconds: 0.0,
            light_nodes,
        })
    }
}
