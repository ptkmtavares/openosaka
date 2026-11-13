use super::*;

/// Replays the source callbacks up to `phase` (`marker`, then `reference`) and returns that phase's scene; phases only move forward and `inputs` must be the fixture `state` was built from.
pub fn prepare_reference<'state, 'source>(
    state: &'state mut SceneState<'source>,
    inputs: &ReferenceInputs,
    phase: &str,
) -> Result<&'state PreparedScene<'source, 'source>, SceneError> {
    if !core::ptr::eq(state.inputs, inputs) {
        return Err(SceneError("prepare_reference inputs differ from the SceneState source fixture".into()));
    }
    if !matches!(phase, "marker" | "reference") {
        return Err(SceneError(format!("prepare_reference: unsupported source phase {phase:?}")));
    }
    let requested_index = if phase == "marker" { 0 } else { 1 };
    if state.phase_index > requested_index {
        return Err(SceneError(format!("prepare_reference: source phase {phase} was already passed or prepared")));
    }
    while state.phase_index <= requested_index {
        let active_phase = if state.phase_index == 0 { "marker" } else { "reference" };
        state.begin_phase();
        state.process_phase(active_phase)?;
        state.secondary_force = crate::secondary::DEFAULT_FORCE;
        if active_phase == phase {
            let prepared = state.build_prepared_scene(active_phase)?;
            state.prepared_scenes.push(prepared);
        }
        state.phase_index += 1;
    }
    state.prepared_scene()
}

fn camera_mode_word(mode: CameraMode) -> u32 {
    match mode {
        CameraMode::Manual => 0,
        CameraMode::Automatic => 1,
        CameraMode::Initial => u32::MAX,
    }
}

fn camera_fsm_word(fsm: CameraFsm) -> u32 {
    match fsm {
        CameraFsm::Track => 0,
        CameraFsm::Wait => 1,
        CameraFsm::Overlook => 2,
    }
}

fn same_f32_words(left: f32, right: f32) -> bool {
    left.to_bits() == right.to_bits()
}

pub(super) fn same_vec3_words(left: Vec3, right: Vec3) -> bool {
    left.iter().zip(right).all(|(left, right)| same_f32_words(*left, right))
}

fn same_vec4_words(left: [f32; 4], right: [f32; 4]) -> bool {
    left.iter().zip(right).all(|(left, right)| same_f32_words(*left, right))
}

fn same_mat4_words(left: &Mat4, right: &Mat4) -> bool {
    left.iter().zip(right).all(|(left, right)| left.to_bits() == right.to_bits())
}

impl<'source> SceneState<'source> {
    fn begin_phase(&mut self) {
        self.phase_queues.clear();
        self.phase_lights.clear();
        self.skin_palette.clear();
        // Source camera setters persist until the next same-transform setter, across phases.
        self.current_projection = None;
        self.current_camera = None;
        self.current_ambient = None;
    }

    fn process_phase(&mut self, phase: &'static str) -> Result<(), SceneError> {
        let start = self.callback_cursor;
        while let Some(callback) = self.inputs.callback_order.get(self.callback_cursor).copied() {
            if callback.phase != phase {
                break;
            }
            self.process_callback(callback)?;
            self.callback_cursor += 1;
        }
        if self.callback_cursor == start {
            return Err(SceneError(format!("callback-order.tsv: missing source phase {phase}")));
        }
        Ok(())
    }
}

