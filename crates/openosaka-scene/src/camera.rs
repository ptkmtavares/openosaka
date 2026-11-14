#![expect(clippy::neg_cmp_op_on_partial_ord, reason = "bit-exact source arithmetic: keep the original form")]
use crate::{SceneError, error::contract};
use openosaka_core::math::{self, Mat4, Vec3};

mod automatic;
mod manual;
mod movers;
mod queue;
mod setter;

use movers::candidate_mean;
pub use queue::CameraProviderQueue;
pub use setter::wait_band_point;

/// Overlook countdown and restart value: `O+0x28 = 4000f` (ctor `0040c43c`), copied to `O+0x24` on entry
/// (`0040c550`) and on each speed restart (`0040c5e7`).
const OVERLOOK_TIMER: f32 = 4_000.0;

/// Speed threshold `maxV0` = owner `B+0x58` (reader `0040adb0`; ctor literal `1.6f`, `0040a370`).
/// Live value in every oracle callback: `0x3fcccccd`.
const MAX_V0: f32 = 1.6;

/// `maxV1` = owner `B+0x5c` (ctor literal `1.0f`). Live value `0x3f800000` in every oracle callback.
const MAX_V1: f32 = 1.0;

/// `overlookTimeConst0` = owner `B+0x60` = 100.0 (live `0x42c80000`). Copied to the Track and Wait speed timers.
const SPEED_TIMER_RELOAD: f32 = 100.0;

/// `overlookTimeConst1` = owner `B+0x64` = 3000.0 (live `0x453b8000`). Copied to the Track and Wait count timers.
const COUNT_TIMER_RELOAD: f32 = 3_000.0;

/// Track `T+0x30` (ctor `0040b208`): Track→Wait countdown reset on any movement.
const TRACK_WAIT_RESET: f32 = 4_000.0;

/// Wait `W+0x34` (ctor `0040ba51`), copied to `W+0x30` on entry (`0040bba0`). Live `0x459c4000`.
const WAIT_EXPIRY_RESET: f32 = 5_000.0;

/// Auto target scalar `B+0x20` (`0040aa40`).
const AUTO_TARGET: f32 = 1_200.0;
/// Overlook target scalar `B+0x20` (`0040c5f7`).
const OVERLOOK_TARGET: f32 = 2_700.0;
/// Wait target scalar `B+0x20` (`0040bd99`).
const WAIT_TARGET: f32 = 800.0;

/// Limiter scalar box `[L+0x28, L+0x2c]` (`0040a330`): literals `0x44480000` (800) and `0x4528c000` (2700)
/// in the limiter initializer `0040a200` (CONFIRMED). The live scalar stayed within `[809.99, 2690.08]`.
const SCALAR_MIN: f32 = 800.0;
const SCALAR_MAX: f32 = 2_700.0;

/// Owner vector box `L` (`0040a2a0`): x in `[-500,450]`, y in `[-100,300]`, z in `[-200,350]`
/// (`0040a200` initializer).
const TARGET_MIN: Vec3 = [-500.0, -100.0, -200.0];
const TARGET_MAX: Vec3 = [450.0, 300.0, 350.0];

/// Speed scale `[4e43b8]` (16.666666) applied by `0040abb0`.
const SPEED_SCALE: f32 = f32::from_bits(0x4185_5555);

/// Track state constants. Ctor literals `0040b208`; the three values not written by the ctor (`T+0x3c`,
/// `T+0x40`) are zero in every oracle Track callback (raw words).
const TRACK_SCALAR_EPSILON: f32 = 10.0; // T+0x34
const TRACK_SCALAR_K3: f32 = f32::from_bits(0x3a51_b717); // T+0x38 = 0.0008
const TRACK_SCALAR_K2: f32 = 0.0; // T+0x3c, oracle raw 0
const TRACK_SCALAR_A4: f32 = 0.0; // T+0x40, oracle raw 0
const TRACK_VECTOR_EPSILON: f32 = 65.0; // T+0x44
const TRACK_VECTOR_K1: f32 = f32::from_bits(0x3b03_126f); // T+0x48 = 0.002
const TRACK_VECTOR_K2: f32 = f32::from_bits(0x3951_b717); // T+0x4c = 0.0002
const TRACK_VECTOR_A: f32 = 60.0; // T+0x50

