//! Sleeping: lying down, waking up, sleeping in place, the sleeping moves and the half-asleep walk.
use super::{
    Case, action_group, actor, append, first_draw_at_or_above, float_token, numeric_pair, seed_for_first_draw,
    seed_where, sleep_out_prefix, target_walk_prefix, walk_group,
};
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, coordinate_target, fallback_script};
use openosaka_sim::layer::Layers;
use openosaka_sim::rules::Rules;

fn basic_sleep<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let mut expected = target_walk_prefix("sleepIn", origins);
    append(&mut expected, "blend", &["0.000000", "40.000000"]);
    append(&mut expected, "sleepIn", &[]);

    let mut cases = vec![Case { key: "sleep", setup: actor(origins), seed: 42, expected, expected_rng: 42 }];
    cases.push(Case {
        key: "resleep",
        setup: actor(origins),
        seed: 42,
        expected: vec![
            ("sleepOut01".to_string(), vec![]),
            ("wait".to_string(), vec!["10000t".to_string()]),
            ("sleepOut02".to_string(), vec![]),
            ("sleep".to_string(), vec!["10000t".to_string()]),
        ],
        expected_rng: 42,
    });
    let seed = 2_028_533_313;
    let mut expected_rng = Rng::new(seed);
    let first = expected_rng.next_u15() % 5;
    let second = expected_rng.next_u15() % 5;
    cases.push(Case {
        key: "wakeup",
        setup: actor(origins),
        seed,
        expected: vec![
            ("sleepOut01".to_string(), vec![]),
            ("sleepOut03".to_string(), vec![float_token(f32::from(first))]),
            ("sleepOut05".to_string(), vec![]),
            ("sleepOut06".to_string(), vec![]),
            ("sleepOut07".to_string(), vec![]),
            ("sleepOut08".to_string(), vec![float_token(f32::from(second))]),
            ("sleepOut09".to_string(), vec![]),
            ("sleepOutL09".to_string(), vec![]),
        ],
        expected_rng: expected_rng.state(),
    });
    cases.push(Case {
        key: "sleeping",
        setup: actor(origins),
        seed: 42,
        expected: vec![("sleep".to_string(), vec!["20000t".to_string()])],
        expected_rng: 42,
    });
    cases
}

/// With hidden content `sleep` first draws: below 0.2 she sits on the edge of the bed, stands up, walks to a drawn spot
/// and stands there before going to bed (with `FACE_GLOOM` while she stands when one more draw is below 0.7), else the
/// original's bed-in on the stream after that draw.
fn hidden_sleep<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let setup = Actor { layers: Layers::ALL, ..actor(origins) };
    let boundary = first_draw_at_or_above(0.2);
    let bed_in = |tail: &[(&str, &[&str])]| {
        let mut expected = target_walk_prefix("sleepIn", origins);
        append(&mut expected, "blend", &["0.000000", "40.000000"]);
        for (name, params) in tail {
            append(&mut expected, name, params);
        }
        expected
    };
    // The hesitation's draws are the choice, the walk target's two, then the gloom draw.
    let hesitating_seed = |gloomy: bool| seed_where(|[choice, _, _, gloom]| choice < 0.2 && (gloom < 0.7) == gloomy);
    let mut cases = Vec::new();
    for gloomy in [true, false] {
        let seed = hesitating_seed(gloomy);
        let mut rng = Rng::new(seed);
        rng.next_u15();
        let (x, z) = coordinate_target(setup.kotatsu_active, &mut rng);
        rng.next_u15();
        let mut sit = bed_in(&[("sleepIn", &["2250t"]), ("sleepOut", &[])]);
        sit.extend(walk_group(x, z, true, false));
        if gloomy {
            append(&mut sit, "face", &["0.000000", "12.000000", "2000.000000"]);
        }
        append(&mut sit, "stand", &["2000t"]);
        sit.extend(bed_in(&[("sleepIn", &[])]));
        cases.push(Case { key: "sleep", setup, seed, expected: sit, expected_rng: rng.state() });
    }

    let seed = seed_for_first_draw(boundary);
    let mut rng = Rng::new(seed);
    rng.next_u15();
    cases.push(Case { key: "sleep", setup, seed, expected: bed_in(&[("sleepIn", &[])]), expected_rng: rng.state() });
    cases
}

#[test]
fn sleeping_fallback_consumes_no_rng() {
    let mut rng = Rng::new(42);
    let asleep = Actor {
        sleeping: true,
        sleepiness: 0.0,
        in_nightwear: false,
        latest_history: None,
        kotatsu_active: false,
        layers: Layers::ORIGINAL,
        rules: Rules::builtin(),
        action_origins: &[],
    };
    assert_eq!(fallback_script(&asleep, &mut rng), "sleeping");
    assert_eq!(rng.state(), 42);
}

#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn sleeping_move<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let mut result = Vec::new();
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
        result.push(Case {
            key: "sleepingmove",
            setup: actor(origins),
            seed,
            expected,
            expected_rng: expected_rng.state(),
        });
    }
    result
}

fn osage_chiyo<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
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
    vec![Case { key: "osageChiyo", setup: actor(origins), seed, expected, expected_rng: expected_rng.state() }]
}

fn halfsleeping<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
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
    vec![Case { key: "halfsleeping", setup: actor(origins), seed, expected, expected_rng: expected_rng.state() }]
}

pub(super) fn cases<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    [basic_sleep(origins), hidden_sleep(origins), sleeping_move(origins), osage_chiyo(origins), halfsleeping(origins)]
        .into_iter()
        .flatten()
        .collect()
}
