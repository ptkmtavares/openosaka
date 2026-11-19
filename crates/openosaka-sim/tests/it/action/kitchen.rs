//! The kitchen: the cooking body, the refrigerator (ice cream and milk) and the pan.
use super::{
    Case, action_group, actor, append, first_draw_at_or_above, norm, seed_for_first_draw, sleep_out_prefix, walk_group,
};
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, coordinate_target};

fn houchou<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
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
    vec![Case { key: "houchou", setup: actor(origins), seed, expected, expected_rng: expected_rng.state() }]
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

fn ice_cream_and_milk<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    let mut cases = Vec::new();
    for (key, threshold) in [("iceCream", 0.3f32), ("milk", 0.5f32)] {
        let boundary = first_draw_at_or_above(threshold);
        for draw in [boundary - 1, boundary] {
            let seed = seed_for_first_draw(draw);
            let mut expected_rng = Rng::new(seed);
            expected_rng.next_u15();
            cases.push(Case {
                key,
                setup: actor(origins),
                seed,
                expected: reizouko_expected(origins, key, norm(draw)),
                expected_rng: expected_rng.state(),
            });
        }
    }
    cases
}

fn otama<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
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
    vec![Case { key: "otama", setup: actor(origins), seed, expected, expected_rng: expected_rng.state() }]
}

pub(super) fn cases<'a>(origins: &'a [ActionOrigin<'a>]) -> Vec<Case<'a>> {
    [houchou(origins), ice_cream_and_milk(origins), otama(origins)].into_iter().flatten().collect()
}
