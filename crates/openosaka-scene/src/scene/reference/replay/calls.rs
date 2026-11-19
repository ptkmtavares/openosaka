//! The measured call rows of `inputs.tsv` (pose, getters, hair, cameras, skin palettes, type-7 cloth): each row drives
//! the pose, hair, camera or cloth solver and is checked against what the row recorded.
use super::{
    CLOTH_TYPE7, CachedTarget, CameraMatrices, ClothFrame, ColliderParents, FACE_SELECTOR_COMPONENT, HAIR_ANCHORS,
    HAIR_NAMES, HAIR_OVERRIDES, HAIR_SUBSTEPS, Hair, SOURCE_EPSILON, SceneError, SceneState, TEXTURE_TARGET_TYPE,
    contract, math, parse_f32_word, parse_float_array, parse_value, resolve_pose_node, same_mat4_words, sequence_list,
    source_name_matches,
};

impl<'source> SceneState<'source> {
    pub(super) fn process_input(&mut self, row_index: usize) -> Result<(), SceneError> {
        let input = &self.inputs.calls[row_index];
        let fields = &input.fields;
        let context = format!("inputs.tsv sequence {}", input.sequence);
        if fields.len() < 2 || fields[1].parse::<u64>().ok() != Some(input.sequence) {
            return Err(contract(format!("{context}: malformed source callback row")));
        }
        if input.phase.is_none() {
            return Err(contract(format!("{context}: callback-order phase is missing")));
        }
        match input.kind.as_str() {
            "pose" if fields.len() == 4 => {
                let curve_name = fields[2].as_str();
                let query = parse_f32_word(&fields[3], &context)?;
                let mut found_curve = false;
                for animation in &self.animations {
                    let clip = &animation.clip;
                    for (curve_index, curve) in clip.curves().iter().enumerate() {
                        if curve.name() != curve_name {
                            continue;
                        }
                        found_curve = true;
                        let mut found_control = false;
                        for control in clip.controls().iter().filter(|control| control.curve == curve_index) {
                            found_control = true;
                            let value = curve
                                .sample(query)
                                .map_err(|error| contract(format!("{context} curve {curve_name}: {error}")))?;
                            match control.target {
                                CachedTarget::Scalar { node, component } => {
                                    self.pose.set_component(node, component, value).map_err(|error| {
                                        contract(format!("{context} control {}: {error}", control.name))
                                    })?
                                }
                                CachedTarget::RenderGate { node } => {
                                    self.pose.set_render_gate(node, value).map_err(|error| {
                                        contract(format!("{context} control {}: {error}", control.name))
                                    })?
                                }
                                CachedTarget::Unsupported {
                                    target: "osaka_face",
                                    target_type: TEXTURE_TARGET_TYPE,
                                    component: FACE_SELECTOR_COMPONENT,
                                } => self.face_selector = Some(value),
                                CachedTarget::Unsupported { target, target_type, component } => {
                                    return Err(contract(format!(
                                        "{context} control {} target {target} type {target_type} component {component}: required animation semantics are unsupported",
                                        control.name
                                    )));
                                }
                            }
                        }
                        if !found_control {
                            return Err(contract(format!(
                                "{context}: source curve {curve_name} has no target control"
                            )));
                        }
                    }
                }
                if !found_curve {
                    return Err(contract(format!("{context}: source HGA curve {curve_name:?} is missing")));
                }
                Ok(())
            }
            "getasset" if fields.len() == 6 => {
                let asset =
                    self.assets.assets.iter().position(|candidate| candidate.name == fields[2]).ok_or_else(|| {
                        contract(format!("{context}: exact HGM asset {:?} is not selected", fields[2]))
                    })?;
                let node = resolve_pose_node(self.assets, &self.pose, &fields[3], Some(asset))
                    .map_err(|error| contract(format!("{context}: {error}")))?;
                if fields[5] != "-" {
                    self.pose
                        .set_scalars(node, parse_float_array(&fields[5], &context)?)
                        .map_err(|error| contract(format!("{context} local owner scalars: {error}")))?;
                }
                let epoch: u64 = parse_value(&fields[4], &context)?;
                let global = self
                    .pose
                    .global_at(node, epoch)
                    .map_err(|error| contract(format!("{context} epoch {epoch}: {error}")))?;
                self.get_globals.insert(input.sequence, global);
                self.get_epochs.insert(input.sequence, epoch);
                self.latest_epoch = epoch;
                Ok(())
            }
            "get" if fields.len() == 7 => {
                let node_name = fields[2].as_str();
                let phase = input.phase.ok_or_else(|| contract(format!("{context}: source phase is missing")))?;
                let node = if let Some(&consumer_index) =
                    self.inputs.skin_consumer_by_sequence.get(&(input.sequence, phase))
                {
                    let consumer = &self.inputs.skin_consumers[consumer_index];
                    if !source_name_matches(node_name, &consumer.node) {
                        return Err(contract(format!(
                            "{context}: getter node {node_name:?} differs from exact skin consumer {:?}",
                            consumer.node
                        )));
                    }
                    self.skin_consumer_nodes[consumer_index]
                } else {
                    resolve_pose_node(self.assets, &self.pose, node_name, Some(self.osaka_asset))
                        .map_err(|error| contract(format!("{context}: {error}")))?
                };
                if fields[4] != "-" {
                    self.pose
                        .set_scalars(self.actor_root, parse_float_array(&fields[4], &context)?)
                        .map_err(|error| contract(format!("{context} actor root: {error}")))?;
                }
                if fields[5] != "-" {
                    let scale = parse_float_array::<3>(&fields[5], &context)?;
                    let mut scalars = self
                        .pose
                        .local_scalars(self.osaka_root)
                        .map_err(|error| contract(format!("{context} osakaRoot: {error}")))?;
                    scalars[6..9].copy_from_slice(&scale);
                    self.pose
                        .set_scalars(self.osaka_root, scalars)
                        .map_err(|error| contract(format!("{context} osakaRoot: {error}")))?;
                }
                if node_name == "maruKage" {
                    self.pose
                        .update_marukage_shadow(self.osaka_asset)
                        .map_err(|error| contract(format!("{context} shadow update: {error}")))?;
                }
                let epoch: u64 = parse_value(&fields[3], &context)?;
                let global = self
                    .pose
                    .global_at(node, epoch)
                    .map_err(|error| contract(format!("{context} epoch {epoch}: {error}")))?;
                self.get_globals.insert(input.sequence, global);
                self.get_epochs.insert(input.sequence, epoch);
                self.latest_epoch = epoch;
                if node_name == "head" {
                    self.hair_head = self
                        .pose
                        .fresh_actor_fk(node)
                        .map_err(|error| contract(format!("{context} head FK: {error}")))?;
                }
                if let Some(anchor_index) = HAIR_NAMES.iter().position(|name| *name == node_name)
                    && let Some(slot) = HAIR_ANCHORS.iter().position(|index| *index == anchor_index)
                {
                    let world = self
                        .pose
                        .fresh_actor_fk(node)
                        .map_err(|error| contract(format!("{context} hair anchor FK: {error}")))?;
                    self.hair_anchors[slot] = [world[12], world[13], world[14]];
                }
                if fields[6] == "1" {
                    if self.hair.is_some() {
                        return Err(contract(format!("{context}: duplicate source hair cold initialization")));
                    }
                    let mut initial = [[0.0; 3]; 16];
                    for (index, hair_node) in self.hair_nodes.iter().copied().enumerate() {
                        let world = self
                            .pose
                            .fresh_actor_fk(hair_node)
                            .map_err(|error| contract(format!("{context} hair cold FK[{index}]: {error}")))?;
                        initial[index] = [world[12], world[13], world[14]];
                    }
                    self.hair = Some(
                        Hair::new(initial, self.hair_rest)
                            .map_err(|error| contract(format!("{context} hair cold initialization: {error}")))?,
                    );
                    self.secondary_force = crate::secondary::DEFAULT_FORCE;
                }
                Ok(())
            }
            "integrate" if fields.len() == 2 => {
                let hair = self.hair.as_mut().ok_or_else(|| {
                    contract(format!("{context}: source hair cold initialization must precede integration"))
                })?;
                hair.integrate_step(self.hair_anchors, self.secondary_force);
                hair.constrain_pairs();
                self.hair_integrations += 1;
                if self.hair_integrations.is_multiple_of(HAIR_SUBSTEPS) {
                    self.hair_overrides = Some(
                        hair.overrides_at(hair.points(), &self.hair_head)
                            .map_err(|error| contract(format!("{context} hair overrides: {error}")))?,
                    );
                }
                Ok(())
            }
            "solved" if fields.len() == 2 => {
                if self.hair.is_none() {
                    return Err(contract(format!("{context}: solved hair output precedes initialization")));
                }
                Ok(())
            }
            "override" if fields.len() == 3 => {
                let index = HAIR_NAMES
                    .iter()
                    .position(|name| *name == fields[2])
                    .ok_or_else(|| contract(format!("{context}: unknown exact hair transform {:?}", fields[2])))?;
                let slot = HAIR_OVERRIDES.iter().position(|hair_index| *hair_index == index).ok_or_else(|| {
                    contract(format!("{context}: hair transform {:?} has no override slot", fields[2]))
                })?;
                let matrices = self.hair_overrides.as_ref().ok_or_else(|| {
                    contract(format!("{context}: source hair override requested before its fifth integration stage"))
                })?;
                self.pose
                    .set_local_override(self.hair_nodes[index], matrices[slot])
                    .map_err(|error| contract(format!("{context} transform {:?}: {error}", fields[2])))?;
                Ok(())
            }
            "camera" if fields.len() == 6 => {
                let eye = parse_float_array::<3>(&fields[2], &context)?;
                let target = parse_float_array::<3>(&fields[3], &context)?;
                let up = parse_float_array::<3>(&fields[4], &context)?;
                let mut local = math::inverse(&math::look_at_rh(eye, target, up, SOURCE_EPSILON))
                    .map_err(|error| contract(format!("{context} setter pose: {error}")))?;
                if fields[5] == "main" {
                    if input.sequence < self.inputs.camera_controllers[0].sequence {
                        let &(scalar, target) = self.camera_bootstraps.get(&input.sequence).ok_or_else(|| {
                            contract(format!(
                                "{context}: pre-controller setter requires explicit source bootstrap scalar/Target"
                            ))
                        })?;
                        self.camera.bootstrap(scalar, target);
                    }
                    self.camera.set().map_err(|error| contract(format!("{context} controller setter: {error}")))?;
                    let expected_local = self
                        .camera
                        .setter_local()
                        .map_err(|error| contract(format!("{context} controller setter: {error}")))?;
                    if !same_mat4_words(expected_local, &local) {
                        return Err(contract(format!(
                            "{context}: source Eye/Target/Up setter differs from generated camera controller pose"
                        )));
                    }
                    local = *expected_local;
                }
                self.camera_poses.insert(fields[5].clone(), local);
                Ok(())
            }
            "provider" if fields.len() == 4 => {
                let provider = fields[2].as_str();
                let phase = fields[3].as_str();
                if input.phase != Some(phase) {
                    return Err(contract(format!(
                        "{context}: provider phase {phase:?} differs from callback-order phase {:?}",
                        input.phase
                    )));
                }
                let local = self.camera_poses.get(provider).copied().ok_or_else(|| {
                    contract(format!("{context}: provider {provider:?} has no generated setter pose"))
                })?;
                let view = math::inverse(&math::multiply(&local, &math::identity()))
                    .map_err(|error| contract(format!("{context} provider view: {error}")))?;
                if provider == "main" {
                    let projection = self.current_projection.ok_or_else(|| {
                        contract(format!("{context}: main provider precedes generated scalar projection"))
                    })?;
                    let camera = CameraMatrices { projection, view };
                    let controller = self
                        .camera
                        .provider_matrices()
                        .map_err(|error| contract(format!("{context} controller provider: {error}")))?;
                    if !same_mat4_words(&controller.view, &camera.view)
                        || !same_mat4_words(&controller.projection, &camera.projection)
                    {
                        return Err(contract(format!(
                            "{context}: generated main provider differs from source camera controller"
                        )));
                    }
                    self.camera_providers.entry(phase.to_owned()).or_insert(camera);
                    if self.current_camera.is_none() {
                        self.current_camera = Some(camera);
                    }
                } else {
                    let projection = self.current_projection.unwrap_or_else(math::identity);
                    self.camera_providers.insert(format!("{phase}/{provider}"), CameraMatrices { projection, view });
                }
                Ok(())
            }
            "skin" if fields.len() == 4 => {
                if input.phase != Some(fields[3].as_str()) {
                    return Err(contract(format!(
                        "{context}: skin provider phase {:?} differs from callback-order phase {:?}",
                        fields[3], input.phase
                    )));
                }
                let phase = input.phase.ok_or_else(|| contract(format!("{context}: callback phase is missing")))?;
                let consumer_index =
                    *self.inputs.skin_consumer_by_sequence.get(&(input.sequence, phase)).ok_or_else(|| {
                        contract(format!(
                            "{context}: exact source draw consumer is missing from skin-consumer-inputs.tsv"
                        ))
                    })?;
                let consumer = &self.inputs.skin_consumers[consumer_index];
                if !source_name_matches(fields[2].as_str(), &consumer.node) {
                    return Err(contract(format!(
                        "{context}: source node {:?} differs from palette consumer {:?}",
                        fields[2], consumer.node
                    )));
                }
                let node = self.skin_consumer_nodes[consumer_index];
                let getter_epoch = *self.get_epochs.get(&input.sequence).ok_or_else(|| {
                    contract(format!(
                        "{context}: source getter epoch is missing (caller {}, parent serial {})",
                        consumer.caller_return, consumer.parent_serial_actual
                    ))
                })?;
                if getter_epoch != consumer.global_epoch {
                    return Err(contract(format!(
                        "{context}: measured global epoch {} differs from generated getter epoch {}",
                        consumer.global_epoch, getter_epoch
                    )));
                }
                let global = self
                    .get_globals
                    .get(&input.sequence)
                    .ok_or_else(|| contract(format!("{context}: exact source getter global is missing")))?;
                let camera = self.camera_providers.get(phase).ok_or_else(|| {
                    contract(format!("{context}: source view for phase {phase} has no frozen provider"))
                })?;
                let bind = *self.pose.bind(node).map_err(|error| contract(format!("{context} bind: {error}")))?;
                let source_matrix = math::multiply(&bind, &math::multiply(global, &camera.view));
                if self.skin_palette.insert((input.sequence, phase), source_matrix).is_some() {
                    return Err(contract(format!(
                        "{context}: source getter palette value was consumed more than once"
                    )));
                }
                Ok(())
            }
            "type7" if fields.len() == 4 => {
                let garment_asset = self
                    .assets
                    .assets
                    .iter()
                    .position(|asset| asset.name == "DYNAMICSCLOTHPINK")
                    .ok_or_else(|| contract(format!("{context}: selected garment HGM is missing")))?;
                let material = self.assets.assets[garment_asset]
                    .model
                    .materials
                    .iter()
                    .position(|material| material.source_type == CLOTH_TYPE7)
                    .ok_or_else(|| contract(format!("{context}: type-7 HGM material is missing")))?;
                let bone_slot = self.assets.assets[garment_asset].model.materials[material]
                    .bone_names
                    .iter()
                    .position(|name| *name == fields[2])
                    .ok_or_else(|| contract(format!("{context}: type-7 bone {:?} is missing", fields[2])))?;
                let binding = self.assets.assets[garment_asset].material_bones[material][bone_slot];
                let node = self
                    .pose
                    .node_for_transform(binding.asset, binding.transform)
                    .map_err(|error| contract(format!("{context} bone {:?}: {error}", fields[2])))?;
                let getter: u64 = parse_value(&fields[3], &context)?;
                let epoch = *self
                    .get_epochs
                    .get(&getter)
                    .ok_or_else(|| contract(format!("{context}: source getter sequence {getter} is missing")))?;
                let matrix = self
                    .pose
                    .dynamic_palette(node, epoch)
                    .map_err(|error| contract(format!("{context} palette: {error}")))?;
                self.type7_palettes.insert(input.sequence, matrix);
                if let Some((row, _, context)) = self.pending_cloth.take_if(|(_, last, _)| *last == input.sequence) {
                    self.commit_cloth(row, &context)?;
                }
                Ok(())
            }
            "cloth" if fields.len() == 6 => {
                let last_palette = parse_value(fields[4].rsplit(',').next().unwrap_or(""), &context)?;
                if self.type7_palettes.contains_key(&last_palette) {
                    self.commit_cloth(row_index, &context)
                } else {
                    if self.pending_cloth.is_some() {
                        return Err(contract(format!(
                            "{context}: nested outer cloth callback before recursive palettes completed"
                        )));
                    }
                    self.pending_cloth = Some((row_index, last_palette, context));
                    Ok(())
                }
            }
            other => Err(contract(format!(
                "{context}: unsupported or malformed source callback {other:?} with {} columns",
                fields.len()
            ))),
        }
    }

