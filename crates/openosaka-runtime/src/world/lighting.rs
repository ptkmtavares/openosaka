//! Optional fluorescent-room presentation. Authoritative lighting and its clock stay unchanged.
//! Times are effective update milliseconds; this module never observes rendering or wall time.

use openosaka_sim::{Tables, simulation::Simulation, world::Lighting};

/// Cold ambient tint the room passes through while the lamp switches off (the ambient row's RGB): 8-bit RGB
/// `(46, 74, 98)` as unit floats.
const CYAN: [f32; 3] = [46.0 / 255.0, 74.0 / 255.0, 98.0 / 255.0];
/// Per-channel tint of the switch-on starter flash (cold white).
const FLASH: [f32; 3] = [0.92, 0.96, 1.0];
/// Length of the switch-off transition.
const TURN_OFF_MS: f32 = 250.0;
/// The additional lamp's contribution reaches zero this long into the switch-off.
const TURN_OFF_LAMP_MS: f32 = 45.0;
/// The ambient holds the full cold tint until this long into the switch-off, then eases back to the room colours.
const TURN_OFF_HOLD_MS: f32 = 80.0;
/// Length of the switch-on transition.
const TURN_ON_MS: f32 = 500.0;
/// The switch-on keeps the previous (dark) colours until this long in, then the starter flash begins.
const TURN_ON_DARK_MS: f32 = 400.0;
/// The starter flash ends this long into the switch-on; the remainder settles to the room colours.
const TURN_ON_FLASH_MS: f32 = 420.0;
/// Starter flash peak relative to the steady room colour: a 70% flash versus the 50% steady level.
const FLASH_GAIN: f32 = 0.7 / 0.5;

/// The two light rows the transition changes: the point (lamp) row and the ambient row, as RGBA.
type Colors = [[f32; 4]; 2];

/// Where the lamp is in its switching; the elapsed times are in milliseconds.
#[derive(Clone, Copy)]
enum LightState {
    On,
    Off,
    TurningOff { elapsed: f32 },
    TurningOn { elapsed: f32 },
}

/// The lamp's switch transition: remembers the flag and the colours shown so that a reversal starts from what is
/// displayed, not from the old source endpoint.
pub(super) struct LampTransition {
    /// The lamp flag of the previous update; `None` before the first.
    lit: Option<bool>,
    /// Where the switching is.
    state: LightState,
    /// The colours a switching started from.
    from: Colors,
    /// The colours shown by the last update.
    current: Colors,
}

/// Linear blend of `a` to `b` at `t` in `0..=1`.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Smoothstep of `t` in `0..=1`.
fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// The point and ambient rows of the lighting vectors.
fn colors(vectors: &[[f32; 4]; 4]) -> Colors {
    [vectors[0], vectors[1]]
}

impl LampTransition {
    /// A transition that has seen no update yet: the first one never invents a flash.
    pub(super) fn new() -> Self {
        Self { lit: None, state: LightState::Off, from: [[0.0; 4]; 2], current: [[0.0; 4]; 2] }
    }

    /// The lighting of this update: the authoritative one, with the lamp's transition applied when `enabled`. `flag` is the
    /// clock's lamp flag before the update's step.
    pub(super) fn present(&mut self, tables: &Tables<'_>, sim: &Simulation<'_>, flag: bool, enabled: bool) -> Lighting {
        let mut lighting = *sim.lighting();
        if enabled {
            let affected = if self.changed(flag) {
                let mut alternate = *sim.clock();
                alternate.flag = !flag;
                alternate.lighting(tables).vectors[..2] != lighting.vectors[..2]
            } else {
                true
            };
            self.apply(flag, affected, sim.last_dt(), &mut lighting.vectors);
        }
        lighting
    }

    /// Whether the lamp flag `lit` differs from the previous update's.
    fn changed(&self, lit: bool) -> bool {
        self.lit.is_some_and(|old| old != lit)
    }

