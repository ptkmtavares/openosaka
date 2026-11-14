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