    fn commit_cloth(&mut self, row_index: usize, context: &str) -> Result<(), SceneError> {
        let fields = &self.inputs.calls[row_index].fields;
        let context_palettes = sequence_list(&fields[4], context)?;
        if context_palettes.len() != self.cloth_palette_scratch.len() {
            return Err(contract(format!(
                "{context}: type-7 palette product has {} entries, expected {} source material bones",
                context_palettes.len(),
                self.cloth_palette_scratch.len()
            )));
        }
        for (slot, sequence) in context_palettes.iter().copied().enumerate() {
            self.cloth_palette_scratch[slot] = *self
                .type7_palettes
                .get(&sequence)
                .ok_or_else(|| contract(format!("{context}: source type-7 palette sequence {sequence} is missing")))?;
        }
        let parents = sequence_list(&fields[5], context)?;
        if parents.len() != 3 {
            return Err(contract(format!(
                "{context}: source cloth requires three parent getter sequences, found {}",
                parents.len()
            )));
        }
        let parent_global = |sequence: u64| {
            self.get_globals
                .get(&sequence)
                .copied()
                .ok_or_else(|| contract(format!("{context}: source collider getter sequence {sequence} is missing")))
        };
        let collider_parents = ColliderParents {
            koshi: parent_global(parents[0])?,
            leg_l1: parent_global(parents[1])?,
            leg_r1: parent_global(parents[2])?,
        };
        let elapsed_word: u32 = parse_value(&fields[3], context)?;
        let elapsed_ms = f32::from_bits(elapsed_word);
        let cloth = self
            .cloth
            .as_mut()
            .ok_or_else(|| contract(format!("{context}: required source type-7 cloth solver is unavailable")))?;
        cloth
            .update(
                ClothFrame { palettes: &self.cloth_palette_scratch, parents: collider_parents, elapsed_ms },
                &mut self.secondary_force,
            )
            .map_err(|error| contract(format!("{context} type-7 update: {error}")))?;
        self.cloth_updated = true;
        Ok(())
    }
}
