//! The presentation layer as `Autonomous` uses it: the smoothing transitions and lamp, each switched by its setting
//! (`VisualOptions`); with the setting off they show the authoritative state, as the original does.
use openosaka_scene::secondary::BodyEvent;

pub(super) use super::{
    lighting::LampTransition,
    transition::{PoseBoundary, Step, Transition},
};

/// What presenting one update's pose gives the scene besides the presented bones ([`Transition::pose`]).
pub(super) struct Presented {
    /// The presented gameplay instance.
    pub(super) instance: [f32; 9],
    /// How the presented body relates to the authoritative one: whether the presentation glides it or shows it as it is.
    pub(super) body: BodyEvent,
}
