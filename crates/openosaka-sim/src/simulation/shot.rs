//! The camera shot a script shows with `a.shot`: which one, and for how long still. It is presentation the camera
//! reads; nothing in the simulation depends on it. Not in the original.

use super::Simulation;
use super::routine::{Reader, RoutineError, Writer};
use openosaka_core::math::Vec3;

/// The shot that shows.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shot {
    /// Its row among the rules' camera shots.
    index: usize,
    /// The milliseconds it still shows.
    left_ms: f32,
}

impl Simulation<'_> {
    /// Where the camera looks and how wide it frames while a mod's shot shows, as [`Self::camera_override`] gives them.
    pub fn camera_shot(&self) -> Option<(Vec3, f32)> {
        let shot = &self.tables.ruleset().tables().camera_shots[self.shot?.index];
        let [x, y, z, ..] = self.actor.instance;
        let target = match shot.spot {
            Some([x, z]) => [x, shot.height, z],
            None => [x, y + shot.height, z],
        };
        Some((target, shot.zoom))
    }

    /// Shows the shot `name` for `ms`, in place of the one that shows.
    pub(super) fn show_shot(&mut self, name: &str, ms: f32) {
        let shots = &self.tables.ruleset().tables().camera_shots;
        self.shot = shots.iter().position(|shot| shot.name == name).map(|index| Shot { index, left_ms: ms });
    }

    /// Takes `dt` off the shot's time and drops it once none is left.
    pub(super) fn age_shot(&mut self, dt: f32) {
        if let Some(shot) = &mut self.shot {
            shot.left_ms -= dt;
            if shot.left_ms <= 0.0 {
                self.shot = None;
            }
        }
    }

    pub(super) fn write_shot(&self, out: &mut Writer) -> Result<(), RoutineError> {
        out.bool(self.shot.is_some());
        if let Some(shot) = &self.shot {
            out.text(&self.tables.ruleset().tables().camera_shots[shot.index].name)?;
            out.f32(shot.left_ms);
        }
        Ok(())
    }

    pub(super) fn read_shot(&mut self, input: &mut Reader<'_>) -> Result<(), RoutineError> {
        self.shot = None;
        if input.bool()? {
            let name = input.text(256)?;
            let left_ms = input.f32()?;
            if !left_ms.is_finite() || left_ms <= 0.0 {
                return Err(RoutineError::Invalid);
            }
            self.show_shot(name, left_ms);
            if self.shot.is_none() {
                return Err(RoutineError::Invalid);
            }
        }
        Ok(())
    }
}
