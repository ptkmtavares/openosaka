//! The presentation layer as `Autonomous` uses it: the smoothing one with the `modern-visuals` feature, its identity form
//! ([`super::identity`]) without. Both have the same interface, so the pass is one path in every build.
use openosaka_scene::secondary::BodyEvent;

#[cfg(not(feature = "modern-visuals"))]
pub(super) use super::identity::{LampTransition, PoseBoundary, Step, Transition};
#[cfg(feature = "modern-visuals")]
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
