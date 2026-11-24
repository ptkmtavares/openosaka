//! Ending scene (`engine+0x230`), the G5 credits: factory `0041b4f0`, FSM `004e53d4`
//! (`0041d150`, `0041dd80`, `0040e320`).
//!
//! Modelled: the six FSM states with their timers and counters, the smoke particles with the
//! original RNG consumption, the EndRoll clip timeline, the mask alpha and gates, and the camera
//! override. Not modelled: the credit and smoke meshes, the window-height scale of the credits root,
//! and the audio calls themselves (BGM load/play/stop at `00458000`/`004580e0`/`00458120` are emitted
//! as [`AudioEvent`]s only).

use crate::Rng;
use crate::audio_event::AudioEvent;
use crate::controller::{Clip, content_clip_period};
use crate::registry::RegistryError;
use openosaka_core::math::Vec3;

/// The end-roll clip group (source `animation/ending/endRoll.hga`, member `ENDROLL`).
const ENDROLL_GROUP: &str = "endRoll";

/// EndRoll `animParam` constructor literal (`0x3f8ed917`, 1.116).
const ROLL_SPEED: f32 = 1.116;
/// Init constructor defaults `cameraDist` (1000) and `counterConst` (21000).
const CAMERA_DISTANCE: f32 = 1000.0;
const INIT_DURATION_MS: f32 = 21_000.0;
/// Eye override `(0, 100, -100)` written by Init.enter (`0040d260`).
const CAMERA_OVERRIDE: Vec3 = [0.0, 100.0, -100.0];
/// FadeOut defaults: `maskStartTime` 3000, `maskEndTime` 10000, `endTime` 10000.
const FADE_OUT_MASK_START_MS: f32 = 3_000.0;
const FADE_OUT_MASK_END_MS: f32 = 10_000.0;
const FADE_OUT_END_MS: f32 = 10_000.0;
/// FadeIn defaults: `maskStartTime` 1000, `maskEndTime` 4000.
const FADE_IN_MASK_START_MS: f32 = 1_000.0;
const FADE_IN_MASK_END_MS: f32 = 4_000.0;
/// EndRoll freezes from its fourth update on (`counter > 3`).
const FREEZE_FROM_ROLL_UPDATE: u32 = 4;
/// Exit finishes on its sixth update (`counter > 5`).
const EXIT_LAST_UPDATE: u32 = 6;

/// Smoke particles (`+0x44`, 64 × `0x28` bytes).
const PARTICLES: usize = 64;
/// Emission segment `(-35, 93, -150) → (35, 93, -150)` (`0041d1b0`).
const EMISSION_START: Vec3 = [-35.0, 93.0, -150.0];
const EMISSION_END: Vec3 = [35.0, 93.0, -150.0];
/// Age written to every particle by Init.enter; respawn happens above `LIFETIME` (10.0).
const SPAWN_AGE: f32 = 11.0;
const LIFETIME: f32 = 10.0;
/// `[4e436c]`: centre of the offset and velocity draws.
const HALF: f32 = 0.5;
/// `[4e5be8]` = 2^-10 (segment fraction, offset and velocity scale).
const UNIT_1024: f32 = 0.0009765625;
/// `[4e5be4]` = 2^-11 (second offset component).
const UNIT_2048: f32 = 0.00048828125;
/// `[4e5be0]` = 0.1 (velocity and alpha scale).
const TENTH: f32 = 0.1;
/// `[4e5a28]` = 10.0 (offset scale; alpha reference is `LIFETIME`).
const OFFSET_SCALE: f32 = 10.0;
/// `[4e5bd8]` (age rate scale).
const AGE_RATE_SCALE: f32 = 0.02222;
/// `[4e5bdc]` = -1/102.4 (start age scale).
const START_AGE_SCALE: f32 = -0.009765625;
/// `[4e5bd4]` = 2^-9 (rotation rate scale); the offset is `[4e3610]` = 1.0.
const ROTATION_RATE_SCALE: f32 = 0.001953125;
/// `[4e5bec]` = pi/180.
const DEG_TO_RAD: f32 = 0.017453289;
/// `0x38d1b717`: puff size while a particle has not started.
const HIDDEN_SIZE: f32 = 0.0001;

/// Phases in FSM index order (state vtables `004e5324`..`004e53b8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Entry phase.
    Entrypoint,
    /// Initial phase; smoke puffs are shown.
    Init,
    /// Fade out.
    FadeOut,
    /// End roll.
    EndRoll,
    /// Fade in.
    FadeIn,
    /// Exit phase.
    Exit,
}

