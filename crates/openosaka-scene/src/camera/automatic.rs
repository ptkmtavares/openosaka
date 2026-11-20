//! The automatic camera: the three states of the source FSM (Overlook, Track, Wait), their entry, their update and the
//! dispatch between them.
use super::movers::{candidate_speed, mover1, mover3, speed_exceeds_threshold};
use super::setter::wait_band_point;
use super::{
    COUNT_TIMER_RELOAD, CameraController, CameraFsm, MAX_V1, OVERLOOK_SCALAR_A4, OVERLOOK_SCALAR_EPSILON,
    OVERLOOK_SCALAR_K2, OVERLOOK_SCALAR_K3, OVERLOOK_TARGET, OVERLOOK_TIMER, OVERLOOK_VECTOR_A,
    OVERLOOK_VECTOR_EPSILON, OVERLOOK_VECTOR_K1, OVERLOOK_VECTOR_K2, SPEED_TIMER_RELOAD, SceneError, TRACK_SCALAR_A4,
    TRACK_SCALAR_EPSILON, TRACK_SCALAR_K2, TRACK_SCALAR_K3, TRACK_VECTOR_A, TRACK_VECTOR_EPSILON, TRACK_VECTOR_K1,
    TRACK_VECTOR_K2, TRACK_WAIT_RESET, WAIT_BAND_INNER, WAIT_BAND_OUTER, WAIT_EXPIRY_RESET, WAIT_SCALAR_A4,
    WAIT_SCALAR_EPSILON, WAIT_SCALAR_K2, WAIT_SCALAR_K3, WAIT_TARGET, WAIT_VECTOR_A, WAIT_VECTOR_EPSILON,
    WAIT_VECTOR_K1, WAIT_VECTOR_K2,
};

impl CameraController {
    /// Auto entry (`0040aa00`): owner outputs take the committed pair, counts reset, Track is requested.
    pub(super) fn automatic_enter(&mut self) {
        self.state.scalar = self.committed.1;
        self.state.target = self.committed.0;
        self.candidate_count = 0;
        self.previous_candidate_count = 0;
        self.requested = CameraFsm::Track;
    }

    /// FSM dispatch (`0041dd80`): enter a requested state, run its update, repeat only when the update
    /// requested a transition and returned 0.
    pub(super) fn dispatch(&mut self, dt: f32) -> Result<(), SceneError> {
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
    pub(super) fn enter(&mut self, fsm: CameraFsm) {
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

        self.track_candidates(dt) && self.track_candidate_speed(dt) && self.move_tracked_camera(dt)
    }

    /// Reuses the previous candidate while the count timer allows it. Source: `0040b39e`–`0040b3dc`.
    fn track_candidates(&mut self, dt: f32) -> bool {
        let count = self.candidate_count;
        if count > 1 {
            self.requested = CameraFsm::Overlook;
            return false;
        }
        if count == 0 {
            if !(self.track_count_timer > 0.0) || self.previous_candidate_count == 0 {
                self.requested = CameraFsm::Overlook;
                return false;
            }
            self.candidate_count = self.previous_candidate_count;
            self.state.mean = self.state.previous_mean;
            self.track_count_timer -= dt;
        } else {
            self.track_count_timer = COUNT_TIMER_RELOAD;
        }
        true
    }

    /// Requests Overlook when candidate speed stays above the threshold. Source: `0040b3e6`–`0040b44e`.
    fn track_candidate_speed(&mut self, dt: f32) -> bool {
        if self.forced.is_none() && self.candidate_count > 0 {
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
        true
    }

    fn move_tracked_camera(&mut self, dt: f32) -> bool {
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
}
