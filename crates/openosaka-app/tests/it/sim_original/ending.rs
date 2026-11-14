//! G5 ending through the simulation. The controlled save
//! (84 normal receivers owned, `ending` unowned, balance 7940) offers the ending from supplier 7 with
//! seed 1791478514; the click owns it at zero cost, and the ending scene runs to handback.

use super::common::{legacy_save, osaka, store};
use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_import::original::save::{SaveFile, parse_save};
use openosaka_sim::{
    ending::{EndingScene, Phase},
    scheduler::INTERVAL_MS,
    shop::ShopInput,
    simulation::{Simulation, Start},
    world::WorldClock,
};

const SEED: u32 = 1_791_478_514;
/// Captured 640x480 client pixel of the visible "Click me to Buy" sign (`shopping.rs`).
const CLICK: ShopInput = ShopInput { click: Some((68, 172)), viewport: (640, 480) };
const MAX_STEPS: usize = 60_000;
/// Updates recorded after handback, to check the return to normal play.
const POST_STEPS: usize = 600;
/// EndRoll updates until the clip cursor reaches its bound. Single-precision accumulation of
/// `0.06 * (dt * 1.116)` from zero reaches 8599 at update 7705 (exact arithmetic would give 7706);
/// `end_roll_length_is_the_f32_cursor_count` checks this count independently of `Clip`.
const ROLL_UPDATES: usize = 7705;

/// Per-update observation after `Simulation::step`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Snap {
    /// The ending scene exists (`engine+0x230`).
    scene: bool,
    phase: Option<Phase>,
    counter: u32,
    mask: f32,
    frozen: bool,
    camera: bool,
    world_bits: u32,
    rng: u32,
    action: Option<&'static str>,
    owned: bool,
    wallet: u32,
}

#[derive(Debug, Default, PartialEq)]
struct Drive {
    steps: Vec<Snap>,
    click: Option<usize>,
    callback: Option<usize>,
    created: Option<usize>,
    finished: Option<usize>,
}

/// The distributed save with all 84 normal receivers owned and `ending` unowned (§8 controlled input 1).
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

fn snap(sim: &Simulation<'_>, frozen: bool) -> Snap {
    let scene = sim.ending();
    Snap {
        scene: scene.is_some(),
        phase: scene.and_then(EndingScene::phase),
        counter: scene.map_or(0, EndingScene::counter),
        mask: scene.map_or(0.0, EndingScene::mask_alpha),
        frozen,
        camera: sim.camera_override().is_some(),
        world_bits: sim.world_seconds().to_bits(),
        rng: sim.rng_state(),
        action: sim.controller().current().map(|index| sim.objects().name(index)),
        owned: sim.items().active("ending"),
        wallet: sim.brain().actor_60,
    }
}

/// Runs the controlled save from the 20:59 clock until the scene hands back and `POST_STEPS` more updates.
fn drive(save: &SaveFile<'_>) -> Drive {
    let start = Start {
        seed: SEED,
        clock: WorldClock { seconds: 75_540.0, ..WorldClock::default() },
        hirahira: true,
        context_flag: false,
    };
    let mut sim = Simulation::new(store(), osaka(), &[], &save.progress(), start).unwrap();
    let mut drive = Drive::default();
    while drive.finished.is_none_or(|finished| drive.steps.len() <= finished + POST_STEPS) {
        let index = drive.steps.len();
        assert!(index < MAX_STEPS, "the ending scene did not hand back within {MAX_STEPS} updates");
        let offer = {
            let shop = sim.shop();
            shop.open && shop.state == 0 && shop.candidate.as_ref().is_some_and(|c| c.key == "ending")
        };
        let input = if offer && drive.click.is_none() {
            drive.click = Some(index);
            CLICK
        } else {
            ShopInput::default()
        };
        let outcome = sim.step(INTERVAL_MS, input).unwrap();
        if drive.callback.is_none() && sim.brain().byte_14e {
            drive.callback = Some(index);
        }
        if drive.created.is_none() && sim.ending().is_some() {
            drive.created = Some(index);
        }
        drive.steps.push(snap(&sim, outcome.frozen));
        if drive.created.is_some() && sim.ending().is_none() && drive.finished.is_none() {
            drive.finished = Some(index);
        }
    }
    drive
}

