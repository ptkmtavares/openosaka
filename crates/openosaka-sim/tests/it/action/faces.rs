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

/// The ice cream: a cat smile before the first lick below 0.5, a brain freeze before the second below 0.15, each from its
/// own draw.
#[test]
fn the_ice_cream_shows_a_cat_smile_and_sometimes_a_brain_freeze() {
    let names = ["face", "iceCream00", "iceCream02"];
    let smile = command("face", &["0.000000", "10.000000", "5500.000000"]);
    let freeze = command("face", &["0.000000", "12.000000", "2000.000000"]);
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

/// The fall of the chair (`chairRide01`): below 0.5 it is astonished as the chair tips, timed from the start of the clip;
/// only the ride that falls has the cue.
#[test]
fn the_chair_that_falls_shows_astonishment_as_it_tips() {
    let names = ["face", "chairRide00", "chairRide01"];
    let ride = |again: fn(f32) -> bool, face: fn(f32) -> bool| {
        let seed = seed_where(|[first, second, third]| first >= 0.5 && again(second) && face(third));
        queued("chair", true, seed, &names)
    };
    let (first, falls) = (command("chairRide00", &[]), command("chairRide01", &[]));
    let tips = command("face", &["9667.000000", "4.000000", "1833.000000"]);
    assert_eq!(ride(|d| (0.5..0.7).contains(&d), |d| d < 0.5), [first.clone(), tips, falls.clone()]);
    assert_eq!(ride(|d| (0.5..0.7).contains(&d), |d| d >= 0.5), [first.clone(), falls]);
    assert_eq!(ride(|d| d < 0.5, |_| true), [first.clone(), first]);
}
