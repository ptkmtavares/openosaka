//! Developer tooling: reference scene replay, and the actor as a prepared frame draws her.

mod drawn;
mod reference;

pub use drawn::{ActorMesh, ActorRegion, actor_meshes};
pub(crate) use reference::parse_value;
pub use reference::{REFERENCE_CLIP_GROUPS, ReferenceInputs, SceneState, load_reference_clips, prepare_reference};
