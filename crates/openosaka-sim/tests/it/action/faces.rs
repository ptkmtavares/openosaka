//! The `face` commands hidden content adds to the scripts: where they stand in the queue and what they show.
use super::{actor, seed_where, source_action_origins, tokens};
use openosaka_sim::Rng;
use openosaka_sim::action::{Actor, expand_script};

/// The commands of `key` named in `names`, in queue order, with their parameters.
fn queued(key: &str, hidden_content: bool, seed: u32, names: &[&str]) -> Vec<(String, Vec<String>)> {
    let setup = Actor { hidden_content, ..actor(source_action_origins()) };
    let commands = expand_script(key, &setup, &mut Rng::new(seed)).unwrap();
    tokens(&commands).into_iter().filter(|(name, _)| names.contains(&name.as_str())).collect()
}

fn command(name: &str, params: &[&str]) -> (String, Vec<String>) {
    (name.to_string(), params.iter().map(|param| (*param).to_string()).collect())
}

/// The `face` command with the delay and the (face, milliseconds) pairs, spelled as the queue prints floats.
fn face(values: &[f32]) -> (String, Vec<String>) {
    ("face".to_string(), values.iter().map(|value| format!("{value:.6}")).collect())
}

/// Without hidden content no script queues a face, whatever it draws.
#[test]
fn no_face_is_queued_without_hidden_content() {
    let keys = [
        "senti",
        "dance",
        "chair",
        "punchingBag",
        "bodyBlade",
        "lightSaber",
        "teleporter",
        "iceCream",
        "kotatsu",
        "papaMakura",
        "japanet_ed",
        "sleep",
        "doorbell",
        "conga",
    ];
    for key in keys {
        for seed in 0..40 {
            assert_eq!(queued(key, false, seed, &["face"]), [], "{key} seed {seed}");
        }
    }
}

/// The ending: astonished then gloomy as the old television breaks, and below 0.8 pleased with the new one.
#[test]
fn the_ending_shows_a_face_for_each_television() {
    let names = ["face", "tvBroken00", "tvNew00"];
    let broken = face(&[0.0, 4.0, 2500.0, 12.0, 3000.0]);
    let pleased = |yes: bool| queued("japanet_ed", true, seed_where(|[draw]| (draw < 0.8) == yes), &names);
    assert_eq!(
        pleased(true),
        [broken.clone(), command("tvBroken00", &[]), face(&[5000.0, 10.0, 5500.0]), command("tvNew00", &[])]
    );
    assert_eq!(pleased(false), [broken, command("tvBroken00", &[]), command("tvNew00", &[])]);
}

/// The ice cream: a cat smile before the first lick below 0.5, a brain freeze before the second below 0.15, each from its
/// own draw.
#[test]
fn the_ice_cream_shows_a_cat_smile_and_sometimes_a_brain_freeze() {
    let names = ["face", "iceCream00", "iceCream02"];
    let (smile, freeze) = (face(&[0.0, 10.0, 5500.0]), face(&[0.0, 12.0, 2000.0]));
    let (lick, start) = (command("iceCream02", &[]), command("iceCream00", &[]));
    // The first four of the cues: the cat smile and the brain freeze come before the licks they cover.
    let opening = |purr: bool, frozen: bool| {
        let seed = seed_where(|[first, second]| (first < 0.5) == purr && (second < 0.15) == frozen);
        queued("iceCream", true, seed, &names).into_iter().take(4).collect::<Vec<_>>()
    };
    assert_eq!(opening(true, true), [smile.clone(), start.clone(), lick.clone(), freeze.clone()]);
    assert_eq!(opening(true, false), [smile, start.clone(), lick.clone(), lick.clone()]);
    assert_eq!(opening(false, true), [start, lick.clone(), freeze, lick]);
}

/// The chair ride that falls (`chairRide01`): astonished as the chair tips and gloomy once it lies, each below 0.5 from its
/// own draw and timed from the start of the clip; the ride that does not fall has no cue.
#[test]
fn the_chair_that_falls_shows_astonishment_then_gloom() {
    let names = ["face", "chairRide00", "chairRide01"];
    let ride = |again: fn(f32) -> bool, tips: bool, floor: bool| {
        let seed = seed_where(|[first, second, tip, lies]| {
            first >= 0.5 && again(second) && (tip < 0.5) == tips && (lies < 0.5) == floor
        });
        queued("chair", true, seed, &names)
    };
    let falls = |d: f32| (0.5..0.7).contains(&d);
    let (first, last) = (command("chairRide00", &[]), command("chairRide01", &[]));
    let (tips, lies) = (face(&[9667.0, 4.0, 1833.0]), face(&[11500.0, 12.0, 3000.0]));
    assert_eq!(ride(falls, true, true), [first.clone(), tips.clone(), lies.clone(), last.clone()]);
    assert_eq!(ride(falls, true, false), [first.clone(), tips, last.clone()]);
    assert_eq!(ride(falls, false, true), [first.clone(), lies, last.clone()]);
    assert_eq!(ride(falls, false, false), [first.clone(), last]);
    assert_eq!(ride(|d| d < 0.5, true, true), [first.clone(), first]);
}

/// Each arrival of `teleporter01` is its own draw below 0.35, timed from the start of the clip.
#[test]
fn the_teleporter_startles_her_at_the_arrivals_that_draw_it() {
    let seed = seed_where(|[arm, a, b, c, d, e]| {
        arm >= 0.7 && [a, b, c, d, e].map(|draw| draw < 0.35) == [true, false, true, false, false]
    });
    assert_eq!(
        queued("teleporter", true, seed, &["face", "teleporter01"]),
        [face(&[3150.0, 4.0, 1000.0]), face(&[8817.0, 4.0, 1000.0]), command("teleporter01", &[])]
    );
}

/// Looking up: below 0.2 she is gloomy while she does, at the moment of each clip where the face of the clip changes.
#[test]
fn the_look_upwards_can_be_gloomy() {
    let senti = |first: bool| {
        let seed = seed_where(|[arm, gloom]| (arm < 0.7) == first && gloom < 0.2);
        queued("senti", true, seed, &["face", "senti00", "senti01"])
    };
    assert_eq!(senti(true), [face(&[483.0, 12.0, 4000.0]), command("senti00", &[])]);
    assert_eq!(senti(false), [face(&[2150.0, 12.0, 3750.0]), command("senti01", &[])]);
}
