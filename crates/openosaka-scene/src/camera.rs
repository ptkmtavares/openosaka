#![expect(
    clippy::neg_cmp_op_on_partial_ord,
    reason = "the source's `!(a > b)` is true for NaN, unlike `a <= b`; the comparison form keeps that behaviour"
)]
use crate::{SceneError, error::contract};
use openosaka_core::math::{self, Mat4, Vec3};

mod automatic;
mod glide;
mod manual;
mod movers;
mod setter;
mod shot;

use glide::Glide;
use movers::candidate_mean;
pub(crate) use setter::ShownCamera;
pub use setter::wait_band_point;
use shot::ShotMove;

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

/// Lower bound of the limiter scalar box `[L+0x28, L+0x2c]` (`0040a330`): literal `0x44480000` (800) in the limiter
/// initializer `0040a200` (CONFIRMED). The live scalar stayed within `[809.99, 2690.08]`.
const SCALAR_MIN: f32 = 800.0;
/// Upper bound of the limiter scalar box: literal `0x4528c000` (2700) in `0040a200` (CONFIRMED).
const SCALAR_MAX: f32 = 2_700.0;

/// Lower corner of the owner vector box `L` (`0040a2a0`): x `-500`, y `-100`, z `-200` (`0040a200` initializer).
const TARGET_MIN: Vec3 = [-500.0, -100.0, -200.0];
/// Upper corner of the owner vector box `L` (`0040a2a0`): x `450`, y `300`, z `350` (`0040a200` initializer).
const TARGET_MAX: Vec3 = [450.0, 300.0, 350.0];

/// Speed scale `[4e43b8]` (16.666666) applied by `0040abb0`.
const SPEED_SCALE: f32 = 16.666666;

// Track state constants. Ctor literals `0040b208`; the two values not written by the ctor (`T+0x3c`, `T+0x40`) are
// zero in every oracle Track callback (raw words).
/// Track scalar mover epsilon (`T+0x34`).
const TRACK_SCALAR_EPSILON: f32 = 10.0;
/// Track scalar mover `k3` (`T+0x38`).
const TRACK_SCALAR_K3: f32 = 0.0008;
/// Track scalar mover `k2` (`T+0x3c`, oracle raw 0).
const TRACK_SCALAR_K2: f32 = 0.0;
/// Track scalar mover `a4` (`T+0x40`, oracle raw 0).
const TRACK_SCALAR_A4: f32 = 0.0;
/// Track vector mover epsilon (`T+0x44`).
const TRACK_VECTOR_EPSILON: f32 = 65.0;
/// Track vector mover `k1` (`T+0x48`).
const TRACK_VECTOR_K1: f32 = 0.002;
/// Track vector mover `k2` (`T+0x4c`).
const TRACK_VECTOR_K2: f32 = 0.0002;
/// Track vector mover `a` (`T+0x50`).
const TRACK_VECTOR_A: f32 = 60.0;

// Overlook constants: ctor `0040c43c`. `O+0x2c` and `O+0x3c` are 10.0 and `O+0x34`/`O+0x38`/`O+0x48` are 0 in every
// oracle Overlook callback.
/// Overlook scalar mover epsilon (`O+0x2c`).
const OVERLOOK_SCALAR_EPSILON: f32 = 10.0;
/// Overlook scalar mover `k3` (`O+0x30`).
const OVERLOOK_SCALAR_K3: f32 = 0.0006;
/// Overlook scalar mover `k2` (`O+0x34`, oracle raw 0).
const OVERLOOK_SCALAR_K2: f32 = 0.0;
/// Overlook scalar mover `a4` (`O+0x38`, oracle raw 0).
const OVERLOOK_SCALAR_A4: f32 = 0.0;
/// Overlook vector mover epsilon (`O+0x3c`).
const OVERLOOK_VECTOR_EPSILON: f32 = 10.0;
/// Overlook vector mover `k1` (`O+0x40`).
const OVERLOOK_VECTOR_K1: f32 = 0.001;
/// Overlook vector mover `k2` (`O+0x44`).
const OVERLOOK_VECTOR_K2: f32 = 0.0002;
/// Overlook vector mover `a` (`O+0x48`, oracle raw 0).
const OVERLOOK_VECTOR_A: f32 = 0.0;

