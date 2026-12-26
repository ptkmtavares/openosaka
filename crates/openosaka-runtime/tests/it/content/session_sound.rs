//! The soundtrack of a session: what a film of the game holds.
use openosaka_runtime::session::{Command, SOUNDTRACK_CHANNELS, SOUNDTRACK_RATE, Session, SessionConfig, SessionError};

use crate::support::content;

/// Updates run: long enough for the shop to open with its jingle.
const TICKS: u32 = 240;

/// The soundtrack of `TICKS` ticks at `speed` with the TV shop opening, taken after every update.
fn soundtrack(speed: f32, enabled: bool) -> Vec<f32> {
    let update = (SOUNDTRACK_RATE / 60) as usize * usize::from(SOUNDTRACK_CHANNELS);
    Session::with(content(), &SessionConfig::new(7), |session| {
        session.open_soundtrack(enabled, 100)?;
        session.command(Command::SetSpeed(speed)).map_err(|error| SessionError::new(error.to_string()))?;
        session.command(Command::ForceOffer("chair".into())).map_err(|error| SessionError::new(error.to_string()))?;
        let (mut sound, mut block) = (Vec::new(), vec![0.0; update]);
        session.step_each(TICKS, |session| {
            session.mix(&mut block);
            sound.extend_from_slice(&block);
            Ok::<_, SessionError>(())
        })?;
        assert_eq!(sound.len(), session.state().updates as usize * update, "one block after every update");
        Ok(sound)
    })
    .expect("the world runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_same_run_gives_the_same_soundtrack_to_the_sample() {
    let first = soundtrack(1.0, true);
    assert!(first.iter().any(|&sample| sample != 0.0), "the shop is heard");
    assert!(first == soundtrack(1.0, true), "the same calls, the same samples");
    // Two updates a tick: every one still has its block, and the first half is the run at speed 1.
    let fast = soundtrack(2.0, true);
    assert_eq!(fast.len(), 2 * first.len());
    assert!(fast[..first.len()] == first);
    let off = soundtrack(1.0, false);
    assert_eq!(off.len(), first.len());
    assert!(off.iter().all(|&sample| sample == 0.0), "sound off is silence of the same length");
}
