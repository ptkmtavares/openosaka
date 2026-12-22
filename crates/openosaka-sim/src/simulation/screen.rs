//! The screen effect a script's `a.screen` runs over the room picture, and the clock the mods' shaders read. Both are
//! presentation the scene reads; nothing in the simulation depends on them. Not in the original.

use super::Simulation;
use super::room_light::{EASE_MS, ROOM_LIGHT_MAX_MS, smooth};
use super::routine::{Reader, RoutineError, Writer};
use std::sync::Arc;

/// The longest a script runs a screen effect, in milliseconds.
pub(crate) const SCREEN_MAX_MS: f32 = ROOM_LIGHT_MAX_MS;
/// The clock of the shaders starts again at 0 after this long, in milliseconds, so that its `f32` seconds keep their
/// precision in a session that runs for days.
const CLOCK_WRAP_MS: f64 = 3_600_000.0;

/// The effect that runs.
#[derive(Debug, Clone)]
pub(super) struct Screen {
    /// The name of its `screen_effect` rule.
    name: Arc<str>,
    /// How far it had eased in when it began: what the same effect was showing, so that a repeat does not jump.
    from: f32,
    /// Its whole time, in milliseconds.
    total_ms: f32,
    /// The milliseconds of it that have passed; below `total_ms`.
    elapsed_ms: f32,
}

impl Screen {
    fn fade(&self) -> f32 {
        let ease = EASE_MS.min(self.total_ms * 0.5);
        let out_from = self.total_ms - ease;
        if self.elapsed_ms < ease {
            self.from + (1.0 - self.from) * smooth(self.elapsed_ms / ease)
        } else if self.elapsed_ms > out_from {
            smooth((self.total_ms - self.elapsed_ms) / ease)
        } else {
            1.0
        }
    }
}

/// The screen effect that runs now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenEffect<'a> {
    /// The name of its `screen_effect` rule.
    pub name: &'a str,
    /// Its shader, `<mod>--<slug>`.
    pub shader: &'a str,
    /// How far it has eased in, from 0 to 1.
    pub fade: f32,
}

impl Simulation<'_> {
    /// The screen effect a script runs now, if one does.
    pub fn screen_effect(&self) -> Option<ScreenEffect<'_>> {
        let screen = self.screen.as_ref()?;
        let shader = self.rules.screen_shader(&screen.name)?;
        Some(ScreenEffect { name: &screen.name, shader, fade: screen.fade() })
    }

    /// The seconds the mods' shaders read: the time of the game the world has been stepped, which stops while it is
    /// paused and starts again at 0 every hour.
    pub fn shader_seconds(&self) -> f32 {
        (self.shader_ms / 1000.0) as f32
    }

    /// Runs the effect `name` for `ms`, in place of the one that runs. A value the script could not queue (a damaged
    /// routine image) is clamped, and a time below a millisecond ends the effect.
    pub(super) fn show_screen(&mut self, name: &Arc<str>, ms: f32) {
        let from = self.screen.as_ref().filter(|screen| screen.name == *name).map_or(0.0, Screen::fade);
        self.screen = (ms >= 1.0).then(|| Screen {
            name: Arc::clone(name),
            from,
            total_ms: ms.min(SCREEN_MAX_MS),
            elapsed_ms: 0.0,
        });
    }

    /// Adds `dt` to the shaders' clock and to the effect's time, and drops the effect once its time has passed.
    pub(super) fn age_screen(&mut self, dt: f32) {
        self.shader_ms = (self.shader_ms + f64::from(dt)) % CLOCK_WRAP_MS;
        if let Some(screen) = &mut self.screen {
            screen.elapsed_ms += dt;
            if screen.elapsed_ms >= screen.total_ms {
                self.screen = None;
            }
        }
    }

    pub(super) fn write_screen(&self, out: &mut Writer) -> Result<(), RoutineError> {
        out.bool(self.screen.is_some());
        if let Some(screen) = &self.screen {
            out.text(&screen.name)?;
            for value in [screen.from, screen.total_ms, screen.elapsed_ms] {
                out.f32(value);
            }
        }
        Ok(())
    }

    pub(super) fn read_screen(&mut self, input: &mut Reader<'_>) -> Result<(), RoutineError> {
        self.screen = None;
        if input.bool()? {
            let name = input.text(256)?;
            if self.rules.screen_shader(name).is_none() {
                return Err(RoutineError::Invalid);
            }
            let name = Arc::from(name);
            let from = input.f32()?;
            let total_ms = input.f32()?;
            let elapsed_ms = input.f32()?;
            if !(0.0..=1.0).contains(&from)
                || !(1.0..=SCREEN_MAX_MS).contains(&total_ms)
                || !(0.0..total_ms).contains(&elapsed_ms)
            {
                return Err(RoutineError::Invalid);
            }
            self.screen = Some(Screen { name, from, total_ms, elapsed_ms });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_eases_in_holds_and_eases_out() {
        let fade = |from, elapsed_ms| Screen { name: "a:b".into(), from, total_ms: 4000.0, elapsed_ms }.fade();
        assert_eq!(fade(0.0, 0.0), 0.0);
        assert_eq!(fade(0.0, 250.0), 0.5);
        assert_eq!(fade(0.5, 250.0), 0.75, "a repeat goes on from what showed");
        assert_eq!(fade(0.0, 2000.0), 1.0);
        assert_eq!(fade(0.0, 3750.0), 0.5);
    }
}
