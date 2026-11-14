//! The everyday routines of the room: eating and the bath, the kotatsu, the TV, changing clothes, washing, sitting,
//! rolling and the conga line.
use super::{
    actor, append, expected_walk_prefix, first_draw_at_or_above, float_token, seed_for_draw_at, seed_for_first_draw,
    source_action_origins, target_walk_prefix, tokens,
};
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, coordinate_target, expand_script};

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

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn eat_and_furo_keep_room_commands_and_furo_rng_boundaries() {
    let origins = source_action_origins();
    let actor = actor(origins);

    let mut eat_expected = target_walk_prefix("doorOut00", origins);
    append(&mut eat_expected, "doorOut00", &[]);
    append(&mut eat_expected, "roomOut", &["out"]);
    append(&mut eat_expected, "doorIn00", &[]);
    append(&mut eat_expected, "wait", &["15000t"]);
    append(&mut eat_expected, "doorOut00", &[]);
    append(&mut eat_expected, "roomOut", &["in"]);
    append(&mut eat_expected, "doorIn00", &[]);
    let mut eat_rng = Rng::new(42);
    assert_eq!(tokens(&expand_script("eat", &actor, &mut eat_rng).unwrap()), eat_expected);
    assert_eq!(eat_rng.state(), 42);

    for (position, threshold) in [0.5, 0.8, 0.1, 0.5].into_iter().enumerate() {
        let boundary = first_draw_at_or_above(threshold);
        for draw in [boundary - 1, boundary] {
            let seed = seed_for_draw_at(position, draw);
            let mut expected_rng = Rng::new(seed);
            let draws = std::array::from_fn(|_| expected_rng.next_u15());
            let mut rng = Rng::new(seed);
            assert_eq!(tokens(&expand_script("furo", &actor, &mut rng).unwrap()), furo_expected(origins, draws));
            assert_eq!(rng.state(), expected_rng.state());
        }
    }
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

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn kotatsu_and_papa_makura_use_the_shared_draw_boundaries() {
    let origins = source_action_origins();
    let actor = actor(origins);
    for (key, papa_makura, threshold) in
        [("kotatsu", false, 0.1), ("kotatsu", false, 0.5), ("kotatsu", false, 0.8), ("papaMakura", true, 0.5)]
    {
        let boundary = first_draw_at_or_above(threshold);
        for draw in [boundary - 1, boundary] {
            let seed = seed_for_first_draw(draw);
            let mut expected_rng = Rng::new(seed);
            expected_rng.next_u15();
            let mut rng = Rng::new(seed);
            assert_eq!(
                tokens(&expand_script(key, &actor, &mut rng).unwrap()),
                kotatsu_expected(origins, papa_makura, draw)
            );
            assert_eq!(rng.state(), expected_rng.state());
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn japanet_scripts_follow_the_tv_action_variant_without_rng() {
    let origins = source_action_origins();
    let actor = actor(origins);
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

        let mut rng = Rng::new(42);
        assert_eq!(tokens(&expand_script(key, &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), 42);
    }
}

fn expected_change(byte_5d: bool, select_accessory: bool) -> Vec<(String, Vec<String>)> {
    let mut expected = Vec::new();
    append(&mut expected, "blend", &["0.000000", "30.000000"]);
    append(&mut expected, "walk", &["150.000000", "-150.000000"]);
    append(&mut expected, "walk", &["150.000000", "-400.000000"]);
    if byte_5d {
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

#[test]
fn change_uses_byte_5d_and_the_0_8_boundary() {
    let base = actor(&[]);
    let awake_change = Actor { byte_5d: false, ..base };
    let mut no_draw = Rng::new(42);
    assert_eq!(tokens(&expand_script("change", &awake_change, &mut no_draw).unwrap()), expected_change(false, false));
    assert_eq!(no_draw.state(), 42);

    let change = Actor { byte_5d: true, ..base };
    let first_at_or_above = first_draw_at_or_above(f32::from_bits(0x3f4c_cccd));
    for (draw, selects_accessory) in [(first_at_or_above - 1, true), (first_at_or_above, false)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let mut rng = Rng::new(seed);
        assert_eq!(
            tokens(&expand_script("change", &change, &mut rng).unwrap()),
            expected_change(true, selects_accessory)
        );
        assert_eq!(rng.state(), expected_rng.state());
    }
}

#[test]
fn wash_expands_source_numeric_walk_before_hand_commands() {
    let actor = actor(&[]);
    let seed = 12_345_678;
    let mut expected_rng = Rng::new(seed);
    let (x, z) = coordinate_target(actor.kotatsu_active, &mut expected_rng);
    let mut rng = Rng::new(seed);
    let commands = tokens(&expand_script("wash", &actor, &mut rng).unwrap());
    let mut expected = expected_walk_prefix(x, z);
    append(&mut expected, "washHands00", &[]);
    append(&mut expected, "washHands01", &["15000t"]);
    assert_eq!(commands, expected);
    assert_eq!(rng.state(), expected_rng.state());
}

#[test]
fn senti_threshold_boundary_and_simple_arms() {
    let actor = actor(&[]);
    // Seeds whose first draw is 22936 (last below 0.7 after PC24 scaling) and 22937.
    for (seed, name) in [(2_028_533_313, "senti00"), (2_856_187_457, "senti01")] {
        let commands = expand_script("senti", &actor, &mut Rng::new(seed)).unwrap();
        assert_eq!(tokens(&commands), [(name.to_string(), vec![]), ("wait".to_string(), vec!["3000t".to_string()])]);
    }
    let mut rng = Rng::new(7);
    assert_eq!(tokens(&expand_script("hechyo", &actor, &mut rng).unwrap()), [("hechyo01".to_string(), vec![])]);
    assert_eq!(
        tokens(&expand_script("stand", &actor, &mut rng).unwrap()),
        [("stand".to_string(), vec!["10000t".to_string()])]
    );
    assert_eq!(rng.state(), 7);
}
#[test]
fn box_uses_numeric_target_draws_before_its_variant_draw() {
    let actor = actor(&[]);
    let seed = 2_856_187_457;
    let mut expected_rng = Rng::new(seed);
    let (x, z) = coordinate_target(actor.kotatsu_active, &mut expected_rng);
    let variant_draw = expected_rng.next_u15();
    assert!(f32::from(variant_draw) * f32::from_bits(0x3800_0100) >= f32::from_bits(0x3dcc_cccd));

    let mut rng = Rng::new(seed);
    let commands = tokens(&expand_script("box", &actor, &mut rng).unwrap());
    let mut expected = expected_walk_prefix(x, z);
    append(&mut expected, "box00", &[]);
    append(&mut expected, "box02", &["10"]);
    append(&mut expected, "box01", &[]);
    assert_eq!(commands, expected);
    assert_eq!(rng.state(), expected_rng.state());

    let low_seed = 3_175_359_823;
    let mut low_rng = Rng::new(low_seed);
    let mut low_draws = Rng::new(low_seed);
    let (x, z) = coordinate_target(actor.kotatsu_active, &mut low_draws);
    let variant_draw = low_draws.next_u15();
    assert!(f32::from(variant_draw) * f32::from_bits(0x3800_0100) < f32::from_bits(0x3dcc_cccd));
    let low = tokens(&expand_script("box", &actor, &mut low_rng).unwrap());
    let mut expected_low = expected_walk_prefix(x, z);
    append(&mut expected_low, "box00", &[]);
    append(&mut expected_low, "box02", &["10"]);
    append(&mut expected_low, "box03", &[]);
    append(&mut expected_low, "box02", &["3"]);
    assert_eq!(low, expected_low);
    assert_eq!(low_rng.state(), low_draws.state());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn source_action_targets_regenerate_chair_roll_and_conga_sequences() {
    let origins = source_action_origins();
    let actor = actor(origins);

    let mut ride_rng = Rng::new(2_028_533_313);
    let ride = tokens(&expand_script("chair", &actor, &mut ride_rng).unwrap());
    let mut expected_ride = target_walk_prefix("chairRideOn00", origins);
    append(&mut expected_ride, "chairRideOn00", &[]);
    append(&mut expected_ride, "chairRide00", &[]);
    append(&mut expected_ride, "chairRideOff00", &[]);
    assert_eq!(ride, expected_ride);
    let mut one_draw = Rng::new(2_028_533_313);
    one_draw.next_u15();
    assert_eq!(ride_rng.state(), one_draw.state());

    let mut down_rng = Rng::new(3);
    let down = tokens(&expand_script("chair", &actor, &mut down_rng).unwrap());
    let mut expected_down = target_walk_prefix("chairDown00", origins);
    append(&mut expected_down, "chairDown00", &[]);
    append(&mut expected_down, "chair02", &[]);
    append(&mut expected_down, "chair04", &["3.000000"]);
    append(&mut expected_down, "chair03", &[]);
    append(&mut expected_down, "chairUp00", &[]);
    assert_eq!(down, expected_down);
    let mut two_draws = Rng::new(3);
    two_draws.next_u15();
    two_draws.next_u15();
    assert_eq!(down_rng.state(), two_draws.state());

    let mut down_alt_rng = Rng::new(4);
    let down_alt = tokens(&expand_script("chair", &actor, &mut down_alt_rng).unwrap());
    let mut expected_down_alt = target_walk_prefix("chairDown00", origins);
    append(&mut expected_down_alt, "chairDown00", &[]);
    append(&mut expected_down_alt, "chair01", &["6.000000"]);
    append(&mut expected_down_alt, "chair00", &[]);
    append(&mut expected_down_alt, "chairUp00", &[]);
    assert_eq!(down_alt, expected_down_alt);
    let mut down_alt_draws = Rng::new(4);
    down_alt_draws.next_u15();
    down_alt_draws.next_u15();
    assert_eq!(down_alt_rng.state(), down_alt_draws.state());

    let mut roll_rng = Rng::new(2_028_533_313);
    let roll = tokens(&expand_script("roll", &actor, &mut roll_rng).unwrap());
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
    assert_eq!(roll, expected_roll);
    let mut one_draw = Rng::new(2_028_533_313);
    one_draw.next_u15();
    assert_eq!(roll_rng.state(), one_draw.state());

    let mut low_roll_rng = Rng::new(1);
    let low_roll = tokens(&expand_script("roll", &actor, &mut low_roll_rng).unwrap());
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
    assert_eq!(low_roll, expected_low_roll);
    let mut low_roll_draws = Rng::new(1);
    low_roll_draws.next_u15();
    assert_eq!(low_roll_rng.state(), low_roll_draws.state());

    let high_roll_seed = 3_126_916_673;
    let mut high_roll_rng = Rng::new(high_roll_seed);
    let high_roll = tokens(&expand_script("roll", &actor, &mut high_roll_rng).unwrap());
    let mut expected_high_roll = target_walk_prefix("roll00", origins);
    append(&mut expected_high_roll, "roll00", &[]);
    append(&mut expected_high_roll, "wait", &["5000t"]);
    append(&mut expected_high_roll, "roll01", &[]);
    append(&mut expected_high_roll, "roll04", &[]);
    append(&mut expected_high_roll, "wait", &["20000t"]);
    append(&mut expected_high_roll, "roll05", &[]);
    assert_eq!(high_roll, expected_high_roll);
    let mut high_roll_draws = Rng::new(high_roll_seed);
    high_roll_draws.next_u15();
    assert_eq!(high_roll_rng.state(), high_roll_draws.state());

    // Dense05 selects the >= 0.6 conga arm and its `% 4 == 3` draw, producing `conga05(10)`.
    let mut conga_rng = Rng::new(2_856_187_457);
    let conga = tokens(&expand_script("conga", &actor, &mut conga_rng).unwrap());
    let mut expected_conga = target_walk_prefix("congaOn00", origins);
    append(&mut expected_conga, "congaOn00", &[]);
    append(&mut expected_conga, "conga00", &[]);
    append(&mut expected_conga, "conga05", &["10.000000"]);
    append(&mut expected_conga, "conga06", &[]);
    append(&mut expected_conga, "conga03", &[]);
    append(&mut expected_conga, "congaOff00", &[]);
    assert_eq!(conga, expected_conga);
    let mut two_draws = Rng::new(2_856_187_457);
    two_draws.next_u15();
    two_draws.next_u15();
    assert_eq!(conga_rng.state(), two_draws.state());

    let mut low_conga_rng = Rng::new(1);
    let low_conga = tokens(&expand_script("conga", &actor, &mut low_conga_rng).unwrap());
    let mut expected_low_conga = target_walk_prefix("congaOn00", origins);
    append(&mut expected_low_conga, "congaOn00", &[]);
    append(&mut expected_low_conga, "conga00", &[]);
    append(&mut expected_low_conga, "conga02", &["13.000000"]);
    append(&mut expected_low_conga, "conga06", &[]);
    append(&mut expected_low_conga, "conga03", &[]);
    append(&mut expected_low_conga, "congaOff00", &[]);
    assert_eq!(low_conga, expected_low_conga);
    let mut low_conga_draws = Rng::new(1);
    low_conga_draws.next_u15();
    low_conga_draws.next_u15();
    assert_eq!(low_conga_rng.state(), low_conga_draws.state());

    let middle_conga_seed = 1_791_478_514;
    let mut middle_conga_rng = Rng::new(middle_conga_seed);
    let middle_conga = tokens(&expand_script("conga", &actor, &mut middle_conga_rng).unwrap());
    let mut expected_middle_conga = target_walk_prefix("congaOn00", origins);
    append(&mut expected_middle_conga, "congaOn00", &[]);
    append(&mut expected_middle_conga, "conga00", &[]);
    append(&mut expected_middle_conga, "conga05", &["2.000000"]);
    append(&mut expected_middle_conga, "conga01", &["8.000000"]);
    append(&mut expected_middle_conga, "conga06", &[]);
    append(&mut expected_middle_conga, "conga03", &[]);
    append(&mut expected_middle_conga, "congaOff00", &[]);
    assert_eq!(middle_conga, expected_middle_conga);
    let mut middle_conga_draws = Rng::new(middle_conga_seed);
    middle_conga_draws.next_u15();
    middle_conga_draws.next_u15();
    middle_conga_draws.next_u15();
    assert_eq!(middle_conga_rng.state(), middle_conga_draws.state());
}
