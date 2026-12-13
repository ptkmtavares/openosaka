//! Contacts with the room: the bed, the kotatsu, the TV floor and the arms do not swallow the dress or the hair, and nothing
//! shakes in a held pose.

use openosaka_core::math::{dot, length};

use super::{
    Command, REFERENCE, SEED, Session, SessionConfig, SessionError, Tick, Timing, Vec3, clip, content, dress_vertices,
    options, run, walk,
};

/// The second difference of a tracked point's position (units per update squared) over `window`, for each of the `count`
/// points `at` reads from a tick: the 99.9th percentile of all of them and the longest run of consecutive updates in which
/// a point's acceleration turned against the one before it (a zigzag; a push and its rebound are a run of one or two).
fn jitter(
    ticks: &[Tick],
    window: std::ops::Range<usize>,
    count: usize,
    at: impl Fn(&Tick, usize) -> Vec3,
) -> (f32, usize) {
    let mut acceleration = Vec::new();
    let mut longest = 0;
    for point in 0..count {
        let (mut before, mut run) = (None::<Vec3>, 0);
        for t in window.start + 2..window.end {
            let (a, b, c) = (at(&ticks[t], point), at(&ticks[t - 1], point), at(&ticks[t - 2], point));
            let now = [a[0] - 2.0 * b[0] + c[0], a[1] - 2.0 * b[1] + c[1], a[2] - 2.0 * b[2] + c[2]];
            acceleration.push(length(now));
            let flipped = before.is_some_and(|previous| {
                dot(now, previous) < 0.0 && length(now) > ZIGZAG_FLOOR && length(previous) > ZIGZAG_FLOOR
            });
            run = if flipped { run + 1 } else { 0 };
            longest = longest.max(run);
            before = Some(now);
        }
    }
    acceleration.sort_by(f32::total_cmp);
    (acceleration[acceleration.len() * 999 / 1000], longest)
}

/// [`jitter`] of the first garment's drawn vertices.
fn dress_jitter(ticks: &[Tick], window: std::ops::Range<usize>) -> (f32, usize) {
    jitter(ticks, window.clone(), ticks[window.start].dress.len(), |tick, vertex| tick.dress[vertex])
}

/// [`jitter`] of the hair's guides.
fn hair_jitter(ticks: &[Tick], window: std::ops::Range<usize>) -> (f32, usize) {
    jitter(ticks, window.clone(), ticks[window.start].guides.len(), |tick, guide| tick.guides[guide])
}

/// Accelerations below this (units per update squared) are the solver at rest, not a zigzag.
const ZIGZAG_FLOOR: f32 = 0.02;
/// A squeezed contact (the body inside the floor, a mattress, a seat) must not shake: second difference
/// at the 99.9th percentile and the longest zigzag.
const JITTER_LIMIT: f32 = 0.1;
const ZIGZAG_LIMIT: usize = 2;
/// Deepest a garment point may be inside the room (units) in any pose.
const ENVIRONMENT_LIMIT: f32 = 0.2;

/// Updates at the end of an action the held pose is no longer held.
const HELD_TAIL: usize = 10;

/// Where a scenario's quiet windows are, and what its gates saw.
struct Scenario {
    name: &'static str,
    ticks: Vec<Tick>,
    /// Quiet windows start at this update or later (the natural TV run has no dress vertices before she sits).
    not_before: usize,
}

impl Scenario {
    /// The ticks of the longest stretch whose action is `action`, without its first `skip` updates and its last
    /// `HELD_TAIL` (the body is already leaving the pose: a getting-up kicks the skirt, which is motion, not shaking).
    fn quiet(&self, action: &str, skip: usize) -> std::ops::Range<usize> {
        let (mut best, mut start) = ((0, 0), None::<usize>);
        for (index, tick) in
            self.ticks.iter().chain(std::iter::once(&Tick { action: None, ..self.ticks[0].clone() })).enumerate()
        {
            if tick.action.as_deref() == Some(action) && index >= self.not_before {
                start.get_or_insert(index);
            } else if let Some(begin) = start.take()
                && index - begin > best.1 - best.0
            {
                best = (begin, index);
            }
        }
        best.0 + skip..best.1.saturating_sub(HELD_TAIL)
    }

