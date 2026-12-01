//! The faces a script shows for a while instead of the one her clip selects (the hidden `face` command).

use super::ActorState;
use crate::action::{Params, Token};

/// The held texture selector that picks the face texture. Source: the `osaka_face` track target of the clips.
const FACE_TARGET: &str = "osaka_face";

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

impl<'a> ActorState<'a> {
    /// Starts the `face` cue `params`. The cues that run together show the face of the one that started last and has a
    /// face at this moment.
    pub(crate) fn show_face(&mut self, params: Params) {
        self.face_cues.push(FaceCue { params, elapsed: 0.0 });
    }

    /// Advances the cues by `dt` milliseconds and drops the ones that are over.
    pub(crate) fn advance_face(&mut self, dt: f32) {
        for cue in &mut self.face_cues {
            cue.elapsed += dt;
        }
        self.face_cues.retain(|cue| cue.elapsed < cue.end());
    }

    /// The held texture selectors as they are presented: the cues' face stands in for the clip's while one runs. The pose
    /// itself keeps what the clips write.
    pub fn shown_texture_selectors(&self) -> impl Iterator<Item = (&'a str, f32)> + '_ {
        let face = self.face_cues.iter().rev().find_map(FaceCue::face);
        self.pose
            .held_texture_selector_values()
            .map(move |(target, value)| (target, if target == FACE_TARGET { face.unwrap_or(value) } else { value }))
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
