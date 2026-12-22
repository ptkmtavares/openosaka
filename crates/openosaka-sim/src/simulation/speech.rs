//! The speech balloon a script shows with `a.say`: which image, and for how long still. It is presentation the scene
//! reads; nothing in the simulation depends on it. Not in the original.

use super::Simulation;
use super::routine::{Reader, RoutineError, Writer};
use std::sync::Arc;

/// The balloon that shows.
#[derive(Debug, Clone)]
pub(super) struct Balloon {
    /// The catalog name of its texture.
    texture: Arc<str>,
    /// The milliseconds it still shows.
    left_ms: f32,
}

impl Simulation<'_> {
    /// The catalog texture of the speech balloon that shows over the actor, if one does.
    pub fn speech(&self) -> Option<&str> {
        self.balloon.as_ref().map(|balloon| &*balloon.texture)
    }

    /// Shows the balloon of `texture` for `ms`, in place of the one that shows.
    pub(super) fn say(&mut self, texture: &Arc<str>, ms: f32) {
        self.balloon = Some(Balloon { texture: Arc::clone(texture), left_ms: ms });
    }

    /// Takes `dt` off the balloon's time and drops it once none is left.
    pub(super) fn age_speech(&mut self, dt: f32) {
        if let Some(balloon) = &mut self.balloon {
            balloon.left_ms -= dt;
            if balloon.left_ms <= 0.0 {
                self.balloon = None;
            }
        }
    }

    pub(super) fn write_speech(&self, out: &mut Writer) -> Result<(), RoutineError> {
        out.bool(self.balloon.is_some());
        if let Some(balloon) = &self.balloon {
            out.text(&balloon.texture)?;
            out.f32(balloon.left_ms);
        }
        Ok(())
    }

    pub(super) fn read_speech(&mut self, input: &mut Reader<'_>) -> Result<(), RoutineError> {
        self.balloon = None;
        if input.bool()? {
            let texture = self.rules.declared_speech_texture(input.text(256)?).ok_or(RoutineError::Invalid)?;
            let texture = Arc::clone(texture);
            let left_ms = input.f32()?;
            if !left_ms.is_finite() || left_ms <= 0.0 {
                return Err(RoutineError::Invalid);
            }
            self.balloon = Some(Balloon { texture, left_ms });
        }
        Ok(())
    }
}
