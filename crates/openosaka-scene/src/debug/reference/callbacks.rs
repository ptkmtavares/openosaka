//! The ordered source callbacks of a phase (queue, light, ambient, camera controller, projection): each one is
//! checked against the generated state before it advances it.
use super::{
    CallbackInput, CallbackKind, CameraInput, PreparedLight, QueuedSceneEntry, SceneError, SceneState, camera_fsm_word,
    camera_mode_word, contract, math, resolve_mesh_asset, resolve_pose_node, same_f32_words, same_vec3_words,
};

impl<'source> SceneState<'source> {
    pub(super) fn process_callback(&mut self, callback: CallbackInput) -> Result<(), SceneError> {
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
                        contract(format!(
                            "queue-inputs sequence {}: nested getter {} did not produce native G",
                            input.sequence, input.world_getter_sequence
                        ))
                    })?;
                    if self.get_epochs.get(&input.world_getter_sequence) != Some(&input.epoch) {
                        return Err(contract(format!(
                            "queue-inputs sequence {}: nested getter epoch differs",
                            input.sequence
                        )));
                    }
                    let signed_depth = math::transform_position([world[12], world[13], world[14]], &camera.view)[2];
                    if !signed_depth.is_finite() {
                        return Err(contract(format!(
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
                    return Err(contract(format!(
                        "queue-inputs sequence {}: camera index {} has no qualified source provider mapping",
                        input.sequence, input.camera_index
                    )));
                }
                let camera = self.camera_providers.get(input.phase).copied().ok_or_else(|| {
                    contract(format!(
                        "queue-inputs sequence {}: frozen main provider for phase {} is missing",
                        input.sequence, input.phase
                    ))
                })?;
                let (asset_index, mesh_index) =
                    resolve_mesh_asset(self.assets, &self.pose, &input.source_mesh, &input.source_transform)
                        .map_err(|error| contract(format!("queue-inputs sequence {}: {error}", input.sequence)))?;
                let node = resolve_pose_node(self.assets, &self.pose, &input.source_transform, Some(asset_index))
                    .map_err(|error| contract(format!("queue-inputs sequence {}: {error}", input.sequence)))?;
                // The measured queue callback must be reachable through the SDK's
                // property13 hierarchy gate; never silently drop an ordered draw.
                if !self.pose.render_enabled(node)? {
                    return Err(contract(format!(
                        "queue-inputs sequence {}: source mesh {} is beneath a disabled transform traversal gate",
                        input.sequence, input.source_mesh
                    )));
                }
                // Source 470f9b consumes G after the outer enqueue entry.
                // Retain its camera now, commit only the exact generated nested getter.
                if self.pending_queue.is_some() {
                    return Err(contract(format!(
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
                    return Err(contract(format!(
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
                        contract(format!(
                            "light callback sequence {} transform {:?}: {error}",
                            callback.sequence, input.transform
                        ))
                    })?;
                let world = self.pose.global_at(node, self.latest_epoch).map_err(|error| {
                    contract(format!(
                        "light callback sequence {} transform {:?}: {error}",
                        callback.sequence, input.transform
                    ))
                })?;
                let camera = self.current_camera.ok_or_else(|| {
                    contract(format!(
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
                    return Err(contract(format!(
                        "camera-controller-inputs sequence {} outer {}: measured enabled/forced modes are {}/{}, expected 1/0",
                        input.sequence, input.outer, input.enabled, input.forced
                    )));
                }
                if input.timeout.to_bits() != self.camera_config.wheel_timeout.to_bits() {
                    return Err(contract(format!(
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
                    return Err(contract(format!(
                        "camera-controller-inputs sequence {} return {} outer {}: source before-state does not match ordered controller state",
                        input.sequence, input.return_sequence, input.outer
                    )));
                }
                let update = self.camera_updates.get(self.camera_update_index).ok_or_else(|| {
                    contract(format!(
                        "camera-controller-inputs sequence {}: source update {} is missing",
                        input.sequence, self.camera_update_index
                    ))
                })?;
                if update.index != self.camera_update_index
                    || input.axis != update.axis
                    || !same_f32_words(input.dt, update.dt)
                {
                    return Err(contract(format!(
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
                        contract(format!("camera-controller-inputs sequence {}: {error}", input.sequence))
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
                        return Err(contract(format!(
                            "projection-inputs sequence {}: unsupported source caller {}",
                            input.sequence, input.caller_return
                        )));
                    }
                };
                let [aspect, near, far] = values.map(f32::from_bits);
                let fov = state.scalar * fov_factor;
                if [fov.to_bits(), values[0], values[1], values[2]] != input.arguments {
                    return Err(contract(format!(
                        "projection-inputs sequence {} camera {:?} caller {}: generated scalar arguments differ from source function boundary",
                        input.sequence, input.camera_object, input.caller_return
                    )));
                }
                self.current_projection =
                    Some(self.camera.project(fov_factor, aspect, near, far).map_err(|error| {
                        contract(format!("projection-inputs sequence {}: {error}", input.sequence))
                    })?);
                Ok(())
            }
            CallbackKind::Clear => Ok(()),
        }
    }
}
