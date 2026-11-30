//! Script expansion of the actor's actions: commands and random draws on synthetic action origins.
mod draws;
mod faces;
mod gadgets;
mod home;
mod kitchen;
mod sleep;

use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, Command, expand_script};
use std::sync::LazyLock;

// The script tests need action names and distinct origins, not imported animation data.
fn source_action_origins() -> &'static [ActionOrigin<'static>] {
    static ORIGINS: LazyLock<Vec<ActionOrigin<'static>>> = LazyLock::new(load_action_origins);
    &ORIGINS
}

fn load_action_origins() -> Vec<ActionOrigin<'static>> {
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
    .enumerate()
    .map(|(index, (action_name, _, _))| ActionOrigin {
        action_name,
        stored_origin: [index as f32 * 10.0, 0.0, index as f32 * -5.0],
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
    Actor {
        sleeping: false,
        sleepiness: 0.0,
        in_nightwear: false,
        latest_history: None,
        kotatsu_active: true,
        hidden_content: false,
        action_origins,
    }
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

fn tokens(commands: &[Command]) -> Vec<(String, Vec<String>)> {
    commands.iter().map(|c| (c.name.to_string(), c.params.iter().map(ToString::to_string).collect())).collect()
}

type ExpectedCommands = Vec<(String, Vec<String>)>;

struct Case<'a> {
    key: &'static str,
    setup: Actor<'a>,
    seed: u32,
    expected: ExpectedCommands,
    expected_rng: u32,
}

fn check(case: &Case<'_>) {
    let mut rng = Rng::new(case.seed);
    let commands = expand_script(case.key, &case.setup, &mut rng)
        .unwrap_or_else(|error| panic!("{} seed {}: {error}", case.key, case.seed));
    assert_eq!(tokens(&commands), case.expected, "{} seed {} commands", case.key, case.seed);
    assert_eq!(rng.state(), case.expected_rng, "{} seed {} RNG", case.key, case.seed);
}

#[test]
fn action_expansions_follow_their_cases() {
    let origins = source_action_origins();
    for case in [
        draws::cases(origins),
        gadgets::cases(origins),
        home::cases(origins),
        kitchen::cases(origins),
        sleep::cases(origins),
    ]
    .into_iter()
    .flatten()
    {
        check(&case);
    }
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

fn norm(draw: u16) -> f32 {
    f32::from(draw) * f32::from_bits(0x3800_0100)
}

/// The first seed whose first `N` draws, as fractions of one, satisfy `holds`.
fn seed_where<const N: usize>(holds: impl Fn([f32; N]) -> bool) -> u32 {
    (0..)
        .find(|&seed| {
            let mut rng = Rng::new(seed);
            holds(std::array::from_fn(|_| norm(rng.next_u15())))
        })
        .unwrap()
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
