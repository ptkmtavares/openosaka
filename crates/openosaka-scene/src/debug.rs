//! Developer tooling for reference scene replay.

mod reference;

pub(crate) use reference::parse_value;
pub use reference::{REFERENCE_CLIP_GROUPS, ReferenceInputs, SceneState, load_reference_clips, prepare_reference};
