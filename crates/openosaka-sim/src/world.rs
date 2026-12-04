//! World clock object `engine+0x220` (constructor `0045af90`) and its tick `0045b5f0`:
//! day clock, hour transition factor and the time-of-day render inputs.
//! Arithmetic under x87 control word `007f` (24-bit precision), i.e. f32 operations.
use crate::advance_day_seconds_pc24;

/// Palettes `P[index][vector]` used by `00453e70` (words checked against the original's world tick).
const PALETTES: [[[f32; 4]; 4]; 5] = [
    [[0.8, 0.8, 0.95, 1.0], [0.5, 0.5, 0.8, 1.0], [0.35, 0.35, 0.35, 1.0], [0.65, 0.65, 0.7, 1.0]],
    [[1.0, 1.0, 1.0, 1.0], [0.45, 0.4, 0.55, 1.0], [0.5, 0.5, 0.5, 1.0], [0.7, 0.7, 0.7, 1.0]],
    [[0.9, 0.9, 0.5, 1.0], [0.4, 0.3, 0.55, 1.0], [0.5, 0.4, 0.3, 1.0], [0.6, 0.6, 0.6, 1.0]],
    [[0.8, 0.8, 0.8, 1.0], [0.2, 0.2, 0.3, 1.0], [0.75, 0.7, 0.6, 1.0], [0.5, 0.5, 0.5, 1.0]],
    [[0.3, 0.3, 0.6, 1.0], [0.2, 0.2, 0.5, 1.0], [0.3, 0.3, 0.3, 1.0], [0.3, 0.3, 0.3, 1.0]],
];
/// Reciprocal of seconds per hour (1/3600), binary32 0x3991a2b4; converts seconds-in-hour to a 0..1 fraction.
pub(crate) const INV_HOUR: f32 = 0.00027777778;
/// Seconds per hour, binary32 3600.0; the day clock is split into hours with it.
const SECONDS_PER_HOUR: f32 = 3600.0;
/// Reciprocal of seconds per minute (1/60), binary32 0x3c888889.
const INV_MINUTE: f32 = 0.016666668;
/// Seconds per minute, binary32 60.0.
const SECONDS_PER_MINUTE: f32 = 60.0;
/// Day-clock value at construction: binary32 64800.0 (18:00).
const START_SECONDS: f32 = 64800.0;
/// Day-clock rate at construction: binary32 120.0.
const START_RATIO: f32 = 120.0;
/// Hours in which lighting blends across the hour: the factor falls from 1 towards 0 over its minutes.
const BLEND_HOURS: [i32; 4] = [6, 11, 15, 17];

/// World owner keys written through the gate/material fades, in world-pointer order (live
/// name join, checked against a live run of the original): gates `+20..+34` and their
/// material pairs `+38..+64`.
pub const FADE_GATES: [&str; 6] = [
    "skyCilinderDay",
    "skyCilinderEvening",
    "skyCilinderNight",
    "room_mado1_Day",
    "room_mado2_evening",
    "room_mado0_Night",
];
/// Material name pairs for `FADE_GATES`, one pair per gate.
pub const FADE_MATERIALS: [[&str; 2]; 6] = [
    ["skyCilinderDay_m0", "skyCilinderDay_m1"],
    ["skyCilinderEvening_m0", "skyCilinderEvening_m1"],
    ["skyCilinderNight_m0", "skyCilinderNight_m1"],
    ["room_mado1_Day_m0", "room_mado1_Day_m1"],
    ["room_mado2_evening_m0", "room_mado2_evening_m1"],
    ["room_mado0_Night_m0", "room_mado0_Night_m1"],
];

/// Time-of-day render inputs written by one tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lighting {
    /// `render+238` (point-light owner, `00474b30`), `+44c` (ambient owner, `00474890`),
    /// `+498` and `+6ac` (owners at `+490`/`+6a4`).
    pub vectors: [[f32; 4]; 4],
    /// Arguments of `0045b880(a,b,c)` then `0045ba20(a,b,c)`. Slot `i` sets gate
    /// `FADE_GATES[i]` `+0x124` to 1.0 when positive (else 0) and both `FADE_MATERIALS[i]` to
    /// colour `(1,1,1,fade)` via `00469cd0` (`+40 = 1-fade`, `+61 = fade != 1`).
    pub fades: [f32; 6],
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

impl Default for WorldClock {
    /// Constructor `0045af90`: 64800f (`477d2000`), ratio 120f (`42f00000`), flag 1.
    fn default() -> Self {
        Self { seconds: START_SECONDS, ratio: START_RATIO, flag: true }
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

impl WorldClock {
    /// Tick `0045b5f0` with the effective callback dt: advance the clock, then derive lighting.
    pub fn tick(&mut self, dt_ms: f32) -> Lighting {
        self.seconds = advance_day_seconds_pc24(self.seconds, self.ratio, dt_ms);
        self.lighting()
    }

    /// Lighting for the current seconds and flag (`0045b630..0045b86e`).
    pub fn lighting(&self) -> Lighting {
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
        let vectors = core::array::from_fn(|vector| {
            core::array::from_fn(|lane| PALETTES[p][vector][lane] * f + PALETTES[q][vector][lane] * g)
        });
        Lighting { vectors, fades: [first[0], first[1], first[2], second[0], second[1], second[2]] }
    }
}