    fn gate(&self, windows: &[(&str, usize)]) {
        let worst = |pick: fn(&Tick) -> f32| self.ticks.iter().map(pick).fold(0.0, f32::max);
        let dress = worst(|tick| {
            tick.cloth.iter().filter_map(|piece| piece.penetration).map(|p| p.environment).fold(0.0, f32::max)
        });
        let hair = worst(|tick| tick.hair.environment);
        println!("{}: environment depth dress {dress:.3} hair {hair:.3}", self.name);
        let intruded = self.ticks.last().map_or(0, |tick| tick.intruded);
        println!("{}: body pushes into a room volume: {intruded}", self.name);
        assert_eq!(intruded, 0, "{}: a body contact pushed {intruded} dress or hair points into the room", self.name);
        assert!(dress <= ENVIRONMENT_LIMIT, "{}: the dress is {dress:.2} u inside the room", self.name);
        assert!(hair <= ENVIRONMENT_LIMIT, "{}: the hair is {hair:.2} u inside the room", self.name);
        for &(action, skip) in windows {
            let window = self.quiet(action, skip);
            assert!(window.len() > 60, "{}: no quiet {action} window ({window:?})", self.name);
            let (p999, zigzag) = hair_jitter(&self.ticks, window.clone());
            println!("{}: {action} hair: acceleration p99.9 {p999:.3}, zigzag {zigzag}", self.name);
            assert!(p999 <= JITTER_LIMIT, "{}: {action} the hair shakes: {p999:.3} u per update squared", self.name);
            assert!(zigzag <= ZIGZAG_LIMIT, "{}: {action} the hair zigzags for {zigzag} updates", self.name);
            let (p999, zigzag) = dress_jitter(&self.ticks, window.clone());
            println!("{}: {action} {window:?}: acceleration p99.9 {p999:.3}, zigzag {zigzag}", self.name);
            assert!(p999 <= JITTER_LIMIT, "{}: {action} shakes: {p999:.3} u per update squared", self.name);
            assert!(zigzag <= ZIGZAG_LIMIT, "{}: {action} zigzags for {zigzag} updates", self.name);
        }
    }
}

fn scenario(name: &'static str, setup: &[Command], script: &[Command], ticks: u32) -> Scenario {
    Scenario { name, ticks: run(true, setup, script, ticks, true), not_before: 0 }
}

/// A dress point is never farther than this from the surface of the body (units): the reference run
/// (walking, washing, standing) reaches 22 with the swinging skirt, a skirt lying flat beside the hips on the mattress 40.8.
const STRAY_LIMIT: f32 = 25.0;
/// While she lies a dress point is held within `DRESS_SILHOUETTE` (10 u) of the body by the tether: a little more for the
/// point's own thickness and the updates it takes to be brought back. Derived from that constant, not measured.
const LYING_STRAY_LIMIT: f32 = 12.0;

/// The largest distance any point of the first garment is from the body silhouette over `window`.
fn stray_over(ticks: &[Tick], window: std::ops::Range<usize>) -> f32 {
    ticks[window]
        .iter()
        .flat_map(|tick| tick.cloth.first().and_then(|piece| piece.penetration))
        .map(|found| found.stray)
        .fold(0.0, f32::max)
}

/// The skirt of a lying girl falls onto the mattress beside her hips: a thin strip of dress on the blanket where the original
/// has the skirt sunk into the bed. It stays by the body instead (measured: the farthest point from the body surface).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_dress_of_a_lying_girl_stays_beside_her_body() {
    let bed = bed_scenario();
    let lying = bed.quiet("sleep", 120);
    assert!(lying.len() > 60, "no lying window: {lying:?}");
    let stray = stray_over(&bed.ticks, lying);
    println!("bed: the dress strays {stray:.1} u from the body while she lies");
    assert!(stray <= LYING_STRAY_LIMIT, "a strip of dress lies {stray:.1} u from the body");
    let reference = &REFERENCE.1;
    let standing = stray_over(reference, 0..reference.len());
    println!("reference run: the dress strays {standing:.1} u at most");
    assert!(standing <= STRAY_LIMIT, "the dress strays {standing:.1} u in the reference run");
}

/// Least share of its reach the dress of a girl on her stomach keeps while she waits there (derived: the reach of a skirt
/// spread over her hips and legs moves by a few units as it settles, where one that telescoped into its waist ring and dropped
/// through her kept two thirds).
const PRONE_REACH_KEPT: f32 = 0.85;

/// She rolls onto her stomach and waits as the roll script has her (`roll01`, then a wait): the skirt stays spread over her
/// instead of sliding off her hips and dropping through her to the floor.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_dress_of_a_girl_on_her_stomach_stays_spread_over_her() {
    let force = |action: &str, params: &[&str]| Command::ForceAction {
        action: action.into(),
        params: params.iter().map(|&token| token.into()).collect(),
        timing: Timing::Next,
    };
    let script = [clip("roll00", 2000), force("roll01", &[]), force("wait", &["15000t"])];
    let prone = Scenario { name: "prone", ticks: run(true, &[], &script, 1300, false), not_before: 0 };
    let waiting = prone.quiet("wait", 0);
    assert!(waiting.len() > 300, "no waiting window: {waiting:?}");
    let reach = |tick: &Tick| tick.cloth.first().map_or(0.0, |piece| piece.reach);
    let (first, least) =
        (reach(&prone.ticks[waiting.start]), prone.ticks[waiting].iter().map(reach).fold(f32::MAX, f32::min));
    println!("prone: the dress reaches {first:.1} u when she starts waiting, {least:.1} u at the least after");
    assert!(
        least >= PRONE_REACH_KEPT * first,
        "the dress shrinks from {first:.1} to {least:.1} u while she lies on her stomach"
    );
}

