//! Controller action objects for callbacks and fade timing.

use super::{Action, ActorState, CallbackEvent, CallbackKind, Params};
use crate::controller::ControllerError;

/// Callback object (ctor `00444b60`). `set` (`vt+08`) always queues one call; `update` (`vt+14`)
/// returns false (`00444bc0`), so it finishes on its first update; `prepare` and `finish` are no-ops.
pub struct CallbackAction {
    kind: CallbackKind,
}

impl CallbackAction {
    /// Wraps one callback kind as an action object.
    pub fn new(kind: CallbackKind) -> Self {
        Self { kind }
    }
}

impl Action for CallbackAction {
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        actor.callbacks.push(CallbackEvent::Call { kind: self.kind, params: *params });
        Ok(())
    }
    fn update(
        &mut self,
        _dt: f32,
        _additive: bool,
        _weight: f32,
        _actor: &mut ActorState<'_>,
    ) -> Result<bool, ControllerError> {
        Ok(false)
    }
    fn words(&self) -> [u32; 7] {
        [0; 7]
    }
    fn routine_state(&self) -> Option<[u32; 16]> {
        Some([0; 16])
    }
    fn restore_routine_state(&mut self, state: [u32; 16]) -> bool {
        state == [0; 16]
    }
}

/// `fadeColor` object (ctor `004042c0`, vtable `004e36e0`): a timed RGB fade from `from` to `to`,
/// alpha 1. The original calls the renderer with each update's color; that output is
/// [`ActorState::fade_color`].
pub struct FadeAction {
    from: [f32; 3],
    to: [f32; 3],
    /// `+80`: integer duration in animation units.
    duration: i32,
    /// `+7c`: elapsed animation units.
    elapsed: f32,
}

impl Default for FadeAction {
    fn default() -> Self {
        Self::new()
    }
}

impl FadeAction {
    /// Constructor state: both colors `0.8f` (`3f4ccccd`), duration 0, elapsed 0.
    pub fn new() -> Self {
        Self { from: [0.8; 3], to: [0.8; 3], duration: 0, elapsed: 0.0 }
    }
}

impl Action for FadeAction {
    /// Setter `004043d0`: fewer than seven tokens return without state change. Otherwise
    /// `from = (t0,t1,t2)`, `to = (t3,t4,t5)` as `atof` prefixes, `duration = ftol(atof(t6))`, and
    /// `elapsed = 0`.
    fn set(&mut self, params: &Params, actor: &mut ActorState<'_>) -> Result<(), ControllerError> {
        if params.len() < 7 {
            return Ok(());
        }
        let value = |index: usize| params[index].number();
        self.from = [value(0), value(1), value(2)];
        self.to = [value(3), value(4), value(5)];
        self.duration = value(6) as i32;
        self.elapsed = 0.0;
        // The original divides by the duration with no guard, so an instant fade is 0/0. Its own rules never queue the
        // action, so here a mod's duration of 0 shows the end color at once.
        if self.duration == 0 {
            actor.fade_color = Some([self.to[0], self.to[1], self.to[2], 1.0]);
        }
        Ok(())
    }
    /// Update `004044a0(dt)`: `elapsed += dt / 0.06f`. Below zero clamps to 0 and finishes; at or
    /// past the duration clamps to it and finishes. The color is the lerp at `elapsed / duration`;
    /// with a duration of 0 it is left as [`Self::set`] wrote it, or unwritten when no set took.
    /// Returns whether the fade is still running.
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
    fn update(
        &mut self,
        dt: f32,
        _additive: bool,
        _weight: f32,
        actor: &mut ActorState<'_>,
    ) -> Result<bool, ControllerError> {
        let mut elapsed = self.elapsed + dt / crate::original::ANIMATION_DELTA_SCALE;
        let duration = self.duration as f32;
        let running = if elapsed < 0.0 {
            elapsed = 0.0;
            false
        } else if !(elapsed < duration) {
            elapsed = duration;
            false
        } else {
            true
        };
        self.elapsed = elapsed;
        if self.duration != 0 {
            let ratio = elapsed / duration;
            let mix = |a: f32, b: f32| (1.0 - ratio) * a + ratio * b;
            actor.fade_color = Some([
                mix(self.from[0], self.to[0]),
                mix(self.from[1], self.to[1]),
                mix(self.from[2], self.to[2]),
                1.0,
            ]);
        }
        Ok(running)
    }
    fn words(&self) -> [u32; 7] {
        [self.elapsed.to_bits(), 0, 0, 0, 0, 0, 0]
    }
    fn routine_state(&self) -> Option<[u32; 16]> {
        let mut state = [0; 16];
        for (dst, value) in state[..3].iter_mut().zip(self.from) {
            *dst = value.to_bits();
        }
        for (dst, value) in state[3..6].iter_mut().zip(self.to) {
            *dst = value.to_bits();
        }
        state[6] = self.duration as u32;
        state[7] = self.elapsed.to_bits();
        Some(state)
    }
    fn restore_routine_state(&mut self, state: [u32; 16]) -> bool {
        if state[..6].iter().chain(&state[7..8]).any(|word| !f32::from_bits(*word).is_finite()) {
            return false;
        }
        self.from = [f32::from_bits(state[0]), f32::from_bits(state[1]), f32::from_bits(state[2])];
        self.to = [f32::from_bits(state[3]), f32::from_bits(state[4]), f32::from_bits(state[5])];
        self.duration = state[6] as i32;
        self.elapsed = f32::from_bits(state[7]);
        true
    }
}
