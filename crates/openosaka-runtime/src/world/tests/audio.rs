//! What `audio.mute_when_hidden` does to a world: its engine is silent while the game is hidden, plays again at once when
//! it is shown, and the simulation is the one a game with sound makes.

use openosaka_audio::{Audio, VoicePolicy};
use openosaka_sim::AudioEvent;

use super::diagnostics::state_line;
use super::shared::MenuCommand;
use super::*;

/// Updates a run covers: a walk, doors and several actions, enough for the sound graph to raise cues.
const UPDATES: u32 = 3000;

/// An engine over a virtual output with the content's cues: audible like a real one, no device touched.
fn engine() -> Audio {
    let members = openosaka_audio::load_content_members(content()).expect("the content has its sound members");
    Audio::open_virtual(100, VoicePolicy::ReplacePrimary, members).expect("a virtual engine opens")
}

/// What a run leaves: the simulation's state line, every audio event the simulation raised, and the engine's voices
/// playing and stream running (`None` without an engine).
type Outcome = (String, Vec<AudioEvent>, Option<(usize, bool)>);

/// A world on the real content, `UPDATES` updates in passes of one second, shown or hidden the whole time, with `audio`
/// (when given) as its engine and `audio.mute_when_hidden` on.
fn run(hidden: bool, audio: Option<Audio>) -> Outcome {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, false), |input| {
        let mut world = input.build()?;
        world.audio = audio;
        world.mute_when_hidden = true;
        world.recorded_audio = Some(Vec::new());
        world.set_hidden(hidden);
        for _ in 0..UPDATES / 60 {
            world.pass(60, false)?;
        }
        let events = world.recorded_audio.take().unwrap_or_default();
        Ok((
            state_line(&world.sim),
            events,
            world.audio.as_ref().map(|audio| (audio.playing(), audio.stream_running())),
        ))
    })
    .expect("the run completes")
}

/// Hidden, the engine plays nothing and its stream is paused; shown, it plays the same events. In both the simulation
/// reaches the state it reaches with no engine at all and raises the same events: the silence is in the engine only.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_hidden_game_is_silent_and_its_simulation_is_the_one_a_game_with_sound_makes() {
    let bare = run(false, None);
    let heard = run(false, Some(engine()));
    let muted = run(true, Some(engine()));
    assert!(!bare.1.is_empty(), "{UPDATES} updates raised no audio event: the run proves nothing");
    assert_eq!((&heard.0, &heard.1), (&bare.0, &bare.1), "an engine changed the simulation");
    assert_eq!((&muted.0, &muted.1), (&bare.0, &bare.1), "muting the engine changed the simulation");
    assert_eq!(heard.2, Some((1, true)), "shown, the last cue plays");
    assert_eq!(muted.2, Some((0, false)), "hidden, nothing plays and the stream rests");
}

/// A cue that comes due while the game is hidden is lost, and the first one after the show plays at once.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn the_sound_returns_with_the_show_and_what_came_due_hidden_is_not_played_late() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, false), |input| {
        let mut world = input.build()?;
        world.audio = Some(engine());
        world.mute_when_hidden = true;
        let playing = |world: &autonomous::Autonomous<'_>| world.audio.as_ref().map(Audio::playing);

        world.apply_menu(MenuCommand::Cue("kettei"))?;
        assert_eq!(playing(&world), Some(1), "shown: a cue plays");
        world.set_hidden(true);
        assert_eq!(playing(&world), Some(0), "the hide stops what plays");
        world.apply_menu(MenuCommand::Cue("kettei"))?;
        assert_eq!(playing(&world), Some(0), "hidden: a cue that comes due is dropped");
        world.set_hidden(false);
        assert_eq!(playing(&world), Some(0), "the show does not play it late");
        world.apply_menu(MenuCommand::Cue("kettei"))?;
        assert_eq!(playing(&world), Some(1), "after the show a cue plays at once");
        Ok(())
    })
    .expect("the run completes");
}

/// With the setting off a hidden game keeps its sound: the engine is never muted.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_game_that_does_not_mute_when_hidden_keeps_playing() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world::<_, crate::WorldError>(real_spec(&assets, &pointer, false), |input| {
        let mut world = input.build()?;
        world.audio = Some(engine());
        world.mute_when_hidden = false;
        world.set_hidden(true);
        assert!(world.audible(), "a hidden game with the setting off is still heard, so it is not batched");
        world.apply_menu(MenuCommand::Cue("kettei"))?;
        assert_eq!(world.audio.as_ref().map(Audio::playing), Some(1));
        Ok(())
    })
    .expect("the run completes");
}
