//! The gadgets of the shop: the punching bag, the body blade, the light saber, the vibrator belt, the body vac, the
//! domohorn, the teleporter, the fan and the segway.
use super::{
    action_group, actor, append, expected_walk_prefix, first_draw_at_or_above, norm, numeric_pair, seed_for_draw_at,
    seed_for_first_draw, source_action_origins, target_walk_prefix, tokens, walk_group,
};
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, expand_script};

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