impl Phase {
    /// Next FSM state, or completion after Exit. Source: FSM index order `004e53d4`.
    fn next(self) -> Option<Self> {
        match self {
            Self::Entrypoint => Some(Self::Init),
            Self::Init => Some(Self::FadeOut),
            Self::FadeOut => Some(Self::EndRoll),
            Self::EndRoll => Some(Self::FadeIn),
            Self::FadeIn => Some(Self::Exit),
            Self::Exit => None,
        }
    }
}

/// Result of one scene update (`0041d150`). `Frozen` skips the world, camera, actor and indicator
/// updates of that engine frame; both draw passes still run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneStep {
    /// Scene advances normally.
    Running,
    /// Engine frame skipped; both draw passes still run.
    Frozen,
    /// Scene has finished.
    Finished,
}

/// Presentation gates (`+0x134`): `root` is the indicator root `E`, `credits` is `X`, `mask` is `M`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Gates {
    /// Indicator root `E`.
    pub root: bool,
    /// Credits `X`.
    pub credits: bool,
    /// Mask `M`.
    pub mask: bool,
}

/// One smoke particle and the mesh values its last update produced.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Particle {
    /// Position (`+0/+4/+8`).
    pub position: Vec3,
    /// Velocity (`+0xc..+0x14`).
    pub velocity: Vec3,
    /// Age (`+0x18`).
    pub age: f32,
    /// Age increment per update (`+0x1c`).
    pub age_rate: f32,
    /// Rotation in degrees (`+0x20`).
    pub rotation: f32,
    /// Rotation increment per update (`+0x24`).
    pub rotation_rate: f32,
    /// Mesh translation of the last update (the position before that update's move).
    pub translation: Vec3,
    /// Mesh size of the last update (`+0x58`).
    pub size: f32,
    /// Mesh rotation of the last update in radians (`+0x54`).
    pub angle: f32,
    /// Material alpha of the last update.
    pub alpha: f32,
}

/// Scene action controller (`+0x38`) with its single `endRoll` clip. The queued command is consumed
/// by the first update; the clip is released when it finishes (`00402170`, state 1 path).
#[derive(Debug, Clone)]
struct RollController {
    period: f32,
    queued: bool,
    clip: Option<Clip>,
    /// Cursor of the last update that advanced the clip. The material transparencies keep their final values
    /// after the clip ends (the credits stay in their last state until the EndRoll exit).
    last_cursor: Option<f32>,
}

impl RollController {
    /// `00402170(scaled_dt)`: `scaled_dt` is the EndRoll `dt * animParam`.
    fn update(&mut self, scaled_dt: f32) {
        if self.queued && self.clip.is_none() {
            self.clip = Some(Clip::new(self.period));
            self.queued = false;
        }
        if let Some(clip) = self.clip.as_mut() {
            let alive = clip.advance(scaled_dt * crate::original::ANIMATION_DELTA_SCALE);
            self.last_cursor = Some(clip.cursor());
            if !alive {
                self.clip = None;
            }
        }
    }

    fn clear(&mut self) {
        self.queued = false;
        self.clip = None;
    }
}

/// Ending scene object (factory `0041b4f0`). Owned by the simulation while it runs.
#[derive(Debug, Clone)]
pub struct EndingScene {
    /// State currently entered, or none before entry and after completion. Source: FSM index `+8`.
    current: Option<Phase>,
    /// State requested by the update, or none for completion. Source: FSM index `+4`.
    requested: Option<Phase>,
    /// Engine dt of the running update (`+0xa44`, ms).
    dt_ms: f32,
    /// Set by EndRoll during the running update (`+0xa50 == 1`).
    frozen: bool,
    /// Timer of Init, FadeOut and FadeIn (ms).
    timer_ms: f32,
    /// Update counter of EndRoll and Exit.
    counter: u32,
    roll: RollController,
    smoke: [Particle; PARTICLES],
    mask_alpha: f32,
    gates: Gates,
    camera_override: Option<(Vec3, f32)>,
}

