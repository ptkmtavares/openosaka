//! The faces a script shows for a while instead of the one her clip selects (the hidden `face` command).

use super::ActorState;
use crate::action::{Params, Token};
use crate::controller::ControllerError;
use crate::simulation::{
    RoutineError,
    routine::{MAX_ROUTINE_CUES, Reader, Writer},
};

/// The held texture selector that picks the face texture. Source: the `osaka_face` track target of the clips.
const FACE_TARGET: &str = "osaka_face";

/// At this limit binary32 still resolves milliseconds; the scheduler's update interval is about 16.7 ms.
const MAX_FACE_TIME_MS: f32 = 16_777_216.0;

/// A running `face` cue: its parameters are the delay in milliseconds, then pairs of (face number, milliseconds). The
/// clock is the actor's own, so it stops while the shop is open, as the clips do.
#[derive(Debug, Clone, Copy)]
pub(super) struct FaceCue {
    params: Params,
    elapsed: f32,
}

impl FaceCue {
    fn steps(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        let (pairs, _) = self.params.get(1..).unwrap_or_default().as_chunks::<2>();
        pairs.iter().map(|[face, ms]| (face.number(), ms.number()))
    }

    fn delay(&self) -> f32 {
        self.params.first().map_or(0.0, Token::number)
    }

    fn end(&self) -> f32 {
        self.steps().fold(self.delay(), |end, (_, ms)| end + ms)
    }

    fn valid(&self) -> bool {
        if !self.elapsed.is_finite() || !(0.0..=MAX_FACE_TIME_MS).contains(&self.elapsed) {
            return false;
        }
        if self
            .params
            .iter()
            .any(|token| !token.number().is_finite() || token.routine_float().is_some_and(|value| !value.is_finite()))
        {
            return false;
        }
        let mut end = self.delay();
        if !(0.0..=MAX_FACE_TIME_MS).contains(&end) {
            return false;
        }
        for (face, duration) in self.steps() {
            if !face.is_finite() || !duration.is_finite() || duration < 0.0 {
                return false;
            }
            end += duration;
            if end > MAX_FACE_TIME_MS || !end.is_finite() {
                return false;
            }
        }
        true
    }

    /// The face of this moment; none before the delay.
    fn face(&self) -> Option<f32> {
        let mut start = self.delay();
        for (face, ms) in self.steps() {
            if self.elapsed < start {
                return None;
            }
            start += ms;
            if self.elapsed < start {
                return Some(face);
            }
        }
        None
    }
}

/// Whether `params` are a `face` cue that can start.
pub(crate) fn valid_face(params: Params) -> bool {
    FaceCue { params, elapsed: 0.0 }.valid()
}

impl<'a> ActorState<'a> {
    /// Starts the `face` cue `params`. The cues that run together show the face of the one that started last and has a
    /// face at this moment.
    pub(crate) fn show_face(&mut self, params: Params) -> Result<(), ControllerError> {
        let cue = FaceCue { params, elapsed: 0.0 };
        if !cue.valid() {
            return Err(ControllerError::InvalidFaceTiming);
        }
        self.face_cues.push(cue);
        Ok(())
    }

    pub(crate) fn write_face_routine(&self, out: &mut Writer) -> Result<(), RoutineError> {
        if self.face_cues.len() > MAX_ROUTINE_CUES {
            return Err(RoutineError::Invalid);
        }
        out.len(self.face_cues.len())?;
        for cue in &self.face_cues {
            if !cue.valid() {
                return Err(RoutineError::Invalid);
            }
            out.f32(cue.elapsed);
            out.params(&cue.params)?;
        }
        Ok(())
    }

    pub(crate) fn read_face_routine(&mut self, input: &mut Reader<'_>) -> Result<(), RoutineError> {
        let count = input.len(MAX_ROUTINE_CUES)?;
        let mut cues = Vec::with_capacity(count);
        for _ in 0..count {
            let elapsed = input.f32()?;
            let cue = FaceCue { elapsed, params: input.params()? };
            if !cue.valid() {
                return Err(RoutineError::Invalid);
            }
            cues.push(cue);
        }
        self.face_cues = cues;
        Ok(())
    }

    /// Advances the cues by `dt` milliseconds and drops the ones that are over.
    pub(crate) fn advance_face(&mut self, dt: f32) {
        for cue in &mut self.face_cues {
            cue.elapsed += dt;
        }
        self.face_cues.retain(|cue| cue.elapsed < cue.end());
    }

    /// Shows the face of selector `slot` over the cues and the clips until `None` releases it.
    pub(crate) fn hold_face(&mut self, slot: Option<u32>) {
        self.held_face = slot;
    }

    /// The held texture selectors as they are presented: a held face, else the cues' face while one runs, stands in for
    /// the clip's. The pose itself keeps what the clips write.
    pub fn shown_texture_selectors(&self) -> impl Iterator<Item = (&'a str, f32)> + '_ {
        let held = self.held_face.map(|slot| slot as f32);
        let face = held.or_else(|| self.face_cues.iter().rev().find_map(FaceCue::face));
        // A held face shows before any clip has selected one too.
        let unselected = held.filter(|_| self.pose.held_texture_selector(FACE_TARGET).is_none());
        self.pose
            .held_texture_selector_values()
            .map(move |(target, value)| (target, if target == FACE_TARGET { face.unwrap_or(value) } else { value }))
            .chain(unselected.map(|value| (FACE_TARGET, value)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(params: &[f32], elapsed: f32) -> FaceCue {
        FaceCue { params: Params::floats(params), elapsed }
    }

    #[test]
    fn a_cue_waits_for_its_delay_then_shows_each_face_for_its_time() {
        let params = [100.0, 4.0, 50.0, 12.0, 30.0];
        for (elapsed, face) in [
            (0.0, None),
            (99.0, None),
            (100.0, Some(4.0)),
            (149.0, Some(4.0)),
            (150.0, Some(12.0)),
            (179.0, Some(12.0)),
            (180.0, None),
        ] {
            assert_eq!(cue(&params, elapsed).face(), face, "at {elapsed} ms");
        }
        assert_eq!(cue(&params, 0.0).end(), 180.0);
    }
}