impl<'source> SceneState<'source> {
    fn process_callback(&mut self, callback: CallbackInput) -> Result<(), SceneError> {
        let row_index = callback.table_row - 1;
        match callback.kind {
            CallbackKind::Input => {
                self.process_input(row_index)?;
                let finished = self.pending_queue.take_if(|(queue_index, _, _, _)| {
                    self.inputs.calls[row_index].sequence == self.inputs.queue[*queue_index].world_getter_sequence
                });
                if let Some((queue_index, asset_index, mesh_index, camera)) = finished {
                    let input = &self.inputs.queue[queue_index];
                    let world = *self.get_globals.get(&input.world_getter_sequence).ok_or_else(|| {
                        SceneError(format!(
                            "queue-inputs sequence {}: nested getter {} did not produce native G",
                            input.sequence, input.world_getter_sequence
                        ))
                    })?;
                    if self.get_epochs.get(&input.world_getter_sequence) != Some(&input.epoch) {
                        return Err(SceneError(format!(
                            "queue-inputs sequence {}: nested getter epoch differs",
                            input.sequence
                        )));
                    }
                    let signed_depth = math::transform_position([world[12], world[13], world[14]], &camera.view)[2];
                    if !signed_depth.is_finite() {
                        return Err(SceneError(format!(
                            "queue-inputs sequence {}: generated view depth is not finite",
                            input.sequence
                        )));
                    }
                    self.phase_queues.push(QueuedSceneEntry {
                        queue_index,
                        asset_index,
                        mesh_index,
                        world,
                        camera,
                        signed_depth,
                    });
                }
                Ok(())
            }
            CallbackKind::Queue => {
                let input = &self.inputs.queue[row_index];
                if input.camera_index != 0 {
                    return Err(SceneError(format!(
                        "queue-inputs sequence {}: camera index {} has no qualified source provider mapping",
                        input.sequence, input.camera_index
                    )));
                }
                let camera = self.camera_providers.get(input.phase).copied().ok_or_else(|| {
                    SceneError(format!(
                        "queue-inputs sequence {}: frozen main provider for phase {} is missing",
                        input.sequence, input.phase
                    ))
                })?;
                let (asset_index, mesh_index) =
                    resolve_mesh_asset(self.assets, &self.pose, &input.source_mesh, &input.source_transform)
                        .map_err(|error| SceneError(format!("queue-inputs sequence {}: {error}", input.sequence)))?;
                let node = resolve_pose_node(self.assets, &self.pose, &input.source_transform, Some(asset_index))
                    .map_err(|error| SceneError(format!("queue-inputs sequence {}: {error}", input.sequence)))?;
                // The measured queue callback must be reachable through the SDK's
                // property13 hierarchy gate; never silently drop an ordered draw.
                if !self.pose.render_enabled(node)? {
                    return Err(SceneError(format!(
                        "queue-inputs sequence {}: source mesh {} is beneath a disabled transform traversal gate",
                        input.sequence, input.source_mesh
                    )));
                }
                // Source 470f9b consumes G after the outer enqueue entry.
                // Retain its camera now, commit only the exact generated nested getter.
                if self.pending_queue.is_some() {
                    return Err(SceneError(format!(
                        "queue-inputs sequence {}: previous nested world getter is incomplete",
                        input.sequence
                    )));
                }
                self.pending_queue = Some((row_index, asset_index, mesh_index, camera));
                Ok(())
            }
            CallbackKind::Material | CallbackKind::Uv => Ok(()),
            CallbackKind::Ambient => {
                let ambient = self.inputs.lights[row_index].ambient;
                if self.current_ambient.is_some_and(|previous| {
                    previous.iter().zip(ambient).any(|(left, right)| !same_f32_words(*left, right))
                }) {
                    return Err(SceneError(format!(
                        "ambient callback sequence {}: per-phase varying ambient values have no qualified per-draw association",
                        callback.sequence
                    )));
                }
                self.current_ambient = Some(ambient);
                Ok(())
            }
            CallbackKind::Light => {
                let input = &self.inputs.lights[row_index];
                let osaka = self.osaka_asset;
                let node =
                    resolve_pose_node(self.assets, &self.pose, &input.transform, Some(osaka)).map_err(|error| {
                        SceneError(format!(
                            "light callback sequence {} transform {:?}: {error}",
                            callback.sequence, input.transform
                        ))
                    })?;
                let world = self.pose.global_at(node, self.latest_epoch).map_err(|error| {
                    SceneError(format!(
                        "light callback sequence {} transform {:?}: {error}",
                        callback.sequence, input.transform
                    ))
                })?;
                let camera = self.current_camera.ok_or_else(|| {
                    SceneError(format!(
                        "light callback sequence {}: generated main camera provider is unavailable",
                        callback.sequence
                    ))
                })?;
                let world_position = [world[12], world[13], world[14]];
                let view_position = math::transform_point4(world_position, &camera.view);
                self.phase_lights.push(PreparedLight {
                    sequence: callback.sequence,
                    source_transform_name: &input.transform,
                    rgba: input.point,
                    world_position: [world_position[0], world_position[1], world_position[2], 1.0],
                    view_position,
                });
                Ok(())
            }
            CallbackKind::CameraController => {
                let input = &self.inputs.camera_controllers[row_index];
                if input.enabled != 1 || input.forced != 0 {
                    return Err(SceneError(format!(
                        "camera-controller-inputs sequence {} outer {}: measured enabled/forced modes are {}/{}, expected 1/0",
                        input.sequence, input.outer, input.enabled, input.forced
                    )));
                }
                if input.timeout.to_bits() != self.camera_config.wheel_timeout.to_bits() {
                    return Err(SceneError(format!(
                        "camera-controller-inputs sequence {}: timeout differs from source camera owner",
                        input.sequence
                    )));
                }
                let state = self.camera.state();
                if !same_f32_words(state.scalar, input.scalar)
                    || !same_f32_words(state.timer, input.timer)
                    || !same_vec3_words(state.target, input.target)
                    || !same_vec3_words(state.mean, input.mean)
                    || !same_vec3_words(state.previous_mean, input.previous_mean)
                    || camera_mode_word(state.mode) != input.mode
                    || camera_fsm_word(state.fsm) != input.fsm
                {
                    return Err(SceneError(format!(
                        "camera-controller-inputs sequence {} return {} outer {}: source before-state does not match ordered controller state",
                        input.sequence, input.return_sequence, input.outer
                    )));
                }
                let update = self.camera_updates.get(self.camera_update_index).ok_or_else(|| {
                    SceneError(format!(
                        "camera-controller-inputs sequence {}: source update {} is missing",
                        input.sequence, self.camera_update_index
                    ))
                })?;
                if update.index != self.camera_update_index
                    || input.axis != update.axis
                    || !same_f32_words(input.dt, update.dt)
                {
                    return Err(SceneError(format!(
                        "camera-controller-inputs sequence {} return {}: axis2/dt differs from same-launch source update {}",
                        input.sequence, input.return_sequence, update.index
                    )));
                }
                self.camera
                    .update(
                        update.dt,
                        CameraInput { wheel: update.axis, ..CameraInput::default() },
                        update.candidate.as_slice(),
                    )
                    .map_err(|error| {
                        SceneError(format!("camera-controller-inputs sequence {}: {error}", input.sequence))
                    })?;
                self.camera_update_index += 1;
                Ok(())
            }
            CallbackKind::Projection => {
                let input = &self.inputs.projections[row_index];
                let state = self.camera.state();
                let fov_factor = f32::from_bits(input.scalars[0].word);
                // 409e45 uses owner fields; 409d57 uses explicit aspect/near/far
                // arguments without writing those owner fields (409d30..409d57).
                let values = match input.caller_return.as_str() {
                    "0x409e45" => [input.scalars[1].word, input.scalars[2].word, input.scalars[3].word],
                    "0x409d57" => [input.arguments[1], input.arguments[2], input.arguments[3]],
                    _ => {
                        return Err(SceneError(format!(
                            "projection-inputs sequence {}: unsupported source caller {}",
                            input.sequence, input.caller_return
                        )));
                    }
                };
                let [aspect, near, far] = values.map(f32::from_bits);
                let fov = state.scalar * fov_factor;
                if [fov.to_bits(), values[0], values[1], values[2]] != input.arguments {
                    return Err(SceneError(format!(
                        "projection-inputs sequence {} camera {:?} caller {}: generated scalar arguments differ from source function boundary",
                        input.sequence, input.camera_object, input.caller_return
                    )));
                }
                self.current_projection =
                    Some(self.camera.project(fov_factor, aspect, near, far).map_err(|error| {
                        SceneError(format!("projection-inputs sequence {}: {error}", input.sequence))
                    })?);
                Ok(())
            }
            CallbackKind::Clear => Ok(()),
        }
    }

