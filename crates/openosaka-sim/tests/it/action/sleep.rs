//! Sleeping: lying down, waking up, sleeping in place, the sleeping moves and the half-asleep walk.
use super::{
    action_group, actor, append, first_draw_at_or_above, float_token, numeric_pair, seed_for_first_draw,
    sleep_out_prefix, source_action_origins, target_walk_prefix, tokens, walk_group,
};
use openosaka_sim::Rng;
use openosaka_sim::action::{Actor, coordinate_target, expand_script, fallback_script};

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn sleep_walks_to_sleep_in_then_blends_into_it() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let mut expected = target_walk_prefix("sleepIn", origins);
    append(&mut expected, "blend", &["0.000000", "40.000000"]);
    append(&mut expected, "sleepIn", &[]);

    let mut rng = Rng::new(42);
    assert_eq!(tokens(&expand_script("sleep", &actor, &mut rng).unwrap()), expected);
    assert_eq!(rng.state(), 42);
}

#[test]
fn resleep_expands_the_source_sleep_out_sequence_without_rng() {
    let actor = actor(&[]);
    let mut rng = Rng::new(42);
    assert_eq!(
        tokens(&expand_script("resleep", &actor, &mut rng).unwrap()),
        [
            ("sleepOut01".to_string(), vec![]),
            ("wait".to_string(), vec!["10000t".to_string()]),
            ("sleepOut02".to_string(), vec![]),
            ("sleep".to_string(), vec!["10000t".to_string()]),
        ]
    );
    assert_eq!(rng.state(), 42);
}

#[test]
fn wakeup_uses_two_sleep_out_variant_draws() {
    let actor = actor(&[]);
    let seed = 2_028_533_313;
    let mut expected_rng = Rng::new(seed);
    let first = expected_rng.next_u15() % 5;
    let second = expected_rng.next_u15() % 5;

    let mut rng = Rng::new(seed);
    assert_eq!(
        tokens(&expand_script("wakeup", &actor, &mut rng).unwrap()),
        [
            ("sleepOut01".to_string(), vec![]),
            ("sleepOut03".to_string(), vec![float_token(f32::from(first))]),
            ("sleepOut05".to_string(), vec![]),
            ("sleepOut06".to_string(), vec![]),
            ("sleepOut07".to_string(), vec![]),
            ("sleepOut08".to_string(), vec![float_token(f32::from(second))]),
            ("sleepOut09".to_string(), vec![]),
            ("sleepOutL09".to_string(), vec![]),
        ]
    );
    assert_eq!(rng.state(), expected_rng.state());
}

#[test]
fn sleeping_fallback_consumes_no_rng() {
    let mut rng = Rng::new(42);
    let asleep = Actor {
        sleeping: true,
        f50: 0.0,
        byte_5d: false,
        latest_history: None,
        kotatsu_active: false,
        action_origins: &[],
    };
    assert_eq!(fallback_script(&asleep, &mut rng), "sleeping");
    assert_eq!(rng.state(), 42);
}

#[test]
fn sleeping_key_is_a_single_sleep_command_without_rng() {
    let actor = actor(&[]);
    let mut rng = Rng::new(42);
    assert_eq!(
        tokens(&expand_script("sleeping", &actor, &mut rng).unwrap()),
        [("sleep".to_string(), vec!["20000t".to_string()])]
    );
    assert_eq!(rng.state(), 42);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn sleeping_move_variant_order_and_sleep_up_only_below_0_2() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let below_0_2 = first_draw_at_or_above(f32::from_bits(0x3e4c_cccd)) - 1;
    let at_0_2 = first_draw_at_or_above(f32::from_bits(0x3e4c_cccd));
    let at_0_6 = first_draw_at_or_above(f32::from_bits(0x3f19_999a));
    let cases: [(u16, Vec<(&str, Vec<&str>)>); 3] = [
        (
            below_0_2,
            vec![
                ("sleep", vec!["5000t"]),
                ("sleep01", vec![]),
                ("sleepUp00", vec![]),
                ("wait", vec!["10000t"]),
                ("sleepUp01", vec![]),
                ("sleep02", vec![]),
                ("sleep", vec!["10000t"]),
            ],
        ),
        (
            at_0_2,
            vec![
                ("sleep", vec!["5000t"]),
                ("sleep01", vec![]),
                ("sleep03", vec![]),
                ("sleep02", vec![]),
                ("sleep", vec!["10000t"]),
            ],
        ),
        (
            at_0_6,
            vec![
                ("sleep", vec!["5000t"]),
                ("sleep01", vec![]),
                ("sleep04", vec!["5.000000"]),
                ("sleep02", vec![]),
                ("sleep", vec!["10000t"]),
            ],
        ),
    ];
    for (draw, expected) in cases {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let expected: Vec<(String, Vec<String>)> = expected
            .into_iter()
            .map(|(name, params)| (name.to_string(), params.into_iter().map(String::from).collect()))
            .collect();
        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("sleepingmove", &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), expected_rng.state());
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn osage_chiyo_always_takes_the_on_branch_and_returns_to_origin() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let origin = origins.iter().find(|entry| entry.action_name == "osageChiyoOff00").unwrap().stored_origin;
    let seed = 1_791_478_514;
    let mut expected_rng = Rng::new(seed);
    expected_rng.next_u15();
    let mut expected = vec![
        ("sleep".to_string(), vec!["5000t".to_string()]),
        ("sleep01".to_string(), vec![]),
        ("sleepUp00".to_string(), vec![]),
        ("osageChiyoOn00".to_string(), vec![]),
    ];
    for (x, z) in [(250.0, 100.0), (-200.0, 250.0), (-200.0, -100.0), (250.0, -100.0), (origin[0], origin[2])] {
        numeric_pair(&mut expected, "osageChiyo00", x, z);
    }
    append(&mut expected, "osageChiyoOff00", &[]);
    append(&mut expected, "sleepUp01", &[]);
    append(&mut expected, "sleep02", &[]);
    append(&mut expected, "sleep", &["10000t"]);
    let mut rng = Rng::new(seed);
    assert_eq!(tokens(&expand_script("osageChiyo", &actor, &mut rng).unwrap()), expected);
    assert_eq!(rng.state(), expected_rng.state());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn halfsleeping_tail_draws_two_destinations_and_sleeps_in() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let seed = 2_028_533_313;
    let mut expected_rng = Rng::new(seed);
    let (x1, z1) = coordinate_target(true, &mut expected_rng);
    let (x2, z2) = coordinate_target(true, &mut expected_rng);
    let mut expected = sleep_out_prefix();
    expected.extend(walk_group(x1, z1, true, false));
    expected.extend(walk_group(-150.0, 100.0, false, false));
    expected.extend(walk_group(x2, z2, false, false));
    append(&mut expected, "blend", &["0.000000", "50.000000"]);
    expected.extend(action_group(origins, "sleepInSleep00", false, true));
    append(&mut expected, "sleepInSleep00", &[]);
    append(&mut expected, "sleep", &["10000t"]);
    let mut rng = Rng::new(seed);
    assert_eq!(tokens(&expand_script("halfsleeping", &actor, &mut rng).unwrap()), expected);
    assert_eq!(rng.state(), expected_rng.state());
}
