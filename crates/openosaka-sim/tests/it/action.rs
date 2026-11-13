use openosaka_sim::Rng;
use openosaka_sim::action::{
    ActionOrigin, Actor, Command, ExpansionError, coordinate_target, expand_script, fallback_script, weighted_index,
};
use openosaka_sim::walk::{chain_matrix, sample_chain};
use std::sync::LazyLock;

use crate::common::{osaka, store};

// The input is each action object's own HGA group sampled at frame zero, then its stored-matrix origin.
fn source_action_origins() -> &'static [ActionOrigin<'static>] {
    static ORIGINS: LazyLock<Vec<ActionOrigin<'static>>> = LazyLock::new(load_action_origins);
    &ORIGINS
}

fn load_action_origins() -> Vec<ActionOrigin<'static>> {
    let rest = |name: &str| osaka().transforms.iter().find(|transform| transform.name == name).unwrap().scalars;
    let root = rest("osakaRoot");
    let koshi = rest("koshi");
    [
        ("sleepIn", "OSAKASLEEPIN00", "osakaSleepIn00"),
        ("chairDown00", "OSAKACHAIRDOWN00", "osakaChairDown00"),
        ("chairRideOn00", "OSAKACHAIRRIDEON00", "osakaChairRideOn00"),
        ("roll00", "OSAKAROLL00", "osakaRoll00"),
        ("congaOn00", "OSAKACONGAON00", "osakaCongaOn00"),
        ("tvDown00", "OSAKATVDOWN00", "osakaTVDown00"),
        ("doorOut00", "OSAKADOOROUT00", "osakaDoorOut00"),
        ("kotatsuIn00", "OSAKAKOTATSUIN00", "osakaKotatsuIn00"),
        ("punchingBagP03", "OSAKAPUNCHINGBAGP03", "osakaPunchingBagP03"),
        ("punchingBag04", "OSAKAPUNCHINGBAG04", "osakaPunchingBag04"),
        ("bodyBladeHandleP01", "OSAKABODYBLADEHANDLEP01", "osakaBodyBladeHandleP01"),
        ("bodyBladeReleaseP00", "OSAKABODYBLADERELEASEP00", "osakaBodyBladeReleaseP00"),
        ("lightSaberHandle00", "OSAKALIGHTSABERHANDLE00", "osakaLightSaberHandle00"),
        ("lightSaberReleaseP00", "OSAKALIGHTSABERRELEASEP00", "osakaLightSaberReleaseP00"),
        ("bodyVibratorOn00", "OSAKABELTVIBRATORON00", "osakaBeltVibratorOn00"),
        ("bodyVacHandle00", "OSAKABODYVACHANDLE00", "osakaBodyVacHandle00"),
        ("bodyVac00", "OSAKABODYVAC00", "osakaBodyVac00"),
        ("bodyVacReleaseP00", "OSAKABODYVACRELEASEP00", "osakaBodyVacReleaseP00"),
        ("domohornHandle00", "OSAKADOMOHORNWINKLEHANDLE00", "osakaDomohornWinkleHandle00"),
        ("domohornReleaseP00", "OSAKADOMOHORNWINKLERELEASEP00", "osakaDomohornWinkleReleaseP00"),
        ("teleporterHandle00", "OSAKATELEPORTERHANDLE00", "osakaTeleporterHandle00"),
        ("teleporter00", "OSAKATELEPORTER00", "osakaTeleporter00"),
        ("teleporter01", "OSAKATELEPORTER01", "osakaTeleporter01"),
        ("teleporter02", "OSAKATELEPORTER02", "osakaTeleporter02"),
        ("teleporterReleaseP00", "OSAKATELEPORTERRELEASEP00", "osakaTeleporterReleaseP00"),
        ("senpukiOn00", "OSAKASENPUKION00", "osakaSenpukiOn00"),
        ("sleepInSleep00", "OSAKASLEEPIN01", "osakaSleepIn01"),
        ("osageChiyoOff00", "OSAKAOSAGECHIYOOFF00", "osakaOsageChiyoOff00"),
        ("reizoukoOn00", "OSAKAREIZOUKOON00", "osakaReizoukoOn00"),
        ("eatDown00", "OSAKAEATDOWN00", "osakaEatDown00"),
        ("segwayOn01", "OSAKASEGWAYON01", "osakaSegwayOn01"),
        ("segwayOn00", "OSAKASEGWAYON00", "osakaSegwayOn00"),
        ("segwayOffPP02", "OSAKASEGWAYOFFPP02", "osakaSegwayOffPP02"),
    ]
    .into_iter()
    .map(|(action_name, _member, group)| {
        let clip = store().load_anim(group).unwrap();
        let chain = sample_chain(&clip, root, koshi, 0.0).unwrap();
        let matrix = chain_matrix(chain.iter());
        ActionOrigin { action_name, stored_origin: openosaka_core::math::transform_position([0.0; 3], &matrix) }
    })
    .collect()
}

