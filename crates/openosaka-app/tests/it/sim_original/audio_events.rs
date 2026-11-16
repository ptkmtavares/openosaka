//! Audio cue points through the production simulation. Events are presentation output: they
//! must be ordered, drain-frequency independent, and invisible to the simulation state.

use super::common::{legacy_save, osaka, store};
use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_import::original::save::{SaveFile, parse_save};
use openosaka_sim::{
    AudioEvent,
    scheduler::INTERVAL_MS,
    shop::ShopInput,
    simulation::{Simulation, Start},
    world::WorldClock,
};

/// Captured 640x480 client pixel of the visible "Click me to Buy" sign (`tests/shopping.rs`).
const HIT: ShopInput = ShopInput { click: Some((68, 172)), viewport: (640, 480) };
/// Far left of the sign: `Shop::hit_test` rejects it (X = -33600 < -32000 at 640x480).
const MISS: ShopInput = ShopInput { click: Some((0, 0)), viewport: (640, 480) };
const ENDING_SEED: u32 = 1_791_478_514;
const MAX_STEPS: usize = 60_000;
const POST_STEPS: usize = 600;
/// EndRoll updates (`tests/ending.rs::end_roll_length_is_the_f32_cursor_count`).
const ROLL_UPDATES: usize = 7705;

const JINGLE: AudioEvent = AudioEvent::Cue("tvJingle");
const REGI: AudioEvent = AudioEvent::Cue("tvRegi");

/// The distributed save with all 84 normal receivers owned and `ending` unowned (`tests/ending.rs`).
fn controlled_save<'a>(save: &SaveFile<'a>) -> SaveFile<'a> {
    let items = save
        .items
        .iter()
        .map(|item| SavedItem {
            key: item.key,
            status: u32::from(!matches!(item.key, ItemKey::Ansi(name) if name == "ending".as_bytes())),
        })
        .collect();
    SaveFile {
        preamble: save.preamble,
        outer_state_words: save.outer_state_words,
        actor_scalar_word: save.actor_scalar_word,
        items,
    }
}

/// Simulation observables other than the audio buffer, as one comparable string.
fn fingerprint(sim: &Simulation<'_>) -> String {
    format!(
        "{} {:08x} {:08x} {} {:?} {:?}",
        sim.updates(),
        sim.rng_state(),
        sim.world_seconds().to_bits(),
        sim.brain().actor_60,
        sim.shop(),
        sim.ending().map(|scene| (scene.phase(), scene.counter(), scene.timer_ms().to_bits()))
    )
}

#[derive(Debug, PartialEq)]
struct Run {
    /// `(step, event)`; with `drain_every > 1` the step is that of the draining step.
    events: Vec<(usize, AudioEvent)>,
    fingerprints: Vec<String>,
    click: Option<usize>,
    created: Option<usize>,
    finished: Option<usize>,
    opened: Option<usize>,
}

impl Run {
    fn flat(&self) -> Vec<AudioEvent> {
        self.events.iter().map(|&(_, event)| event).collect()
    }
}

/// Steps `sim` until `done(run, next_step_index)`. The first offer of `key` is clicked, after one
/// missed click when `miss_first`. Drains every `drain_every` steps (0: once, after the last step).
fn drive(
    sim: &mut Simulation<'_>,
    key: &str,
    drain_every: usize,
    miss_first: bool,
    done: impl Fn(&Run, usize) -> bool,
) -> Run {
    let mut run =
        Run { events: vec![], fingerprints: vec![], click: None, created: None, finished: None, opened: None };
    let mut missed = !miss_first;
    let mut index = 0;
    while !done(&run, index) {
        assert!(index < MAX_STEPS, "run did not complete within {MAX_STEPS} updates");
        let offer = {
            let shop = sim.shop();
            shop.open && shop.state == 0 && shop.candidate.as_ref().is_some_and(|c| c.key == key)
        };
        let input = if offer && run.click.is_none() {
            if missed {
                run.click = Some(index);
                HIT
            } else {
                missed = true;
                MISS
            }
        } else {
            ShopInput::default()
        };
        sim.step(INTERVAL_MS, input).unwrap();
        if run.opened.is_none() && sim.shop().open {
            run.opened = Some(index);
        }
        if run.created.is_none() && sim.ending().is_some() {
            run.created = Some(index);
        }
        if run.created.is_some() && sim.ending().is_none() && run.finished.is_none() {
            run.finished = Some(index);
        }
        run.fingerprints.push(fingerprint(sim));
        index += 1;
        if drain_every != 0 && index % drain_every == 0 {
            run.events.extend(sim.audio_events().iter().map(|&event| (index - 1, event)));
            sim.clear_audio_events();
        }
    }
    run.events.extend(sim.audio_events().iter().map(|&event| (index - 1, event)));
    sim.clear_audio_events();
    run
}