/// Overlook constants: ctor `0040c43c`. `O+0x2c` and `O+0x3c` are 10.0 and `O+0x34`/`O+0x38`/`O+0x48` are 0 in
/// every oracle Overlook callback.
const OVERLOOK_SCALAR_EPSILON: f32 = 10.0; // O+0x2c
const OVERLOOK_SCALAR_K3: f32 = f32::from_bits(0x3a1d_4952); // O+0x30 = 0.0006
const OVERLOOK_SCALAR_K2: f32 = 0.0; // O+0x34, oracle raw 0
const OVERLOOK_SCALAR_A4: f32 = 0.0; // O+0x38, oracle raw 0
const OVERLOOK_VECTOR_EPSILON: f32 = 10.0; // O+0x3c
const OVERLOOK_VECTOR_K1: f32 = f32::from_bits(0x3a83_126f); // O+0x40 = 0.001
const OVERLOOK_VECTOR_K2: f32 = f32::from_bits(0x3951_b717); // O+0x44 = 0.0002
const OVERLOOK_VECTOR_A: f32 = 0.0; // O+0x48, oracle raw 0

/// Wait constants: ctor `0040ba51`. Every value below is constant in every oracle Wait callback
/// (raw state words), including the three that the ctor leaves unwritten.
const WAIT_BAND_INNER: f32 = f32::from_bits(0x3e4c_cccd); // W+0x38 = 0.2
const WAIT_BAND_OUTER: f32 = f32::from_bits(0x3ecc_cccd); // W+0x3c = 0.4
const WAIT_SCALAR_EPSILON: f32 = 10.0; // W+0x40
const WAIT_SCALAR_K3: f32 = f32::from_bits(0x3a83_126f); // W+0x44 = 0.001
const WAIT_SCALAR_K2: f32 = 0.0; // W+0x48, oracle raw 0
const WAIT_SCALAR_A4: f32 = 0.0; // W+0x4c, oracle raw 0
const WAIT_VECTOR_EPSILON: f32 = 24.0; // W+0x50
const WAIT_VECTOR_K1: f32 = f32::from_bits(0x3a51_b717); // W+0x54 = 0.0008
const WAIT_VECTOR_K2: f32 = f32::from_bits(0x3851_b717); // W+0x58 = 5e-5
const WAIT_VECTOR_A: f32 = 20.0; // W+0x5c

/// Manual orbit scale `0.004f` (`[4e4430]`, `0040cd0e`, `0040cd3a`): radians per unit of left-drag motion.
const MANUAL_SCALE: f32 = f32::from_bits(0x3b83_126f);

/// `M+0x18` constructor literal `2000.0` (`0040cb10`); the Manual enter overwrites it.
const MANUAL_RADIUS_CTOR: f32 = 2_000.0;

/// The selected camera behavior: the three automatic states of the source FSM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraFsm {
    /// Wide view (target scalar 2700) pulled toward the origin; entered when no or several candidates are tracked.
    Overlook,
    /// Follows the mean of the single accepted candidate; hands over to `Wait` when its track-to-wait timer expires.
    Track,
    /// Holds the view (target scalar 800) while the candidate stays inside the wait band; leaves when it exits it.
    Wait,
}

/// Source mode selected by comparing the return timer before subtracting `dt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMode {
    /// The FSM drives the camera (return timer expired).
    Automatic,
    /// Mouse or wheel input drives the camera while the return timer runs.
    Manual,
    /// Raw source initialization sentinel, replaced by timer-derived mode on update.
    Initial,
}

/// Explicit scalar camera constants for the measured reference profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraConfig {
    /// World X of the fixed eye position.
    pub eye_x: f32,
    /// World Z of the fixed eye position.
    pub eye_z: f32,
    /// Floor of the target's horizontal distance from the eye used to derive the eye height.
    pub minimum_radial_distance: f32,
    /// Numerator of the eye height: height = numerator / radial distance + offset.
    pub eye_height_numerator: f32,
    /// Constant added to the distance-derived eye height.
    pub eye_height_offset: f32,
    /// Multiplier from the FSM scalar to the projection field of view.
    pub fov_factor: f32,
    /// Projection aspect ratio (width over height).
    pub aspect: f32,
    /// Projection near plane distance.
    pub near: f32,
    /// Projection far plane distance.
    pub far: f32,
    /// Manual-mode return timer value set by a left drag or wheel notch; counts down by `dt`.
    pub wheel_timeout: f32,
    /// Epsilon of the look-at basis normalization when setting the view.
    pub normalization_epsilon: f32,
    /// CameraMode (`A+0x30c` = p, `0040d1e9`): true = Automatic with the return timer, false = Manual only.
    pub auto_enabled: bool,
}

