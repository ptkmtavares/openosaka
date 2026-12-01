//! The everyday routines of the room: eating and the bath, the kotatsu, the TV, changing clothes, washing, sitting,
//! rolling and the conga line.
use super::{
    Case, actor, append, expected_walk_prefix, first_draw_at_or_above, float_token, seed_for_draw_at,
    seed_for_first_draw, seed_where, target_walk_prefix,
};
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, coordinate_target};

fn furo_expected(origins: &[ActionOrigin<'_>], draws: [u16; 4]) -> Vec<(String, Vec<String>)> {
    let mut expected = target_walk_prefix("doorOut00", origins);
    append(&mut expected, "doorOut00", &[]);
    append(&mut expected, "roomOut", &["out"]);
    append(&mut expected, "doorIn00", &[]);
    append(&mut expected, "wait", &["4000t"]);
    append(&mut expected, "furo00", &[]);
    append(&mut expected, "wait", &["3000t"]);
    if f32::from(draws[0]) * f32::from_bits(0x3800_0100) < 0.5 {
        append(&mut expected, "furo01", &[]);
    }
    append(&mut expected, "wait", &["5000t"]);
    if f32::from(draws[1]) * f32::from_bits(0x3800_0100) < 0.8 {
        append(&mut expected, "furo02", &[]);
    }
    append(&mut expected, "wait", &["1000t"]);
    if f32::from(draws[2]) * f32::from_bits(0x3800_0100) < 0.1 {
        append(&mut expected, "furo03", &[]);
    }
    append(&mut expected, "wait", &["5000t"]);
    if f32::from(draws[3]) * f32::from_bits(0x3800_0100) < 0.5 {
        append(&mut expected, "furo00", &[]);
    }
    append(&mut expected, "wait", &["3000t"]);
    append(&mut expected, "doorOut00", &[]);
    append(&mut expected, "roomOut", &["in"]);
    append(&mut expected, "doorIn00", &[]);
    expected
}

fn eat_and_furo<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let mut cases = Vec::new();

    let mut eat_expected = target_walk_prefix("doorOut00", origins);
    append(&mut eat_expected, "doorOut00", &[]);
    append(&mut eat_expected, "roomOut", &["out"]);
    append(&mut eat_expected, "doorIn00", &[]);
    append(&mut eat_expected, "wait", &["15000t"]);
    append(&mut eat_expected, "doorOut00", &[]);
    append(&mut eat_expected, "roomOut", &["in"]);
    append(&mut eat_expected, "doorIn00", &[]);
    cases.push(Case { key: "eat", setup: actor(origins), seed: 42, expected: eat_expected, expected_rng: 42 });

    for (position, threshold) in [0.5, 0.8, 0.1, 0.5].into_iter().enumerate() {
        let boundary = first_draw_at_or_above(threshold);
        for draw in [boundary - 1, boundary] {
            let seed = seed_for_draw_at(position, draw);
            let mut expected_rng = Rng::new(seed);
            let draws = std::array::from_fn(|_| expected_rng.next_u15());
            cases.push(Case {
                key: "furo",
                setup: actor(origins),
                seed,
                expected: furo_expected(origins, draws),
                expected_rng: expected_rng.state(),
            });
        }
    }
    cases
}

