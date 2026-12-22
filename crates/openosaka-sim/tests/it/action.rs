//! Script expansion of the actor's actions: commands and random draws on synthetic action origins.
mod draws;
mod faces;
mod gadgets;
mod home;
mod kitchen;
mod rules;
mod sleep;

use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, Command, expand_script};
use openosaka_sim::choice::{Facts, pick};
use openosaka_sim::supplier::{History, Needs};
use std::sync::LazyLock;

// The script tests need action names and distinct origins, not imported animation data.
fn source_action_origins() -> &'static [ActionOrigin<'static>] {
    static ORIGINS: LazyLock<Vec<ActionOrigin<'static>>> = LazyLock::new(load_action_origins);
    &ORIGINS
}

fn load_action_origins() -> Vec<ActionOrigin<'static>> {
    [
        "sleepIn",
        "chairDown00",
        "chairRideOn00",
        "roll00",
        "congaOn00",
        "tvDown00",
        "doorOut00",
        "kotatsuIn00",
        "punchingBagP03",
        "punchingBag04",
        "bodyBladeHandleP01",
        "bodyBladeReleaseP00",
        "lightSaberHandle00",
        "lightSaberReleaseP00",
        "bodyVibratorOn00",
        "bodyVacHandle00",
        "bodyVac00",
        "bodyVacReleaseP00",
        "domohornHandle00",
        "domohornReleaseP00",
        "teleporterHandle00",
        "teleporter00",
        "teleporter01",
        "teleporter02",
        "teleporterReleaseP00",
        "senpukiOn00",
        "sleepInSleep00",
        "osageChiyoOff00",
        "reizoukoOn00",
        "eatDown00",
        "segwayOn01",
        "segwayOn00",
        "segwayOffPP02",
    ]
    .into_iter()
    .enumerate()
    .map(|(index, action_name)| ActionOrigin {
        action_name,
        stored_origin: [index as f32 * 10.0, 0.0, index as f32 * -5.0],
        clip_period: None,
    })
    .collect()
}

fn float_token(value: f32) -> String {
    format!("{:.6}", f64::from(value))
}

fn target_walk_prefix(action_name: &str, origins: &[ActionOrigin<'_>]) -> Vec<(String, Vec<String>)> {
    action_group(origins, action_name, true, true)
}

/// An awake actor at rest with the kotatsu active.
fn actor<'a>(action_origins: &'a [ActionOrigin<'a>]) -> Actor<'a> {
    static NO_HISTORY: LazyLock<History> = LazyLock::new(History::default);
    let mut facts = Facts::at_rest(&NO_HISTORY);
    facts.active = &|key| key == "kotatsu";
    Actor { facts, rules: crate::support::rules(), action_origins }
}

/// `actor` with the facts `change` sets.
fn with<'a>(mut actor: Actor<'a>, change: impl FnOnce(&mut Facts<'a>)) -> Actor<'a> {
    change(&mut actor.facts);
    actor
}

fn kotatsu_active(actor: &Actor<'_>) -> bool {
    (actor.facts.active)("kotatsu")
}

/// The facts the fallback choice reads for `setup`: its latest history entry and its sleepiness; the rest is at rest.
fn facts<'a>(setup: &Actor<'_>, history: &'a History, sleepiness: f32) -> Facts<'a> {
    Facts {
        layers: setup.facts.layers,
        sleeping: setup.facts.sleeping,
        in_nightwear: setup.facts.in_nightwear,
        needs: Needs { sleepiness, ..Needs::default() },
        ..Facts::at_rest(history)
    }
}

/// One pick of the built-in fallback choice (`0044b970`) for `setup` whose latest history entry is `latest`.
fn fallback(setup: &Actor<'_>, latest: Option<&'static str>, sleepiness: f32, rng: &mut Rng) -> &'static str {
    let mut history = History::default();
    if let Some(key) = latest {
        history.append(key);
    }
    let rules = crate::support::rules();
    pick(rules, rules.fallback(), &facts(setup, &history, sleepiness), rng).expect("the fallback choice runs")
}

fn expected_walk_prefix(x: f32, z: f32) -> Vec<(String, Vec<String>)> {
    walk_group(x, z, true, true)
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
    (0..=32767).find(|draw| norm(*draw) >= threshold).unwrap()
}

fn tokens(commands: &[Command]) -> Vec<(String, Vec<String>)> {
    commands.iter().map(|c| (c.name.to_string(), c.params.iter().map(ToString::to_string).collect())).collect()
}

type ExpectedCommands = Vec<(String, Vec<String>)>;

struct Case<'a> {
    key: &'a str,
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

pub(crate) fn norm(draw: u16) -> f32 {
    f32::from(draw) * 0.00003051851
}

/// The first seed whose first `N` draws, as fractions of one, satisfy `holds`.
fn seed_where<const N: usize>(holds: impl Fn([f32; N]) -> bool) -> u32 {
    (0..1 << 24)
        .find(|&seed| {
            let mut rng = Rng::new(seed);
            holds(std::array::from_fn(|_| norm(rng.next_u15())))
        })
        .expect("a seed satisfies the predicate")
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