// Wait constants: ctor `0040ba51`. Every value below is constant in every oracle Wait callback (raw state words),
// including the three that the ctor leaves unwritten.
/// Inner edge of the wait band (`W+0x38`).
const WAIT_BAND_INNER: f32 = 0.2;
/// Outer edge of the wait band (`W+0x3c`).
const WAIT_BAND_OUTER: f32 = 0.4;
/// Wait scalar mover epsilon (`W+0x40`).
const WAIT_SCALAR_EPSILON: f32 = 10.0;
/// Wait scalar mover `k3` (`W+0x44`).
const WAIT_SCALAR_K3: f32 = 0.001;
/// Wait scalar mover `k2` (`W+0x48`, oracle raw 0).
const WAIT_SCALAR_K2: f32 = 0.0;
/// Wait scalar mover `a4` (`W+0x4c`, oracle raw 0).
const WAIT_SCALAR_A4: f32 = 0.0;
/// Wait vector mover epsilon (`W+0x50`).
const WAIT_VECTOR_EPSILON: f32 = 24.0;
/// Wait vector mover `k1` (`W+0x54`).
const WAIT_VECTOR_K1: f32 = 0.0008;
/// Wait vector mover `k2` (`W+0x58`).
const WAIT_VECTOR_K2: f32 = 0.00005;
/// Wait vector mover `a` (`W+0x5c`).
const WAIT_VECTOR_A: f32 = 20.0;
/// Ctor value of the target scalar `B+0x20` and its previous value `B+0x24` (`0040a370`).
const CONSTRUCTOR_TARGET_SCALAR: f32 = 1_800.0;

/// Manual orbit scale `0.004f` (`[4e4430]`, `0040cd0e`, `0040cd3a`): radians per unit of left-drag motion.
const MANUAL_SCALE: f32 = 0.004;

/// Motion of one press, in camera input units, up to which it still counts as a click for
/// [`CameraController::player_holds`]: the window's click slop of 8 pixels.
const DRAG_SLOP: i64 = 8;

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

/// Scalar constants of the original's camera setter and limiter configuration (the camera owner's parameters read
/// from the reference profile).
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
/// Candidate positions are explicit source-event inputs. The forced override (`B+0x68`) is written by the ending
/// scene (`cam+0x37c`, `0040d260`) through [`CameraController::set_forced`]; Manual input is an argument of
/// [`CameraController::update`].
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
    /// B+0x68 override with forced vector B+0x6c and scalar B+0x78, written by the ending scene.
    forced: Option<(Vec3, f32)>,
    /// The framing of a mod's shot and the move to it.
    shot: Option<(Vec3, f32)>,
    shot_move: ShotMove,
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
    /// Motion of the left button's current press. Not in the original, which [`Self::player_holds`] does not change.
    press_motion: [i32; 2],
    /// Whether a drag or the wheel restarted the return timer that runs.
    player_moved: bool,
    /// How far the view is behind the committed pair after the player moves it. Not in the original.
    glide: Glide,
}

/// `target` inside the source's box.
fn clamped(target: Vec3) -> Vec3 {
    std::array::from_fn(|axis| target[axis].clamp(TARGET_MIN[axis], TARGET_MAX[axis]))
}

impl CameraController {
    /// Builds a controller with `config` constants, seeded from `initial`.
    pub fn new(config: CameraConfig, initial: CameraInitialState) -> Self {
        Self {
            config,
            requested: initial.fsm,
            committed: (initial.target, initial.scalar),
            // Ctor values of B+0x20 and B+0x24 (`0040a370`).
            target_scalar: CONSTRUCTOR_TARGET_SCALAR,
            previous_target_scalar: CONSTRUCTOR_TARGET_SCALAR,
            state: initial,
            pose: None,
            candidate_count: 0,
            previous_candidate_count: 0,
            forced: None,
            shot: None,
            shot_move: ShotMove::default(),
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
            press_motion: [0; 2],
            player_moved: false,
            glide: Glide::default(),
        }
    }

    /// Menu `CameraMode` setter (`0045a700` -> camera slot `+0x1c` `0040d240`): stores `A+0x30c`; the
    /// mode and timer state are untouched, a cleared flag makes every later update Manual.
    pub fn set_auto_enabled(&mut self, enabled: bool) {
        self.config.auto_enabled = enabled;
    }

    /// Whether the view glides to where a drag or a zoom puts the camera (`modern.smooth_camera`) instead of jumping
    /// there; off in a new controller. The committed pair is the same either way.
    pub fn set_smooth(&mut self, smooth: bool) {
        self.glide.set_enabled(smooth);
    }

