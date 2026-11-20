//! Scene pose, cached clips, and interpolation between presented frames.

pub(crate) mod blend;
mod blend_plan;
mod clip;
mod pose;

pub use blend_plan::BlendPlan;
pub use clip::{CachedClip, CachedControl, CachedGroup, CachedTarget, Channel, TargetKind};
pub(crate) use clip::{TEXTURE_CHANNEL_COMPONENTS, TEXTURE_CHANNEL_FIRST_COMPONENT};
pub use pose::{PoseNodeId, PoseState};