fn kotatsu_expected(origins: &[ActionOrigin<'_>], papa_makura: bool, draw: u16) -> Vec<(String, Vec<String>)> {
    let origin = origins.iter().find(|entry| entry.action_name == "kotatsuIn00").unwrap().stored_origin;
    let mut expected = Vec::new();
    append(&mut expected, "blend", &["0.000000", "30.000000"]);
    append(&mut expected, "walk", &["-100.000000", "100.000000"]);
    append(&mut expected, "walk", &[float_token(origin[0]).as_str(), float_token(origin[2]).as_str()]);
    append(&mut expected, "blend", &["0.000000", "15.000000"]);
    append(&mut expected, "kotatsuIn00", &[]);

    let value = f32::from(draw) * f32::from_bits(0x3800_0100);
    if papa_makura {
        append(&mut expected, "papaMakura00", &[]);
        append(&mut expected, if value < 0.5 { "papaMakura01" } else { "papaMakura03" }, &[]);
        append(&mut expected, "wait", &["5000t"]);
        append(&mut expected, "papaMakura02", &["30000t"]);
        append(&mut expected, "papaMakura04", &[]);
    } else if value < 0.1 {
        append(&mut expected, "wait", &["15000t"]);
    } else if value < 0.5 {
        append(&mut expected, "kotatsu03", &[]);
        append(&mut expected, "kotatsu04", &["10000t"]);
        append(&mut expected, "kotatsu05", &[]);
    } else if value < 0.8 {
        append(&mut expected, "kotatsu06", &[]);
        append(&mut expected, "wait", &["15000t"]);
        append(&mut expected, "kotatsu07", &[]);
    } else {
        append(&mut expected, "wait", &["10000t"]);
        append(&mut expected, "kotatsu01", &[]);
        append(&mut expected, "wait", &["30000t"]);
        append(&mut expected, "kotatsu02", &[]);
        append(&mut expected, "wait", &["10000t"]);
    }

    append(&mut expected, "kotatsuOut00", &[]);
    append(&mut expected, "blend", &["0.000000", "30.000000"]);
    append(&mut expected, "walk", &["-150.000000", "0.000000"]);
    append(&mut expected, "walk", &["-150.000000", "150.000000"]);
    append(&mut expected, "blend", &["0.000000", "15.000000"]);
    expected
}

fn kotatsu_and_papa_makura<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let mut cases = Vec::new();
    for (key, papa_makura, threshold) in
        [("kotatsu", false, 0.1), ("kotatsu", false, 0.5), ("kotatsu", false, 0.8), ("papaMakura", true, 0.5)]
    {
        let boundary = first_draw_at_or_above(threshold);
        for draw in [boundary - 1, boundary] {
            let seed = seed_for_first_draw(draw);
            let mut expected_rng = Rng::new(seed);
            expected_rng.next_u15();
            cases.push(Case {
                key,
                setup: actor(origins),
                seed,
                expected: kotatsu_expected(origins, papa_makura, draw),
                expected_rng: expected_rng.state(),
            });
        }
    }
    cases
}

/// With hidden content the kotatsu's 15 s of sitting still (draw below 0.1) is the doze `kotatsu00` and 8 s of waiting,
/// and the 15 s of lying with the head down (draw 0.5 to 0.8) is `kotatsu08`, four crawls `kotatsu10` and `kotatsu09`.
/// The draws before the arm (settling in) and after the crawl (rising) are at or above 0.35, so no face is queued.
#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn hidden_kotatsu<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let setup = Actor { hidden_content: true, ..actor(origins) };
    let step = |name: &str, params: &[&str]| (name.to_string(), params.iter().map(|p| p.to_string()).collect());
    // The draw, the draws the script makes, the arm of the draw, and the steps that stand in for the original's first `wait`.
    let arms: [(u16, usize, fn(f32) -> bool, Vec<_>); 2] = [
        (first_draw_at_or_above(0.1) - 1, 2, |arm| arm < 0.1, vec![step("kotatsu00", &[]), step("wait", &["8000t"])]),
        (
            first_draw_at_or_above(0.5),
            3,
            |arm| (0.5..0.8).contains(&arm),
            ["kotatsu08", "kotatsu10", "kotatsu10", "kotatsu10", "kotatsu10", "kotatsu09"]
                .map(|name| step(name, &[]))
                .to_vec(),
        ),
    ];
    arms.into_iter()
        .map(|(draw, draws, in_arm, instead)| {
            let seed = seed_where(|[settle, arm, rise]| settle >= 0.35 && in_arm(arm) && (draws == 2 || rise >= 0.35));
            let mut expected_rng = Rng::new(seed);
            for _ in 0..draws {
                expected_rng.next_u15();
            }
            let mut expected = kotatsu_expected(origins, false, draw);
            let at = expected.iter().position(|(name, _)| name == "wait").unwrap();
            expected.splice(at..=at, instead);
            Case { key: "kotatsu", setup, seed, expected, expected_rng: expected_rng.state() }
        })
        .collect()
}

fn japanet<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let mut cases = Vec::new();
    for (key, extended) in [("japanet", false), ("japanet_ed", true)] {
        let mut expected = target_walk_prefix("tvDown00", origins);
        append(&mut expected, "tvDown00", &[]);
        append(&mut expected, "japanet", &[]);
        if extended {
            append(&mut expected, "wait", &["1000t"]);
            append(&mut expected, "ending", &[]);
            append(&mut expected, "wait", &["7000t"]);
            append(&mut expected, "tvBroken00", &[]);
            append(&mut expected, "wait", &["13000t"]);
            append(&mut expected, "tvNew00", &[]);
        } else {
            append(&mut expected, "wait", &["2000t"]);
            append(&mut expected, "tvUp00", &[]);
        }

        cases.push(Case { key, setup: actor(origins), seed: 42, expected, expected_rng: 42 });
    }
    cases
}