impl EndingScene {
    /// Factory state: ENTRYPOINT requested, nothing entered yet. `roll_period` is the `endRoll` clip
    /// period from [`roll_period`].
    pub fn new(roll_period: f32) -> Self {
        Self {
            current: None,
            requested: Some(Phase::Entrypoint),
            dt_ms: 0.0,
            frozen: false,
            timer_ms: 0.0,
            counter: 0,
            roll: RollController { period: roll_period, queued: false, clip: None, last_cursor: None },
            smoke: [Particle::default(); PARTICLES],
            mask_alpha: 0.0,
            gates: Gates::default(),
            camera_override: None,
        }
    }

    /// Current phase; `None` before the first update and after the scene finished.
    pub fn phase(&self) -> Option<Phase> {
        self.current
    }
    /// Timer of the timed phases (Init, FadeOut, FadeIn), ms.
    pub fn timer_ms(&self) -> f32 {
        self.timer_ms
    }
    /// Update counter of EndRoll and Exit.
    pub fn counter(&self) -> u32 {
        self.counter
    }
    /// Mask alpha (`M` material colour alpha; 0 transparent, 1 black).
    pub fn mask_alpha(&self) -> f32 {
        self.mask_alpha
    }
    /// Current presentation gates.
    pub fn gates(&self) -> Gates {
        self.gates
    }
    /// `endRoll` clip cursor in HGA units while the roll runs (the current update).
    pub fn roll_cursor(&self) -> Option<f32> {
        self.roll.clip.as_ref().map(Clip::cursor)
    }
    /// Cursor the material transparencies are sampled at: the running clip's cursor, or the final cursor once the
    /// clip has ended (the transparencies keep their last values until the EndRoll exit).
    pub fn roll_alpha_cursor(&self) -> Option<f32> {
        self.roll.clip.as_ref().map(Clip::cursor).or(self.roll.last_cursor)
    }
    /// Smoke puffs for the current scene state: empty outside Init and FadeOut.
    pub fn presented_smoke(&self) -> &[Particle] {
        if matches!(self.phase(), Some(Phase::Init | Phase::FadeOut)) { &self.smoke } else { &[] }
    }
    /// All smoke particles.
    pub fn particles(&self) -> &[Particle] {
        &self.smoke
    }
    /// Forced camera `(vector, scalar)` held from Init.enter until Exit.exit.
    pub fn camera_override(&self) -> Option<(Vec3, f32)> {
        self.camera_override
    }

    /// One scene update (`0041d150`) with the engine dt in ms. Draws from `rng` only in Init and
    /// FadeOut (smoke), in the same order as the original. The audio calls the update makes are appended to `audio`, in
    /// call order.
    pub fn update(&mut self, dt_ms: f32, rng: &mut Rng, audio: &mut Vec<AudioEvent>) -> SceneStep {
        self.dt_ms = dt_ms;
        self.frozen = false;
        if self.run_fsm(rng, audio) {
            if self.frozen { SceneStep::Frozen } else { SceneStep::Running }
        } else {
            self.finish(audio);
            SceneStep::Finished
        }
    }

    /// FSM update (`0041dd80`): transitions and state updates until a state keeps running. A state
    /// that returns false is replaced in the same call; the result is whether the requested state
    /// is still live.
    fn run_fsm(&mut self, rng: &mut Rng, audio: &mut Vec<AudioEvent>) -> bool {
        loop {
            if self.current != self.requested {
                if let Some(phase) = self.current {
                    self.exit(phase, audio);
                }
                self.current = self.requested;
                if let Some(phase) = self.current {
                    self.enter(phase, audio);
                }
            }
            let Some(phase) = self.requested else { break };
            if self.update_phase(phase, rng) {
                break;
            }
        }
        self.requested.is_some()
    }

    /// Finish (`0040e320`): exits the current state and clears both indices.
    fn finish(&mut self, audio: &mut Vec<AudioEvent>) {
        if let Some(phase) = self.current {
            self.exit(phase, audio);
        }
        self.current = None;
        self.requested = None;
    }

    fn request_next(&mut self) {
        self.requested = self.requested.and_then(Phase::next);
    }

    fn enter(&mut self, phase: Phase, audio: &mut Vec<AudioEvent>) {
        match phase {
            Phase::Entrypoint => {}
            Phase::Init => {
                self.camera_override = Some((CAMERA_OVERRIDE, CAMERA_DISTANCE));
                audio.push(AudioEvent::LoadMusic);
                for particle in &mut self.smoke {
                    particle.age = SPAWN_AGE;
                }
                self.timer_ms = 0.0;
            }
            Phase::FadeOut => {
                self.gates.root = true;
                audio.push(AudioEvent::PlayMusic);
                self.gates.mask = true;
                self.mask_alpha = 0.0;
                self.timer_ms = 0.0;
            }
            Phase::EndRoll => {
                self.gates.credits = true;
                self.roll.queued = true;
                self.counter = 0;
            }
            Phase::FadeIn => {
                self.gates.mask = true;
                self.mask_alpha = 1.0;
                self.timer_ms = 0.0;
            }
            Phase::Exit => self.counter = 0,
        }
    }