/// Seed 1 opens the TV shop on `houchou` at update 6350 (`tests/shopping.rs`); the run continues past
/// the purchase through the close timer.
fn shop_run(drain_every: usize, miss_first: bool) -> Run {
    let save_bytes = legacy_save();
    let save = parse_save(&save_bytes).unwrap();
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    drive(&mut sim, "houchou", drain_every, miss_first, |run, index| {
        run.click.is_some_and(|click| index >= click + 600)
    })
}

/// The controlled ending save (`tests/ending.rs`), until the scene hands back plus `POST_STEPS`.
fn ending_run(drain_every: usize) -> Run {
    let save_bytes = legacy_save();
    let save = controlled_save(&parse_save(&save_bytes).unwrap());
    let start = Start {
        seed: ENDING_SEED,
        clock: WorldClock { seconds: 75_540.0, ..WorldClock::default() },
        hirahira: true,
        context_flag: false,
    };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    drive(&mut sim, "ending", drain_every, false, |run, index| {
        run.finished.is_some_and(|finished| index > finished + POST_STEPS)
    })
}

/// `tvJingle` plays on the first active shop update only; `tvRegi` on the purchase update only. The
/// missed click on the first active update makes no sound.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn shop_emits_jingle_once_and_regi_on_the_purchase_update() {
    let run = shop_run(1, true);
    let opened = run.opened.expect("seed 1 opens the shop");
    let click = run.click.expect("the offer is clicked");
    // `Shop::open` runs after the shop update of its own callback; the next update is the first active one
    // and carries the missed click.
    let jingle = opened + 1;
    assert!(click > jingle, "the purchase follows the missed click");
    assert_eq!(run.events, vec![(jingle, JINGLE), (click, REGI)]);
}

/// Draining after every step, every 7 steps or only at the end yields the same ordered events, and the
/// simulation observables are identical whatever the draining.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn shop_events_are_independent_of_drain_frequency() {
    let every = shop_run(1, false);
    let seven = shop_run(7, false);
    let end = shop_run(0, false);
    assert_eq!(every.flat(), vec![JINGLE, REGI]);
    assert_eq!(seven.flat(), every.flat());
    assert_eq!(end.flat(), every.flat());
    assert_eq!(every.fingerprints, seven.fingerprints);
    assert_eq!(every.fingerprints, end.fingerprints);
}

/// Init.enter loads the music on the scene's first update, FadeOut.enter plays it, and EndRoll.exit (the
/// last, frozen EndRoll update) unloads it; `tvJingle`/`tvRegi` precede them.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn ending_emits_load_play_unload_at_the_fsm_transitions() {
    let run = ending_run(1);
    let click = run.click.expect("the controlled save offers the ending");
    let created = run.created.expect("the ending scene is built");
    let opened = run.opened.expect("the offer opened the shop");
    // The scene exists before its first update; Init (1261 updates) starts it, FadeOut follows, and the
    // 600th FadeOut update enters EndRoll (`tests/ending.rs` run-length table).
    let init = created + 1;
    let fade_out = init + 1261;
    let roll_exit = created + 1860 + ROLL_UPDATES;
    assert_eq!(
        run.events,
        vec![
            (opened + 1, JINGLE),
            (click, REGI),
            (init, AudioEvent::LoadMusic),
            (fade_out, AudioEvent::PlayMusic),
            (roll_exit, AudioEvent::UnloadMusic),
        ]
    );
    // EndRoll.exit lands in a frozen callback: the ending update precedes the frozen early return.
    assert!(run.fingerprints[roll_exit].contains("FadeIn"), "the EndRoll update hands over to FadeIn");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn ending_events_are_independent_of_drain_frequency() {
    let every = ending_run(1);
    let end = ending_run(0);
    assert_eq!(end.flat(), every.flat());
    assert_eq!(end.fingerprints, every.fingerprints);
}
