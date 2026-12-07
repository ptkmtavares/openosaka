//! The built-in ruleset against what the original does: the fallback choice and the gates of the original layer.
use super::{actor, fallback, seed_for_draw_at, source_action_origins};
use openosaka_sim::Rng;
use openosaka_sim::action::Actor;
use openosaka_sim::choice::weighted_index;
use openosaka_sim::layer::Layers;

/// The original's fallback records (`0044b970`), written out: the five that always hold, `chair`, `hechyo` and `hiji`
/// unless the latest history entry is that key, `roll` unless it is and while sleepiness is strictly above 10, and the
/// OpenOsaka layer's `doorbell` at the end.
fn reference(layers: Layers, latest: Option<&str>, sleepiness: f32, draw: u16) -> &'static str {
    let mut records: Vec<(&'static str, i32)> =
        vec![("stand", 10), ("dance", 50), ("wash", 30), ("box", 30), ("senti", 20)];
    for (key, weight) in [("chair", 30), ("hechyo", 20), ("hiji", 30)] {
        if latest != Some(key) {
            records.push((key, weight));
        }
    }
    if latest != Some("roll") && sleepiness > 10.0 {
        records.push(("roll", 20));
    }
    if layers == Layers::ALL {
        records.push(("doorbell", 3));
    }
    let weights: Vec<i32> = records.iter().map(|record| record.1).collect();
    records[weighted_index(&weights, draw)].0
}

/// Every state the choice reads, at every draw where the reference changes its answer and its neighbours, the first and the
/// last draw: the scan is constant between them, so these are the draws where a weight or a bound that is off shows.
#[test]
fn the_fallback_choice_picks_what_the_original_picks_at_every_edge_of_the_scan() {
    let origins = source_action_origins();
    for layers in [Layers::ORIGINAL, Layers::ALL] {
        for latest in [None, Some("chair"), Some("hechyo"), Some("hiji"), Some("roll"), Some("dance")] {
            for sleepiness in [0.0_f32, 10.0, 10.000_001, 40.0] {
                let setup = Actor { layers, ..actor(origins) };
                let edges = (0..=32_767_u16).filter(|&draw| {
                    draw == 0
                        || draw == 32_767
                        || reference(layers, latest, sleepiness, draw)
                            != reference(layers, latest, sleepiness, draw - 1)
                });
                let mut draws: Vec<u16> =
                    edges.flat_map(|edge| [edge.saturating_sub(1), edge, (edge + 1).min(32_767)]).collect();
                draws.dedup();
                assert!(draws.len() > 10, "the scan has edges to check");
                for draw in draws {
                    let mut rng = Rng::new(seed_for_draw_at(0, draw));
                    assert_eq!(
                        fallback(&setup, latest, sleepiness, &mut rng),
                        reference(layers, latest, sleepiness, draw),
                        "draw {draw} {layers:?} {latest:?} {sleepiness}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_sleeping_actor_gets_its_key_without_a_draw_and_an_awake_one_makes_one() {
    let origins = source_action_origins();
    let asleep = Actor { sleeping: true, ..actor(origins) };
    let mut rng = Rng::new(42);
    assert_eq!(fallback(&asleep, None, 0.0, &mut rng), "sleeping");
    assert_eq!(rng.state(), 42);
    let awake = actor(origins);
    let mut one = Rng::new(42);
    fallback(&awake, None, 0.0, &mut one);
    let mut expected = Rng::new(42);
    expected.next_u15();
    assert_eq!(one.state(), expected.state());
}

/// The original's own bounds, as the table recorded them: binary32 literals, one of them a double.
#[test]
fn the_gates_of_the_original_layer_keep_the_bits_of_the_original_literals() {
    let rules = crate::support::rules();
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