/// Explicit input and observable output state of the selected source controller.
///
/// `scalar` and `target` are the owner outputs `B+0x48` and `B+0x4c`; `mean` and `previous_mean` are
/// `B+0x2c` and `B+0x3c`; `fsm` is the FSM current index `F+8`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraInitialState {
    /// Output scalar the projection field of view derives from.
    pub scalar: f32,
    /// Manual-mode return timer; automatic mode resumes once it is no longer positive.
    pub timer: f32,
    /// Look-at target.
    pub target: Vec3,
    /// Mean position of the previous update.
    pub previous_mean: Vec3,
    /// Mean position of the tracked candidates.
    pub mean: Vec3,
    /// Whether the FSM or the input drives the camera.
    pub mode: CameraMode,
    /// Current FSM state.
    pub fsm: CameraFsm,
}

/// Wrapper arguments and input-object reads of one camera callback (`0040d5f0`, `0040cbc0`).
///
/// `flag` is wrapper argument 2; the Manual update tests its low byte. `left_button` is the mouse object
/// `P+8` (`P.vt0(0)`); `shift` is LShift or RShift (`K.vt0(0x2a)`, `K.vt0(0x36)`). `mouse_dx`/`mouse_dy`
/// are the relative motion since the previous callback (`P+0x18`, `P+0x20`); `wheel` is `P+0x28`, 120 per
/// notch, wheel up positive. Motion and wheel are per-callback deltas, not absolute positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraInput {
    /// Wrapper argument 2: the Manual update tests it; `true` in normal play.
    pub flag: bool,
    /// Left mouse button held.
    pub left_button: bool,
    /// Either shift key held.
    pub shift: bool,
    /// Horizontal mouse motion since the previous callback.
    pub mouse_dx: i32,
    /// Vertical mouse motion since the previous callback.
    pub mouse_dy: i32,
    /// Wheel motion since the previous callback: 120 per notch, wheel up positive.
    pub wheel: i32,
}

impl Default for CameraInput {
    /// Normal play: the flag is set and no button, key, motion, or wheel is reported.
    fn default() -> Self {
        Self { flag: true, left_button: false, shift: false, mouse_dx: 0, mouse_dy: 0, wheel: 0 }
    }
}

/// Projection and consumed view captured together at one provider event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraMatrices {
    /// Perspective projection.
    pub projection: Mat4,
    /// View matrix.
    pub view: Mat4,
}

#[derive(Clone, Copy)]
struct CameraPose {
    local: Mat4,
    projection: Mat4,
}

/// Full source-visible controller state for inspection and oracle seeding.
///
/// Owner fields use the source `B` offsets in their comments; active-state timers are the source
/// state-object offsets. Inactive state timers are retained but are not observable in the source dumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraSourceState {
    /// B+0x48 output scalar.
    pub scalar: f32,
    /// B+0x4c output target.
    pub target: Vec3,
    /// B+0x2c current mean.
    pub mean: Vec3,
    /// B+0x3c previous mean.
    pub previous_mean: Vec3,
    /// B+0x20 target scalar.
    pub target_scalar: f32,
    /// B+0x24 previous target scalar.
    pub previous_target_scalar: f32,
    /// B+0x28 accepted candidate count.
    pub candidate_count: usize,
    /// B+0x38 previous accepted candidate count.
    pub previous_candidate_count: usize,
    /// A+0x2ac committed target.
    pub committed_target: Vec3,
    /// A+0x2b8 committed scalar.
    pub committed_scalar: f32,
    /// A+0x3d8 return timer.
    pub timer: f32,
    /// A+0x310 mode.
    pub mode: CameraMode,
    /// F+8 current FSM state.
    pub fsm: CameraFsm,
    /// F+4 requested FSM state.
    pub requested: CameraFsm,
    /// O+0x24 Overlook countdown.
    pub overlook_timer: f32,
    /// T+0x24 Track speed countdown.
    pub track_speed_timer: f32,
    /// T+0x28 Track count countdown.
    pub track_count_timer: f32,
    /// T+0x2c Track→Wait countdown.
    pub track_wait_timer: f32,
    /// W+0x24 byte flag.
    pub wait_flag: bool,
    /// W+0x28 Wait speed countdown.
    pub wait_speed_timer: f32,
    /// W+0x2c Wait count countdown.
    pub wait_count_timer: f32,
    /// M+0x18 Manual radius `|A.pos - A.ref|` (set by Manual enter).
    pub manual_radius: f32,
    /// W+0x30 Wait expiry countdown.
    pub wait_expiry: f32,
}

