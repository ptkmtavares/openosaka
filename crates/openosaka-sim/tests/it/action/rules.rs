//! The built-in ruleset against what the original does: the fallback choice and the gates of the original layer.
use super::{actor, source_action_origins};
use openosaka_sim::Rng;
use openosaka_sim::action::{Actor, choose, fallback_script, pick, weighted_index};
use openosaka_sim::layer::Layers;
use openosaka_sim::rules::{FALLBACK, Rules};

/// The original's fallback records (`0044b970`), written out: the five that always hold, `chair`, `hechyo` and `hiji`
/// unless the latest history entry is that key, `roll` unless it is and while sleepiness is strictly above 10, and the
/// OpenOsaka layer's `doorbell` at the end.
fn reference(setup: &Actor<'_>, draw: u16) -> &'static str {
    let mut records: Vec<(&'static str, i32)> =
        vec![("stand", 10), ("dance", 50), ("wash", 30), ("box", 30), ("senti", 20)];
    for (key, weight) in [("chair", 30), ("hechyo", 20), ("hiji", 30)] {
        if setup.latest_history != Some(key) {
            records.push((key, weight));
        }
    }
    if setup.latest_history != Some("roll") && setup.sleepiness > 10.0 {
        records.push(("roll", 20));
    }
    if setup.layers == Layers::ALL {
        records.push(("doorbell", 3));
    }
    let weights: Vec<i32> = records.iter().map(|record| record.1).collect();
    records[weighted_index(&weights, draw)].0
}

/// Every draw the generator can make, for every state the choice reads.
#[test]
fn the_fallback_choice_picks_what_the_original_picks_for_every_draw() {
    let choice = Rules::builtin().choice(FALLBACK).expect("the fallback choice");
    let origins = source_action_origins();
    for layers in [Layers::ORIGINAL, Layers::ALL] {
        for history in [None, Some("chair"), Some("hechyo"), Some("hiji"), Some("roll"), Some("dance")] {
            for sleepiness in [0.0_f32, 10.0, 10.000_001, 40.0] {
                let setup = Actor { layers, latest_history: history, sleepiness, ..actor(origins) };
                for draw in 0..=32_767 {
                    assert_eq!(
                        pick(choice, &setup, draw),
                        reference(&setup, draw),
                        "draw {draw} {layers:?} {history:?} {sleepiness}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_sleeping_actor_gets_its_key_without_a_draw_and_an_awake_one_makes_one() {
    let choice = Rules::builtin().choice(FALLBACK).expect("the fallback choice");
    let origins = source_action_origins();
    let asleep = Actor { sleeping: true, ..actor(origins) };
    let mut rng = Rng::new(42);
    assert_eq!(choose(choice, &asleep, &mut rng), "sleeping");
    assert_eq!(rng.state(), 42);
    let awake = actor(origins);
    let mut one = Rng::new(42);
    choose(choice, &awake, &mut one);
    let mut expected = Rng::new(42);
    expected.next_u15();
    assert_eq!(one.state(), expected.state());
}

/// Until the scripts read the ruleset, the function of the same name is the reference.
#[test]
fn the_choice_and_fallback_script_agree_over_many_seeds() {
    let choice = Rules::builtin().choice(FALLBACK).expect("the fallback choice");
    let origins = source_action_origins();
    for layers in [Layers::ORIGINAL, Layers::ALL] {
        for sleeping in [false, true] {
            for history in [None, Some("chair"), Some("roll")] {
                for sleepiness in [0.0_f32, 40.0] {
                    for seed in 0..500 {
                        let setup = Actor { layers, sleeping, latest_history: history, sleepiness, ..actor(origins) };
                        let (mut a, mut b) = (Rng::new(seed), Rng::new(seed));
                        assert_eq!(choose(choice, &setup, &mut a), fallback_script(&setup, &mut b), "seed {seed}");
                        assert_eq!(a.state(), b.state(), "seed {seed} left another RNG state");
                    }
                }
            }
        }
    }
}

/// The original's own bounds, as the table recorded them: binary32 literals, one of them a double.
#[test]
fn the_gates_of_the_original_layer_keep_the_bits_of_the_original_literals() {
    let rules = Rules::builtin();
    for (name, bound) in [
        ("dance_monkey", f64::from(0.2_f32)),
        ("body_blade_extra", f64::from(0.3_f32)),
        ("ice_cream_extra", f64::from(0.3_f32)),
        ("otama_variant", f64::from(0.5_f32)),
        ("otama_third", f64::from(0.2_f32)),
        ("sleep_up", f64::from(0.2_f32)),
        ("sleep_special", f64::from(0.6_f32)),
        ("conga_02", f64::from(0.3_f32)),
        ("conga_05", 0.6_f64),
    ] {
        assert_eq!(rules.gate(name).map(f64::to_bits), Some(bound.to_bits()), "{name}");
    }
}