    fn process_input(&mut self, row_index: usize) -> Result<(), SceneError> {
        let input = &self.inputs.calls[row_index];
        let fields = &input.fields;
        let context = format!("inputs.tsv sequence {}", input.sequence);
        if fields.len() < 2 || fields[1].parse::<u64>().ok() != Some(input.sequence) {
            return Err(SceneError(format!("{context}: malformed source callback row")));
        }
        if input.phase.is_none() {
            return Err(SceneError(format!("{context}: callback-order phase is missing")));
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
                                .map_err(|error| SceneError(format!("{context} curve {curve_name}: {error}")))?;
                            match control.target {
                                CachedTarget::Scalar { node, component } => {
                                    self.pose.set_component(node, component, value).map_err(|error| {
                                        SceneError(format!("{context} control {}: {error}", control.name))
                                    })?
                                }
                                CachedTarget::RenderGate { node } => {
                                    self.pose.set_render_gate(node, value).map_err(|error| {
                                        SceneError(format!("{context} control {}: {error}", control.name))
                                    })?
                                }
                                CachedTarget::Unsupported {
                                    target: "osaka_face",
                                    target_type: TEXTURE_TARGET_TYPE,
                                    component: FACE_SELECTOR_COMPONENT,
                                } => self.face_selector = Some(value),
                                CachedTarget::Unsupported { target, target_type, component } => {
                                    return Err(SceneError(format!(
                                        "{context} control {} target {target} type {target_type} component {component}: required animation semantics are unsupported",
                                        control.name
                                    )));
                                }
                            }
                        }
                        if !found_control {
                            return Err(SceneError(format!(
                                "{context}: source curve {curve_name} has no target control"
                            )));
                        }
                    }
                }
                if !found_curve {
                    return Err(SceneError(format!("{context}: source HGA curve {curve_name:?} is missing")));
                }
                Ok(())
            }
            "getasset" if fields.len() == 6 => {
                let asset =
                    self.assets.assets.iter().position(|candidate| candidate.name == fields[2]).ok_or_else(|| {
                        SceneError(format!("{context}: exact HGM asset {:?} is not selected", fields[2]))
                    })?;
                let node = resolve_pose_node(self.assets, &self.pose, &fields[3], Some(asset))
                    .map_err(|error| SceneError(format!("{context}: {error}")))?;
                if fields[5] != "-" {
                    self.pose
                        .set_scalars(node, parse_float_array(&fields[5], &context)?)
                        .map_err(|error| SceneError(format!("{context} local owner scalars: {error}")))?;
                }
                let epoch: u64 = parse_value(&fields[4], &context)?;
                let global = self
                    .pose
                    .global_at(node, epoch)
                    .map_err(|error| SceneError(format!("{context} epoch {epoch}: {error}")))?;
                self.get_globals.insert(input.sequence, global);
                self.get_epochs.insert(input.sequence, epoch);
                self.latest_epoch = epoch;
                Ok(())
            }
            "get" if fields.len() == 7 => {
                let node_name = fields[2].as_str();
                let phase = input.phase.ok_or_else(|| SceneError(format!("{context}: source phase is missing")))?;
                let node = if let Some(&consumer_index) =
                    self.inputs.skin_consumer_by_sequence.get(&(input.sequence, phase))
                {
                    let consumer = &self.inputs.skin_consumers[consumer_index];
                    if !source_name_matches(node_name, &consumer.node) {
                        return Err(SceneError(format!(
                            "{context}: getter node {node_name:?} differs from exact skin consumer {:?}",
                            consumer.node
                        )));
                    }
                    self.skin_consumer_nodes[consumer_index]
                } else {
                    resolve_pose_node(self.assets, &self.pose, node_name, Some(self.osaka_asset))
                        .map_err(|error| SceneError(format!("{context}: {error}")))?
                };
                if fields[4] != "-" {
                    self.pose
                        .set_scalars(self.actor_root, parse_float_array(&fields[4], &context)?)
                        .map_err(|error| SceneError(format!("{context} actor root: {error}")))?;
                }
                if fields[5] != "-" {
                    let scale = parse_float_array::<3>(&fields[5], &context)?;
                    let mut scalars = self
                        .pose
                        .local_scalars(self.osaka_root)
                        .map_err(|error| SceneError(format!("{context} osakaRoot: {error}")))?;
                    scalars[6..9].copy_from_slice(&scale);
                    self.pose
                        .set_scalars(self.osaka_root, scalars)
                        .map_err(|error| SceneError(format!("{context} osakaRoot: {error}")))?;
                }
                if node_name == "maruKage" {
                    self.pose
                        .update_marukage_shadow(self.osaka_asset)
                        .map_err(|error| SceneError(format!("{context} shadow update: {error}")))?;
                }
                let epoch: u64 = parse_value(&fields[3], &context)?;
                let global = self
                    .pose
                    .global_at(node, epoch)
                    .map_err(|error| SceneError(format!("{context} epoch {epoch}: {error}")))?;
                self.get_globals.insert(input.sequence, global);
                self.get_epochs.insert(input.sequence, epoch);
                self.latest_epoch = epoch;
                if node_name == "head" {
                    self.hair_head = self
                        .pose
                        .fresh_actor_fk(node)
                        .map_err(|error| SceneError(format!("{context} head FK: {error}")))?;
                }
                if let Some(anchor_index) = HAIR_NAMES.iter().position(|name| *name == node_name)
                    && let Some(slot) = HAIR_ANCHORS.iter().position(|index| *index == anchor_index)
                {
                    let world = self
                        .pose
                        .fresh_actor_fk(node)
                        .map_err(|error| SceneError(format!("{context} hair anchor FK: {error}")))?;
                    self.hair_anchors[slot] = [world[12], world[13], world[14]];
                }
                if fields[6] == "1" {
                    if self.hair.is_some() {
                        return Err(SceneError(format!("{context}: duplicate source hair cold initialization")));
                    }
                    let mut initial = [[0.0; 3]; 16];
                    for (index, hair_node) in self.hair_nodes.iter().copied().enumerate() {
                        let world = self
                            .pose
                            .fresh_actor_fk(hair_node)
                            .map_err(|error| SceneError(format!("{context} hair cold FK[{index}]: {error}")))?;
                        initial[index] = [world[12], world[13], world[14]];
                    }
                    self.hair = Some(
                        Hair::new(initial, self.hair_rest)
                            .map_err(|error| SceneError(format!("{context} hair cold initialization: {error}")))?,
                    );
                    self.secondary_force = crate::secondary::DEFAULT_FORCE;
                }
                Ok(())
            }
            "integrate" if fields.len() == 2 => {
                let hair = self.hair.as_mut().ok_or_else(|| {
                    SceneError(format!("{context}: source hair cold initialization must precede integration"))
                })?;
                hair.integrate_step(self.hair_anchors, self.secondary_force);
                hair.constrain_pairs();
                self.hair_integrations += 1;
                if self.hair_integrations.is_multiple_of(HAIR_SUBSTEPS) {
                    self.hair_overrides = Some(
                        hair.overrides_at(hair.points(), &self.hair_head)
                            .map_err(|error| SceneError(format!("{context} hair overrides: {error}")))?,
                    );
                }
                Ok(())
            }
            "solved" if fields.len() == 2 => {
                if self.hair.is_none() {
                    return Err(SceneError(format!("{context}: solved hair output precedes initialization")));
                }
                Ok(())
            }
            "override" if fields.len() == 3 => {
                let index = HAIR_NAMES
                    .iter()
                    .position(|name| *name == fields[2])
                    .ok_or_else(|| SceneError(format!("{context}: unknown exact hair transform {:?}", fields[2])))?;
                let slot = HAIR_OVERRIDES.iter().position(|hair_index| *hair_index == index).ok_or_else(|| {
                    SceneError(format!("{context}: hair transform {:?} has no override slot", fields[2]))
                })?;
                let matrices = self.hair_overrides.as_ref().ok_or_else(|| {
                    SceneError(format!("{context}: source hair override requested before its fifth integration stage"))
                })?;
                self.pose
                    .set_local_override(self.hair_nodes[index], matrices[slot])
                    .map_err(|error| SceneError(format!("{context} transform {:?}: {error}", fields[2])))?;
                Ok(())
            }
            "camera" if fields.len() == 6 => {
                let eye = parse_float_array::<3>(&fields[2], &context)?;
                let target = parse_float_array::<3>(&fields[3], &context)?;
                let up = parse_float_array::<3>(&fields[4], &context)?;
                let mut local = math::inverse(&math::look_at_rh(eye, target, up, SOURCE_EPSILON))
                    .map_err(|error| SceneError(format!("{context} setter pose: {error}")))?;
                if fields[5] == "main" {
                    if input.sequence < self.inputs.camera_controllers[0].sequence {
                        let &(scalar, target) = self.camera_bootstraps.get(&input.sequence).ok_or_else(|| {
                            SceneError(format!(
                                "{context}: pre-controller setter requires explicit source bootstrap scalar/Target"
                            ))
                        })?;
                        self.camera.bootstrap(scalar, target);
                    }
                    self.camera.set().map_err(|error| SceneError(format!("{context} controller setter: {error}")))?;
                    let expected_local = self
                        .camera
                        .setter_local()
                        .map_err(|error| SceneError(format!("{context} controller setter: {error}")))?;
                    if !same_mat4_words(expected_local, &local) {
                        return Err(SceneError(format!(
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
                    return Err(SceneError(format!(
                        "{context}: provider phase {phase:?} differs from callback-order phase {:?}",
                        input.phase
                    )));
                }
                let local = self.camera_poses.get(provider).copied().ok_or_else(|| {
                    SceneError(format!("{context}: provider {provider:?} has no generated setter pose"))
                })?;
                let view = math::inverse(&math::multiply(&local, &math::identity()))
                    .map_err(|error| SceneError(format!("{context} provider view: {error}")))?;
                if provider == "main" {
                    let projection = self.current_projection.ok_or_else(|| {
                        SceneError(format!("{context}: main provider precedes generated scalar projection"))
                    })?;
                    let camera = CameraMatrices { projection, view };
                    let controller = self
                        .camera
                        .provider_matrices()
                        .map_err(|error| SceneError(format!("{context} controller provider: {error}")))?;
                    if !same_mat4_words(&controller.view, &camera.view)
                        || !same_mat4_words(&controller.projection, &camera.projection)
                    {
                        return Err(SceneError(format!(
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
                    return Err(SceneError(format!(
                        "{context}: skin provider phase {:?} differs from callback-order phase {:?}",
                        fields[3], input.phase
                    )));
                }
                let phase = input.phase.ok_or_else(|| SceneError(format!("{context}: callback phase is missing")))?;
                let consumer_index =
                    *self.inputs.skin_consumer_by_sequence.get(&(input.sequence, phase)).ok_or_else(|| {
                        SceneError(format!(
                            "{context}: exact source draw consumer is missing from skin-consumer-inputs.tsv"
                        ))
                    })?;
                let consumer = &self.inputs.skin_consumers[consumer_index];
                if !source_name_matches(fields[2].as_str(), &consumer.node) {
                    return Err(SceneError(format!(
                        "{context}: source node {:?} differs from palette consumer {:?}",
                        fields[2], consumer.node
                    )));
                }
                let node = self.skin_consumer_nodes[consumer_index];
                let getter_epoch = *self.get_epochs.get(&input.sequence).ok_or_else(|| {
                    SceneError(format!(
                        "{context}: source getter epoch is missing (caller {}, parent serial {})",
                        consumer.caller_return, consumer.parent_serial_actual
                    ))
                })?;
                if getter_epoch != consumer.global_epoch {
                    return Err(SceneError(format!(
                        "{context}: measured global epoch {} differs from generated getter epoch {}",
                        consumer.global_epoch, getter_epoch
                    )));
                }
                let global = self
                    .get_globals
                    .get(&input.sequence)
                    .ok_or_else(|| SceneError(format!("{context}: exact source getter global is missing")))?;
                let camera = self.camera_providers.get(phase).ok_or_else(|| {
                    SceneError(format!("{context}: source view for phase {phase} has no frozen provider"))
                })?;
                let bind = *self.pose.bind(node).map_err(|error| SceneError(format!("{context} bind: {error}")))?;
                let source_matrix = math::multiply(&bind, &math::multiply(global, &camera.view));
                if self.skin_palette.insert((input.sequence, phase), source_matrix).is_some() {
                    return Err(SceneError(format!(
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
                    .ok_or_else(|| SceneError(format!("{context}: selected garment HGM is missing")))?;
                let material = self.assets.assets[garment_asset]
                    .model
                    .materials
                    .iter()
                    .position(|material| material.source_type == CLOTH_TYPE7)
                    .ok_or_else(|| SceneError(format!("{context}: type-7 HGM material is missing")))?;
                let bone_slot = self.assets.assets[garment_asset].model.materials[material]
                    .bone_names
                    .iter()
                    .position(|name| *name == fields[2])
                    .ok_or_else(|| SceneError(format!("{context}: type-7 bone {:?} is missing", fields[2])))?;
                let binding = self.assets.assets[garment_asset].material_bones[material][bone_slot];
                let node = self
                    .pose
                    .node_for_transform(binding.asset, binding.transform)
                    .map_err(|error| SceneError(format!("{context} bone {:?}: {error}", fields[2])))?;
                let getter: u64 = parse_value(&fields[3], &context)?;
                let epoch = *self
                    .get_epochs
                    .get(&getter)
                    .ok_or_else(|| SceneError(format!("{context}: source getter sequence {getter} is missing")))?;
                let matrix = self
                    .pose
                    .dynamic_palette(node, epoch)
                    .map_err(|error| SceneError(format!("{context} palette: {error}")))?;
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
                        return Err(SceneError(format!(
                            "{context}: nested outer cloth callback before recursive palettes completed"
                        )));
                    }
                    self.pending_cloth = Some((row_index, last_palette, context));
                    Ok(())
                }
            }
            other => Err(SceneError(format!(
                "{context}: unsupported or malformed source callback {other:?} with {} columns",
                fields.len()
            ))),
        }
    }

    fn commit_cloth(&mut self, row_index: usize, context: &str) -> Result<(), SceneError> {
        let fields = &self.inputs.calls[row_index].fields;
        let context_palettes = sequence_list(&fields[4], context)?;
        if context_palettes.len() != self.cloth_palette_scratch.len() {
            return Err(SceneError(format!(
                "{context}: type-7 palette product has {} entries, expected {} source material bones",
                context_palettes.len(),
                self.cloth_palette_scratch.len()
            )));
        }
        for (slot, sequence) in context_palettes.iter().copied().enumerate() {
            self.cloth_palette_scratch[slot] = *self.type7_palettes.get(&sequence).ok_or_else(|| {
                SceneError(format!("{context}: source type-7 palette sequence {sequence} is missing"))
            })?;
        }
        let parents = sequence_list(&fields[5], context)?;
        if parents.len() != 3 {
            return Err(SceneError(format!(
                "{context}: source cloth requires three parent getter sequences, found {}",
                parents.len()
            )));
        }
        let parent_global = |sequence: u64| {
            self.get_globals
                .get(&sequence)
                .copied()
                .ok_or_else(|| SceneError(format!("{context}: source collider getter sequence {sequence} is missing")))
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
            .ok_or_else(|| SceneError(format!("{context}: required source type-7 cloth solver is unavailable")))?;
        cloth
            .update(
                ClothFrame { palettes: &self.cloth_palette_scratch, parents: collider_parents, elapsed_ms },
                &mut self.secondary_force,
            )
            .map_err(|error| SceneError(format!("{context} type-7 update: {error}")))?;
        self.cloth_updated = true;
        Ok(())
    }
}

impl<'source> SceneState<'source> {
    fn build_prepared_scene(&mut self, phase: &'static str) -> Result<PreparedScene<'source, 'source>, SceneError> {
        if let Some((row, _, _)) = self.pending_cloth.as_ref() {
            return Err(SceneError(format!(
                "phase {phase}: outer cloth callback {} has incomplete recursive palette inputs",
                self.inputs.calls[*row].sequence
            )));
        }
        if let Some((queue_index, _, _, _)) = self.pending_queue.as_ref() {
            return Err(SceneError(format!(
                "phase {phase}: queue {} has an incomplete nested world getter",
                self.inputs.queue[*queue_index].sequence
            )));
        }
        if self.phase_queues.is_empty() {
            return Err(SceneError(format!("phase {phase}: source render queue is empty")));
        }
        let camera = self.phase_queues[0].camera;
        if self.phase_queues.iter().any(|queued| queued.camera != camera) {
            return Err(SceneError(format!("phase {phase}: queued source draws consume different camera snapshots")));
        }
        let view_projection = math::multiply(&camera.view, &camera.projection);
        let ambient = self
            .current_ambient
            .ok_or_else(|| SceneError(format!("phase {phase}: source ambient callback is missing")))?;
        let phase_light = *self
            .phase_lights
            .first()
            .ok_or_else(|| SceneError(format!("phase {phase}: source point-light callback is missing")))?;
        for light in self.phase_lights.iter().skip(1) {
            if light.source_transform_name != phase_light.source_transform_name
                || !same_vec4_words(light.rgba, phase_light.rgba)
                || !same_vec4_words(light.world_position, phase_light.world_position)
                || !same_vec4_words(light.view_position, phase_light.view_position)
            {
                return Err(SceneError(format!(
                    "phase {phase} light callback sequence {}: varying per-draw light inputs lack an exact draw association",
                    light.sequence
                )));
            }
        }
        let mut draws = Vec::with_capacity(self.phase_queues.len() * DRAWS_PER_QUEUED_HINT);
        let mut palette_rows = Vec::with_capacity(self.phase_queues.len() * PALETTE_ROWS_PER_QUEUED_HINT);
        for queued in self.phase_queues.iter().copied() {
            let queue_input = &self.inputs.queue[queued.queue_index];
            let asset_index = queued.asset_index;
            let mesh_index = queued.mesh_index;
            let asset = &self.assets.assets[asset_index];
            let mesh = &asset.model.meshes[mesh_index];
            let material_rows = self.inputs.queue_materials.get(queued.queue_index).ok_or_else(|| {
                SceneError(format!(
                    "queue-inputs sequence {}: exact callback-order material span is missing",
                    queue_input.sequence
                ))
            })?;
            let submesh_indices = self.queue_submeshes.get(queued.queue_index).ok_or_else(|| {
                SceneError(format!("queue-inputs sequence {}: exact HGM submesh join is missing", queue_input.sequence))
            })?;
            if material_rows.len() != submesh_indices.len() {
                return Err(SceneError(format!(
                    "queue-inputs sequence {} mesh {:?}: {} source material spans have {} exact HGM joins",
                    queue_input.sequence,
                    mesh.name,
                    material_rows.len(),
                    submesh_indices.len()
                )));
            }
            let mut cached_object_light = None;
            for (material_ordinal, &submesh_index) in submesh_indices.iter().enumerate() {
                let submesh = mesh.submeshes.get(submesh_index).ok_or_else(|| {
                    SceneError(format!(
                        "queue-inputs sequence {}: HGM submesh {} is missing",
                        queue_input.sequence, submesh_index
                    ))
                })?;
                let geometry = &asset.model.geometries[submesh.geometry_index];
                let material = &asset.model.materials[submesh.material_index];
                let material_input_index = material_rows[material_ordinal];
                let material_input = &self.inputs.materials[material_input_index];
                if material_input.phase != phase
                    || !source_name_matches(&material_input.source_material, &material.name)
                    || !source_name_matches(&material_input.source_geometry, &geometry.name)
                {
                    return Err(SceneError(format!(
                        "queue-inputs sequence {} submesh {}: callback-order material {}/{} does not exactly match HGM {}/{}",
                        queue_input.sequence,
                        submesh_index,
                        material_input.source_material,
                        material_input.source_geometry,
                        material.name,
                        geometry.name
                    )));
                }
                if self.phase_material_used[material_input_index] {
                    return Err(SceneError(format!(
                        "material-inputs sequence {} is consumed by multiple queued HGM submeshes",
                        material_input.sequence
                    )));
                }
                let pass = if material_input.flags.iter().all(|flag| *flag == 0) {
                    QueuePass::Primary
                } else {
                    QueuePass::Secondary
                };
                let bucket = depth_bucket(queued.signed_depth, queue_input.far, queue_input.bucket_count, pass)
                    .map_err(|error| SceneError(format!("queue-inputs sequence {}: {error}", queue_input.sequence)))?;
                let shader_family = shader_family(geometry, material).map_err(|error| {
                    SceneError(format!(
                        "queue-inputs sequence {} submesh {}: {error}",
                        queue_input.sequence, submesh_index
                    ))
                })?;
                let (texture_resource_name, texture_frame, texture_frame_id, uv_rows) = self.prepared_texture(
                    asset_index,
                    submesh.material_index,
                    shader_family,
                    phase,
                    queue_input.sequence,
                )?;
                // Preserve the source float32 call grouping: (W*V)*P, not W*(V*P).
                let matrix = match shader_family {
                    ShaderFamily::Room | ShaderFamily::Static => {
                        let world_view = math::multiply(&queued.world, &queued.camera.view);
                        math::multiply(&world_view, &queued.camera.projection)
                    }
                    ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat => {
                        return Err(SceneError("queued room draws cannot select an overlay shader family".into()));
                    }
                    ShaderFamily::Dynamic => view_projection,
                    ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2 => queued.camera.projection,
                };
                let palette_start = palette_rows.len();
                if matches!(shader_family, ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2) {
                    let material_bones = &asset.material_bones[submesh.material_index];
                    if material_bones.len() > self.palette_scratch.len() {
                        return Err(SceneError(format!(
                            "{}/{}: source skin palette of {} bones exceeds preallocated scratch {}",
                            asset.name,
                            material.name,
                            material_bones.len(),
                            self.palette_scratch.len()
                        )));
                    }
                    let consumer_rows = self.inputs.skin_consumers_by_draw
                        .get(&(queue_input.sequence, material_input.sequence, phase))
                        .ok_or_else(|| SceneError(format!(
                            "queue-inputs sequence {} material {} {}/{}: exact ordered palette consumers are missing",
                            queue_input.sequence, material_input.sequence, asset.name, material.name)))?;
                    if consumer_rows.len() != material_bones.len() {
                        return Err(SceneError(format!(
                            "queue-inputs sequence {} material {} {}/{}: {} source getters do not cover {} HGM bone slots",
                            queue_input.sequence,
                            material_input.sequence,
                            asset.name,
                            material.name,
                            consumer_rows.len(),
                            material_bones.len()
                        )));
                    }
                    for (bone_index, &consumer_index) in consumer_rows.iter().enumerate() {
                        let consumer = &self.inputs.skin_consumers[consumer_index];
                        if !source_name_matches(&consumer.node, &material.bone_names[bone_index]) {
                            return Err(SceneError(format!(
                                "skin-consumer-inputs sequence {}: source node {:?} differs from HGM bone slot {} {:?}",
                                consumer.sequence, consumer.node, bone_index, material.bone_names[bone_index]
                            )));
                        }
                        let matrix = self.skin_palette.get(&(consumer.sequence, phase)).ok_or_else(|| SceneError(format!(
                            "queue-inputs sequence {} material {} bone {:?}: exact consumed source matrix at getter {} is missing",
                            queue_input.sequence, material.name, material.bone_names[bone_index],
                            consumer.sequence)))?;
                        self.palette_scratch[bone_index] = *matrix;
                    }
                    for matrix in &self.palette_scratch[..material_bones.len()] {
                        let rows = shader_rows(matrix);
                        palette_rows.push([rows[0], rows[1], rows[2]]);
                    }
                }
                let palette_end = palette_rows.len();
                self.phase_material_used[material_input_index] = true;
                let (primitive_type, primitive_count) =
                    primitive(geometry).map_err(|error| SceneError(format!("{}/{error}", asset.name)))?;
                let light = phase_light;
                let object_light = match cached_object_light {
                    Some(l) => l,
                    None => {
                        let inverse_world = math::inverse(&queued.world).map_err(|error| {
                            SceneError(format!("queue-inputs sequence {} world inverse: {error}", queue_input.sequence))
                        })?;
                        let computed = math::transform_point4(
                            [light.world_position[0], light.world_position[1], light.world_position[2]],
                            &inverse_world,
                        );
                        cached_object_light = Some(computed);
                        computed
                    }
                };
                let cloth_index = (material.source_type == CLOTH_TYPE7).then_some(0);
                draws.push(PreparedDraw {
                    queue_sequence: queue_input.sequence,
                    material_sequence: material_input.sequence,
                    context_slot: queue_input.context_slot,
                    pass,
                    bucket,
                    source_mesh_name: &queue_input.source_mesh,
                    source_transform_name: &queue_input.source_transform,
                    asset_index,
                    mesh_index,
                    submesh_index,
                    geometry_index: submesh.geometry_index,
                    material_index: submesh.material_index,
                    mesh,
                    submesh,
                    geometry,
                    material,
                    primitive_type,
                    first_index: 0,
                    index_count: geometry.index_count,
                    vertex_count: geometry.vertex_count,
                    primitive_count,
                    vertex_source: if cloth_index.is_some() { VertexSource::DynamicCloth } else { VertexSource::Model },
                    cloth_index,
                    shader_family,
                    depth_write: pass == QueuePass::Primary,
                    texture_resource_name,
                    texture_frame,
                    texture_frame_id,
                    matrix_register_base: shader_family.matrix_register_base(),
                    matrix_rows: shader_rows(&matrix),
                    perspective_projection: false,
                    world: queued.world,
                    palette_rows: palette_start..palette_end,
                    // SDK 46a951..46a973 overwrites alpha immediately before c78 upload.
                    material_rgba: [
                        material_input.rgb[0],
                        material_input.rgb[1],
                        material_input.rgb[2],
                        1.0 - material_input.transparency,
                    ],
                    material_extra: material_input.extra,
                    source_flags: material_input.flags,
                    ambient,
                    uv_rows,
                    light_index: 0,
                    object_light_position: object_light,
                    generated: false,
                    balloon_tip: None,
                });
            }
        }
        for (index, material) in self.inputs.materials.iter().enumerate() {
            if material.phase == phase && !self.phase_material_used[index] {
                return Err(SceneError(format!(
                    "phase {phase} material-inputs sequence {} has no exact queued HGM submesh",
                    material.sequence
                )));
            }
        }
        draws.sort_by_key(|draw| {
            (
                draw.context_slot,
                match draw.pass {
                    QueuePass::Primary => 0_u8,
                    QueuePass::Secondary => 1_u8,
                },
                draw.bucket,
                draw.queue_sequence,
                draw.submesh_index,
            )
        });
        let clear = &self.inputs.clear_config;
        if clear.flags != CLEAR_FLAGS || clear.depth.to_bits() != 1.0_f32.to_bits() {
            return Err(SceneError(format!(
                "clear-inputs sequence {} site {:?}: flags/depth/stencil unsupported (flags=0x{:x}, depth={}, stencil={}, sourceColor=0x{:08x}, sourceDepth=0x{:08x})",
                clear.sequence,
                clear.site,
                clear.flags,
                clear.depth,
                clear.stencil,
                clear.source_color,
                clear.source_depth
            )));
        }
        let revision = self.next_revision;
        self.next_revision = self
            .next_revision
            .checked_add(1)
            .ok_or_else(|| SceneError("prepared scene revision space exhausted".into()))?;
        let cloth = if self.cloth_updated { self.cloth.as_ref().map(DynamicCloth::prepared_output) } else { None };
        let cloths = cloth.iter().cloned().collect();
        Ok(PreparedScene {
            phase,
            producer_id: self.producer_id,
            revision,
            camera,
            projection_rows: shader_rows(&camera.projection),
            pv_rows: shader_rows(&view_projection),
            draws,
            palette_rows,
            clear_rgba: argb_rgba(clear.color_argb),
            clear_depth: clear.depth,
            ambient,
            lights: self.phase_lights.clone(),
            overlay: None,
            ui: None,
            cloth,
            cloths,
        })
    }

    #[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
    fn prepared_texture(
        &self,
        asset_index: usize,
        material_index: usize,
        shader: ShaderFamily,
        phase: &'static str,
        queue_sequence: u64,
    ) -> Result<(Option<&'source str>, usize, usize, [[f32; 4]; 2]), SceneError> {
        let assets: &'source SceneAssets = self.assets;
        let material = &assets.assets[asset_index].model.materials[material_index];
        // Own texture records only: the selected replay set binds OSAKA-imported resources as no texture.
        let own_resource = assets.assets[asset_index].material_resources[material_index];
        let unit_uv = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
        let uv_rows = if shader == ShaderFamily::Static {
            let expected_resource_name = match own_resource {
                Some(resource) => assets.assets[asset_index].resources.get(resource)
                    .ok_or_else(|| SceneError(format!(
                        "queue-inputs sequence {queue_sequence}: static material {} has no exact HGM texture resource",
                        material.name)))?.name.as_str(),
                // The measured SDK __NOTEX__ resource has its own UV producer.
                None => "dummyTex",
            };
            let mut uv_index: Option<usize> = None;
            for (index, uv) in self.inputs.uv.iter().enumerate() {
                if self.inputs.uv_phases[index] != phase || !source_name_matches(&uv.resource, expected_resource_name) {
                    continue;
                }
                if let Some(previous_index) = uv_index {
                    let previous = &self.inputs.uv[previous_index];
                    if previous.values.iter().zip(uv.values).any(|(left, right)| !same_f32_words(*left, right)) {
                        return Err(SceneError(format!(
                            "phase {phase} UV resource {:?}: varying source cache inputs have no exact draw association",
                            expected_resource_name
                        )));
                    }
                } else {
                    uv_index = Some(index);
                }
            }
            let index = uv_index.ok_or_else(|| {
                SceneError(format!(
                    "queue-inputs sequence {queue_sequence}: static shader has no exact source UV cache input for {:?}",
                    expected_resource_name
                ))
            })?;
            let uv = &self.inputs.uv[index];
            let [translation_x, translation_y, angle, scale_x, scale_y] = uv.values;
            if translation_x != 0.0 || translation_y != 0.0 || angle != 0.0 || scale_x != 1.0 || scale_y != 1.0 {
                return Err(SceneError(format!(
                    "uv-inputs resource {:?} epochs {}/{}: non-neutral source transform is outside the qualified CPU profile",
                    uv.resource, uv.source_epoch, uv.cache_epoch
                )));
            }
            [[scale_x, 0.0, 0.0, translation_x], [0.0, scale_y, 0.0, translation_y]]
        } else {
            unit_uv
        };
        let Some(resource_index) = own_resource else {
            let white = self.assets.texture_name_indices.get("WHITETEX").copied().ok_or_else(|| {
                SceneError(format!(
                    "{}/{}: explicit no-texture material has no resolved WHITETEX source",
                    self.assets.assets[asset_index].name, material.name
                ))
            })?;
            return Ok((None, 0, white, uv_rows));
        };
        let asset = &assets.assets[asset_index];
        let resource = asset.resources.get(resource_index).ok_or_else(|| {
            SceneError(format!(
                "{}/{}: HGM texture resource index {resource_index} is absent",
                asset.name, material.name
            ))
        })?;
        if resource.frames.is_empty() {
            return Err(SceneError(format!(
                "{}/{}: source texture resource {:?} has no resolved frames",
                asset.name, material.name, resource.name
            )));
        }
        let source_texture = asset.model.textures.get(resource_index).ok_or_else(|| {
            SceneError(format!(
                "{}/{}: source texture metadata index {resource_index} is absent",
                asset.name, material.name
            ))
        })?;
        let texture_frame =
            if source_texture.filename.eq_ignore_ascii_case("osaka_face.tga") {
                let selector = self.face_selector.ok_or_else(|| SceneError(format!(
                "queue-inputs sequence {queue_sequence}: OSAKA_FACE requires a preceding generated face selector")))?;
                if !selector.is_finite() || selector.trunc() < i32::MIN as f32 || selector.trunc() > i32::MAX as f32 {
                    return Err(SceneError(format!(
                        "queue-inputs sequence {queue_sequence}: source face selector is outside signed-int range"
                    )));
                }
                let decremented = (selector.trunc() as i32).saturating_sub(1);
                if decremented < 0 { 0 } else { (decremented as usize).min(resource.frames.len() - 1) }
            } else if resource.frames.len() == 1 {
                0
            } else {
                return Err(SceneError(format!(
                    "{}/{}: animated resource {:?} has no qualified source selector",
                    asset.name, material.name, resource.name
                )));
            };
        Ok((Some(resource.name.as_str()), texture_frame, resource.frames[texture_frame], uv_rows))
    }
}