fn float_token(value: f32) -> String {
    format!("{:.6}", f64::from(value))
}

fn target_walk_prefix(action_name: &str, origins: &[ActionOrigin<'_>]) -> Vec<(String, Vec<String>)> {
    let origin = origins.iter().find(|entry| entry.action_name == action_name).unwrap().stored_origin;
    [
        ("blend", vec!["0.000000".to_string(), "30.000000".to_string()]),
        ("walk", vec![float_token(origin[0]), float_token(origin[2])]),
        ("blend", vec!["0.000000".to_string(), "15.000000".to_string()]),
    ]
    .into_iter()
    .map(|(name, params)| (name.to_string(), params))
    .collect()
}

fn actor<'a>(action_origins: &'a [ActionOrigin<'a>]) -> Actor<'a> {
    Actor { sleeping: false, f50: 0.0, byte_5d: false, latest_history: None, kotatsu_active: true, action_origins }
}

fn expected_walk_prefix(x: f32, z: f32) -> Vec<(String, Vec<String>)> {
    [
        ("blend", vec!["0.000000".to_string(), "30.000000".to_string()]),
        ("walk", vec![float_token(x), float_token(z)]),
        ("blend", vec!["0.000000".to_string(), "15.000000".to_string()]),
    ]
    .into_iter()
    .map(|(name, params)| (name.to_string(), params))
    .collect()
}

fn append(commands: &mut Vec<(String, Vec<String>)>, name: &str, params: &[&str]) {
    commands.push((name.to_string(), params.iter().map(|param| (*param).to_string()).collect()));
}
fn seed_for_first_draw(draw: u16) -> u32 {
    seed_for_draw_at(0, draw)
}

fn seed_for_draw_at(position: usize, draw: u16) -> u32 {
    let mut seed = u32::from(draw) << 16;
    for _ in 0..=position {
        seed = seed.wrapping_sub(0x0026_9ec3).wrapping_mul(0xb9b3_3155);
    }
    let mut rng = Rng::new(seed);
    for _ in 0..position {
        rng.next_u15();
    }
    assert_eq!(rng.next_u15(), draw);
    seed
}

fn first_draw_at_or_above(threshold: f32) -> u16 {
    (0..=32767).find(|draw| f32::from(*draw) * f32::from_bits(0x3800_0100) >= threshold).unwrap()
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
fn punching_bag_uses_the_half_threshold_and_origin_walks() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let boundary = first_draw_at_or_above(0.5);
    for (draw, upper) in [(boundary - 1, false), (boundary, true)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let mut expected = target_walk_prefix(if upper { "punchingBag04" } else { "punchingBagP03" }, origins);
        if upper {
            append(&mut expected, "punchingBag04", &[]);
            append(&mut expected, "wait", &["10000t"]);
        } else {
            append(&mut expected, "punchingBagP03", &[]);
            append(&mut expected, "punchingBag03", &[]);
            append(&mut expected, "wait", &["20000t"]);
            append(&mut expected, "punchingBag03", &["last"]);
            append(&mut expected, "blend", &["0.000000", "30.000000"]);
            append(&mut expected, "punchingBag05", &[]);
        }

        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("punchingBag", &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), expected_rng.state());
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn body_blade_walks_through_the_literal_threshold_sequences() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let boundary = first_draw_at_or_above(f32::from_bits(0x3e99_999a));
    for (draw, long_variant) in [(boundary - 1, true), (boundary, false)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let mut expected = target_walk_prefix("bodyBladeHandleP01", origins);
        append(&mut expected, "bodyBladeHandleP01", &[]);
        append(&mut expected, "bodyBladeHandle01", &[]);
        append(&mut expected, "bodyBladeHandleL01", &[]);
        expected.extend(expected_walk_prefix(250.0, 100.0));
        if long_variant {
            append(&mut expected, "bodyBlade02", &[]);
            append(&mut expected, "bodyBlade03", &["250.000000", "-100.000000"]);
            append(&mut expected, "bodyBlade03", &["-200.000000", "-100.000000"]);
            append(&mut expected, "bodyBlade03", &["-200.000000", "250.000000"]);
            append(&mut expected, "bodyBlade03", &["250.000000", "100.000000"]);
            append(&mut expected, "bodyBlade04", &[]);
        } else {
            append(&mut expected, "bodyBlade00", &[]);
            append(&mut expected, "bodyBlade01", &[]);
            expected.extend(expected_walk_prefix(0.0, 200.0));
            append(&mut expected, "bodyBlade01", &[]);
        }
        expected.extend(target_walk_prefix("bodyBladeReleaseP00", origins));
        append(&mut expected, "bodyBladeReleaseP00", &[]);
        append(&mut expected, "bodyBladeRelease00", &[]);

        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("bodyBlade", &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), expected_rng.state());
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

fn tokens(commands: &[Command]) -> Vec<(String, Vec<String>)> {
    commands.iter().map(|c| (c.name.to_string(), c.params.clone())).collect()
}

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
#[test]
fn natural_startup_seeds_regenerate_first_fallback_queue() {
    for (seed, walk, teijin) in [
        (1_791_471_286, ["272.063354", "210.846283"], "0.000000"),
        (1_791_475_011, ["224.637604", "131.170074"], "1.000000"),
        (1_791_478_514, ["171.614731", "197.511215"], "0.000000"),
    ] {
        let mut rng = Rng::new(seed);
        rng.next_u15(); // initial clothing draw, see clothing.rs
        let actor = actor(&[]);
        let key = fallback_script(&actor, &mut rng);
        assert_eq!(key, "dance");
        let commands = expand_script(key, &actor, &mut rng).unwrap();
        assert_eq!(tokens(&commands), expected(walk, teijin));
    }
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

fn walk_group(x: f32, z: f32, pre: bool, post: bool) -> Vec<(String, Vec<String>)> {
    let mut group = Vec::new();
    if pre {
        append(&mut group, "blend", &["0.000000", "30.000000"]);
    }
    let (x, z) = (float_token(x), float_token(z));
    append(&mut group, "walk", &[x.as_str(), z.as_str()]);
    if post {
        append(&mut group, "blend", &["0.000000", "15.000000"]);
    }
    group
}

fn action_group(origins: &[ActionOrigin<'_>], name: &str, pre: bool, post: bool) -> Vec<(String, Vec<String>)> {
    let origin = origins.iter().find(|entry| entry.action_name == name).unwrap().stored_origin;
    walk_group(origin[0], origin[2], pre, post)
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn light_saber_extra_leg_depends_on_the_literal_half_draw() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let boundary = first_draw_at_or_above(0.5);
    for (draw, extra_leg) in [(boundary - 1, true), (boundary, false)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let mut expected = action_group(origins, "lightSaberHandle00", true, true);
        append(&mut expected, "lightSaberHandle00", &[]);
        append(&mut expected, "lightSaberHandleL00", &[]);
        expected.extend(walk_group(200.0, 200.0, true, true));
        append(&mut expected, "lightSaber00", &[]);
        append(&mut expected, "lightSaber01", &["10"]);
        append(&mut expected, "blend", &["0.000000", "15.000000"]);
        append(&mut expected, "lightSaber02", &[]);
        append(&mut expected, "wait", &["10000t"]);
        append(&mut expected, "lightSaber02", &["last"]);
        if extra_leg {
            expected.extend(walk_group(-100.0, 200.0, true, true));
            append(&mut expected, "lightSaber02", &[]);
            append(&mut expected, "wait", &["5000t"]);
            append(&mut expected, "lightSaber02", &["last"]);
        }
        expected.extend(action_group(origins, "lightSaberReleaseP00", true, true));
        append(&mut expected, "lightSaberReleaseP00", &[]);
        append(&mut expected, "lightSaberRelease00", &[]);

        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("lightSaber", &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), expected_rng.state());
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn body_vibrator_final_pulse_depends_on_the_literal_half_draw() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let boundary = first_draw_at_or_above(0.5);
    for (draw, pulse) in [(boundary - 1, true), (boundary, false)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let mut expected = action_group(origins, "bodyVibratorOn00", true, true);
        append(&mut expected, "bodyVibratorOn00", &[]);
        append(&mut expected, "bodyVibrator00", &["10"]);
        append(&mut expected, "bodyVibrator01", &["20"]);
        append(&mut expected, "bodyVibrator00", &["10"]);
        if pulse {
            append(&mut expected, "bodyVibrator01", &["10"]);
        }
        append(&mut expected, "bodyVibratorOff00", &[]);

        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("bodyVibrator", &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), expected_rng.state());
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn body_vac_and_domohorn_sequences_consume_no_rng() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let mut rng = Rng::new(42);

    let mut vac = action_group(origins, "bodyVacHandle00", true, true);
    append(&mut vac, "bodyVacHandle00", &[]);
    append(&mut vac, "bodyVacHandleL00", &[]);
    vac.extend(walk_group(310.0, 30.0, true, false));
    vac.extend(action_group(origins, "bodyVac00", false, true));
    append(&mut vac, "bodyVac00", &[]);
    append(&mut vac, "bodyVac01", &[]);
    append(&mut vac, "bodyVac01", &[]);
    append(&mut vac, "bodyVac01", &[]);
    append(&mut vac, "bodyVac02", &[]);
    vac.extend(walk_group(310.0, 30.0, true, false));
    vac.extend(action_group(origins, "bodyVacReleaseP00", false, true));
    append(&mut vac, "bodyVacReleaseP00", &[]);
    append(&mut vac, "bodyVacRelease00", &[]);
    assert_eq!(tokens(&expand_script("bodyVac", &actor, &mut rng).unwrap()), vac);

    let mut domohorn = action_group(origins, "domohornHandle00", true, true);
    append(&mut domohorn, "domohornHandle00", &[]);
    append(&mut domohorn, "domohornHandleL00", &[]);
    domohorn.extend(walk_group(0.0, 200.0, true, true));
    append(&mut domohorn, "monkey", &["10"]);
    domohorn.extend(walk_group(250.0, 100.0, true, true));
    append(&mut domohorn, "monkey", &["5"]);
    domohorn.extend(action_group(origins, "domohornReleaseP00", true, true));
    append(&mut domohorn, "domohornReleaseP00", &[]);
    append(&mut domohorn, "domohornRelease00", &[]);
    assert_eq!(tokens(&expand_script("domohornWinkle", &actor, &mut rng).unwrap()), domohorn);
    assert_eq!(rng.state(), 42);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn teleporter_branch_depends_on_the_literal_seven_tenths_draw() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let boundary = first_draw_at_or_above(f32::from_bits(0x3f33_3333));
    for (draw, teleporter01) in [(boundary - 1, false), (boundary, true)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let mut expected = action_group(origins, "teleporterHandle00", true, true);
        append(&mut expected, "teleporterHandle00", &[]);
        append(&mut expected, "teleporterHandleL00", &[]);
        if teleporter01 {
            expected.extend(action_group(origins, "teleporter01", true, true));
            append(&mut expected, "teleporter01", &[]);
        } else {
            expected.extend(action_group(origins, "teleporter00", true, true));
            append(&mut expected, "teleporter00", &[]);
            expected.extend(action_group(origins, "teleporter00", true, true));
            append(&mut expected, "teleporter00", &[]);
            expected.extend(action_group(origins, "teleporter02", true, true));
            append(&mut expected, "teleporter02", &[]);
            append(&mut expected, "wait", &["5000t"]);
            append(&mut expected, "doorIn00", &[]);
        }
        expected.extend(action_group(origins, "teleporterReleaseP00", true, true));
        append(&mut expected, "teleporterReleaseP00", &[]);
        append(&mut expected, "teleporterRelease00", &[]);

        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("teleporter", &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), expected_rng.state());
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn senpuki_optional_pulse_depends_on_the_literal_half_draw() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let boundary = first_draw_at_or_above(0.5);
    for (draw, pulse) in [(boundary - 1, true), (boundary, false)] {
        let seed = seed_for_first_draw(draw);
        let mut expected_rng = Rng::new(seed);
        expected_rng.next_u15();
        let mut expected = action_group(origins, "senpukiOn00", true, true);
        append(&mut expected, "senpukiOn00", &[]);
        append(&mut expected, "senpuki00", &[]);
        if pulse {
            append(&mut expected, "senpuki01", &[]);
        }
        append(&mut expected, "senpukiOff00", &[]);

        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("senpuki", &actor, &mut rng).unwrap()), expected);
        assert_eq!(rng.state(), expected_rng.state());
    }
}

fn norm(draw: u16) -> f32 {
    f32::from(draw) * f32::from_bits(0x3800_0100)
}

fn numeric_pair(expected: &mut Vec<(String, Vec<String>)>, name: &str, x: f32, z: f32) {
    expected.push((name.to_string(), vec![float_token(x), float_token(z)]));
}

fn sleep_out_prefix() -> Vec<(String, Vec<String>)> {
    let mut expected = Vec::new();
    for name in ["sleepOut01", "sleepOut05", "sleepOut06", "sleepOut07", "sleepOutL07"] {
        append(&mut expected, name, &[]);
    }
    expected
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

#[test]
fn houchou_body_walks_to_two_destinations_between_monkey_sleeps() {
    let actor = actor(&[]);
    let seed = 1_791_478_514;
    let mut expected_rng = Rng::new(seed);
    let (x1, z1) = coordinate_target(true, &mut expected_rng);
    let (x2, z2) = coordinate_target(true, &mut expected_rng);
    let mut expected = sleep_out_prefix();
    expected.extend(walk_group(150.0, -150.0, true, false));
    expected.extend(walk_group(150.0, -400.0, false, false));
    append(&mut expected, "houchouHandle00", &[]);
    expected.extend(walk_group(150.0, -150.0, false, false));
    expected.extend(walk_group(x1, z1, false, true));
    append(&mut expected, "monkeySleep00", &["10000t"]);
    expected.extend(walk_group(x2, z2, true, true));
    append(&mut expected, "monkeySleep00", &["10000t"]);
    expected.extend(walk_group(150.0, -150.0, false, false));
    expected.extend(walk_group(150.0, -400.0, false, false));
    append(&mut expected, "houchouRelease00", &[]);
    expected.extend(walk_group(150.0, -150.0, false, false));
    let mut rng = Rng::new(seed);
    assert_eq!(tokens(&expand_script("houchou", &actor, &mut rng).unwrap()), expected);
    assert_eq!(rng.state(), expected_rng.state());
}

fn reizouko_expected(origins: &[ActionOrigin<'_>], key: &str, v: f32) -> Vec<(String, Vec<String>)> {
    let ice_cream = key == "iceCream";
    let mut expected = action_group(origins, "reizoukoOn00", true, true);
    append(&mut expected, "reizoukoOn00", &[]);
    append(&mut expected, if ice_cream { "iceCreamHandle00" } else { "milkHandle00" }, &[]);
    append(&mut expected, "reizoukoOn01", &[]);
    expected.extend(walk_group(-100.0, 100.0, true, false));
    expected.extend(action_group(origins, "eatDown00", false, true));
    append(&mut expected, "eatDown00", &[]);
    if ice_cream {
        append(&mut expected, "iceCream00", &[]);
        append(&mut expected, "iceCream02", &[]);
        append(&mut expected, "iceCream02", &[]);
        append(&mut expected, "wait", &["3000t"]);
        append(&mut expected, "iceCream02", &[]);
        if v < f32::from_bits(0x3e99_999a) {
            append(&mut expected, "iceCream02", &[]);
        }
        append(&mut expected, "iceCreamRelease00", &[]);
        append(&mut expected, "wait", &["3000t"]);
        append(&mut expected, "eaten", &["iceCream"]);
        append(&mut expected, "eatUp01", &[]);
    } else {
        append(&mut expected, "milk00", &[]);
        append(&mut expected, "milk01", &[]);
        append(&mut expected, "milk01", &[]);
        if v >= f32::from_bits(0x3f00_0000) {
            append(&mut expected, "milk02", &[]);
        } else {
            append(&mut expected, "wait", &["2000t"]);
            append(&mut expected, "milk01", &[]);
        }
        append(&mut expected, "eatUp00", &[]);
        append(&mut expected, "eaten", &["milk"]);
        append(&mut expected, "milkRelease00", &[]);
    }
    expected.extend(walk_group(-100.0, 100.0, true, true));
    expected
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn ice_cream_and_milk_follow_their_literal_draws() {
    let origins = source_action_origins();
    let actor = actor(origins);
    for (key, threshold) in [("iceCream", 0.3f32), ("milk", 0.5f32)] {
        let boundary = first_draw_at_or_above(threshold);
        for draw in [boundary - 1, boundary] {
            let seed = seed_for_first_draw(draw);
            let mut expected_rng = Rng::new(seed);
            expected_rng.next_u15();
            let mut rng = Rng::new(seed);
            assert_eq!(
                tokens(&expand_script(key, &actor, &mut rng).unwrap()),
                reizouko_expected(origins, key, norm(draw))
            );
            assert_eq!(rng.state(), expected_rng.state());
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn otama_three_literal_draws_select_its_variants() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let seed = 2_856_187_457;
    let mut expected_rng = Rng::new(seed);
    let draws: [u16; 3] = std::array::from_fn(|_| expected_rng.next_u15());
    let variant = |draw: u16, threshold: f32| if norm(draw) >= threshold { "otama01" } else { "otama00" };
    let mut expected = walk_group(150.0, -150.0, true, false);
    expected.extend(walk_group(150.0, -400.0, false, false));
    append(&mut expected, "otamaHandle00", &[]);
    append(&mut expected, "flypanBHandle00", &[]);
    expected.extend(walk_group(150.0, -150.0, false, false));
    expected.extend(action_group(origins, "doorOut00", false, true));
    append(&mut expected, "doorOut00", &[]);
    append(&mut expected, "roomOut", &["out"]);
    append(&mut expected, "doorIn00", &[]);
    append(&mut expected, "roomOut", &["out2"]);
    append(&mut expected, "roomOut", &["in"]);
    append(&mut expected, variant(draws[0], 0.5), &[]);
    append(&mut expected, variant(draws[1], 0.5), &[]);
    append(&mut expected, "wait", &["3000t"]);
    append(&mut expected, variant(draws[2], 0.2), &[]);
    append(&mut expected, "wait", &["5000t"]);
    append(&mut expected, "roomOut", &["out"]);
    append(&mut expected, "doorOut00", &[]);
    append(&mut expected, "roomOut", &["in"]);
    append(&mut expected, "doorIn00", &[]);
    expected.extend(walk_group(150.0, -150.0, true, false));
    expected.extend(walk_group(150.0, -400.0, false, false));
    append(&mut expected, "flypanBRelease00", &[]);
    append(&mut expected, "otamaRelease00", &[]);
    expected.extend(walk_group(150.0, -150.0, false, true));
    let mut rng = Rng::new(seed);
    assert_eq!(tokens(&expand_script("otama", &actor, &mut rng).unwrap()), expected);
    assert_eq!(rng.state(), expected_rng.state());
}

fn segway_expected(origins: &[ActionOrigin<'_>], v: f32, second: Option<f32>) -> Vec<(String, Vec<String>)> {
    let mut expected = Vec::new();
    if v >= f32::from_bits(0x3f66_6666) {
        expected.extend(action_group(origins, "segwayOn01", true, true));
        append(&mut expected, "segwayOn01", &[]);
        append(&mut expected, "segwayOnL01", &[]);
        append(&mut expected, "blend", &["0.000000", "20.000000"]);
        numeric_pair(&mut expected, "segway05", 0.0, 200.0);
        append(&mut expected, "segway06", &[]);
        append(&mut expected, "blend", &["0.000000", "20.000000"]);
        numeric_pair(&mut expected, "segway05", 350.0, 250.0);
        append(&mut expected, "blend", &["0.000000", "10.000000"]);
        append(&mut expected, "segwayOff03", &[]);
    } else {
        expected.extend(action_group(origins, "segwayOn00", true, true));
        append(&mut expected, "segwayOn00", &[]);
        append(&mut expected, "segwayOnL00", &[]);
        append(&mut expected, "segwayOnLL00", &[]);
        append(&mut expected, "blend", &["0.000000", "30.000000"]);
        if second.unwrap() >= f32::from_bits(0x3f33_3333) {
            numeric_pair(&mut expected, "segway01", 0.0, 200.0);
            append(&mut expected, "segway04", &[]);
        } else {
            numeric_pair(&mut expected, "segway02", -200.0, 200.0);
            append(&mut expected, "blend", &["0.000000", "30.000000"]);
            numeric_pair(&mut expected, "segway01", 250.0, 200.0);
            append(&mut expected, "blend", &["0.000000", "30.000000"]);
            numeric_pair(&mut expected, "segway02", -200.0, 200.0);
            append(&mut expected, "blend", &["0.000000", "30.000000"]);
            numeric_pair(&mut expected, "segway01", 170.0, 200.0);
            append(&mut expected, "blend", &["0.000000", "15.000000"]);
            numeric_pair(&mut expected, "segway02", 170.0, -400.0);
            append(&mut expected, "blend", &["0.000000", "30.000000"]);
            numeric_pair(&mut expected, "segway03", 170.0, 200.0);
            append(&mut expected, "blend", &["0.000000", "15.000000"]);
            numeric_pair(&mut expected, "segway01", -200.0, 200.0);
            append(&mut expected, "blend", &["0.000000", "30.000000"]);
            numeric_pair(&mut expected, "segway03", 250.0, 200.0);
            append(&mut expected, "blend", &["0.000000", "30.000000"]);
            numeric_pair(&mut expected, "segway01", 0.0, 200.0);
        }
    }
    append(&mut expected, "segway00", &["2000t"]);
    append(&mut expected, "blend", &["0.000000", "30.000000"]);
    let origin = origins.iter().find(|entry| entry.action_name == "segwayOffPP02").unwrap().stored_origin;
    numeric_pair(&mut expected, "segway01", origin[0], origin[2]);
    append(&mut expected, "blend", &["0.000000", "10.000000"]);
    append(&mut expected, "segwayOffPP02", &[]);
    append(&mut expected, "segwayOffP02", &[]);
    append(&mut expected, "segwayOff02", &[]);
    expected
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn segway_first_draw_selects_on01_or_on00_and_second_draw_the_on00_leg() {
    let origins = source_action_origins();
    let actor = actor(origins);
    let boundary_0_9 = first_draw_at_or_above(f32::from_bits(0x3f66_6666));
    let boundary_0_7 = first_draw_at_or_above(f32::from_bits(0x3f33_3333));
    for seed in [
        seed_for_first_draw(boundary_0_9 - 1),
        seed_for_first_draw(boundary_0_9),
        seed_for_draw_at(1, boundary_0_7 - 1),
        seed_for_draw_at(1, boundary_0_7),
    ] {
        let mut expected_rng = Rng::new(seed);
        let v = norm(expected_rng.next_u15());
        let second = if v < f32::from_bits(0x3f66_6666) { Some(norm(expected_rng.next_u15())) } else { None };
        let mut rng = Rng::new(seed);
        assert_eq!(tokens(&expand_script("segway", &actor, &mut rng).unwrap()), segway_expected(origins, v, second));
        assert_eq!(rng.state(), expected_rng.state());
    }
}