/// Source-driven automatic camera controller: owner `B`, FSM `F`, and the Eye/Target/Up setter.
///
/// Candidate positions are explicit source-event inputs. Forced-override branches (`B+0x68`) are
/// implemented from the contract; no source writer has been observed for them. Manual input wiring is
/// outside this type.
pub struct CameraController {
    config: CameraConfig,
    state: CameraInitialState,
    /// F+4: the requested FSM state; differs from `state.fsm` only between a request and its dispatch.
    requested: CameraFsm,
    pose: Option<CameraPose>,
    /// A+0x2ac / A+0x2b8: target and scalar last committed by `00409d60`.
    committed: (Vec3, f32),
    /// B+0x20 target scalar (1200 Auto, 2700 Overlook, 800 Wait) and B+0x24 its previous value.
    target_scalar: f32,
    previous_target_scalar: f32,
    /// B+0x28 accepted candidate count and B+0x38 its previous value.
    candidate_count: usize,
    previous_candidate_count: usize,
    /// B+0x68 override with forced vector B+0x6c and scalar B+0x78. No writer observed.
    forced: Option<(Vec3, f32)>,
    /// O+0x24 countdown.
    overlook_timer: f32,
    /// T+0x24 speed countdown.
    track_speed_timer: f32,
    /// T+0x28 count countdown.
    track_count_timer: f32,
    /// T+0x2c Track→Wait countdown; initial value is the first-entry raw word (`4000.0`).
    track_wait_timer: f32,
    /// W+0x24 byte flag: set by Wait entry and when d2 exceeds 0.2, cleared when the vector mover stops.
    wait_flag: bool,
    /// W+0x28 speed countdown.
    wait_speed_timer: f32,
    /// W+0x2c count countdown.
    wait_count_timer: f32,
    /// W+0x30 expiry countdown.
    wait_expiry: f32,
    /// NDC point of the last Wait band test (`004666c0` chain of the mean); cleared at each update.
    wait_chain: Option<Vec3>,
    /// M+0x18 Manual radius held while the left drag orbits; set by Manual enter (`0040cb60`).
    manual_radius: f32,
}

impl CameraController {
    /// Builds a controller with `config` constants, seeded from `initial`.
    pub fn new(config: CameraConfig, initial: CameraInitialState) -> Self {
        Self {
            config,
            requested: initial.fsm,
            committed: (initial.target, initial.scalar),
            // Ctor values of B+0x20 and B+0x24 (`0040a370`): both 1800.
            target_scalar: 1_800.0,
            previous_target_scalar: 1_800.0,
            state: initial,
            pose: None,
            candidate_count: 0,
            previous_candidate_count: 0,
            forced: None,
            overlook_timer: OVERLOOK_TIMER,
            track_speed_timer: SPEED_TIMER_RELOAD,
            track_count_timer: COUNT_TIMER_RELOAD,
            track_wait_timer: TRACK_WAIT_RESET,
            wait_flag: false,
            wait_speed_timer: SPEED_TIMER_RELOAD,
            wait_count_timer: COUNT_TIMER_RELOAD,
            wait_expiry: WAIT_EXPIRY_RESET,
            wait_chain: None,
            manual_radius: MANUAL_RADIUS_CTOR,
        }
    }

    /// Menu `CameraMode` setter (`0045a700` -> camera slot `+0x1c` `0040d240`): stores `A+0x30c`; the
    /// mode and timer state are untouched, a cleared flag makes every later update Manual.
    pub fn set_auto_enabled(&mut self, enabled: bool) {
        self.config.auto_enabled = enabled;
    }

    /// Current source scalar, timer, target, mean and selected FSM state.
    pub fn state(&self) -> CameraInitialState {
        self.state
    }

    /// NDC point of the last Wait band test (the `004666c0` chain of the mean); `None` when the last
    /// update did not reach that test.
    pub fn last_wait_chain(&self) -> Option<Vec3> {
        self.wait_chain
    }

    /// Full source-visible state, for inspection and oracle seeding.
    pub fn source_state(&self) -> CameraSourceState {
        CameraSourceState {
            scalar: self.state.scalar,
            target: self.state.target,
            mean: self.state.mean,
            previous_mean: self.state.previous_mean,
            target_scalar: self.target_scalar,
            previous_target_scalar: self.previous_target_scalar,
            candidate_count: self.candidate_count,
            previous_candidate_count: self.previous_candidate_count,
            committed_target: self.committed.0,
            committed_scalar: self.committed.1,
            timer: self.state.timer,
            mode: self.state.mode,
            fsm: self.state.fsm,
            requested: self.requested,
            overlook_timer: self.overlook_timer,
            track_speed_timer: self.track_speed_timer,
            track_count_timer: self.track_count_timer,
            track_wait_timer: self.track_wait_timer,
            wait_flag: self.wait_flag,
            wait_speed_timer: self.wait_speed_timer,
            wait_count_timer: self.wait_count_timer,
            wait_expiry: self.wait_expiry,
            manual_radius: self.manual_radius,
        }
    }

