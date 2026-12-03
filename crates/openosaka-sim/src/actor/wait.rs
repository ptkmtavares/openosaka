//! Pose-free wait action and its timer.

use super::ActorState;
use crate::action::Params;
use crate::controller::{Action, ControllerError};

/// `wait` object (ctor `00404130`, vtable `004e36bc`): a pose-free timer.
#[derive(Debug, Default)]
pub struct WaitAction {
    /// Elapsed `+58`.
    elapsed: f32,
    /// Limit `+5c` (integer).
    limit: i32,
}

impl Action for WaitAction {
    /// Setter `00404210`: no token leaves the state unchanged; otherwise
    /// `+5c = ftol(atof(token0))`, `+58 = 0`.
    fn set(&mut self, params: &Params, _actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        if let Some(first) = params.first() {
            let limit = first.number();
            if first.routine_float().is_some_and(|value| !value.is_finite())
                || !limit.is_finite()
                || limit > 16_777_216.0
            {
                return Err(ControllerError::InvalidWaitTiming);
            }
            self.limit = limit as i32;
            self.elapsed = 0.0;
        }
        Ok(())
    }
    /// Update `00404260`: `+58 += dt / 0.06f` (`[505300]`); negative resets to 0 and ends,
    /// below the limit keeps running, otherwise clamps to the limit and ends.
    fn update(
        &mut self,
        dt: f32,
        _additive: bool,
        _weight: f32,
        _actor: &mut ActorState<'_>,
    ) -> Result<bool, ControllerError> {
        let elapsed = self.elapsed + dt / crate::original::ANIMATION_DELTA_SCALE;
        let limit = self.limit as f32;
        if !dt.is_finite() || (dt > 0.0 && elapsed == self.elapsed && elapsed < limit) {
            return Err(ControllerError::InvalidWaitTiming);
        }
        Ok(if elapsed < 0.0 {
            self.elapsed = 0.0;
            false
        } else if elapsed < limit {
            self.elapsed = elapsed;
            true
        } else {
            self.elapsed = limit;
            false
        })
    }
    fn words(&self) -> [u32; 7] {
        [self.elapsed.to_bits(), 0, 0, 0, 0, 0, 0]
    }
    fn routine_state(&self) -> Option<[u32; 16]> {
        let mut state = [0; 16];
        state[0] = self.elapsed.to_bits();
        state[1] = self.limit as u32;
        Some(state)
    }
    fn restore_routine_state(&mut self, state: [u32; 16]) -> bool {
        let elapsed = f32::from_bits(state[0]);
        if !elapsed.is_finite() || state[1] as i32 > 16_777_216 {
            return false;
        }
        self.elapsed = elapsed;
        self.limit = state[1] as i32;
        true
    }
}
#[cfg(test)]
mod tests {
    use super::super::ChainPose;
    use super::*;
    use crate::action::Token;
    #[test]
    fn wait_rejects_unusable_timing_without_changing_its_state() {
        let pose = ChainPose {
            transforms: Vec::new(),
            blend: Vec::new(),
            held_texture_selector: Vec::new(),
            root_index: 0,
            koshi_index: 0,
            osaka_len: 0,
            written: Vec::new(),
            gate_written: Vec::new(),
            children: Vec::new(),
            parents: Vec::new(),
            roots: Vec::new(),
            osaka_roots: 0,
            reparented: Vec::new(),
        };
        let mut actor = ActorState::cold_start(pose);
        let mut wait = WaitAction { elapsed: 7.0, limit: 20 };
        for value in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 16_777_218.0] {
            let params = Params::from_tokens(&[Token::float(value)]).unwrap();
            assert_eq!(wait.set(&params, &mut actor), Err(ControllerError::InvalidWaitTiming), "{value}");
            assert_eq!((wait.elapsed, wait.limit), (7.0, 20));
        }
        let params = Params::from_tokens(&[Token::float(16_777_216.0)]).unwrap();
        assert!(wait.set(&params, &mut actor).is_ok());
        wait.elapsed = 16_777_215.0;
        assert_eq!(wait.update(crate::original::ANIMATION_DELTA_SCALE, false, 1.0, &mut actor), Ok(false));
        wait.elapsed = 8_388_608.0;
        assert_eq!(wait.update(0.0, false, 1.0, &mut actor), Ok(true));
        assert_eq!(wait.update(0.001, false, 1.0, &mut actor), Err(ControllerError::InvalidWaitTiming));
        assert_eq!(wait.elapsed, 8_388_608.0);
        let mut state = wait.routine_state().unwrap();
        state[1] = 16_777_218;
        assert!(!wait.restore_routine_state(state));
        assert_eq!(wait.limit, 16_777_216);
    }
}