    /// Advances the transition by `dt_ms` and writes the colours to show into the point and ambient rows of `vectors`
    /// (the source values of this update). `affected` is false when the source flag has no lighting effect (daytime).
    /// First initialization never invents a switch-on flash. Reversals start at the currently displayed colors, not an
    /// old source endpoint.
    fn apply(&mut self, lit: bool, affected: bool, dt_ms: f32, vectors: &mut [[f32; 4]; 4]) {
        let target = colors(vectors);
        if self.lit.is_none() || !affected {
            self.lit = Some(lit);
            self.state = if lit { LightState::On } else { LightState::Off };
            self.current = target;
            return;
        }
        let changed = self.changed(lit);
        if changed {
            self.lit = Some(lit);
            self.from = self.current;
            self.state =
                if lit { LightState::TurningOn { elapsed: 0.0 } } else { LightState::TurningOff { elapsed: 0.0 } };
        }
        let dt = if changed { 0.0 } else { dt_ms.max(0.0) };
        self.current = target;
        match self.state {
            LightState::On | LightState::Off => {}
            LightState::TurningOff { elapsed } => {
                let t = (elapsed + dt).min(TURN_OFF_MS);
                self.state = if t >= TURN_OFF_MS { LightState::Off } else { LightState::TurningOff { elapsed: t } };
                if t < TURN_OFF_LAMP_MS {
                    let u = t / TURN_OFF_LAMP_MS;
                    // The *additional lamp* reaches zero at `TURN_OFF_LAMP_MS`; night illumination remains.
                    let contribution = (1.0 - u).powi(3);
                    for (axis, &cold) in CYAN.iter().enumerate() {
                        self.current[0][axis] = mix(target[0][axis], self.from[0][axis], contribution);
                        self.current[1][axis] = mix(self.from[1][axis], cold, ease(u));
                    }
                } else if t < TURN_OFF_HOLD_MS {
                    self.current[1][..3].copy_from_slice(&CYAN);
                } else if t < TURN_OFF_MS {
                    let u = ease((t - TURN_OFF_HOLD_MS) / (TURN_OFF_MS - TURN_OFF_HOLD_MS));
                    for (axis, &cold) in CYAN.iter().enumerate() {
                        self.current[1][axis] = mix(cold, target[1][axis], u);
                    }
                }
            }
            LightState::TurningOn { elapsed } => {
                let t = (elapsed + dt).min(TURN_ON_MS);
                self.state = if t >= TURN_ON_MS { LightState::On } else { LightState::TurningOn { elapsed: t } };
                if t < TURN_ON_DARK_MS {
                    self.current = self.from;
                } else if t < TURN_ON_MS {
                    // A `FLASH_GAIN` flash on the source's normal endpoint from `TURN_ON_DARK_MS` to `TURN_ON_FLASH_MS`,
                    // then it settles to the original room colors by `TURN_ON_MS`.
                    let settle = if t < TURN_ON_FLASH_MS {
                        0.0
                    } else {
                        ease((t - TURN_ON_FLASH_MS) / (TURN_ON_MS - TURN_ON_FLASH_MS))
                    };
                    for row in 0..2 {
                        let peak = target[row][..3].iter().copied().fold(0.0_f32, f32::max) * FLASH_GAIN;
                        for (axis, &white_blue) in FLASH.iter().enumerate() {
                            self.current[row][axis] = mix(peak * white_blue, target[row][axis], settle);
                        }
                    }
                }
            }
        }
        // Only point/ambient RGB are changed. Alpha, other light families and
        // sky/window gate/material values retain the original update's values.
        for (output, current) in vectors.iter_mut().zip(self.current.iter()).take(2) {
            output[..3].copy_from_slice(&current[..3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: [[f32; 4]; 4] = [[0.8, 0.8, 0.8, 1.0], [0.2, 0.2, 0.3, 1.0], [0.75; 4], [0.5; 4]];
    const NIGHT: [[f32; 4]; 4] = [[0.3, 0.3, 0.6, 1.0], [0.2, 0.2, 0.5, 1.0], [0.3; 4], [0.3; 4]];

    #[test]
    fn lamp_cut_cold_hold_and_night_endpoint_follow_the_requested_times() {
        let mut light = LampTransition::new();
        let mut on = ON;
        light.apply(true, true, 0.0, &mut on);
        assert_eq!(on, ON); // No startup flash.
        let mut off = NIGHT;
        light.apply(false, true, 0.0, &mut off);
        assert_eq!(&off[..2], &ON[..2]);
        off = NIGHT;
        light.apply(false, true, TURN_OFF_LAMP_MS, &mut off);
        assert_eq!(off[0], NIGHT[0]);
        assert_eq!(&off[1][..3], &CYAN);
        assert_eq!(&off[2..], &NIGHT[2..]);
        // One millisecond short of the hold's end the ambient is still the cold tint.
        off = NIGHT;
        light.apply(false, true, TURN_OFF_HOLD_MS - TURN_OFF_LAMP_MS - 1.0, &mut off);
        assert_eq!(&off[1][..3], &CYAN);
        // The rest of the switch-off ends on the night colours.
        off = NIGHT;
        light.apply(false, true, TURN_OFF_MS - (TURN_OFF_HOLD_MS - 1.0), &mut off);
        assert_eq!(off, NIGHT);
    }

    #[test]
    fn starter_waits_400ms_flashes_above_steady_then_settles_at_500ms() {
        let mut light = LampTransition::new();
        let mut frame = NIGHT;
        light.apply(false, true, 0.0, &mut frame);
        frame = ON;
        light.apply(true, true, 0.0, &mut frame);
        assert_eq!(&frame[..2], &NIGHT[..2]);
        frame = ON;
        light.apply(true, true, TURN_ON_DARK_MS - 1.0, &mut frame);
        assert_eq!(&frame[..2], &NIGHT[..2]);
        frame = ON;
        light.apply(true, true, 1.0, &mut frame);
        let flash = frame;
        assert!(flash[0][0] > ON[0][0] && flash[0][2] > flash[0][0]);
        assert_eq!(flash[0][2], ON[0][2] * FLASH_GAIN);
        // The flash holds until `TURN_ON_FLASH_MS`.
        frame = ON;
        light.apply(true, true, TURN_ON_FLASH_MS - TURN_ON_DARK_MS - 1.0, &mut frame);
        assert_eq!(frame, flash);
        // The settling ends at `TURN_ON_MS` on the room colours.
        frame = ON;
        light.apply(true, true, TURN_ON_MS - (TURN_ON_FLASH_MS - 1.0), &mut frame);
        assert_eq!(frame, ON);
    }

    #[test]
    fn reversal_and_zero_dt_preserve_current_colors_without_restart_on_render() {
        let mut light = LampTransition::new();
        let mut frame = ON;
        light.apply(true, true, 0.0, &mut frame);
        frame = NIGHT;
        light.apply(false, true, 0.0, &mut frame);
        frame = NIGHT;
        light.apply(false, true, 20.0, &mut frame);
        let partial = colors(&frame);
        frame = ON;
        light.apply(true, true, 16.0, &mut frame);
        assert_eq!(colors(&frame), partial);
        for _ in 0..100 {
            frame = ON;
            light.apply(true, true, 0.0, &mut frame);
            assert_eq!(colors(&frame), partial);
        }
        frame = ON;
        light.apply(true, true, TURN_ON_MS, &mut frame);
        assert_eq!(frame, ON);
    }

    #[test]
    fn daytime_flag_changes_do_not_create_a_starter_flash_or_global_filter() {
        let mut light = LampTransition::new();
        let mut frame = ON;
        light.apply(false, false, 0.0, &mut frame);
        light.apply(true, false, TURN_ON_DARK_MS, &mut frame);
        assert_eq!(frame, ON);
        light.apply(true, true, 100.0, &mut frame);
        assert_eq!(frame, ON);
    }
}
