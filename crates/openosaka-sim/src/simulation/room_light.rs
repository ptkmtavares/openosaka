//! What a script's `a.roomlight` multiplies the room's own light by: a colour that eases in, holds, eases out and ends
//! by itself after its time of game. It is presentation the scene reads; nothing in the simulation depends on it. Not in
//! the original.

use super::Simulation;
use super::routine::{Reader, RoutineError, Writer};

/// The largest factor of a channel.
pub(crate) const ROOM_LIGHT_MAX: f32 = 4.0;
/// The longest a script holds the room light, in milliseconds.
pub(crate) const ROOM_LIGHT_MAX_MS: f32 = 60_000.0;
/// How long the colour takes to ease in and, at the end, to ease out. A shorter hold splits its time between the two.
pub(super) const EASE_MS: f32 = 500.0;

/// The colour a script holds the room's light at.
#[derive(Debug, Clone, Copy)]
pub(super) struct RoomLight {
    /// The factor when it began: what the script before it was showing, so a change in between does not jump.
    from: [f32; 3],
    /// The factor it holds.
    to: [f32; 3],
    /// Its whole time, in milliseconds.
    total_ms: f32,
    /// The milliseconds of it that have passed; below `total_ms`.
    elapsed_ms: f32,
}

/// 0 to 1 as `t` goes from 0 to 1, without a corner at either end.
pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `from` to `to` as `t` goes from 0 to 1, eased by [`smooth`].
fn ease(from: [f32; 3], to: [f32; 3], t: f32) -> [f32; 3] {
    let t = smooth(t);
    std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * t)
}

impl RoomLight {
    fn factor(&self) -> [f32; 3] {
        let fade = EASE_MS.min(self.total_ms * 0.5);
        let out_from = self.total_ms - fade;
        if self.elapsed_ms < fade {
            ease(self.from, self.to, self.elapsed_ms / fade)
        } else if self.elapsed_ms > out_from {
            ease(self.to, [1.0; 3], (self.elapsed_ms - out_from) / fade)
        } else {
            self.to
        }
    }
}

impl Simulation<'_> {
    /// What the room's own light is multiplied by now, while a script's `a.roomlight` holds it.
    pub fn room_light(&self) -> Option<[f32; 3]> {
        self.room_light.as_ref().map(RoomLight::factor)
    }

    /// Holds the room light at `color` for `ms`, in place of the one that holds it. A value the script could not queue
    /// (a damaged routine image) is clamped, and a time below a millisecond ends the hold.
    pub(super) fn set_room_light(&mut self, color: [f32; 3], ms: f32) {
        let from = self.room_light().unwrap_or([1.0; 3]);
        self.room_light = (ms >= 1.0).then(|| RoomLight {
            from,
            to: color.map(|channel| channel.clamp(0.0, ROOM_LIGHT_MAX)),
            total_ms: ms.min(ROOM_LIGHT_MAX_MS),
            elapsed_ms: 0.0,
        });
    }

    /// Adds `dt` to the hold's time and drops it once its time has passed.
    pub(super) fn age_room_light(&mut self, dt: f32) {
        if let Some(light) = &mut self.room_light {
            light.elapsed_ms += dt;
            if light.elapsed_ms >= light.total_ms {
                self.room_light = None;
            }
        }
    }

    pub(super) fn write_room_light(&self, out: &mut Writer) -> Result<(), RoutineError> {
        out.bool(self.room_light.is_some());
        if let Some(light) = &self.room_light {
            for value in light.from.into_iter().chain(light.to).chain([light.total_ms, light.elapsed_ms]) {
                out.f32(value);
            }
        }
        Ok(())
    }

    pub(super) fn read_room_light(&mut self, input: &mut Reader<'_>) -> Result<(), RoutineError> {
        self.room_light = None;
        if input.bool()? {
            let mut values = [0.0; 8];
            for value in &mut values {
                *value = input.f32()?;
            }
            let [r0, g0, b0, r1, g1, b1, total_ms, elapsed_ms] = values;
            let in_range = |value: f32| (0.0..=ROOM_LIGHT_MAX).contains(&value);
            if ![r0, g0, b0, r1, g1, b1].into_iter().all(in_range)
                || !(1.0..=ROOM_LIGHT_MAX_MS).contains(&total_ms)
                || !(0.0..total_ms).contains(&elapsed_ms)
            {
                return Err(RoutineError::Invalid);
            }
            self.room_light = Some(RoomLight { from: [r0, g0, b0], to: [r1, g1, b1], total_ms, elapsed_ms });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_factor_eases_in_holds_and_eases_back_to_the_rooms_own() {
        let held =
            |elapsed_ms| RoomLight { from: [1.0; 3], to: [0.0, 0.5, 2.0], total_ms: 4000.0, elapsed_ms }.factor();
        assert_eq!(held(0.0), [1.0; 3]);
        assert_eq!(held(250.0), [0.5, 0.75, 1.5], "half way in");
        assert_eq!(held(500.0), [0.0, 0.5, 2.0]);
        assert_eq!(held(3500.0), [0.0, 0.5, 2.0]);
        assert_eq!(held(3750.0), [0.5, 0.75, 1.5], "half way out");
        let short = RoomLight { from: [1.0; 3], to: [0.0; 3], total_ms: 200.0, elapsed_ms: 100.0 };
        assert_eq!(short.factor(), [0.0; 3], "a short hold reaches its colour half way");
    }
}