/// Run-length encoding of the scene phase per update.
fn runs(steps: &[Snap]) -> Vec<(Option<Phase>, usize)> {
    let mut runs: Vec<(Option<Phase>, usize)> = Vec::new();
    for step in steps {
        match runs.last_mut() {
            Some((phase, count)) if *phase == step.phase => *count += 1,
            _ => runs.push((step.phase, 1)),
        }
    }
    runs
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and the original game (OPENOSAKA_ORIGINAL)"]
fn controlled_save_offers_the_ending_and_the_scene_runs_to_handback() {
    let save_bytes = legacy_save();
    let save = controlled_save(&parse_save(&save_bytes).unwrap());
    let run = drive(&save);
    let steps = &run.steps;
    let click = run.click.expect("the controlled save offers the ending");
    let callback = run.callback.expect("the accepted click reaches the ending callback");
    let created = run.created.expect("the ending scene is built");
    let finished = run.finished.expect("the ending scene hands back");

    // The offer: the click marks `ending` owned at zero cost.
    assert!(click > 0 && !steps[click - 1].owned && steps[click].owned, "click owns ending");
    assert_eq!(steps[click - 1].wallet, 7940, "balance before the click");
    assert_eq!(steps[click].wallet, 7940, "debit is zero");
    assert!(click < callback, "ending callback follows the click");

    // The callback sets its flag during the actor update; the next actor update builds the scene.
    assert_eq!(created, callback + 1, "scene built by the update after the callback");
    assert!(steps[created].scene && steps[created].phase.is_none(), "scene exists before its first update");
    assert!(!steps[created].frozen && !steps[created].camera, "no freeze or override before the first update");

    // Scene state sequence. The FadeIn counter holds the EndRoll update count `n` at its first update.
    let fade_in = (created..finished).find(|&i| steps[i].phase == Some(Phase::FadeIn)).unwrap();
    let n = steps[fade_in].counter as usize;
    assert_eq!(n, ROLL_UPDATES, "EndRoll updates until its clip cursor reaches the bound");
    assert_eq!(finished, created + 2104 + n, "1261 Init + 600 FadeOut + n EndRoll + 240 FadeIn + 6 Exit updates");
    assert_eq!(
        runs(&steps[created + 1..=finished]),
        vec![
            (Some(Phase::Init), 1261),
            (Some(Phase::FadeOut), 599), // its 600th update hands over to EndRoll in the same frame
            (Some(Phase::EndRoll), n - 1),
            (Some(Phase::FadeIn), 239), // its 240th update hands over to Exit in the same frame
            (Some(Phase::Exit), 5),     // its 6th update finishes the scene
            (None, 1),
        ]
    );

    // Freeze window: EndRoll updates 4..n and the FadeIn update that shares the last EndRoll frame.
    let frozen: Vec<usize> = (created..=finished).filter(|&i| steps[i].frozen).collect();
    assert_eq!(frozen.len(), n - 3);
    assert_eq!(frozen.first(), Some(&(created + 1864)));
    assert_eq!(frozen.last(), Some(&(created + 1860 + n)));
    assert!(frozen.windows(2).all(|pair| pair[1] == pair[0] + 1), "one contiguous freeze");

    // Camera override: set by Init.enter, cleared by Exit.exit in the finishing update.
    assert!(steps[created + 1..finished].iter().all(|step| step.camera), "override while the scene runs");
    assert!(!steps[finished].camera, "override cleared at handback");

    // World ticks: unfrozen updates only. Creation to the EndRoll clip start is 1860 ticks; from there to
    // handback 246 ticks (3 EndRoll + 239 FadeIn + 4 Exit updates), as in the live receipt.
    let ticks =
        |range: std::ops::Range<usize>| range.filter(|&i| steps[i].world_bits != steps[i - 1].world_bits).count();
    assert_eq!(ticks(created + 1..created + 1861), 1860);
    assert_eq!(ticks(created + 1861..finished), 246);

    // Return to normal play: the scene is gone and the actor script continues.
    assert!(steps[finished + 1..=finished + POST_STEPS].iter().all(|step| !step.scene && !step.frozen));
    let actions: Vec<&str> = steps[finished..].iter().filter_map(|step| step.action).collect();
    assert!(actions.windows(2).any(|pair| pair[0] != pair[1]), "actor script resumes");

    // Actor script timing against the live receipt: tvBroken00 is set 422 updates after the callback
    // (wait 7000t) and tvNew00 1440 updates after that (clip 660 + wait 13000t).
    let first_action = |name: &str| (callback + 1..steps.len()).find(|&i| steps[i].action == Some(name)).unwrap();
    let broken = first_action("tvBroken00");
    let new = first_action("tvNew00");
    assert_eq!(broken - callback, 422, "tvBroken00 setter after the callback");
    assert_eq!(new - broken, 1440, "tvNew00 setter after tvBroken00");

    // Same seed and inputs → identical updates, through the whole scene.
    assert_eq!(run, drive(&save));
}
