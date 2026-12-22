//! World clock object `engine+0x220` (constructor `0045af90`) and its tick `0045b5f0`:
//! day clock, hour transition factor and the time-of-day render inputs.
//! Arithmetic under x87 control word `007f` (24-bit precision), i.e. f32 operations.
use crate::advance_day_seconds_pc24;
use crate::tables::Tables;
use openosaka_rules::tables::FADES;

/// Reciprocal of seconds per hour (1/3600), binary32 0x3991a2b4; converts seconds-in-hour to a 0..1 fraction.
pub(crate) const INV_HOUR: f32 = 0.00027777778;
/// Seconds per hour, binary32 3600.0; the day clock is split into hours with it.
const SECONDS_PER_HOUR: f32 = 3600.0;
/// Reciprocal of seconds per minute (1/60), binary32 0x3c888889.
const INV_MINUTE: f32 = 0.016666668;
/// Seconds per minute, binary32 60.0.
const SECONDS_PER_MINUTE: f32 = 60.0;
/// Hours in which lighting blends across the hour: the factor falls from 1 towards 0 over its minutes.
const BLEND_HOURS: [i32; 4] = [6, 11, 15, 17];

/// Time-of-day render inputs written by one tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lighting {
    /// `render+238` (point-light owner, `00474b30`), `+44c` (ambient owner, `00474890`),
    /// `+498` and `+6ac` (owners at `+490`/`+6a4`).
    pub vectors: [[f32; 4]; 4],
    /// Arguments of `0045b880(a,b,c)` then `0045ba20(a,b,c)`. Slot `i` sets the gate
    /// of `time_fade` `i` (`rules/world.luau`) `+0x124` to 1.0 when positive (else 0) and both its materials to
    /// colour `(1,1,1,fade)` via `00469cd0` (`+40 = 1-fade`, `+61 = fade != 1`).
    pub fades: [f32; FADES],
}

/// World clock state.
#[derive(Debug, Clone, Copy)]
pub struct WorldClock {
    /// `+10` seconds of day.
    pub seconds: f32,
    /// `+18` ratio.
    pub ratio: f32,
    /// `+14` byte: `wakeup` 1, `sleep` 0 (`0045bc40`); selects the night palette.
    pub flag: bool,
}

impl WorldClock {
    /// Constructor `0045af90` (`start_seconds` and `start_ratio` of `rules/world.luau`), flag 1.
    pub fn of(tables: &Tables<'_>) -> Self {
        let start = tables.world;
        Self { seconds: start.start_seconds, ratio: start.start_ratio, flag: true }
    }
}

/// `0045bbc0`: hour and the integer second within the hour (`60*M + S`), truncating.
fn breakdown(seconds: f32) -> (i32, i32) {
    let hour = (seconds * INV_HOUR) as i32;
    let remainder = seconds - hour as f32 * SECONDS_PER_HOUR;
    let minute = (remainder * INV_MINUTE) as i32;
    let second = (remainder - minute as f32 * SECONDS_PER_MINUTE) as i32;
    (hour, 60 * minute + second)
}

/// The minute of the hour at `seconds` of the day, as `0045bbc0` truncates it.
pub(crate) fn minute_of_hour(seconds: f32) -> i32 {
    breakdown(seconds).1 / 60
}

impl WorldClock {
    /// Tick `0045b5f0` with the effective callback dt: advance the clock, then derive lighting.
    pub fn tick(&mut self, tables: &Tables<'_>, dt_ms: f32) -> Lighting {
        self.seconds = advance_day_seconds_pc24(self.seconds, self.ratio, dt_ms);
        self.lighting(tables)
    }

    /// Lighting for the current seconds and flag (`0045b630..0045b86e`).
    pub fn lighting(&self, tables: &Tables<'_>) -> Lighting {
        let (hour, n) = breakdown(self.seconds);
        let factor = if BLEND_HOURS.contains(&hour) { 1.0 - n as f32 * INV_HOUR } else { 1.0 };
        let rest = 1.0 - factor;
        let night = 4 - usize::from(self.flag);
        let partial = |value: f32| if value != 1.0 { 1.0 } else { 0.0 };
        let (p, q, f, first, second) = match hour {
            6 => (night, 0, factor, [partial(factor), 0.0, factor], [rest, 0.0, 1.0]),
            7..=10 => (0, 1, 1.0, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            11 => (0, 1, factor, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            12..=14 => (1, 2, 1.0, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            15 => (1, 2, factor, [1.0, rest, 0.0], [factor, partial(factor), 0.0]),
            16 => (2, 3, 1.0, [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            17 => (2, 3, factor, [0.0, 1.0, rest], [0.0, 1.0, rest]),
            _ => (night, 0, 1.0, [0.0, 0.0, 1.0], [rest, 0.0, 1.0]),
        };
        let g = 1.0 - f;
        let palettes = &tables.palettes;
        let (first_palette, second_palette) = (&palettes[p], &palettes[q]);
        let vectors = core::array::from_fn(|vector| {
            core::array::from_fn(|lane| first_palette[vector][lane] * f + second_palette[vector][lane] * g)
        });
        Lighting { vectors, fades: [first[0], first[1], first[2], second[0], second[1], second[2]] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_rules::Ruleset;

    #[test]
    fn the_clock_starts_at_the_constructors_words() {
        let clock = WorldClock::of(&Tables::of(Ruleset::builtin()));
        assert_eq!(clock.seconds.to_bits(), 0x477d_2000, "64800.0");
        assert_eq!(clock.ratio.to_bits(), 0x42f0_0000, "120.0");
        assert!(clock.flag);
    }

    #[test]
    fn an_hour_without_a_blend_lights_with_one_palette() {
        let tables = Tables::of(Ruleset::builtin());
        let palettes = &tables.palettes;
        // (hour, awake, palette): the blend factor is 1, so the hour's first palette is the lighting.
        for (hour, flag, palette) in [(8, true, 0), (13, true, 1), (16, true, 2), (21, true, 3), (21, false, 4)] {
            let clock = WorldClock { seconds: hour as f32 * 3600.0, ratio: 0.0, flag };
            assert_eq!(clock.lighting(&tables).vectors, palettes[palette], "hour {hour}, awake {flag}");
        }
    }
}
