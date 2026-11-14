//! Source vertex decoding shared by the model importer: field reads and the skin lanes of the Skin4/3/2 layouts.
use openosaka_content::VertexLayout;

use crate::model::F32_BYTES;
use crate::{ImportError, Result};

pub(crate) fn field(vertex: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([vertex[offset], vertex[offset + 1], vertex[offset + 2], vertex[offset + 3]])
}

/// Explicit skin lanes of one geometry as glTF `JOINTS_0`/`WEIGHTS_0` (four lanes, unused lanes weight 0).
pub(crate) struct SkinLanes {
    pub lanes: u8,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
}

/// Selector registers of every skinned layout (Skin4/3/2 all carry four, `lanes` of them weighted).
const SELECTOR_LANES: usize = 4;
/// Palette rows per material slot; the slot of a selector address is `address / ROWS_PER_SLOT`.
const ROWS_PER_SLOT: u32 = 3;

/// Decodes the skin lanes exactly as `scene.wgsl::skin_vertex` consumes them: lane `i < lanes` has the explicit
/// weight `weights[i]` (no implicit weight) and the constant-register address `u32(selectors[i])`; the palette
/// stores three rows per material slot (`constants.rs`: row `12 + 3 * slot`), so the slot is `address / 3`.
/// `slot_joints[slot]` is the skin joint of `material.bone_names[slot]`. Every one of the four selector lanes,
/// weighted or not, records the joint of its slot, so the content decoder restores the source selector bytes; a
/// zero-weight lane whose address is not a palette slot contributes nothing and is written as slot 0 (address 0).
/// With weight > 0 such a lane is a contract violation.
pub(crate) fn skin_lanes(
    context: &str,
    vertex_bytes: &[u8],
    layout: &VertexLayout,
    slot_joints: &[u16],
) -> Result<SkinLanes> {
    let ((weights_at, lanes), Some(selectors_at)) = (
        layout
            .weights
            .ok_or_else(|| ImportError::Contract(format!("{context}: geometry layout has no skin weights")))?,
        layout.selectors,
    ) else {
        return Err(ImportError::Contract(format!("{context}: geometry layout has no skin selectors")));
    };
    let zero_joint = slot_joints.first().copied().unwrap_or(0);
    let count = vertex_bytes.len() / layout.stride;
    let mut joints = Vec::with_capacity(count);
    let mut weights = Vec::with_capacity(count);
    for (vertex_index, vertex) in vertex_bytes.chunks_exact(layout.stride).enumerate() {
        let (mut joint, mut weight) = ([zero_joint; SELECTOR_LANES], [0f32; SELECTOR_LANES]);
        for lane in 0..SELECTOR_LANES {
            let w = if lane < usize::from(lanes) { field(vertex, weights_at + F32_BYTES * lane) } else { 0.0 };
            let register = field(vertex, selectors_at + F32_BYTES * lane);
            if !w.is_finite() {
                return Err(ImportError::Contract(format!("{context} vertex {vertex_index}: non-finite weight")));
            }
            let slot = (register.is_finite() && register >= 0.0 && register < u32::MAX as f32)
                .then_some(register as u32)
                .filter(|address| address % ROWS_PER_SLOT == 0)
                .map(|address| (address / ROWS_PER_SLOT) as usize)
                .filter(|slot| *slot < slot_joints.len());
            match slot {
                Some(slot) => (joint[lane], weight[lane]) = (slot_joints[slot], w),
                None if w == 0.0 => {}
                None => {
                    return Err(ImportError::Contract(format!(
                        "{context} vertex {vertex_index} lane {lane}: selector {register} is outside the {}-slot palette \
                         but its weight is {w}",
                        slot_joints.len()
                    )));
                }
            }
        }
        joints.push(joint);
        weights.push(weight);
    }
    Ok(SkinLanes { lanes, joints, weights })
}
