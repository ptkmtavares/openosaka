//! The draw rules of the script expansion: the weighted scan, the target coordinates, the first fallback after a
//! natural startup and the keys that expand to nothing.
use super::{Case, actor};
use openosaka_sim::Rng;
use openosaka_sim::action::{Actor, ExpansionError, coordinate_target, expand_script, fallback_script, weighted_index};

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

/// Three natural original startups (controller02/04, dense05): seed -> clothing draw -> fallback -> dance queue.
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
        let key = fallback_script(&setup, &mut rng);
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
    // Draw 32767, total 20: PC24 threshold 20 (wider x87 037f gives 19 and index 0).
    assert_eq!(weighted_index(&[19, 1], 32767), 1);
    // Draw 0 selects the first record even with zero weight (inclusive comparison).
    assert_eq!(weighted_index(&[0, 5], 0), 0);
    // Natural controller04 fallback draw.
    assert_eq!(weighted_index(&[10, 50, 30, 30, 20, 30, 20, 30], 3332), 1);
}

/// The hidden `doorbell` is a rare fallback record, and only with hidden content.
#[test]
fn the_doorbell_is_a_rare_fallback_of_hidden_content() {
    let rings = |hidden_content: bool| {
        let setup = Actor { hidden_content, ..actor(&[]) };
        (0..2000_u32)
            .filter(|&seed| fallback_script(&setup, &mut Rng::new(seed.wrapping_mul(2_654_435_761))) == "doorbell")
            .count()
    };
    assert_eq!(rings(false), 0, "the original never picks it");
    let hidden = rings(true);
    assert!((1..200).contains(&hidden), "{hidden} of 2000 fallbacks");
}

#[test]
fn coordinate_branches_follow_kotatsu_predicate() {
    let mut on = Rng::new(1);
    let mut off = Rng::new(1);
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
    assert_eq!(rng.state(), 42);
    assert!(expand_script("", &actor, &mut rng).unwrap().is_empty());
    assert_eq!(rng.state(), 42);
    assert!(expand_script("not-a-source-script", &actor, &mut rng).unwrap().is_empty());
    assert_eq!(rng.state(), 42);
    assert_eq!(expand_script("roll", &actor, &mut rng), Err(ExpansionError::MissingActionOrigin("roll00")));
    assert_eq!(rng.state(), 42);
}
