//! When the real pass thread asks the OS to treat it as background work, with a recording platform hook in place of the
//! OS: only while nothing is shown or heard, and never later than a show.

use std::{
    io,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use super::*;

/// A platform that records every level the pass thread asks for.
#[derive(Default)]
struct Recorder(Mutex<Vec<Level>>);

impl crate::background::Hook for Recorder {
    fn set(&self, level: Level) -> io::Result<()> {
        self.0.lock().unwrap().push(level);
        Ok(())
    }
}

impl Recorder {
    fn levels(&self) -> Vec<Level> {
        self.0.lock().unwrap().clone()
    }

    /// Waits until the pass thread has asked for `count` levels, for at most `within`.
    fn wait_for(&self, count: usize, within: Duration) {
        let began = Instant::now();
        while self.levels().len() < count {
            assert!(began.elapsed() < within, "after {within:?} the pass thread had asked for {:?}", self.levels());
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// What the pass thread had asked for after each stretch of a run that shows the game, hides it and shows it again.
struct Asked {
    shown: Vec<Level>,
    hidden: Vec<Level>,
    shown_again: Vec<Level>,
}

/// Runs the real pass thread resting at `floor`: shown, then hidden for longer than a hidden batch, then shown again.
fn hide_and_show(floor: Level) -> Asked {
    /// How long the game stays shown, so a pass thread that wanted to ask would have by then.
    const SHOWN_FOR: Duration = Duration::from_millis(400);
    /// How long it stays hidden: longer than a hidden batch (1 s), so a request repeated per batch would show.
    const HIDDEN_FOR: Duration = Duration::from_millis(1500);
    /// The longest a level may take to follow the presenter's word: well under what a hidden sleep would cost.
    const FOLLOWS_WITHIN: Duration = Duration::from_millis(400);

    let pointer = super::input::CameraPointer::default();
    let assets = real_assets();
    let mut spec = real_spec(&assets, &pointer, false);
    spec.persistence = None;
    let recorder = Recorder::default();
    let mut asked = Asked { shown: Vec::new(), hidden: Vec::new(), shown_again: Vec::new() };
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let shared = super::shared::Shared::new(false);
        let wake = |_: super::shared::Wake| true;
        thread::scope(|scope| {
            let pass = scope.spawn(|| {
                let background = Background::new(&recorder, floor);
                super::passes::modern_passes(input, &shared, &wake, Instant::now(), None, background)
            });
            // The world builds on the pass thread (slow under load): its first published frame ends the load.
            while shared.take().is_none() {
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(SHOWN_FOR);
            asked.shown = recorder.levels();

            shared.set_present_due_us(u64::MAX);
            recorder.wait_for(asked.shown.len() + 1, FOLLOWS_WITHIN);
            thread::sleep(HIDDEN_FOR);
            asked.hidden = recorder.levels();

            let shown_at = Instant::now();
            shared.set_present_due_us(0);
            recorder.wait_for(asked.hidden.len() + 1, FOLLOWS_WITHIN);
            println!("{floor:?} floor: the level was back {:?} after the show", shown_at.elapsed());
            thread::sleep(SHOWN_FOR);
            shared.finish(true);
            pass.join().unwrap()
        })
    })
    .unwrap();
    asked.shown_again = recorder.levels();
    asked
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_hidden_window_is_background_work_until_it_is_shown() {
    let asked = hide_and_show(Level::Foreground);
    assert_eq!(asked.shown, [], "a shown window is foreground work");
    assert_eq!(asked.hidden, [Level::Hidden], "asked once for the whole hidden stretch, not once per batch");
    assert_eq!(asked.shown_again, [Level::Hidden, Level::Foreground], "and given back by the show, once");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_wallpaper_is_background_work_always_and_hidden_work_while_paused() {
    let asked = hide_and_show(Level::Background);
    assert_eq!(asked.shown, [Level::Background]);
    assert_eq!(asked.hidden, [Level::Background, Level::Hidden]);
    assert_eq!(
        asked.shown_again,
        [Level::Background, Level::Hidden, Level::Background],
        "the show returns it to background work, never to the foreground"
    );
}