fn expected_change(in_nightwear: bool, select_accessory: bool) -> Vec<(String, Vec<String>)> {
    let mut expected = Vec::new();
    append(&mut expected, "blend", &["0.000000", "30.000000"]);
    append(&mut expected, "walk", &["150.000000", "-150.000000"]);
    append(&mut expected, "walk", &["150.000000", "-400.000000"]);
    if in_nightwear {
        if select_accessory {
            append(&mut expected, "changeAcce", &["select"]);
        }
        append(&mut expected, "changeCloth", &[]);
    } else {
        append(&mut expected, "changeAcce", &[]);
        append(&mut expected, "changeCloth", &["pajama"]);
    }
    append(&mut expected, "wait", &["10000t"]);
    append(&mut expected, "walk", &["150.000000", "-150.000000"]);
    append(&mut expected, "blend", &["0.000000", "15.000000"]);
    expected
}

fn change<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let base = actor(origins);
    let awake_change = Actor { in_nightwear: false, ..base };
    let mut cases = vec![Case {
        key: "change",
        setup: awake_change,
        seed: 42,
        expected: expected_change(false, false),
        expected_rng: 42,
    }];

    let change = Actor { in_nightwear: true, ..base };
    let first_at_or_above = first_draw_at_or_above(f32::from_bits(0x3f4c_cccd));
    for (draw, selects_accessory) in [(first_at_or_above - 1, true), (first_at_or_above, false)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        cases.push(Case {
            key: "change",
            setup: change,
            seed,
            expected: expected_change(true, selects_accessory),
            expected_rng: expected_rng.state(),
        });
    }
    cases
}

fn wash<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let actor = actor(origins);
    let seed = 12_345_678;
    let mut expected_rng = Rng::new(seed);
    let (x, z) = coordinate_target(actor.kotatsu_active, &mut expected_rng);
    let mut expected = expected_walk_prefix(x, z);
    append(&mut expected, "washHands00", &[]);
    append(&mut expected, "washHands01", &["15000t"]);
    vec![Case { key: "wash", setup: actor, seed, expected, expected_rng: expected_rng.state() }]
}

fn simple_actions<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let setup = actor(origins);
    let mut cases = Vec::new();
    for (seed, name) in [(2_028_533_313, "senti00"), (2_856_187_457, "senti01")] {
        let mut rng = Rng::new(seed);
        rng.next_u15();
        cases.push(Case {
            key: "senti",
            setup,
            seed,
            expected: vec![(name.to_string(), vec![]), ("wait".to_string(), vec!["3000t".to_string()])],
            expected_rng: rng.state(),
        });
    }
    for (key, name, params) in [("hechyo", "hechyo01", vec![]), ("stand", "stand", vec!["10000t".to_string()])] {
        cases.push(Case { key, setup, seed: 7, expected: vec![(name.to_string(), params)], expected_rng: 7 });
    }
    cases
}
fn box_action<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let actor = actor(origins);
    let seed = 2_856_187_457;
    let mut expected_rng = Rng::new(seed);
    let (x, z) = coordinate_target(actor.kotatsu_active, &mut expected_rng);
    let variant_draw = expected_rng.next_u15();
    assert!(f32::from(variant_draw) * f32::from_bits(0x3800_0100) >= f32::from_bits(0x3dcc_cccd));

    let mut expected = expected_walk_prefix(x, z);
    append(&mut expected, "box00", &[]);
    append(&mut expected, "box02", &["10"]);
    append(&mut expected, "box01", &[]);

    let low_seed = 3_175_359_823;
    let mut low_draws = Rng::new(low_seed);
    let (x, z) = coordinate_target(actor.kotatsu_active, &mut low_draws);
    let variant_draw = low_draws.next_u15();
    assert!(f32::from(variant_draw) * f32::from_bits(0x3800_0100) < f32::from_bits(0x3dcc_cccd));
    let mut expected_low = expected_walk_prefix(x, z);
    append(&mut expected_low, "box00", &[]);
    append(&mut expected_low, "box02", &["10"]);
    append(&mut expected_low, "box03", &[]);
    append(&mut expected_low, "box02", &["3"]);
    vec![
        Case { key: "box", setup: actor, seed, expected, expected_rng: expected_rng.state() },
        Case { key: "box", setup: actor, seed: low_seed, expected: expected_low, expected_rng: low_draws.state() },
    ]
}

