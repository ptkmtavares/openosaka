use super::{
    CLEAR_FLAGS, CLOTH_TYPE7, CachedTarget, CallbackInput, CallbackKind, CameraFsm, CameraInput, CameraMatrices,
    CameraMode, Channel, ClothFrame, ColliderParents, DRAWS_PER_QUEUED_HINT, DynamicCloth, HAIR_ANCHORS, HAIR_NAMES,
    HAIR_OVERRIDES, HAIR_SUBSTEPS, Hair, Mat4, PALETTE_ROWS_PER_QUEUED_HINT, PreparedCloth, PreparedDraw,
    PreparedLight, PreparedScene, QueuePass, QueuedSceneEntry, ReferenceInputs, SOURCE_EPSILON, SceneAssets,
    SceneError, SceneState, ShaderFamily, TargetKind, Vec3, VertexSource, argb_rgba, contract, depth_bucket, math,
    parse_f32_word, parse_float_array, parse_value, primitive, resolve_mesh_asset, resolve_pose_node, sequence_list,
    shader_family, shader_rows, source_name_matches,
};

#[path = "callbacks.rs"]
mod callbacks;
#[path = "calls.rs"]
mod calls;
#[path = "prepared.rs"]
mod prepared;

/// Replays the source callbacks up to `phase` (`marker`, then `reference`) and returns that phase's scene; phases only move forward and `inputs` must be the fixture `state` was built from.
pub fn prepare_reference<'state, 'source>(
    state: &'state mut SceneState<'source>,
    inputs: &ReferenceInputs,
    phase: &str,
) -> Result<&'state PreparedScene<'source, 'source>, SceneError> {
    if !core::ptr::eq(state.inputs, inputs) {
        return Err(contract("prepare_reference inputs differ from the SceneState source fixture".into()));
    }
    if !matches!(phase, "marker" | "reference") {
        return Err(contract(format!("prepare_reference: unsupported source phase {phase:?}")));
    }
    let requested_index = if phase == "marker" { 0 } else { 1 };
    if state.phase_index > requested_index {
        return Err(contract(format!("prepare_reference: source phase {phase} was already passed or prepared")));
    }
    while state.phase_index <= requested_index {
        let active_phase = if state.phase_index == 0 { "marker" } else { "reference" };
        state.begin_phase();
        state.process_phase(active_phase)?;
        state.secondary_force = crate::physics::DEFAULT_FORCE;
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
            return Err(contract(format!("callback-order.tsv: missing source phase {phase}")));
        }
        Ok(())
    }
}