    fn exit(&mut self, phase: Phase, audio: &mut Vec<AudioEvent>) {
        match phase {
            Phase::Entrypoint | Phase::Init => {}
            Phase::FadeOut => self.mask_alpha = 1.0,
            Phase::EndRoll => {
                self.gates.credits = false;
                audio.push(AudioEvent::UnloadMusic);
                self.roll.clear();
            }
            Phase::FadeIn => self.gates.root = false,
            Phase::Exit => self.camera_override = None,
        }
    }

    /// State update (`vt+0c`): `true` keeps this state; `false` requests the next one.
    fn update_phase(&mut self, phase: Phase, rng: &mut Rng) -> bool {
        match phase {
            Phase::Entrypoint => {
                self.request_next();
                false
            }
            Phase::Init => {
                self.timer_ms += self.dt_ms;
                self.update_smoke(rng);
                if self.timer_ms >= INIT_DURATION_MS {
                    self.request_next();
                }
                true
            }
            Phase::FadeOut => {
                self.timer_ms += self.dt_ms;
                self.update_smoke(rng);
                if self.timer_ms >= FADE_OUT_MASK_START_MS {
                    self.mask_alpha = ramp(self.timer_ms, FADE_OUT_MASK_START_MS, FADE_OUT_MASK_END_MS).min(1.0);
                }
                if self.timer_ms >= FADE_OUT_END_MS {
                    self.request_next();
                    false
                } else {
                    true
                }
            }
            Phase::EndRoll => {
                self.counter += 1;
                if self.counter >= FREEZE_FROM_ROLL_UPDATE {
                    self.gates.mask = false;
                    self.frozen = true;
                }
                self.roll.update(self.dt_ms * ROLL_SPEED);
                if self.roll.clip.is_some() {
                    true
                } else {
                    self.request_next();
                    false
                }
            }
            Phase::FadeIn => {
                self.timer_ms += self.dt_ms;
                if self.timer_ms >= FADE_IN_MASK_START_MS {
                    self.mask_alpha = (1.0 - ramp(self.timer_ms, FADE_IN_MASK_START_MS, FADE_IN_MASK_END_MS)).max(0.0);
                }
                if self.timer_ms >= FADE_IN_MASK_END_MS {
                    self.request_next();
                    false
                } else {
                    true
                }
            }
            Phase::Exit => {
                self.counter += 1;
                if self.counter >= EXIT_LAST_UPDATE {
                    self.request_next();
                }
                true
            }
        }
    }

    /// Smoke update of one Init or FadeOut update (`0041d220`): each particle in index order.
    fn update_smoke(&mut self, rng: &mut Rng) {
        for particle in &mut self.smoke {
            update_particle(particle, rng);
        }
    }
}

/// Period of the end-roll clip (`anims/endRoll.glb`) loaded from `store`.
pub fn roll_period(store: &openosaka_content::ContentStore) -> Result<f32, RegistryError> {
    content_clip_period(store, ENDROLL_GROUP)
}

/// `(time - start) / (end - start)`. The x87 control word of the original is `007f` (single precision),
/// so each operation rounds to f32 exactly like this expression.
fn ramp(time: f32, start: f32, end: f32) -> f32 {
    (time - start) / (end - start)
}

/// Particle update (`00457540`): respawn above `LIFETIME`, then age and rotation steps, the mesh
/// values, and the move for particles that have started.
fn update_particle(particle: &mut Particle, rng: &mut Rng) {
    if particle.age > LIFETIME {
        respawn(particle, rng);
    }
    particle.age += particle.age_rate;
    particle.rotation += particle.rotation_rate;
    particle.translation = particle.position;
    if particle.age > 0.0 {
        for axis in 0..3 {
            particle.position[axis] += particle.velocity[axis];
        }
        particle.size = particle.age;
    } else {
        particle.size = HIDDEN_SIZE;
    }
    particle.angle = particle.rotation * DEG_TO_RAD;
    particle.alpha = (LIFETIME - particle.age) * TENTH;
}

