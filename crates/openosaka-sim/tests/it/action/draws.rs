//! The draw rules of the script expansion: the weighted scan, the target coordinates, the first fallback after a
//! natural startup and the keys that expand to nothing.
use super::{Case, actor, fallback, seed_for_draw_at, with};
use openosaka_sim::Rng;
use openosaka_sim::action::{Actor, ExpansionError, coordinate_target, expand_script};
use openosaka_sim::choice::weighted_index;
use openosaka_sim::layer::Layers;

fn expected(walk: [&str; 2], teijin: &str) -> Vec<(String, Vec<String>)> {
    [
        ("blend", vec!["0.000000", "30.000000"]),
        ("walk", walk.to_vec()),
        ("blend", vec!["0.000000", "15.000000"]),
        ("teijin00", vec![teijin]),
        ("stand", vec!["5000t"]),
    ]
    .into_iter()
    .map(|(n, p)| (n.to_string(), p.into_iter().map(String::from).collect()))
    .collect()
}

/// Three original startup seeds: clothing draw -> fallback -> dance queue.
pub(super) fn cases<'a>(origins: &'a [openosaka_sim::action::ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let mut cases = Vec::new();
    for (seed, walk, teijin) in [
        (1_791_471_286, ["272.063354", "210.846283"], "0.000000"),
        (1_791_475_011, ["224.637604", "131.170074"], "1.000000"),
        (1_791_478_514, ["171.614731", "197.511215"], "0.000000"),
    ] {
        let mut rng = Rng::new(seed);
        rng.next_u15(); // initial clothing draw, see clothing.rs
        let setup = actor(origins);
        let key = fallback(&setup, None, 0.0, &mut rng);
        assert_eq!(key, "dance", "startup seed {seed}");
        let expansion_seed = rng.state();
        for _ in 0..4 {
            rng.next_u15();
        }
        cases.push(Case {
            key,
            setup,
            seed: expansion_seed,
            expected: expected(walk, teijin),
            expected_rng: rng.state(),
        });
    }
    cases
}

#[test]
fn weighted_threshold_uses_pc24_product_and_inclusive_scan() {
    // Draw 32767, total 20: PC24 threshold 20 selects index 1.
    assert_eq!(weighted_index(&[19, 1], 32767), 1);
    // Draw 0 selects the first record even with zero weight (inclusive comparison).
    assert_eq!(weighted_index(&[0, 5], 0), 0);
    // A captured fallback draw.
    assert_eq!(weighted_index(&[10, 50, 30, 30, 20, 30, 20, 30], 3332), 1);
}

/// The final hidden record receives the last two residuals of the inclusive weighted scan.
#[test]
fn the_doorbell_is_a_rare_fallback_of_hidden_content() {
    let hidden = with(actor(&[]), |facts| facts.layers = Layers::ALL);
    let ordinary = actor(&[]);
    // The eight ordinary weights total 220; adding doorbell gives 223.
    // With the inclusive scan the first doorbell residual is 221, reached at draw 32474.
    for (draw, expected) in [(32473, "hiji"), (32474, "doorbell"), (32767, "doorbell")] {
        let mut rng = Rng::new(seed_for_draw_at(0, draw));
        assert_eq!(fallback(&hidden, None, 0.0, &mut rng), expected, "draw {draw}");
    }
    let mut rng = Rng::new(seed_for_draw_at(0, 32767));
    assert_eq!(fallback(&ordinary, None, 0.0, &mut rng), "hiji", "hidden content disabled");
    let rings = |setup: &Actor<'_>| {
        (0..2000_u32)
            .filter(|&seed| fallback(setup, None, 0.0, &mut Rng::new(seed.wrapping_mul(2_654_435_761))) == "doorbell")
            .count()
    };
    assert_eq!(rings(&ordinary), 0, "hidden content disabled across the seed sweep");
    let count = rings(&hidden);
    assert!((5..60).contains(&count), "{count} of 2000 fallbacks");
}

#[test]
fn coordinate_branches_follow_kotatsu_predicate() {
    for draw in [0, 32767] {
        let mut on = Rng::new(seed_for_draw_at(0, draw));
        let mut off = Rng::new(seed_for_draw_at(0, draw));
        let (x_on, z_on) = coordinate_target(true, &mut on);
        let (x_off, z_off) = coordinate_target(false, &mut off);
        let (expected_on, expected_off) = if draw == 0 { (100.0, -200.0) } else { (300.0, 300.0) };
        assert!((x_on - expected_on).abs() < 0.01, "kotatsu x at draw {draw}: {x_on}");
        assert!((x_off - expected_off).abs() < 0.01, "ordinary x at draw {draw}: {x_off}");
        assert_eq!(z_on.to_bits(), z_off.to_bits(), "z at draw {draw}");
        assert_eq!(on.state(), off.state(), "RNG state at draw {draw}");
    }
    for (draw, expected) in [(0, 100.0), (32767, 250.0)] {
        let mut rng = Rng::new(seed_for_draw_at(1, draw));
        let (_, z) = coordinate_target(true, &mut rng);
        assert!((z - expected).abs() < 0.01, "z at draw {draw}: {z}");
    }
    let (mut on, mut off) = (Rng::new(1), Rng::new(1));
    let (x_on, z_on) = coordinate_target(true, &mut on);
    let (x_off, z_off) = coordinate_target(false, &mut off);
    assert!((100.0..=300.0).contains(&x_on));
    assert!((-200.0..=300.0).contains(&x_off));
    assert_eq!(z_on.to_bits(), z_off.to_bits());
    assert_eq!(on.state(), off.state());
}

#[test]
fn unknown_keys_are_empty_and_missing_origins_are_errors() {
    let actor = actor(&[]);
    let mut rng = Rng::new(42);
    assert!(expand_script("", &actor, &mut rng).unwrap().is_empty());
    assert_eq!(rng.state(), 42);
    assert!(expand_script("not-a-source-script", &actor, &mut rng).unwrap().is_empty());
    assert_eq!(rng.state(), 42);
    assert!(
        matches!(expand_script("roll", &actor, &mut rng), Err(ExpansionError::MissingActionOrigin { object, .. }) if object == "roll00")
    );
    assert_eq!(rng.state(), 42);
}
