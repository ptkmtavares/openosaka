//! The identity form of the presentation layer: what the world shows when the `modern-visuals` feature is left out. It has the
//! interface of [`super::transition::Transition`] and [`super::lighting::LampTransition`] and presents the authoritative pose and
//! lighting unchanged, so `Autonomous::pass` is one path in every build.
use std::error::Error;

use openosaka_scene::scene::PoseWrite;
use openosaka_scene::secondary::BodyEvent;
use openosaka_sim::{
    actor::{ActorState, ChainPose},
    simulation::Simulation,
    world::Lighting,
};

use super::presentation::Presented;

/// What happened to the actor's pose in one update, and how to present it (the fields the real layer reads; nothing here does).
#[expect(dead_code, reason = "the identity form presents every update the same way and reads none of it")]
pub(super) struct Step {
    pub(super) boundary: bool,
    pub(super) reset_pose: bool,
    pub(super) gate_changed: bool,
    pub(super) teleport: bool,
    pub(super) dt: f32,
    pub(super) smooth: bool,
}

/// What the controller exposes of a pose boundary: nothing, there is no boundary to present.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct PoseBoundary;

impl PoseBoundary {
    pub(super) fn read(_sim: &Simulation<'_>) -> Self {
        Self
    }
}

/// A prop as presented: its words as the simulation wrote them.
pub(super) struct PropSample {
    pub(super) scalars: [f32; 9],
    pub(super) written: bool,
}

/// The presented pose is the authoritative one.
pub(super) struct Transition;

impl Transition {
    pub(super) fn new(_sim: &Simulation<'_>, _smooth: bool) -> Result<Self, Box<dyn Error>> {
        Ok(Self)
    }

    pub(super) fn teleport_step(&mut self, _before: &PoseBoundary, _after: &PoseBoundary) -> bool {
        false
    }

    pub(super) fn request_cut(&mut self, _updates: u8) {}

    pub(super) fn cut_at(&mut self, _boundary: bool) -> bool {
        false
    }

    pub(super) fn begin_props(&mut self) {}

    pub(super) fn reparented(&mut self, _pose: &ChainPose<'_>, _child: &str) {}

    /// The presented instance and body: the authoritative ones.
    pub(super) fn present(&mut self, actor: &ActorState<'_>, _step: &Step) -> Result<Presented, Box<dyn Error>> {
        Ok(Presented { instance: actor.instance, body: BodyEvent::Authoritative })
    }

    /// The bones of the last [`Self::present`] as the scene installs them.
    pub(super) fn pose<'a>(&'a self, actor: &'a ActorState<'_>) -> impl ExactSizeIterator<Item = PoseWrite> + 'a {
        actor.pose.osaka().iter().zip(actor.pose.written()).map(|(transform, &written)| PoseWrite {
            scalars: *transform.scalars(),
            gate: transform.render_gate(),
            type14: transform.type14(),
            written,
        })
    }

    pub(super) fn present_prop(
        &mut self,
        _slot: usize,
        scalars: &[f32; 9],
        written: bool,
        _gate_written: bool,
        _step: &Step,
    ) -> PropSample {
        PropSample { scalars: *scalars, written }
    }
}

/// The lighting is the authoritative one.
pub(super) struct LampTransition;

impl LampTransition {
    pub(super) fn new() -> Self {
        Self
    }

    pub(super) fn present(&mut self, sim: &Simulation<'_>, _flag: bool, _enabled: bool) -> Lighting {
        *sim.lighting()
    }
}