    /// Controller seeded from a full source-visible state. No Eye/Target/Up pose is generated until `set`.
    pub fn from_source_state(config: CameraConfig, source: CameraSourceState) -> Self {
        Self {
            config,
            state: CameraInitialState {
                scalar: source.scalar,
                timer: source.timer,
                target: source.target,
                previous_mean: source.previous_mean,
                mean: source.mean,
                mode: source.mode,
                fsm: source.fsm,
            },
            requested: source.requested,
            pose: None,
            committed: (source.committed_target, source.committed_scalar),
            target_scalar: source.target_scalar,
            previous_target_scalar: source.previous_target_scalar,
            candidate_count: source.candidate_count,
            previous_candidate_count: source.previous_candidate_count,
            forced: None,
            overlook_timer: source.overlook_timer,
            track_speed_timer: source.track_speed_timer,
            track_count_timer: source.track_count_timer,
            track_wait_timer: source.track_wait_timer,
            wait_flag: source.wait_flag,
            wait_speed_timer: source.wait_speed_timer,
            wait_count_timer: source.wait_count_timer,
            wait_expiry: source.wait_expiry,
            wait_chain: None,
            manual_radius: source.manual_radius,
        }
    }

    /// Ending-scene override (`cam+0x37c`, `+0x380`, `+0x38c`; `0040d260`/`0040d290`): while set, the
    /// wrapper selects Automatic and the Track/Wait/Overlook states take the forced vector and scalar.
    pub fn set_forced(&mut self, forced: Option<(Vec3, f32)>) {
        self.forced = forced;
    }

    /// Apply one source camera callback (`0040d5f0`): the return timer selects Manual or Automatic, then
    /// the selected container updates from `input` (Manual) or `candidates` (Automatic).
    ///
    /// The Wait band test evaluates the `004666c0` chain from the last commit; its NDC point is kept
    /// for [`Self::last_wait_chain`] until the next update.
    pub fn update(&mut self, dt: f32, input: CameraInput, candidates: &[Vec3]) -> Result<(), SceneError> {
        self.wait_chain = None;
        // With CameraMode p, input() (left button or wheel) restarts the return timer; the mode is Manual
        // while the timer is positive, and the timer then drops by dt. Without p the mode is always Manual.
        let mode = if self.config.auto_enabled {
            if input.left_button || input.wheel != 0 {
                self.state.timer = self.config.wheel_timeout;
            }
            if self.state.timer > 0.0 {
                self.state.timer -= dt;
                CameraMode::Manual
            } else {
                CameraMode::Automatic
            }
        } else {
            CameraMode::Manual
        };
        // 0040d64c: the forced byte selects Automatic after the timer logic (which still runs).
        let mode = if self.forced.is_some() { CameraMode::Automatic } else { mode };
        let previous_mode = self.state.mode;
        self.state.mode = mode;

        if mode == CameraMode::Manual {
            // 0040d6a0: Manual enter runs when the previous wrapper mode was not Manual.
            if previous_mode != CameraMode::Manual {
                self.manual_enter();
            }
            self.manual_update(input);
            return Ok(());
        }

        // 0040aa40 calls 0040aa00 whenever the previous wrapper mode was not Auto.
        if previous_mode != CameraMode::Automatic {
            self.automatic_enter();
        }
        self.previous_candidate_count = self.candidate_count;
        self.previous_target_scalar = self.target_scalar;
        self.target_scalar = AUTO_TARGET;
        self.state.previous_mean = self.state.mean;
        self.candidate_count = candidate_mean(candidates, &mut self.state.mean);

        // 0040aa40 dispatches the FSM before clamping and committing the outputs.
        self.dispatch(dt)?;

        for (value, (min, max)) in self.state.target.iter_mut().zip(TARGET_MIN.into_iter().zip(TARGET_MAX)) {
            *value = value.clamp(min, max);
        }
        self.state.scalar = self.state.scalar.clamp(SCALAR_MIN, SCALAR_MAX);
        self.committed = (self.state.target, self.state.scalar);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