/// Held poses against the bed, kotatsu and TV floor keep the hair and dress outside the room without shaking.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn held_room_contacts_do_not_swallow_or_shake_the_dress_and_hair() {
    type Case = (fn() -> Scenario, &'static str, usize);
    const CASES: &[Case] =
        &[(bed_scenario, "sleep", 120), (kotatsu_scenario, "kotatsu04", 250), (tv_scenario, "wait", 120)];
    for &(make, action, skip) in CASES {
        make().gate(&[(action, skip)]);
    }
}

/// The forced bed run: she lies down, sleeps and gets up.
fn bed_scenario() -> Scenario {
    let script =
        [clip("stand", 600), clip("sleepIn", 4000), clip("sleep", 12000), clip("sleepOut", 4000), clip("stand", 3000)];
    scenario("bed", &[], &script, 1500 + 1200)
}

/// The forced kotatsu run: the item, the walk, in, three clips, out.
fn kotatsu_scenario() -> Scenario {
    let setup = [Command::GrantItem("kotatsu".into())];
    let script = [
        walk(-100.0, 100.0),
        clip("kotatsuIn00", 3000),
        clip("kotatsu03", 2000),
        clip("kotatsu04", 6000),
        clip("kotatsu05", 2000),
        clip("kotatsuOut00", 3000),
        clip("stand", 600),
    ];
    scenario("kotatsu", &setup, &script, 1800)
}

/// Washing her hands: the arms come up to her head, the hair stays out of them (to the capsule fit).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_hair_stays_out_of_the_arms_while_she_washes_her_hands() {
    let script = [
        clip("stand", 1500),
        clip("washHands01", 4000),
        clip("hechyo01", 4000),
        clip("teijin00", 4000),
        clip("stand", 1000),
    ];
    let seen = scenario("wash", &[], &script, 800).ticks;
    let deepest = seen.iter().map(|tick| tick.hair.body).fold(0.0, f32::max);
    println!("wash: hair deepest in a body shape {deepest:.2}");
    assert!(deepest <= BODY_LIMIT, "the hair is {deepest:.2} u inside the arms or the torso");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_right_lock_keeps_its_length_and_hangs_down_after_she_sits_up_in_bed() {
    let clips = ["sleep01", "sleepUp00"].map(|action| Command::ForceAction {
        action: action.into(),
        params: Vec::new(),
        timing: Timing::Next,
    });
    let seen = run(true, &[], &clips, 540, false);
    let right_link = |tick: &Tick| {
        let [joint, tip] = [tick.guides[2], tick.guides[3]];
        length(core::array::from_fn(|axis| tip[axis] - joint[axis]))
    };
    // Use the free strand before the clips start as the length reference, with allowance for contact.
    let rest = right_link(&seen[0]);
    let peak = seen.iter().map(right_link).fold(0.0, f32::max);
    assert!(peak <= 1.35 * rest, "the right lock stretched to {peak:.2} from {rest:.2}");
    let after = seen.last().expect("the clips ran").guides;
    assert!(after[3][1] < after[2][1], "the right lock points up: {:?} to {:?}", after[2], after[3]);
}

/// Deepest the hair may be inside a body shape (units): the capsules are a fit to the skin, not the skin, and the
/// pinned roots sit inside the arm in some clips.
const BODY_LIMIT: f32 = 2.1;

/// Updates of natural play the TV run lasts.
const TV_TICKS: u32 = 11000;

/// The natural run of seed 7 until she has sat at the TV (the dress is read once she sits).
fn tv_scenario() -> Scenario {
    let natural = {
        let mut config = SessionConfig::new(SEED);
        config.visual = options(true);
        Session::with(content(), &config, |session: &mut Session<'_>| -> Result<Vec<Tick>, SessionError> {
            let mut seen = Vec::new();
            for _ in 0..TV_TICKS {
                session.step(1)?;
                let state = session.state();
                let physics = session.physics();
                let points = physics.cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
                let sitting = seen.iter().any(|tick: &Tick| tick.action.as_deref() == Some("tvDown00"));
                let dress = if sitting { dress_vertices(session, points)? } else { vec![[0.0; 3]; points] };
                seen.push(Tick {
                    action: state.action,
                    guides: physics.hair.guides.expect("head"),
                    roots: physics.hair.roots.expect("head"),
                    hair: physics.hair.penetration.unwrap_or_default(),
                    dress,
                    cloth: physics.cloth,
                    pose_digest: state.pose_digest,
                    intruded: physics.secondary.map_or(0, |stats| stats.intruded),
                });
            }
            Ok(seen)
        })
        .expect("the session runs")
    };
    let sat = natural.iter().position(|tick| tick.action.as_deref() == Some("tvDown00"));
    let sat = sat.unwrap_or_else(|| panic!("seed {SEED} never sat at the TV in {TV_TICKS} updates"));
    Scenario { name: "tv", ticks: natural, not_before: sat }
}
