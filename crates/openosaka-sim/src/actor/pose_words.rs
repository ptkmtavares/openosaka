//! The words of a pose apart from the actor's own, for a reader that poses her without moving her.

use super::{ActorState, GroupTracks};
use crate::controller::Clip;
use crate::walk::wrap_query;

/// Transform scalars and an instance apart from the actor's own: what a reader poses without moving her.
#[derive(Debug, Clone, Default)]
pub struct PoseWords {
    /// The nine scalars of every transform, in pose order.
    pub scalars: Vec<[f32; 9]>,
    /// The gameplay instance.
    pub instance: [f32; 9],
}

impl PoseWords {
    /// Takes the actor's pose and instance.
    pub fn copy_from(&mut self, actor: &ActorState<'_>) {
        self.scalars.clear();
        self.scalars.extend(actor.pose.transforms.iter().map(|transform| transform.scalars));
        self.instance = actor.instance;
    }

    /// Poses `tracks` `ahead` frames after the cursor of `clip`, placed as an action running alone places itself.
    pub(super) fn hold(&mut self, clip: &Clip, ahead: f32, tracks: &GroupTracks, position: [f32; 3], yaw: f32) {
        tracks.sample_scalars(wrap_query((clip.cursor() + ahead).trunc(), tracks.period), &mut self.scalars);
        self.instance[..3].copy_from_slice(&position);
        self.instance[4] = yaw;
    }
}