/// The `doorbell` script: one draw, below 0.6 she is astonished while she stands; then a moment standing, out of the
/// door, a short wait and back.
fn doorbell<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let boundary = first_draw_at_or_above(0.6);
    [(boundary - 1, true), (boundary, false)]
        .into_iter()
        .map(|(draw, startled)| {
            let seed = seed_for_first_draw(draw);
            let mut rng = Rng::new(seed);
            rng.next_u15();
            let mut expected = Vec::new();
            if startled {
                append(&mut expected, "face", &["0.000000", "4.000000", "1500.000000"]);
            }
            append(&mut expected, "stand", &["1500t"]);
            expected.extend(target_walk_prefix("doorOut00", origins));
            append(&mut expected, "doorOut00", &[]);
            append(&mut expected, "roomOut", &["out"]);
            append(&mut expected, "doorIn00", &[]);
            append(&mut expected, "wait", &["6000t"]);
            append(&mut expected, "doorOut00", &[]);
            append(&mut expected, "roomOut", &["in"]);
            append(&mut expected, "doorIn00", &[]);
            let setup = Actor { hidden_content: true, ..actor(origins) };
            Case { key: "doorbell", setup, seed, expected, expected_rng: rng.state() }
        })
        .collect()
}

pub(super) fn cases<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    [
        eat_and_furo(origins),
        kotatsu_and_papa_makura(origins),
        hidden_kotatsu(origins),
        japanet(origins),
        change(origins),
        wash(origins),
        simple_actions(origins),
        box_action(origins),
        chair_roll_conga(origins),
        doorbell(origins),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A seed whose first draw picks the ride (at or above 0.5) and whose second draw, the one after `chairRide00`, is
/// `second`.
fn ride_seed(second: u16) -> u32 {
    let ride = first_draw_at_or_above(0.5);
    (0..)
        .find(|&seed| {
            let mut rng = Rng::new(seed);
            rng.next_u15() >= ride && rng.next_u15() == second
        })
        .unwrap()
}

fn chair_roll_conga<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let actor = actor(origins);
    let mut cases = Vec::new();
    let (again, falls) = (first_draw_at_or_above(0.5), first_draw_at_or_above(0.7));
    for (second, tail) in [
        (again - 1, Some("chairRide00")),
        (again, Some("chairRide01")),
        (falls - 1, Some("chairRide01")),
        (falls, None),
    ] {
        let seed = ride_seed(second);
        let mut expected = target_walk_prefix("chairRideOn00", origins);
        append(&mut expected, "chairRideOn00", &[]);
        append(&mut expected, "chairRide00", &[]);
        if let Some(tail) = tail {
            append(&mut expected, tail, &[]);
        }
        append(&mut expected, "chairRideOff00", &[]);
        let mut two_draws = Rng::new(seed);
        two_draws.next_u15();
        two_draws.next_u15();
        cases.push(Case { key: "chair", setup: actor, seed, expected, expected_rng: two_draws.state() });
    }
    let mut expected_down = target_walk_prefix("chairDown00", origins);
    append(&mut expected_down, "chairDown00", &[]);
    append(&mut expected_down, "chair02", &[]);
    append(&mut expected_down, "chair04", &["3.000000"]);
    append(&mut expected_down, "chair03", &[]);
    append(&mut expected_down, "chairUp00", &[]);
    let mut two_draws = Rng::new(3);
    two_draws.next_u15();
    two_draws.next_u15();
    cases.push(Case { key: "chair", setup: actor, seed: 3, expected: expected_down, expected_rng: two_draws.state() });
    let mut expected_down_alt = target_walk_prefix("chairDown00", origins);
    append(&mut expected_down_alt, "chairDown00", &[]);
    append(&mut expected_down_alt, "chair01", &["6.000000"]);
    append(&mut expected_down_alt, "chair00", &[]);
    append(&mut expected_down_alt, "chairUp00", &[]);
    let mut down_alt_draws = Rng::new(4);
    down_alt_draws.next_u15();
    down_alt_draws.next_u15();
    cases.push(Case {
        key: "chair",
        setup: actor,
        seed: 4,
        expected: expected_down_alt,
        expected_rng: down_alt_draws.state(),
    });
    let mut expected_roll = target_walk_prefix("roll00", origins);
    append(&mut expected_roll, "roll00", &[]);
    append(&mut expected_roll, "wait", &["5000t"]);
    append(&mut expected_roll, "roll01", &[]);
    append(&mut expected_roll, "wait", &["30000t"]);
    append(&mut expected_roll, "roll03", &[]);
    append(&mut expected_roll, "wait", &["5000t"]);
    append(&mut expected_roll, "roll04", &[]);
    append(&mut expected_roll, "wait", &["5000t"]);
    append(&mut expected_roll, "roll05", &[]);
    let mut one_draw = Rng::new(2_028_533_313);
    one_draw.next_u15();
    cases.push(Case {
        key: "roll",
        setup: actor,
        seed: 2_028_533_313,
        expected: expected_roll,
        expected_rng: one_draw.state(),
    });
    let mut expected_low_roll = target_walk_prefix("roll00", origins);
    append(&mut expected_low_roll, "roll00", &[]);
    append(&mut expected_low_roll, "wait", &["20000t"]);
    append(&mut expected_low_roll, "roll01", &[]);
    append(&mut expected_low_roll, "wait", &["5000t"]);
    append(&mut expected_low_roll, "roll03", &[]);
    append(&mut expected_low_roll, "wait", &["5000t"]);
    append(&mut expected_low_roll, "roll04", &[]);
    append(&mut expected_low_roll, "wait", &["5000t"]);
    append(&mut expected_low_roll, "roll05", &[]);
    let mut low_roll_draws = Rng::new(1);
    low_roll_draws.next_u15();
    cases.push(Case {
        key: "roll",
        setup: actor,
        seed: 1,
        expected: expected_low_roll,
        expected_rng: low_roll_draws.state(),
    });

    let high_roll_seed = 3_126_916_673;
    let mut expected_high_roll = target_walk_prefix("roll00", origins);
    append(&mut expected_high_roll, "roll00", &[]);
    append(&mut expected_high_roll, "wait", &["5000t"]);
    append(&mut expected_high_roll, "roll01", &[]);
    append(&mut expected_high_roll, "roll04", &[]);
    append(&mut expected_high_roll, "wait", &["20000t"]);
    append(&mut expected_high_roll, "roll05", &[]);
    let mut high_roll_draws = Rng::new(high_roll_seed);
    high_roll_draws.next_u15();
    cases.push(Case {
        key: "roll",
        setup: actor,
        seed: high_roll_seed,
        expected: expected_high_roll,
        expected_rng: high_roll_draws.state(),
    });

    // Dense05 selects the >= 0.6 conga arm and its `% 4 == 3` draw, producing `conga05(10)`.
    let mut expected_conga = target_walk_prefix("congaOn00", origins);
    append(&mut expected_conga, "congaOn00", &[]);
    append(&mut expected_conga, "conga00", &[]);
    append(&mut expected_conga, "conga05", &["10.000000"]);
    append(&mut expected_conga, "conga06", &[]);
    append(&mut expected_conga, "conga03", &[]);
    append(&mut expected_conga, "congaOff00", &[]);
    let mut two_draws = Rng::new(2_856_187_457);
    two_draws.next_u15();
    two_draws.next_u15();
    cases.push(Case {
        key: "conga",
        setup: actor,
        seed: 2_856_187_457,
        expected: expected_conga,
        expected_rng: two_draws.state(),
    });
    let mut expected_low_conga = target_walk_prefix("congaOn00", origins);
    append(&mut expected_low_conga, "congaOn00", &[]);
    append(&mut expected_low_conga, "conga00", &[]);
    append(&mut expected_low_conga, "conga02", &["13.000000"]);
    append(&mut expected_low_conga, "conga06", &[]);
    append(&mut expected_low_conga, "conga03", &[]);
    append(&mut expected_low_conga, "congaOff00", &[]);
    let mut low_conga_draws = Rng::new(1);
    low_conga_draws.next_u15();
    low_conga_draws.next_u15();
    cases.push(Case {
        key: "conga",
        setup: actor,
        seed: 1,
        expected: expected_low_conga,
        expected_rng: low_conga_draws.state(),
    });

    let middle_conga_seed = 1_791_478_514;
    let mut expected_middle_conga = target_walk_prefix("congaOn00", origins);
    append(&mut expected_middle_conga, "congaOn00", &[]);
    append(&mut expected_middle_conga, "conga00", &[]);
    append(&mut expected_middle_conga, "conga05", &["2.000000"]);
    append(&mut expected_middle_conga, "conga01", &["8.000000"]);
    append(&mut expected_middle_conga, "conga06", &[]);
    append(&mut expected_middle_conga, "conga03", &[]);
    append(&mut expected_middle_conga, "congaOff00", &[]);
    let mut middle_conga_draws = Rng::new(middle_conga_seed);
    middle_conga_draws.next_u15();
    middle_conga_draws.next_u15();
    middle_conga_draws.next_u15();
    cases.push(Case {
        key: "conga",
        setup: actor,
        seed: middle_conga_seed,
        expected: expected_middle_conga,
        expected_rng: middle_conga_draws.state(),
    });
    cases
}
