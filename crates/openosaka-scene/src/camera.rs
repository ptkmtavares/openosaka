#![expect(clippy::neg_cmp_op_on_partial_ord, reason = "bit-exact source arithmetic: keep the original form")]
use std::collections::VecDeque;

use crate::SceneError;
use openosaka_core::math::{self, Mat4, Vec3};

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

#[cfg(test)]
#[expect(
    clippy::excessive_precision,
    clippy::inconsistent_digit_grouping,
    reason = "bit-exact source arithmetic: keep the original form"
)]
mod tests {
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
        state.scalar = f32::from_bits(1_154_939_789);
        state.mode = CameraMode::Initial;
        state.fsm = CameraFsm::Track;
        let mut controller = CameraController::new(config(), state);

        // 0040aa40 dispatches the measured Initial reset into Overlook.
        controller.update(f32::from_bits(1_099_253_678), CameraInput::default(), &[]).unwrap();

        let updated = controller.state();
        assert_eq!(updated.mode, CameraMode::Automatic);
        assert_eq!(updated.fsm, CameraFsm::Overlook);
        assert_eq!(updated.scalar.to_bits(), 1_155_020_050);
        assert_eq!(updated.mean, [0.0; 3]);
        assert_eq!(updated.previous_mean, [0.0; 3]);
    }

    #[test]
    fn provider_queue_keeps_prepared_main_matrices_after_later_setter() {
        let mut controller = CameraController::new(config(), initial());
        controller.set().unwrap();
        let mut providers = CameraProviderQueue::with_capacity(1);
        let queued = providers.prepare_provider(&controller).unwrap();

        controller.update(0.0, CameraInput { wheel: 120, ..CameraInput::default() }, &[]).unwrap();
        controller.set().unwrap();
        let latest = controller.provider_matrices().unwrap();
        let consumed = providers.pop_prepared().unwrap();

        assert_eq!(consumed, queued);
        assert_ne!(consumed.projection, latest.projection);
        assert_eq!(consumed.view, latest.view);
        assert!(providers.is_empty());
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

    /// Auto entry (`0040aa00`): owner outputs take the committed pair, counts reset, Track is requested.
    fn automatic_enter(&mut self) {
        self.state.scalar = self.committed.1;
        self.state.target = self.committed.0;
        self.candidate_count = 0;
        self.previous_candidate_count = 0;
        self.requested = CameraFsm::Track;
    }

    /// Manual enter (`0040cb60`): `M+0x18 = |A.pos - A.ref|` with the target and the eye of the last commit.
    fn manual_enter(&mut self) {
        let target = self.committed.0;
        let eye = setter_eye(&self.config, target);
        self.manual_radius = length_source([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    }

    /// Manual update (`0040cbc0`). A left-button drag orbits the target about the eye, or with Shift
    /// changes the scalar by `-2 dy` and keeps the pose. Otherwise the wheel adds its delta to the scalar.
    /// A path that changes the pair commits it (`00409d60`, limiter `L`); otherwise nothing is committed.
    fn manual_update(&mut self, input: CameraInput) {
        let (mut target, mut scalar) = self.committed;
        let drag = input.flag && input.left_button && (input.mouse_dx != 0 || input.mouse_dy != 0);
        if drag {
            if input.shift {
                // 0040cdc7: scalar -= 2 * dy.
                scalar -= 2.0 * input.mouse_dy as f32;
            } else {
                target = self.manual_orbit(input.mouse_dx, input.mouse_dy);
            }
        } else if input.wheel != 0 {
            // 0040cde0: scalar += wheel delta (120 per notch).
            scalar += input.wheel as f32;
        } else {
            return;
        }
        for (value, (min, max)) in target.iter_mut().zip(TARGET_MIN.into_iter().zip(TARGET_MAX)) {
            *value = value.clamp(min, max);
        }
        self.committed = (target, scalar.clamp(SCALAR_MIN, SCALAR_MAX));
    }

    /// Orbit of a left drag (`0040cc9b..0040ce0e`). Azimuth and elevation come from the offset of the target
    /// from the eye (`45ad30`), move by `-0.004 dx` and `+0.004 dy`, and the new target is the point
    /// `(0, 0, radius)` through `Rx(elevation) * Ry(azimuth) * T(eye)` (`462440`, `4624a0`, `4623d0`, `464980`).
    fn manual_orbit(&self, mouse_dx: i32, mouse_dy: i32) -> Vec3 {
        let target = self.committed.0;
        let eye = setter_eye(&self.config, target);
        // 40cc9b..40cdc5 and 45ad30: every x87 operation rounds to f32 (precision control 24-bit).
        let [x, y, z] = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
        let elevation = f64::from(-y).atan2(f64::from((x * x + z * z).sqrt())) as f32;
        let azimuth = f64::from(x).atan2(f64::from(z)) as f32;
        let azimuth = azimuth - MANUAL_SCALE * mouse_dx as f32;
        let elevation = elevation + MANUAL_SCALE * mouse_dy as f32;
        let mut translation = math::identity();
        translation[12..15].copy_from_slice(&eye);
        let pose =
            math::multiply(&source_rotation_x(elevation), &math::multiply(&source_rotation_y(azimuth), &translation));
        math::transform_position([0.0, 0.0, self.manual_radius], &pose)
    }

    /// FSM dispatch (`0041dd80`): enter a requested state, run its update, repeat only when the update
    /// requested a transition and returned 0.
    fn dispatch(&mut self, dt: f32) -> Result<(), SceneError> {
        loop {
            if self.requested != self.state.fsm {
                // Exit slot `470260` is a no-op for every state.
                self.state.fsm = self.requested;
                self.enter(self.state.fsm);
            }
            let keep_current = match self.state.fsm {
                CameraFsm::Track => self.track_update(dt),
                CameraFsm::Overlook => self.overlook_update(dt),
                CameraFsm::Wait => self.wait_update(dt)?,
            };
            if keep_current {
                return Ok(());
            }
        }
    }

    /// Source state entry, run once per transition: Track `0040b320`, Overlook `0040c550`, Wait `0040bba0`.
    fn enter(&mut self, fsm: CameraFsm) {
        match fsm {
            CameraFsm::Track => {
                self.track_speed_timer = SPEED_TIMER_RELOAD;
                self.track_count_timer = COUNT_TIMER_RELOAD;
            }
            CameraFsm::Overlook => self.overlook_timer = OVERLOOK_TIMER,
            CameraFsm::Wait => {
                self.wait_flag = true;
                self.wait_speed_timer = SPEED_TIMER_RELOAD;
                self.wait_count_timer = COUNT_TIMER_RELOAD;
                self.wait_expiry = WAIT_EXPIRY_RESET;
            }
        }
    }

    /// Track update (`0040b340`). Returns `true` when the update returns 1 (state stays dispatched).
    fn track_update(&mut self, dt: f32) -> bool {
        if let Some((vector, scalar)) = self.forced {
            // B+0x68 forced: B+0x2c..0x34 = B+0x3c..0x44 = B+0x6c; B+0x20 = B+0x24 = B+0x78; counts = 1.
            self.state.mean = vector;
            self.state.previous_mean = vector;
            self.target_scalar = scalar;
            self.previous_target_scalar = scalar;
            self.candidate_count = 1;
            self.previous_candidate_count = 1;
        }

        let count = self.candidate_count;
        if count > 1 {
            self.requested = CameraFsm::Overlook;
            return false;
        }
        if count == 0 {
            // 0040b39e..0040b3d4: no set reuses the prior set while T+0x28 > 0 and a prior set exists.
            if !(self.track_count_timer > 0.0) || self.previous_candidate_count == 0 {
                self.requested = CameraFsm::Overlook;
                return false;
            }
            self.candidate_count = self.previous_candidate_count;
            self.state.mean = self.state.previous_mean;
            self.track_count_timer -= dt;
        } else {
            // 0040b3d9..0040b3dc: one candidate reloads the count timer.
            self.track_count_timer = COUNT_TIMER_RELOAD;
        }

        if self.forced.is_none() && self.candidate_count > 0 {
            // 0040b3e6..0040b44e: speed against maxV0; without a prior set the source compares literal 0.
            let speed = if self.previous_candidate_count > 0 {
                candidate_speed(self.state.mean, self.state.previous_mean, dt)
            } else {
                0.0
            };
            if speed_exceeds_threshold(speed) {
                if !(self.track_speed_timer > 0.0) {
                    self.requested = CameraFsm::Overlook;
                    return false;
                }
                self.track_speed_timer -= dt;
            } else {
                self.track_speed_timer = SPEED_TIMER_RELOAD;
            }
        }

        let moved_scalar = mover1(
            &mut self.state.scalar,
            self.target_scalar,
            self.previous_target_scalar,
            dt,
            TRACK_SCALAR_EPSILON,
            TRACK_SCALAR_K3,
            TRACK_SCALAR_K2,
            TRACK_SCALAR_A4,
        );
        let moved_vector = mover3(
            &mut self.state.target,
            self.state.mean,
            self.state.previous_mean,
            dt,
            TRACK_VECTOR_EPSILON,
            TRACK_VECTOR_K1,
            TRACK_VECTOR_K2,
            TRACK_VECTOR_A,
        );
        if self.forced.is_some() || moved_scalar || moved_vector {
            self.track_wait_timer = TRACK_WAIT_RESET;
            return true;
        }
        // Track→Wait: the request takes effect on the next dispatch because the update returns 1.
        self.track_wait_timer -= dt;
        if self.track_wait_timer <= 0.0 {
            self.requested = CameraFsm::Wait;
        }
        true
    }

    /// Overlook update (`0040c560`): countdown, speed-gated restart, origin pull. Never returns to Overlook.
    fn overlook_update(&mut self, dt: f32) -> bool {
        self.overlook_timer -= dt;
        if self.forced.is_some() {
            self.requested = CameraFsm::Track;
            return false;
        }
        if self.candidate_count == 1 && !(self.overlook_timer > 0.0) {
            self.requested = CameraFsm::Track;
            return false;
        }
        // 0040c5c3..0040c5f4: current and prior sets present and speed above maxV0 restart the countdown.
        if self.candidate_count > 0 && self.previous_candidate_count > 0 {
            let speed = candidate_speed(self.state.mean, self.state.previous_mean, dt);
            if speed_exceeds_threshold(speed) {
                self.overlook_timer = OVERLOOK_TIMER;
            }
        }

        self.target_scalar = OVERLOOK_TARGET;
        mover1(
            &mut self.state.scalar,
            self.target_scalar,
            self.previous_target_scalar,
            dt,
            OVERLOOK_SCALAR_EPSILON,
            OVERLOOK_SCALAR_K3,
            OVERLOOK_SCALAR_K2,
            OVERLOOK_SCALAR_A4,
        );
        // 0040c65d: current and previous vectors both point at the zero vector.
        mover3(
            &mut self.state.target,
            [0.0; 3],
            [0.0; 3],
            dt,
            OVERLOOK_VECTOR_EPSILON,
            OVERLOOK_VECTOR_K1,
            OVERLOOK_VECTOR_K2,
            OVERLOOK_VECTOR_A,
        );
        true
    }

    /// Wait update (`0040bbc0`). Returns the source 0/1 as `Ok(keep)`.
    fn wait_update(&mut self, dt: f32) -> Result<bool, SceneError> {
        if self.wait_expiry >= 0.0 {
            self.wait_expiry -= dt;
        }
        if self.forced.is_some() {
            self.requested = CameraFsm::Track;
            return Ok(false);
        }
        let count = self.candidate_count;
        if count > 1 {
            self.requested = CameraFsm::Overlook;
            return Ok(false);
        }
        if count == 0 {
            if !(self.wait_count_timer > 0.0) || self.previous_candidate_count == 0 {
                self.requested = CameraFsm::Overlook;
                return Ok(false);
            }
            self.candidate_count = self.previous_candidate_count;
            self.state.mean = self.state.previous_mean;
            self.wait_count_timer -= dt;
        } else {
            self.wait_count_timer = COUNT_TIMER_RELOAD;
        }

        if self.candidate_count > 0 {
            let speed = if self.previous_candidate_count > 0 {
                candidate_speed(self.state.mean, self.state.previous_mean, dt)
            } else {
                0.0
            };
            if speed_exceeds_threshold(speed) && !(self.wait_speed_timer > 0.0) {
                self.requested = CameraFsm::Overlook;
                return Ok(false);
            }
            if speed > MAX_V1 {
                if self.wait_expiry > 0.0 || self.wait_speed_timer > 0.0 {
                    self.wait_speed_timer -= dt;
                } else {
                    self.requested = CameraFsm::Track;
                    return Ok(false);
                }
            } else {
                self.wait_speed_timer = SPEED_TIMER_RELOAD;
            }
        }

        // Band test on the `004666c0` chain of the current mean, from the last commit.
        let point = wait_band_point(&self.config, self.committed, self.state.mean)?;
        self.wait_chain = Some(point);
        let d2 = point[0] * point[0] + point[1] * point[1];
        if d2 > WAIT_BAND_OUTER {
            self.requested = CameraFsm::Track;
            return Ok(false);
        }
        if d2 > WAIT_BAND_INNER {
            self.wait_flag = true;
        }
        if self.wait_flag {
            let moved = mover3(
                &mut self.state.target,
                self.state.mean,
                self.state.previous_mean,
                dt,
                WAIT_VECTOR_EPSILON,
                WAIT_VECTOR_K1,
                WAIT_VECTOR_K2,
                WAIT_VECTOR_A,
            );
            if !moved {
                self.wait_flag = false;
            }
        }

        self.target_scalar = WAIT_TARGET;
        mover1(
            &mut self.state.scalar,
            self.target_scalar,
            self.previous_target_scalar,
            dt,
            WAIT_SCALAR_EPSILON,
            WAIT_SCALAR_K3,
            WAIT_SCALAR_K2,
            WAIT_SCALAR_A4,
        );
        Ok(true)
    }

    /// Apply an explicit pre-controller source setter's scalar and target.
    #[cfg(any(test, feature = "reference"))]
    pub(crate) fn bootstrap(&mut self, scalar: f32, target: Vec3) {
        self.state.scalar = scalar;
        self.state.target = target;
        self.committed = (target, scalar);
    }

    /// The committed pair as the saved raw words: scalar (`A+0x2b8`) then target XYZ (`A+0x2ac..0x2b4`).
    pub fn committed_words(&self) -> [u32; 4] {
        let (target, scalar) = self.committed;
        [scalar.to_bits(), target[0].to_bits(), target[1].to_bits(), target[2].to_bits()]
    }

    /// Restores saved committed words through the setter math (the loader's commit `00409d60`, not the
    /// automatic update). Only the committed pair and the setter pose change: the FSM, timers, owner
    /// outputs and movers keep their constructor values. Non-finite words or derived Eye/Target/Up,
    /// view or projection matrices are rejected, never clamped; on error nothing changes.
    pub fn load_committed(&mut self, words: [u32; 4]) -> Result<(), SceneError> {
        let [scalar, x, y, z] = words.map(f32::from_bits);
        let committed = ([x, y, z], scalar);
        if !(scalar.is_finite() && x.is_finite() && y.is_finite() && z.is_finite()) {
            return Err(SceneError(format!("committed camera words {words:08x?} are not finite")));
        }
        let pose = self.pose_for(committed)?;
        let view = math::inverse(&math::multiply(&pose.local, &math::identity()))?;
        if [&pose.local, &pose.projection, &view].iter().any(|matrix| matrix.iter().any(|value| !value.is_finite())) {
            return Err(SceneError(format!("committed camera words {words:08x?} derive a non-finite matrix")));
        }
        self.committed = committed;
        self.pose = Some(pose);
        Ok(())
    }

    /// The setter `00409d60` and its projection read the committed pair (`A+0x2ac`, `A+0x2b8`).
    fn pose_for(&self, (target, scalar): (Vec3, f32)) -> Result<CameraPose, SceneError> {
        let local = setter_local(&self.config, target)?;
        let projection =
            math::projection(scalar * self.config.fov_factor, self.config.aspect, self.config.near, self.config.far);
        Ok(CameraPose { local, projection })
    }

    /// Generate the selected Eye/Target/Up setter pose and projection.
    pub fn set(&mut self) -> Result<(), SceneError> {
        self.pose = None;
        self.pose = Some(self.pose_for(self.committed)?);
        Ok(())
    }

    /// View and projection of the currently committed pair, without touching the generated setter pose
    /// (what a setter run now would produce): the camera as it stands before the next `update`.
    pub fn committed_matrices(&self) -> Result<CameraMatrices, SceneError> {
        let pose = self.pose_for(self.committed)?;
        let view = math::inverse(&math::multiply(&pose.local, &math::identity()))?;
        Ok(CameraMatrices { projection: pose.projection, view })
    }

    /// Apply the scalar projection callback after its Eye/Target/Up setter.
    pub(crate) fn project(&mut self, fov_factor: f32, aspect: f32, near: f32, far: f32) -> Result<Mat4, SceneError> {
        let pose = self
            .pose
            .as_mut()
            .ok_or_else(|| SceneError("camera projection requested before a camera setter".into()))?;
        self.config.fov_factor = fov_factor;
        self.config.aspect = aspect;
        self.config.near = near;
        self.config.far = far;
        // `00409d30` projects with the committed scalar (`S+0x2b8` times `S+0x2c8`), not the owner scalar.
        pose.projection = math::projection(self.committed.1 * fov_factor, aspect, near, far);
        Ok(pose.projection)
    }

    /// Local row-vector pose generated by the most recent successful setter.
    pub fn setter_local(&self) -> Result<&Mat4, SceneError> {
        self.pose
            .as_ref()
            .map(|pose| &pose.local)
            .ok_or_else(|| SceneError("camera local requested before a camera setter".into()))
    }

    /// Produce the current provider V from the most recently generated setter.
    pub fn provider_matrices(&self) -> Result<CameraMatrices, SceneError> {
        let pose = self.pose.ok_or_else(|| SceneError("camera provider requested before a camera setter".into()))?;
        let global = math::multiply(&pose.local, &math::identity());
        let view = math::inverse(&global)?;
        Ok(CameraMatrices { projection: pose.projection, view })
    }
}

/// Length of an offset (`004649a0`): `sqrt((x*x + y*y) + z*z)`, each x87 operation rounded to f32.
fn length_source(v: Vec3) -> f32 {
    let [x, y, z] = v;
    ((x * x + y * y) + z * z).sqrt()
}

/// Rotation about Y (`0048e620`, SSE layout over the packed sincos `004986a0`): row-vector
/// `[c 0 -s; 0 1 0; s 0 c]` (CONFIRMED from the variant's `and`/`xor` masks `52f220`/`52f230`).
fn source_rotation_y(angle: f32) -> Mat4 {
    let (cos, sin) = math::sdk_sincos(angle);
    [cos, 0.0, -sin, 0.0, 0.0, 1.0, 0.0, 0.0, sin, 0.0, cos, 0.0, 0.0, 0.0, 0.0, 1.0]
}

/// Rotation about X (`476db0`, dispatch slot `515280`; the variant is not read): row-vector
/// `[1 0 0; 0 c s; 0 -s c]`, the layout of the x87 body `476db6`.
fn source_rotation_x(angle: f32) -> Mat4 {
    let (cos, sin) = math::sdk_sincos(angle);
    [1.0, 0.0, 0.0, 0.0, 0.0, cos, sin, 0.0, 0.0, -sin, cos, 0.0, 0.0, 0.0, 0.0, 1.0]
}

fn candidate_mean(candidates: &[Vec3], mean: &mut Vec3) -> usize {
    if candidates.is_empty() {
        return 0;
    }

    *mean = [0.0; 3];
    let mut count = 0;
    for candidate in candidates {
        if !(candidate[0] >= TARGET_MIN[0]
            && candidate[0] <= TARGET_MAX[0]
            && candidate[1] >= TARGET_MIN[1]
            && candidate[1] <= TARGET_MAX[1]
            && candidate[2] >= TARGET_MIN[2]
            && candidate[2] <= TARGET_MAX[2])
        {
            continue;
        }
        for axis in 0..3 {
            mean[axis] += candidate[axis];
        }
        count += 1;
    }

    if count > 0 {
        // 0040aac0 computes a reciprocal, multiplies each sum, then stores f32.
        let reciprocal = 1.0_f64 / count as f64;
        for component in mean {
            *component = (*component as f64 * reciprocal) as f32;
        }
    }
    count
}

/// Setter eye (`00409d60`): `S+0x2a0`/`S+0x2a8` hold the configured eye X/Z, and `S+0x2a4` is
/// `fovYPerDist / max(dist, minD) + offset`, with `dist` the target's horizontal distance from the eye.
fn setter_eye(config: &CameraConfig, target: Vec3) -> Vec3 {
    let dx = target[0] - config.eye_x;
    let dz = target[2] - config.eye_z;
    let radial = (dz * dz + dx * dx).sqrt().max(config.minimum_radial_distance);
    let height = config.eye_height_numerator / radial + config.eye_height_offset;
    [config.eye_x, height, config.eye_z]
}

/// Element local written by the commit (`00409210`): `inverse(look_at(eye, target, +Y))`.
fn setter_local(config: &CameraConfig, target: Vec3) -> Result<Mat4, SceneError> {
    let look_at = math::look_at_rh(setter_eye(config, target), target, [0.0, 1.0, 0.0], config.normalization_epsilon);
    Ok(math::inverse(&look_at)?)
}

/// Wait band chain `004666c0`: the mean in NDC through the view and projection of the
/// last commit. The chain inverts the element local (`462030`), multiplies it by the commit's projection
/// `Z` (`4621d0`: `view * projection`), and divides by w (`464980`). `committed` is the last `00409d60`
/// pair (`S+0x2ac` target, `S+0x2b8` scalar); the projection is `Proj(scalar * fov_factor, aspect, near,
/// far)` (`4772ce`, written by `409110`).
pub fn wait_band_point(config: &CameraConfig, committed: (Vec3, f32), mean: Vec3) -> Result<Vec3, SceneError> {
    let (target, scalar) = committed;
    let view = math::inverse(&setter_local(config, target)?)?;
    let projection = math::projection(scalar * config.fov_factor, config.aspect, config.near, config.far);
    Ok(math::transform_position(mean, &math::multiply(&view, &projection)))
}

/// Horizontal X/Z speed of the accepted set (`0040abb0`); zero when `dt < 1`.
fn candidate_speed(current: Vec3, previous: Vec3, dt: f32) -> f32 {
    if !(dt >= 1.0) {
        return 0.0;
    }
    let dx = current[0] - previous[0];
    let dz = current[2] - previous[2];
    (dx * dx + dz * dz).sqrt() / dt * SPEED_SCALE
}

/// Strict `speed > maxV0` decision shared by Overlook (`0040c5e7`) and Track (`0040b410`).
fn speed_exceeds_threshold(speed: f32) -> bool {
    speed > MAX_V0
}

/// Scalar mover `0040ad30`: moves `value` toward `target`; returns whether it moved.
#[expect(clippy::too_many_arguments, reason = "mirrors the eight parameters of the original routine")]
fn mover1(value: &mut f32, target: f32, previous: f32, dt: f32, epsilon: f32, k3: f32, k2: f32, a4: f32) -> bool {
    let distance = *value - target;
    if distance.abs() < epsilon {
        return false;
    }
    let term = (previous - target) * dt * k2 + (a4 - distance.abs()) * k3;
    let sign = if distance >= 0.0 { 1.0 } else { -1.0 };
    *value += sign * dt * term;
    true
}

/// Vector mover `0040ac10`: moves `value` along its offset from `current`; returns whether it moved.
#[expect(clippy::too_many_arguments, reason = "mirrors the parameter list of the original routine")]
fn mover3(value: &mut Vec3, current: Vec3, previous: Vec3, dt: f32, epsilon: f32, k1: f32, k2: f32, a: f32) -> bool {
    let offset = [value[0] - current[0], value[1] - current[1], value[2] - current[2]];
    // 4649a0 sums (x²+y²)+z² before fsqrt; the dot helper 4649f0 sums z first. Both orders are source-observed.
    let length = (((offset[0] * offset[0]) + (offset[1] * offset[1])) + offset[2] * offset[2]).sqrt();
    if length < epsilon {
        return false;
    }
    let weighted = [(previous[0] - current[0]) * dt, (previous[1] - current[1]) * dt, (previous[2] - current[2]) * dt];
    let projected = dot_source(offset, weighted) / length;
    let scale = projected * k2 + (a - length) * k1;
    // 464970 → 475b57 normalizes `offset`; epsilon is unnecessary because length >= epsilon > 0 here.
    let direction = math::normalize(offset, 0.0);
    let step = scale * dt;
    for axis in 0..3 {
        value[axis] += step * direction[axis];
    }
    true
}

fn dot_source(a: Vec3, b: Vec3) -> f32 {
    let z = a[2] * b[2];
    let y = a[1] * b[1];
    let x = a[0] * b[0];
    (z + y) + x
}

/// Reusable FIFO of immutable main-camera provider snapshots.
///
/// Auxiliary `cameraIndi` providers are deliberately not eligible for this
/// queue; later setters can only affect snapshots prepared after those setters.
#[derive(Default)]
pub struct CameraProviderQueue {
    pending: VecDeque<CameraMatrices>,
}

impl CameraProviderQueue {
    /// Empty queue with room for `capacity` snapshots.
    pub fn with_capacity(capacity: usize) -> Self {
        Self { pending: VecDeque::with_capacity(capacity) }
    }

    /// Capture main-camera P/V at this provider event and append the snapshot.
    pub fn prepare_provider(&mut self, main_camera: &CameraController) -> Result<CameraMatrices, SceneError> {
        let matrices = main_camera.provider_matrices()?;
        self.pending.push_back(matrices);
        Ok(matrices)
    }

    /// Removes and returns the oldest snapshot.
    pub fn pop_prepared(&mut self) -> Option<CameraMatrices> {
        self.pending.pop_front()
    }

    /// Number of snapshots waiting.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether no snapshot is waiting.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}