    /// Whether the menu enables the automatic camera.
    pub fn auto_enabled(&self) -> bool {
        self.config.auto_enabled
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
            shot: None,
            shot_move: ShotMove::default(),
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
            press_motion: [0; 2],
            player_moved: false,
            glide: Glide::default(),
        }
    }

    /// Whether the player's drag or wheel holds the camera. A click that does not move restarts the return timer too,
    /// as in the original, but holds nothing a mod's shot has to give way to.
    pub fn player_holds(&self) -> bool {
        self.player_moved && self.state.timer > 0.0
    }

    /// Notes whether `input` moves the camera: a wheel notch, or a press that has travelled past [`DRAG_SLOP`].
    fn follow_press(&mut self, input: CameraInput) {
        if input.left_button {
            let [x, y] = &mut self.press_motion;
            (*x, *y) = (x.saturating_add(input.mouse_dx), y.saturating_add(input.mouse_dy));
        } else {
            self.press_motion = [0; 2];
        }
        let [x, y] = self.press_motion.map(i64::from);
        self.player_moved |= input.wheel != 0 || x * x + y * y > DRAG_SLOP * DRAG_SLOP;
    }

    /// Ending-scene override (`cam+0x37c`, `+0x380`, `+0x38c`; `0040d260`/`0040d290`): while set, the
    /// wrapper selects Automatic and the Track/Wait/Overlook states take the forced vector and scalar.
    pub fn set_forced(&mut self, forced: Option<(Vec3, f32)>) {
        self.forced = forced;
    }

    /// The framing of a mod's shot, which the camera glides to and holds while it is set. The ending's override wins over it.
    pub fn set_shot(&mut self, shot: Option<(Vec3, f32)>) {
        self.shot = shot;
    }

    /// Apply one source camera callback (`0040d5f0`): the return timer selects Manual or Automatic, then
    /// the selected container updates from `input` (Manual) or `candidates` (Automatic). `dt` is in milliseconds,
    /// the unit of every timer constant of this controller.
    ///
    /// The Wait band test evaluates the `004666c0` chain from the last commit; its NDC point is kept
    /// for [`Self::last_wait_chain`] until the next update.
    pub fn update(&mut self, dt: f32, input: CameraInput, candidates: &[Vec3]) -> Result<(), SceneError> {
        self.wait_chain = None;
        // With CameraMode p, input() (left button or wheel) restarts the return timer; the mode is Manual
        // while the timer is positive, and the timer then drops by dt. Without p the mode is always Manual.
        let mode = if self.config.auto_enabled {
            self.follow_press(input);
            if input.left_button || input.wheel != 0 {
                self.state.timer = self.config.wheel_timeout;
            }
            if self.state.timer > 0.0 {
                self.state.timer -= dt;
                CameraMode::Manual
            } else {
                self.player_moved = false;
                CameraMode::Automatic
            }
        } else {
            CameraMode::Manual
        };
        // 0040d64c: the forced byte selects Automatic after the timer logic (which still runs).
        let mode = if self.forced.is_some() || self.shot.is_some() { CameraMode::Automatic } else { mode };
        let previous_mode = self.state.mode;
        self.state.mode = mode;

        if mode == CameraMode::Manual {
            // 0040d6a0: Manual enter runs when the previous wrapper mode was not Manual.
            if previous_mode != CameraMode::Manual {
                self.manual_enter();
            }
            let before = self.committed;
            self.manual_update(input);
            self.glide.trail(before, self.committed);
            // In the update of the move itself, so that the view answers without waiting for the next one.
            self.glide.settle(dt);
            return Ok(());
        }
        self.glide.settle(dt);

        // 0040aa40 calls 0040aa00 whenever the previous wrapper mode was not Auto.
        if previous_mode != CameraMode::Automatic {
            self.automatic_enter();
        }
        // A shot that let go closer than the source's box eases out to it before the source's states take over: their movers
        // start at full speed. The source's own scalars never leave the box.
        let way_out = (self.state.scalar < SCALAR_MIN).then_some((self.state.target, SCALAR_MIN));
        if let (Some((target, scalar)), None) = (self.shot.or(way_out), self.forced) {
            let shot = (clamped(target), scalar.min(SCALAR_MAX));
            self.shot_move.advance(&mut self.state.target, &mut self.state.scalar, shot, dt);
            self.committed = (self.state.target, self.state.scalar);
            return Ok(());
        }
        self.shot_move = ShotMove::default();
        self.previous_candidate_count = self.candidate_count;
        self.previous_target_scalar = self.target_scalar;
        self.target_scalar = AUTO_TARGET;
        self.state.previous_mean = self.state.mean;
        self.candidate_count = candidate_mean(candidates, &mut self.state.mean);

        // 0040aa40 dispatches the FSM before clamping and committing the outputs.
        self.dispatch(dt)?;

        self.state.target = clamped(self.state.target);
        self.state.scalar = self.state.scalar.clamp(SCALAR_MIN, SCALAR_MAX);
        self.committed = (self.state.target, self.state.scalar);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::excessive_precision,
        clippy::inconsistent_digit_grouping,
        reason = "bit-exact source arithmetic: keep the original form"
    )]
    use super::movers::{candidate_speed, speed_exceeds_threshold};
    use super::*;

    fn config() -> CameraConfig {
        CameraConfig {
            eye_x: 950.0,
            eye_z: 850.0,
            minimum_radial_distance: 500.0,
            eye_height_numerator: 650_000.0,
            eye_height_offset: -50.0,
            fov_factor: 0.000_261_799_345_025_792_7,
            aspect: 4.0 / 3.0,
            near: 100.0,
            far: 10_000.0,
            wheel_timeout: 3_000.0,
            normalization_epsilon: 0.0,
            auto_enabled: true,
        }
    }

    fn initial() -> CameraInitialState {
        CameraInitialState {
            scalar: 1804.593_627_929_687_5,
            timer: 0.0,
            target: [0.0, 0.0, 0.0],
            previous_mean: [0.0, 0.0, 0.0],
            mean: [0.0, 0.0, 0.0],
            mode: CameraMode::Automatic,
            fsm: CameraFsm::Overlook,
        }
    }

    #[test]
    fn automatic_update_without_candidates_keeps_the_previous_mean_and_zero_count() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Overlook;
        state.mean = [5.0, 6.0, 7.0];
        let mut controller = CameraController::new(config(), state);

        // 0040aac0 returns zero before writing the mean for an empty list.
        controller.update(16.0, CameraInput::default(), &[]).unwrap();

        assert_eq!(controller.candidate_count, 0);
        assert_eq!(controller.state().previous_mean, [5.0, 6.0, 7.0]);
        assert_eq!(controller.state().mean, [5.0, 6.0, 7.0]);
    }

    #[test]
    fn automatic_update_rejects_candidates_outside_the_source_box() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Overlook;
        state.mean = [5.0, 6.0, 7.0];
        let mut controller = CameraController::new(config(), state);

        // 0040a2a0 rejects a candidate when clamping any coordinate changes it.
        controller.update(16.0, CameraInput::default(), &[[451.0, 0.0, 0.0]]).unwrap();

        assert_eq!(controller.candidate_count, 0);
        assert_eq!(controller.state().previous_mean, [5.0, 6.0, 7.0]);
        assert_eq!(controller.state().mean, [0.0; 3]);
    }

    #[test]
    fn automatic_update_rejects_unordered_candidate_coordinates() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Overlook;
        let mut controller = CameraController::new(config(), state);

        // 0040a2a0 treats unordered x87 comparisons as a clamp/rejection.
        controller.update(16.0, CameraInput::default(), &[[f32::NAN, 0.0, 0.0]]).unwrap();

        assert_eq!(controller.candidate_count, 0);
    }

    #[test]
    fn automatic_update_averages_two_accepted_candidates() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Overlook;
        let mut controller = CameraController::new(config(), state);

        // 0040aac0 sums only candidates accepted by 0040a2a0.
        controller.update(16.0, CameraInput::default(), &[[10.0, 20.0, 30.0], [20.0, 40.0, 60.0]]).unwrap();

        assert_eq!(controller.candidate_count, 2);
        assert_eq!(controller.state().mean, [15.0, 30.0, 45.0]);
    }

    #[test]
    fn track_returns_to_overlook_when_the_candidate_list_stays_empty() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Track;
        let mut controller = CameraController::new(config(), state);

        // 0040b39e..0040b3b3 requests Overlook when count and previous count are zero.
        controller.update(16.0, CameraInput::default(), &[]).unwrap();

        assert_eq!(controller.state().fsm, CameraFsm::Overlook);
    }

    #[test]
    fn track_returns_to_overlook_for_multiple_candidates() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Track;
        let mut controller = CameraController::new(config(), state);

        // 0040b38e..0040b394 requests Overlook when the accepted count exceeds one.
        controller.update(16.0, CameraInput::default(), &[[10.0, 20.0, 30.0], [20.0, 40.0, 60.0]]).unwrap();

        assert_eq!(controller.state().fsm, CameraFsm::Overlook);
    }

    #[test]
    fn track_holds_its_previous_mean_until_the_track_timer_expires() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Track;
        state.mean = [10.0, 20.0, 30.0];
        let mut controller = CameraController::new(config(), state);
        controller.candidate_count = 1;
        controller.track_count_timer = 1.0;

        // 0040b3b5..0040b3d4 restores +3c while the Track timer remains positive.
        controller.update(1.0, CameraInput::default(), &[]).unwrap();
        assert_eq!(controller.state().fsm, CameraFsm::Track);
        assert_eq!(controller.state().mean, [10.0, 20.0, 30.0]);

        // 0040b39e..0040b3b3 transitions to Overlook after that timer expires.
        controller.update(0.0, CameraInput::default(), &[]).unwrap();

        assert_eq!(controller.state().fsm, CameraFsm::Overlook);
    }

    #[test]
    fn overlook_enters_track_after_its_timer_with_one_candidate() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Overlook;
        let mut controller = CameraController::new(config(), state);

        // 0040c350 initializes 4000f; 0040c560 transitions to Track at count one after expiry.
        controller.update(4_000.0, CameraInput::default(), &[[10.0, 20.0, 30.0]]).unwrap();

        assert_eq!(controller.state().fsm, CameraFsm::Track);
    }

    #[test]
    fn only_a_drag_or_the_wheel_holds_the_camera_against_a_shot() {
        let press = |dx| CameraInput { flag: true, left_button: true, mouse_dx: dx, ..CameraInput::default() };
        let mut controller = CameraController::new(config(), initial());
        controller.set().unwrap();
        let mut update = |input| {
            controller.update(16.0, input, &[]).unwrap();
            controller.player_holds()
        };

        assert!(!update(press(0)), "a click that stays put");
        assert!(!update(press(5)), "nor the jitter of a press");
        assert!(!update(CameraInput::default()));
        assert!(!update(press(5)), "each press is measured on its own");
        assert!(update(press(5)), "a drag");
        assert!(update(CameraInput::default()), "until the camera returns");
        assert!(update(press(0)));
        for _ in 0..200 {
            update(CameraInput::default());
        }
        assert!(!update(CameraInput::default()), "it has returned");
        assert!(update(CameraInput { flag: true, wheel: 120, ..CameraInput::default() }), "a wheel notch");
    }

    /// A shot arrives exactly at the framing it names, closer than the source's box too, without a jump on the way in or out.
    #[test]
    fn a_shot_frames_exactly_what_it_names_and_leaves_without_a_jump() {
        const SHOT: (Vec3, f32) = ([-160.0, 126.0, 110.0], 125.0);
        let mut controller = CameraController::new(config(), initial());
        controller.set().unwrap();
        let mut run = |shot: Option<(Vec3, f32)>, updates: u32| {
            controller.set_shot(shot);
            let mut pairs = vec![controller.committed];
            for _ in 0..updates {
                controller.update(16.0, CameraInput::default(), &[[10.0, 20.0, 30.0]]).unwrap();
                pairs.push(controller.committed);
            }
            pairs
        };
        let widest = |pairs: &[(Vec3, f32)]| {
            let steps = pairs.windows(2).map(|pair| (pair[1].1 / pair[0].1).ln().abs());
            steps.fold(0.0, f32::max)
        };

        let arrival = run(Some(SHOT), 600);
        assert_eq!(*arrival.last().unwrap(), SHOT);
        assert!(widest(&arrival) < 0.05, "it eases in: {}", widest(&arrival));
        let back = run(None, 600);
        assert!(widest(&back) < 0.05, "it leaves without a jump: {}", widest(&back));
        assert!(back.last().unwrap().1 >= SCALAR_MIN, "and ends inside the box");
    }

    #[test]
    fn automatic_reentry_after_manual_mode_forces_track() {
        let mut state = initial();
        state.mode = CameraMode::Manual;
        state.timer = 0.5;
        state.fsm = CameraFsm::Overlook;
        let mut controller = CameraController::new(config(), state);
        controller.update(0.5, CameraInput::default(), &[]).unwrap();

        // 0040d66b..0040d675 calls 0040aa00 on Manual→Auto; 0040aa00 selects Track.
        controller.update(0.0, CameraInput::default(), &[[10.0, 20.0, 30.0]]).unwrap();

        assert_eq!(controller.state().fsm, CameraFsm::Track);
    }

    #[test]
    fn initial_sentinel_update_selects_the_measured_overlook_fsm() {
        let mut state = initial();
        state.scalar = f32::from_bits(0x44d6_fb8d);
        state.mode = CameraMode::Initial;
        state.fsm = CameraFsm::Track;
        let mut controller = CameraController::new(config(), state);

        // 0040aa40 dispatches the measured Initial reset into Overlook.
        controller.update(f32::from_bits(0x4185_47ae), CameraInput::default(), &[]).unwrap();

        let updated = controller.state();
        assert_eq!(updated.mode, CameraMode::Automatic);
        assert_eq!(updated.fsm, CameraFsm::Overlook);
        assert_eq!(updated.scalar.to_bits(), 0x44d8_3512);
        assert_eq!(updated.mean, [0.0; 3]);
        assert_eq!(updated.previous_mean, [0.0; 3]);
    }

    #[test]
    fn update_without_setter_keeps_last_provider_pose() {
        let mut controller = CameraController::new(config(), initial());
        controller.set().unwrap();
        let prior = controller.provider_matrices().unwrap();
        let prior_local = *controller.setter_local().unwrap();

        controller.update(0.0, CameraInput { wheel: 120, ..CameraInput::default() }, &[]).unwrap();

        assert_eq!(controller.provider_matrices().unwrap(), prior);
        assert_eq!(controller.setter_local().unwrap(), &prior_local);
    }

    /// Two controllers with the same input, the second with the smooth camera.
    struct Twins([CameraController; 2]);

    impl Twins {
        fn new() -> Self {
            let mut twins = [(); 2].map(|()| CameraController::new(config(), initial()));
            twins[1].set_smooth(true);
            Self(twins)
        }

        /// Runs one update of `dt` in both and returns the matrices each one draws. What the original computes, and so
        /// what a save holds, must agree at every update.
        fn update(&mut self, dt: f32, input: CameraInput) -> [CameraMatrices; 2] {
            for controller in &mut self.0 {
                controller.update(dt, input, &[[10.0, 20.0, 30.0]]).unwrap();
                controller.set().unwrap();
            }
            let [plain, smooth] = &self.0;
            assert_eq!(plain.source_state(), smooth.source_state());
            assert_eq!(plain.committed_words(), smooth.committed_words());
            [plain.provider_matrices().unwrap(), smooth.provider_matrices().unwrap()]
        }
    }

    #[test]
    fn the_smooth_camera_answers_a_move_at_once_and_ends_exactly_on_it() {
        let drag = CameraInput { left_button: true, mouse_dx: 60, mouse_dy: 20, ..CameraInput::default() };
        let zoom = CameraInput { wheel: 120, ..CameraInput::default() };
        let shift_drag = CameraInput { left_button: true, shift: true, mouse_dy: 40, ..CameraInput::default() };
        for (case, input, settle_ms) in
            [("drag", drag, 120.0), ("zoom", zoom, 200.0), ("shift drag", shift_drag, 200.0)]
        {
            let mut twins = Twins::new();
            let [start, _] = twins.update(0.0, CameraInput { left_button: true, ..CameraInput::default() });
            // The largest difference between two views and projections.
            let apart = |a: &CameraMatrices, b: &CameraMatrices| {
                let pairs = a.view.iter().zip(&b.view).chain(a.projection.iter().zip(&b.projection));
                pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
            };
            // Ten updates cover the settle time, as at a steady frame rate.
            let [end, first] = twins.update(settle_ms / 10.0, input);
            let whole = apart(&start, &end);
            let left = apart(&first, &end) / whole;
            assert!((0.6..0.9).contains(&left), "{case}: the first update leaves {left} of the move");
            let mut last = first;
            for _ in 1..10 {
                [_, last] = twins.update(settle_ms / 10.0, CameraInput::default());
            }
            let left = apart(&last, &end) / whole;
            assert!((0.03..0.07).contains(&left), "{case}: {left} of the move is left after {settle_ms} ms");
            for _ in 0..20 {
                [_, last] = twins.update(settle_ms / 10.0, CameraInput::default());
            }
            assert_eq!(last, end, "{case}: at rest");
        }
    }

    #[test]
    fn the_automatic_camera_does_not_glide() {
        let mut twins = Twins::new();
        twins.update(16.0, CameraInput { wheel: -240, ..CameraInput::default() });
        let mut automatic = 0;
        for _ in 0..400 {
            let [plain, smooth] = twins.update(16.0, CameraInput::default());
            if twins.0[0].state().mode == CameraMode::Automatic {
                automatic += 1;
                assert_eq!(plain, smooth);
            }
        }
        assert!(automatic > 100, "the camera returned to its own work");
    }

    #[test]
    fn turning_the_smooth_camera_off_ends_the_glide() {
        let mut twins = Twins::new();
        let [plain, smooth] = twins.update(16.0, CameraInput { wheel: 120, ..CameraInput::default() });
        assert_ne!(plain, smooth);
        twins.0[1].set_smooth(false);
        let [plain, smooth] = twins.update(16.0, CameraInput::default());
        assert_eq!(plain, smooth);
    }

    #[test]
    fn candidate_speed_is_horizontal_and_scaled_by_dt() {
        // 0040abb0 ignores Y and multiplies sqrt(dx^2 + dz^2) / dt by 16.666666.
        assert_eq!(candidate_speed([3.0, 900.0, 4.0], [0.0; 3], 1.0), 5.0 * SPEED_SCALE);
        assert_eq!(candidate_speed([3.0, 0.0, 4.0], [0.0; 3], 2.0), 2.5 * SPEED_SCALE);
    }

    #[test]
    fn candidate_speed_is_zero_below_one_unit_of_dt() {
        // 0040abb0 forces zero when dt is below 1, even for a large displacement.
        assert_eq!(candidate_speed([500.0, 0.0, 0.0], [0.0; 3], 0.5), 0.0);
        assert!(candidate_speed([500.0, 0.0, 0.0], [0.0; 3], 1.0) > 0.0);
    }

    #[test]
    fn speed_must_strictly_exceed_the_threshold() {
        // 0040c5e7 and 0040b410 use fcomp then jne: equality and unordered values do not count.
        assert!(!speed_exceeds_threshold(MAX_V0));
        assert!(speed_exceeds_threshold(MAX_V0.next_up()));
        assert!(!speed_exceeds_threshold(f32::NAN));
    }

    #[test]
    fn overlook_restarts_its_countdown_only_above_the_speed_threshold() {
        let mut state = initial();
        state.fsm = CameraFsm::Overlook;
        let mut controller = CameraController::new(config(), state);
        controller.update(1.0, CameraInput::default(), &[[0.0, 0.0, 0.0]]).unwrap();

        controller.overlook_timer = 10.0;
        // Speed 0.05 * 16.666666 = 0.83 is below maxV0: the countdown only decrements.
        controller.update(1.0, CameraInput::default(), &[[0.05, 0.0, 0.0]]).unwrap();
        assert_eq!(controller.overlook_timer, 9.0);

        // Speed 0.2 * 16.666666 = 3.33 is above maxV0: the countdown restarts at 4000.
        controller.update(1.0, CameraInput::default(), &[[0.25, 0.0, 0.0]]).unwrap();
        assert_eq!(controller.overlook_timer, OVERLOOK_TIMER);
    }

    #[test]
    fn overlook_speed_is_ignored_below_one_unit_of_dt() {
        let mut state = initial();
        state.fsm = CameraFsm::Overlook;
        let mut controller = CameraController::new(config(), state);
        controller.update(0.5, CameraInput::default(), &[[0.0, 0.0, 0.0]]).unwrap();

        controller.overlook_timer = 10.0;
        // 0040abb0 forces the speed to zero below dt 1, so a 100-unit move cannot restart it.
        controller.update(0.5, CameraInput::default(), &[[100.0, 0.0, 0.0]]).unwrap();
        assert_eq!(controller.overlook_timer, 9.5);
    }

    #[test]
    fn track_speed_timer_counts_down_while_moving_then_requests_overlook() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Track;
        let mut controller = CameraController::new(config(), state);
        controller.update(1.0, CameraInput::default(), &[[0.0, 0.0, 0.0]]).unwrap();
        // No prior set means speed zero, so 0040b44b reloads the speed timer.
        assert_eq!(controller.track_speed_timer, 100.0);

        controller.update(1.0, CameraInput::default(), &[[100.0, 0.0, 0.0]]).unwrap();
        // 0040b41a..0040b440: a moving set counts the speed timer down by dt.
        assert_eq!(controller.state().fsm, CameraFsm::Track);
        assert_eq!(controller.track_speed_timer, 99.0);

        controller.track_speed_timer = 0.0;
        controller.update(1.0, CameraInput::default(), &[[0.0, 0.0, 0.0]]).unwrap();
        // 0040b42a: an expired speed timer on a moving set requests Overlook.
        assert_eq!(controller.state().fsm, CameraFsm::Overlook);
    }

    #[test]
    fn track_single_candidate_reloads_the_count_timer_without_transition() {
        let mut state = initial();
        state.mode = CameraMode::Automatic;
        state.fsm = CameraFsm::Track;
        let mut controller = CameraController::new(config(), state);
        controller.track_count_timer = 0.0;
        controller.update(1.0, CameraInput::default(), &[[10.0, 20.0, 30.0]]).unwrap();

        // 0040b3d9..0040b3dc reloads state+0x28 from overlookTimeConst1 with no timer check.
        assert_eq!(controller.track_count_timer, 3000.0);
        assert_eq!(controller.state().fsm, CameraFsm::Track);
    }

    #[test]
    fn entering_each_source_state_loads_its_timers() {
        let mut controller = CameraController::new(config(), initial());
        controller.track_speed_timer = 0.0;
        controller.track_count_timer = 0.0;
        controller.overlook_timer = 0.0;

        // 0040b320 copies owner+0x60/+0x64 to Track state+0x24/+0x28.
        controller.enter(CameraFsm::Track);
        assert_eq!(controller.track_speed_timer, 100.0);
        assert_eq!(controller.track_count_timer, 3000.0);

        // 0040c550 copies Overlook state+0x28 (4000) to +0x24.
        controller.enter(CameraFsm::Overlook);
        assert_eq!(controller.overlook_timer, OVERLOOK_TIMER);
    }

    fn saved_words(scalar: f32, target: Vec3) -> [u32; 4] {
        [scalar.to_bits(), target[0].to_bits(), target[1].to_bits(), target[2].to_bits()]
    }

    #[test]
    fn committed_load_rebuilds_the_setter_pose_and_leaves_the_constructor_state_alone() {
        let words = saved_words(1719.862_548_828_125, [19.3, -0.0, 32.6]);
        let mut state = initial();
        state.mode = CameraMode::Initial;
        state.fsm = CameraFsm::Wait;
        let mut loaded = CameraController::new(config(), state);
        let before = loaded.source_state();
        loaded.load_committed(words).unwrap();
        assert_eq!(loaded.committed_words(), words, "valid words keep their exact bits, signed zero included");
        let after = loaded.source_state();
        let restored = CameraSourceState {
            committed_target: after.committed_target,
            committed_scalar: after.committed_scalar,
            ..before
        };
        assert_eq!(after, restored, "no FSM, timer, mean or mover state is replayed");

        // The same pair constructed directly (committed = initial pair) gives the identical setter result.
        let mut direct_state = state;
        direct_state.scalar = f32::from_bits(words[0]);
        direct_state.target = [f32::from_bits(words[1]), f32::from_bits(words[2]), f32::from_bits(words[3])];
        let mut direct = CameraController::new(config(), direct_state);
        direct.set().unwrap();
        let loaded_pose = loaded.provider_matrices().unwrap();
        assert_eq!(loaded_pose, direct.provider_matrices().unwrap());
        loaded.set().unwrap();
        assert_eq!(loaded.provider_matrices().unwrap(), loaded_pose);
    }

    #[test]
    fn committed_load_rejects_non_finite_words_and_matrices_without_changing_state() {
        let mut controller = CameraController::new(config(), initial());
        let before = controller.source_state();
        for words in [
            saved_words(f32::NAN, [0.0; 3]),
            saved_words(1000.0, [f32::INFINITY, 0.0, 0.0]),
            saved_words(1000.0, [0.0, f32::NEG_INFINITY, 0.0]),
            saved_words(1000.0, [0.0, 0.0, f32::from_bits(0x7fc0_0123)]),
            // Finite words whose derived setter matrices overflow: no clamping or substitution.
            saved_words(1000.0, [f32::MAX, 0.0, f32::MAX]),
        ] {
            assert!(controller.load_committed(words).is_err(), "{words:08x?}");
            assert_eq!(controller.source_state(), before);
        }
    }
}
