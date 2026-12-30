//! The clips the mods' props play by themselves: poses the nodes of a prop at the frame the simulation says.

use super::AutonomousScene;
use crate::SceneError;
use crate::animation::{CachedClip, CachedTarget, PoseNodeId, PoseState};
use openosaka_content::ClipGroup;

/// Updates a prop takes from the pose it was in to the clip it changes to.
const BLEND_UPDATES: u64 = 14;

/// What a prop that shows plays now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropClip {
    /// The prop's place in [`Catalog::props`](crate::Catalog::props).
    pub prop: usize,
    /// The clip's place among those of the prop, `None` when the prop rests.
    pub clip: Option<usize>,
    /// The frame of the clip.
    pub frame: f32,
    /// How many updates the prop has shown for.
    pub shown_for: u64,
    /// How many updates it has been at this clip for.
    pub clip_for: u64,
}

/// One number of a node that a clip of the prop moves.
struct Channel {
    node: PoseNodeId,
    /// Which of the nine numbers of its transform; `None` is its render gate.
    component: Option<usize>,
    rest: f32,
    /// The value the prop had when it changed to the clip it is at.
    from: f32,
    value: f32,
}

/// A prop with clips of its own.
pub(super) struct PropPlayer<'source> {
    prop: usize,
    /// The clips and, for each of their controls, the channel it writes.
    clips: Vec<(CachedClip<'source>, Vec<Option<usize>>)>,
    channels: Vec<Channel>,
    /// The clip of the last update, and how long the prop had been at it.
    last: Option<(Option<usize>, u64)>,
}

impl<'source> PropPlayer<'source> {
    /// The player of the prop at `prop`, whose model is `asset`.
    pub(super) fn new(
        prop: usize,
        clips: &'source [ClipGroup],
        pose: &PoseState<'_>,
        asset: usize,
    ) -> Result<Self, SceneError> {
        let mut channels: Vec<Channel> = Vec::new();
        let mut cached = Vec::with_capacity(clips.len());
        for clip in clips {
            let clip = CachedClip::new_supported(clip, pose, asset)?;
            let mut writes = Vec::with_capacity(clip.controls().len());
            for control in clip.controls() {
                let (node, component) = match control.target {
                    CachedTarget::Scalar { node, component } => (node, Some(component)),
                    CachedTarget::RenderGate { node } => (node, None),
                    CachedTarget::Unsupported { .. } => {
                        writes.push(None);
                        continue;
                    }
                };
                let known = channels.iter().position(|channel| channel.node == node && channel.component == component);
                let at = match known {
                    Some(at) => at,
                    None => {
                        let rest = match component {
                            Some(component) => pose.local_scalars(node)?[component],
                            None => pose.render_gate(node)?,
                        };
                        channels.push(Channel { node, component, rest, from: rest, value: rest });
                        channels.len() - 1
                    }
                };
                writes.push(Some(at));
            }
            cached.push((clip, writes));
        }
        Ok(Self { prop, clips: cached, channels, last: None })
    }

    /// Poses the prop as `now` says. What a clip does not move is where the model has it.
    fn pose(&mut self, now: PropClip, pose: &mut PoseState<'_>) -> Result<(), SceneError> {
        let changed = self.last.is_none_or(|(clip, clip_for)| clip != now.clip || now.clip_for < clip_for);
        if changed {
            for channel in &mut self.channels {
                channel.from = channel.value;
            }
        }
        self.last = Some((now.clip, now.clip_for));
        let blending = now.clip_for < now.shown_for && now.clip_for < BLEND_UPDATES;
        let share = now.clip_for as f32 / BLEND_UPDATES as f32;
        let share = if blending { share * share * (3.0 - 2.0 * share) } else { 1.0 };
        for channel in &mut self.channels {
            channel.value = channel.rest;
        }
        if let Some((clip, writes)) = now.clip.and_then(|clip| self.clips.get(clip)) {
            for (control, channel) in clip.controls().iter().zip(writes) {
                if let Some(channel) = *channel {
                    self.channels[channel].value = clip.curves()[control.curve].sample(now.frame);
                }
            }
        }
        for channel in &mut self.channels {
            match channel.component {
                Some(component) => {
                    channel.value = channel.from + (channel.value - channel.from) * share;
                    pose.set_component(channel.node, component, channel.value)?;
                }
                None => pose.set_render_gate(channel.node, channel.value)?,
            }
        }
        Ok(())
    }
}

impl AutonomousScene<'_> {
    /// Poses the props that show and have clips of their own; `playing` names each at most once.
    ///
    /// # Errors
    /// A node of a prop is not in the pose.
    pub fn play_prop_clips(&mut self, playing: impl Iterator<Item = PropClip>) -> Result<(), SceneError> {
        for now in playing {
            if let Some(player) = self.prop_players.iter_mut().find(|player| player.prop == now.prop) {
                player.pose(now, &mut self.pose)?;
            }
        }
        Ok(())
    }
}