/// Respawn (`00457230`): eleven draws from the shared LCG, in this order. The first draw is
/// discarded by the original.
fn respawn(particle: &mut Particle, rng: &mut Rng) {
    rng.next_u15();
    let fraction = unsigned_10(rng) * UNIT_1024;
    for axis in 0..3 {
        let span = EMISSION_END[axis] - EMISSION_START[axis];
        particle.position[axis] = EMISSION_START[axis] + span * fraction;
    }
    let offset = [offset_draw(rng, UNIT_1024), offset_draw(rng, UNIT_2048), offset_draw(rng, UNIT_1024)];
    let unit = normalize(offset);
    for axis in 0..3 {
        particle.position[axis] += unit[axis] * OFFSET_SCALE;
    }
    let velocity = normalize([offset_draw(rng, UNIT_1024), 2.0, offset_draw(rng, UNIT_1024)]);
    particle.velocity = velocity.map(|component| component * TENTH);
    particle.age = index_1023(rng) * START_AGE_SCALE;
    particle.age_rate = (unsigned_10(rng) * UNIT_1024 + HALF) * AGE_RATE_SCALE;
    particle.rotation = (u32::from(rng.next_u15()) % 360) as f32;
    particle.rotation_rate = index_1023(rng) * ROTATION_RATE_SCALE - 1.0;
}

/// `rand() & 1023`. The LCG returns 15 bits, so the original's sign-fix branch never runs.
fn unsigned_10(rng: &mut Rng) -> f32 {
    (u32::from(rng.next_u15()) & 0x3ff) as f32
}

/// `rand() % 1023 + 1`.
fn index_1023(rng: &mut Rng) -> f32 {
    (u32::from(rng.next_u15()) % 1023 + 1) as f32
}

/// Offset component in (-0.5, 0.5): `(rand() % 1023 + 1) * scale - 0.5`.
fn offset_draw(rng: &mut Rng, scale: f32) -> f32 {
    index_1023(rng) * scale - HALF
}

/// `D3DXVec3Normalize` (`00464970` → import `475b57`) of the original, as the shared form
/// [`openosaka_core::math::normalize`] with the SDK's zero-length threshold (`0x28...`, as in the camera look-at). The
/// original takes `RSQRTSS` and a Newton step; the shared form divides exactly, so a result is within the last bits of
/// the original's. CONFIRMED against 64 captured particle velocities and 64 captured billboard matrices.
fn normalize(v: Vec3) -> Vec3 {
    openosaka_core::math::normalize(v, 1.4210855e-14)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::close_to_original;

    /// Present record of the 64 particles of natural-04 frame 102 (see the file header; ten words per `particle` line).
    const CAPTURE: &str = include_str!("../../openosaka-scene/tests/data/ending_smoke_world.txt");

    /// The velocity is fixed at respawn: `normalize((rand % 1023 + 1) * 2^-10 - 0.5, 2, (rand % 1023 + 1) * 2^-10 - 0.5) * 0.1`
    /// (`00457230`), stored unchanged until the next respawn. Every captured velocity must be reproduced, to within the
    /// last bits that the original's `RSQRTSS` leaves (`openosaka_testkit::ORIGINAL_ULPS`), by some pair of draws.
    #[test]
    fn captured_particle_velocities_are_normalised_like_d3dx() {
        let mut matched = 0;
        for line in CAPTURE.lines().filter_map(|line| line.strip_prefix("particle ")) {
            let words: Vec<f32> = line.split(' ').map(|word| f32::from_bits(word.parse().unwrap())).collect();
            let velocity = [words[3], words[4], words[5]];
            // Draws whose offset is within the estimate from the ratio to the fixed y component.
            let near = |component: f32| -> Vec<f32> {
                let estimate = 2.0 * component / velocity[1];
                (1..=1023)
                    .map(|draw| draw as f32 * UNIT_1024 - HALF)
                    .filter(|x| (x - estimate).abs() < 4.0e-3)
                    .collect()
            };
            matched += usize::from(near(velocity[0]).into_iter().any(|x| {
                near(velocity[2]).into_iter().any(|z| {
                    let computed = normalize([x, 2.0, z]).map(|component| component * TENTH);
                    computed.iter().zip(velocity).all(|(computed, captured)| close_to_original(*computed, captured))
                })
            }));
        }
        assert_eq!(matched, 64);
    }
}
