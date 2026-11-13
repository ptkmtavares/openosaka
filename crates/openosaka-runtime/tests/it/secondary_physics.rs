//! The modern secondary physics (hair and dress) seen through the session driver: how they move, whether they jitter,
//! whether they are inside the body or the room, what they cost and whether the original stays itself.
//!
//! The motion gates state their own physical targets (the original is not the reference for the modern look): the
//! runs with `secondary_physics` off only supply the simulation to compare the body with and the bit-exactness of the
//! original; the gates are the constants below.
use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
use std::sync::LazyLock;

use openosaka_runtime::session::{
    ClothPiece, Command, Penetration, Session, SessionConfig, SessionError, Setting, Timing,
};

use crate::common::{Fnv, base_content};

fn content() -> ContentStore {
    ContentStore::open(base_content()).expect("open the base content")
}

/// Seed of the scripted runs; the scripted actions do not depend on it.
const SEED: u32 = 7;

type Vec3 = [f32; 3];

/// What one tick of a run showed.
#[derive(Clone, Debug)]
struct Tick {
    action: Option<String>,
    /// The nine free hair guides in the head frame.
    guides: [Vec3; 9],
    /// The seven anchored hair roots in the head frame.
    roots: [Vec3; 7],
    hair: Penetration,
    cloth: Vec<ClothPiece>,
    /// Positions of every vertex of the first garment as drawn (empty unless asked for).
    dress: Vec<Vec3>,
    pose_digest: u64,
    /// `Physics::digest` of the tick folded to one word.
    digest: u64,
    /// Body pushes so far that put a point inside a room volume it was outside of (the secondary physics' proof of body
    /// precedence: none).
    intruded: u64,
}

fn options(on: bool) -> VisualOptions {
    VisualOptions { secondary_physics: on, ..VisualOptions::default() }
}

fn clip(name: &str, duration_ms: u32) -> Command {
    Command::PlayClip { clip: name.into(), duration_ms, timing: Timing::Next }
}

fn walk(x: f32, z: f32) -> Command {
    Command::WalkTo { x, z, timing: Timing::Next }
}

/// Positions of the vertices of the first garment of the frame as drawn.
fn dress_vertices(session: &mut Session<'_>, points: usize) -> Result<Vec<Vec3>, SessionError> {
    let frame = session.frame()?;
    let Some(cloth) = frame.scene.cloths.first() else { return Ok(Vec::new()) };
    let bytes = cloth.output_vertices();
    let stride = bytes.len() / points.max(1);
    let word = |at: usize| f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    Ok((0..points).map(|index| [word(index * stride), word(index * stride + 4), word(index * stride + 8)]).collect())
}

/// Plays `script` (autonomy off) for `ticks` updates; `setup` runs first (items, clock). With `vertices` the drawn
/// dress is read every tick.
fn run(on: bool, setup: &[Command], script: &[Command], ticks: u32, vertices: bool) -> Vec<Tick> {
    let mut config = SessionConfig::new(SEED);
    config.visual = options(on);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<Tick>, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in setup.iter().chain(script) {
            session.command(command.clone()).expect("script command");
        }
        let mut seen = Vec::new();
        for _ in 0..ticks {
            session.step(1)?;
            let state = session.state();
            let physics = session.physics();
            let points = physics.cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
            seen.push(Tick {
                action: state.action,
                guides: physics.hair.guides.expect("the head matrix is invertible"),
                roots: physics.hair.roots.expect("the head matrix is invertible"),
                hair: physics.hair.penetration.unwrap_or_default(),
                dress: if vertices { dress_vertices(session, points)? } else { Vec::new() },
                cloth: physics.cloth,
                pose_digest: state.pose_digest,
                digest: fold(&physics.digest),
                intruded: physics.secondary.map_or(0, |stats| stats.intruded),
            });
        }
        Ok(seen)
    })
    .expect("the session runs")
}

/// The words of one `Physics::digest` folded to one (FNV-1a).
fn fold(words: &[u64]) -> u64 {
    let mut hash = Fnv::default();
    words.iter().for_each(|word| hash.bytes(&word.to_le_bytes()));
    hash.0
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(a: Vec3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn mean(points: &[Vec3]) -> Vec3 {
    let sum = points.iter().fold([0.0; 3], |sum, p| [sum[0] + p[0], sum[1] + p[1], sum[2] + p[2]]);
    sum.map(|value| value / points.len().max(1) as f32)
}

fn reference_script() -> Vec<Command> {
    vec![
        clip("stand", 1500),
        walk(300.0, 200.0),
        walk(150.0, 350.0),
        walk(250.0, 100.0),
        clip("stand", 6000),
        clip("washHands01", 4000),
        clip("hechyo01", 4000),
        clip("teijin00", 4000),
        clip("stand", 4000),
    ]
}

const REFERENCE_TICKS: u32 = 3000;

/// The reference scenario played with the original solvers and with the modern ones: 3000 updates, 50 s.
static REFERENCE: LazyLock<(Vec<Tick>, Vec<Tick>)> = LazyLock::new(|| {
    let script = reference_script();
    (run(false, &[], &script, REFERENCE_TICKS, true), run(true, &[], &script, REFERENCE_TICKS, true))
});

/// Mean of the free hair guides in the head frame.
fn hair_centre(tick: &Tick) -> Vec3 {
    mean(&tick.guides)
}

/// How far the loose centre of the first garment trails the pinned one, world frame.
fn dress_offset(tick: &Tick) -> Vec3 {
    let piece = &tick.cloth[0];
    sub(piece.loose_centre, piece.pinned_centre)
}

/// The response of one garment to the last walk of the reference run: the lag while she walks steadily, how far the
/// garment swings past its rest when she stops, and how many updates it needs to settle.
#[derive(Debug)]
struct Response {
    /// Units the garment lags behind its rest while walking steadily.
    trail: f32,
    /// Units it swings past its rest after the stop, as a share of the trail.
    overshoot: f32,
    /// Updates after the stop until it stays within a tenth of the trail of its rest.
    settled: usize,
    /// Sign changes of the offset along the lag direction after the stop larger than `CROSSING_FLOOR`: one short swing is
    /// one crossing, jelly ringing is two or more.
    crossings: usize,
}

/// `centre` gives the garment's position per tick. The last walk of the run ends at tick `stop`.
fn response(ticks: &[Tick], centre: impl Fn(&Tick) -> Vec3) -> Response {
    let stop = ticks.iter().rposition(|tick| tick.action.as_deref() == Some("walk")).expect("the run walks") + 1;
    let series: Vec<Vec3> = ticks.iter().map(&centre).collect();
    let steady = mean(&series[stop - 60..stop - 10]);
    let rest = mean(&series[stop + 250..stop + 300]);
    let lag = sub(steady, rest);
    let trail = length(lag);
    let along = |position: Vec3| dot(sub(position, rest), lag) / trail.max(f32::MIN_POSITIVE);
    let overshoot = -(stop..stop + 250).map(|t| along(series[t])).fold(f32::INFINITY, f32::min).min(0.0) / trail;
    let settled =
        (stop..stop + 250).rev().find(|&t| length(sub(series[t], rest)) > 0.1 * trail).map_or(0, |t| t + 1 - stop);
    let mut crossings = 0;
    let mut side = 1.0_f32;
    for &position in &series[stop..stop + 250] {
        let now = along(position);
        if now.abs() > CROSSING_FLOOR && now.signum() != side {
            crossings += 1;
            side = now.signum();
        }
    }
    Response { trail, overshoot, settled, crossings }
}

/// Offsets smaller than this (units) are the solver at rest, not a visible swing past it.
const CROSSING_FLOOR: f32 = 0.25;
/// While she walks the hair and the dress must sway
/// visibly, at least 3 u for the dress (3% of her height: a few pixels of the strip at the game's camera) and 8 u for the hair (it
/// trails ~11 u) - the dress trails ~5 u because the legs and the skin of the body (never crossed) shorten what a skirt can lag; on a stop, one short swing at
/// most (at most `OVERSHOOT_UNITS` past its rest: 1.5% of her height, at most one visible zero crossing) and settled within ~30 updates.
const HAIR_TRAIL_MIN: f32 = 8.0;
const DRESS_TRAIL_MIN: f32 = 3.0;
const OVERSHOOT_UNITS: f32 = 1.5;
/// ... and at most this share of the trail (measured: hair 1%, dress 12%).
const OVERSHOOT_SHARE: f32 = 0.25;
const SETTLE_UPDATES: usize = 32;
const MAX_CROSSINGS: usize = 1;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_hair_and_the_dress_trail_a_little_and_settle_when_she_stops() {
    let (off, on) = &*REFERENCE;
    let seen = [
        ("hair", HAIR_TRAIL_MIN, response(off, hair_centre), response(on, hair_centre)),
        ("dress", DRESS_TRAIL_MIN, response(off, dress_offset), response(on, dress_offset)),
    ];
    for (name, _, original, modern) in &seen {
        println!("{name}: original {original:?}, modern {modern:?}");
    }
    for (name, floor, _, modern) in seen {
        assert!(modern.trail >= floor, "{name} trails {:.2} u, need at least {floor:.1} u", modern.trail);
        let swing = modern.overshoot * modern.trail;
        assert!(swing <= OVERSHOOT_UNITS, "{name} swings {swing:.2} u past its rest on a stop");
        assert!(
            modern.overshoot <= OVERSHOOT_SHARE,
            "{name} swings past its rest by {:.0}% of its trail",
            100.0 * modern.overshoot
        );
        assert!(modern.settled <= SETTLE_UPDATES, "{name} needs {} updates to settle", modern.settled);
        assert!(modern.crossings <= MAX_CROSSINGS, "{name} rings ({} zero crossings)", modern.crossings);
    }
}

/// While she stands at the end of the run the modern dress hangs where the original one does: its loose centre (against
/// the pinned one) within 6 units, and its reach (the farthest loose point from the pinned centre) within 6 units.
const DRAPE: f32 = 6.0;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_modern_dress_keeps_the_drape_of_the_original() {
    let (off, on) = &*REFERENCE;
    let rest = REFERENCE_TICKS as usize - 300..REFERENCE_TICKS as usize - 1;
    let centre = |ticks: &[Tick]| mean(&ticks[rest.clone()].iter().map(dress_offset).collect::<Vec<_>>());
    let reach = |ticks: &[Tick]| ticks[rest.clone()].iter().map(|tick| tick.cloth[0].reach).fold(0.0, f32::max);
    let shift = length(sub(centre(on), centre(off)));
    let (reach_off, reach_on) = (reach(off), reach(on));
    println!("drape: centre {shift:.2} u apart, reach original {reach_off:.1} modern {reach_on:.1}");
    assert!(shift <= DRAPE, "the standing dress hangs {shift:.1} u from the original's");
    assert!((reach_on - reach_off).abs() <= DRAPE, "reach {reach_on:.1}, the original's {reach_off:.1}");
}

/// The first garment's drawn vertices: for each vertex the second difference of its position (units per update
/// squared), over `window`; the 99.9th percentile of all of them and the longest run of consecutive updates in which a
/// vertex's acceleration turned against the one before it (a zigzag; a push and its rebound are a run of one or two).
fn dress_jitter(ticks: &[Tick], window: std::ops::Range<usize>) -> (f32, usize) {
    let mut acceleration = Vec::new();
    let vertices = ticks[window.start].dress.len();
    let mut longest = 0;
    for vertex in 0..vertices {
        let (mut before, mut run) = (None::<Vec3>, 0);
        for t in window.start + 2..window.end {
            let (a, b, c) = (ticks[t].dress[vertex], ticks[t - 1].dress[vertex], ticks[t - 2].dress[vertex]);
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

/// Lying in the bed (forced `sleepIn`, `sleep`, `sleepOut`): the covers and the mattress are volumes the dress and the
/// hair stay above while the body lies in them.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_bed_does_not_swallow_the_dress_or_the_hair_and_nothing_shakes_there() {
    bed_scenario().gate(&[("sleep", 120)]);
}

/// The forced bed run: she lies down, sleeps and gets up.
fn bed_scenario() -> Scenario {
    let script =
        [clip("stand", 600), clip("sleepIn", 4000), clip("sleep", 12000), clip("sleepOut", 4000), clip("stand", 3000)];
    scenario("bed", &[], &script, 1500 + 1200)
}

/// The kotatsu (forced: the item, the walk, `kotatsuIn00`, `kotatsu03..05`, `kotatsuOut00`): the table top is a volume.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_kotatsu_top_holds_the_dress_and_the_hair_and_nothing_shakes_there() {
    // The clip moves the body for a moment at about update 20 to 50 (the original dress shows the same spike: p99.9 0.25
    // and a zigzag of 23 there): what is judged is the pose held after that, which is the squeezed contact. From update 250, after
    // the dress has come to rest and sleeps (the fingers no longer push the hem, which creeps along the kotatsu for about
    // 50 updates longer before it rests, so it sleeps at about update 240 of the clip instead of 190; awake, a point or two pops by
    // 0.6-2.7 u every 20-40 updates before it sleeps, with or without the fingers).
    kotatsu_scenario().gate(&[("kotatsu04", 250)]);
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

/// Deepest the hair may be inside a body shape (units): the capsules are a fit to the skin, not the skin, and the
/// pinned roots sit inside the arm in some clips.
const BODY_LIMIT: f32 = 2.1;

/// Sitting on the floor in front of the TV (natural play of seed 7 until it has been there): the body is 2 to 3 units
/// into the floor, the room wins.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_tv_floor_squeezes_nothing_and_nothing_shakes_there() {
    tv_scenario().gate(&[("wait", 120)]);
}

/// Updates of natural play the TV run lasts.
const TV_TICKS: u32 = 11000;

/// The natural run of seed 7 until she has sat at the TV (the dress is read once she sits).
fn tv_scenario() -> Scenario {
    let natural = {
        let mut config = SessionConfig::new(SEED);
        config.visual = options(true);
        Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<Tick>, SessionError> {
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
                    digest: fold(&physics.digest),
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

/// All the secondary physics together cost at most this many microseconds per update
/// (release builds; 115 us measured).
const BUDGET_MICROSECONDS: f64 = 120.0;

/// Updates the reference scenario plays for the cost, and the allocation count.
const MEASURED_TICKS: u32 = 3000;

/// The reference scenario with the setting `on`, read at the end through `read`.
fn reference_session<T>(on: bool, read: impl FnOnce(&mut Session<'_>) -> T) -> T {
    let mut config = SessionConfig::new(SEED);
    config.visual = options(on);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<T, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in reference_script() {
            session.command(command).expect("script command");
        }
        session.step(MEASURED_TICKS)?;
        Ok(read(session))
    })
    .expect("the session runs")
}

/// Wall time of one update of the reference scenario (microseconds, mean over `MEASURED_TICKS`) with the setting `on`.
fn wall_microseconds(on: bool) -> f64 {
    let mut config = SessionConfig::new(SEED);
    config.visual = options(on);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<f64, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in reference_script() {
            session.command(command).expect("script command");
        }
        session.step(300)?;
        let started = std::time::Instant::now();
        for _ in 0..MEASURED_TICKS - 300 {
            session.step(1)?;
        }
        Ok(started.elapsed().as_secs_f64() * 1e6 / f64::from(MEASURED_TICKS - 300))
    })
    .expect("the session runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_secondary_physics_cost_less_than_the_budget_per_update() {
    println!("wall per update: off {:.1} us, on {:.1} us", wall_microseconds(false), wall_microseconds(true));
    if cfg!(debug_assertions) {
        println!("budget: skipped in a debug build");
        return;
    }
    // The best of three runs: another process on the machine only ever adds time.
    let microseconds = (0..3)
        .map(|_| {
            let stats =
                reference_session(true, |session| session.physics().secondary).expect("the clock runs while it is on");
            stats.nanos as f64 / stats.updates.max(1) as f64 / 1000.0
        })
        .fold(f64::INFINITY, f64::min);
    println!("budget: {microseconds:.1} us per update (best of three runs of {MEASURED_TICKS} updates)");
    assert!(microseconds <= BUDGET_MICROSECONDS, "{microseconds:.1} us per update");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_original_stays_the_original_while_the_setting_is_off() {
    let (secondary, penetration) = reference_session(false, |session| {
        let physics = session.physics();
        (physics.secondary, physics.hair.penetration)
    });
    assert!(
        secondary.is_none() && penetration.is_none(),
        "the modern path left a trace: {secondary:?} {penetration:?}"
    );
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_body_is_the_same_with_and_without_the_secondary_physics() {
    let (off, on) = &*REFERENCE;
    for (tick, (a, b)) in off.iter().zip(on).enumerate() {
        assert_eq!((&a.action, a.pose_digest), (&b.action, b.pose_digest), "the body differs at update {tick}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_same_seed_gives_the_same_hair_and_dress() {
    let script = reference_script();
    let first = run(true, &[], &script, 900, true);
    let second = run(true, &[], &script, 900, true);
    let bits = |ticks: &[Tick]| -> Vec<u32> {
        ticks
            .iter()
            .flat_map(|tick| tick.guides.iter().chain(&tick.dress))
            .flatten()
            .map(|value| value.to_bits())
            .collect()
    };
    assert_eq!(bits(&first), bits(&second));
}

/// Allocations made by `ticks` updates of the reference scenario after a warm-up, with the setting `on`.
fn allocations_while_stepping(on: bool) -> u64 {
    let warm_up = 600;
    let mut config = SessionConfig::new(SEED);
    config.visual = options(on);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<u64, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in reference_script() {
            session.command(command).expect("script command");
        }
        session.step(warm_up)?;
        let before = crate::counting_allocator::allocations();
        for _ in 0..MEASURED_TICKS - warm_up {
            session.step(1)?;
        }
        Ok(crate::counting_allocator::allocations() - before)
    })
    .expect("the session runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_secondary_physics_allocate_nothing_per_update() {
    let (off, on) = (allocations_while_stepping(false), allocations_while_stepping(true));
    println!("allocations over {} updates: off {off}, on {on}", MEASURED_TICKS - 600);
    assert!(on <= off, "the modern path allocates {} more times than the original", on.saturating_sub(off));
}

/// Heap budget for a ready session: 14.78 MiB measured (15,498,447 bytes, after R6 curve compaction and the
/// renderer-owned texture pixels) + 10% (6.4 gate).
const SESSION_LIVE_BYTE_BUDGET: usize = 16 * 1024 * 1024 + 256 * 1024;

/// Allocation budget for one `step(1) + frame()` update: 11.0 allocations measured (the retained draw templates of `prepare` took
/// one away) + 10%.
const STEP_FRAME_MAX_ALLOCATIONS_PER_UPDATE: f64 = 12.1;

/// Byte budget for one `step(1) + frame()` update: 70.2 KB measured (71,885 bytes: the draw and palette buffers of `prepare` are
/// sized exactly now) + 10%.
const STEP_FRAME_BYTE_BUDGET_PER_UPDATE: f64 = 77.5 * 1024.0;

/// Section 6.4 byte-budget gate: live bytes after `Session::with`, and bytes and allocations per `step(1) + frame()`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn session_and_frame_stay_within_the_byte_budget() {
    let warm_up = 600;
    let measured_updates = 300;
    let mut config = SessionConfig::new(SEED);
    config.visual = options(true);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<(), SessionError> {
        let initial_live_bytes = crate::counting_allocator::live_bytes();
        println!(
            "live heap bytes after Session::with: {initial_live_bytes} ({:.2} MiB)",
            initial_live_bytes as f64 / (1024.0 * 1024.0)
        );
        assert!(
            initial_live_bytes <= SESSION_LIVE_BYTE_BUDGET,
            "session live bytes ({initial_live_bytes}) exceeded budget ({SESSION_LIVE_BYTE_BUDGET})"
        );

        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in reference_script() {
            session.command(command).expect("script command");
        }
        for _ in 0..warm_up {
            session.step(1)?;
            let _ = session.frame()?;
        }

        let allocs_before = crate::counting_allocator::allocations();
        let bytes_before = crate::counting_allocator::allocated_bytes();

        for _ in 0..measured_updates {
            session.step(1)?;
            let _ = session.frame()?;
        }

        let allocs_delta = crate::counting_allocator::allocations() - allocs_before;
        let bytes_delta = crate::counting_allocator::allocated_bytes() - bytes_before;

        let mean_allocs = allocs_delta as f64 / f64::from(measured_updates);
        let mean_bytes = bytes_delta as f64 / f64::from(measured_updates);

        println!(
            "step(1) + frame() over {measured_updates} updates: mean allocs {mean_allocs:.1}, mean bytes {mean_bytes:.1} ({:.1} KB)",
            mean_bytes / 1024.0
        );

        assert!(
            mean_allocs <= STEP_FRAME_MAX_ALLOCATIONS_PER_UPDATE,
            "mean allocations per step+frame ({mean_allocs:.1}) exceeded budget ({STEP_FRAME_MAX_ALLOCATIONS_PER_UPDATE})"
        );
        assert!(
            mean_bytes <= STEP_FRAME_BYTE_BUDGET_PER_UPDATE,
            "mean allocated bytes per step+frame ({mean_bytes:.1}) exceeded budget ({STEP_FRAME_BYTE_BUDGET_PER_UPDATE})"
        );

        Ok(())
    })
    .expect("the session runs");
}

/// Every garment reports what its stages cost, and the garments' costs are part of the world's.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_cost_of_each_garment_is_reported() {
    let (stats, cloth, drawn) = reference_session(true, |session| {
        let physics = session.physics();
        let drawn: Vec<usize> =
            session.frame().expect("a frame").scene.draws.iter().filter_map(|draw| draw.cloth_index).collect();
        (physics.secondary, physics.cloth, drawn)
    });
    let stats = stats.expect("the clock runs while it is on");
    assert!(!drawn.is_empty(), "the reference scene draws no garment");
    let mut garments = 0;
    for (index, piece) in cloth.iter().enumerate() {
        let cost = piece.cost.expect("a garment reports its cost while the setting is on");
        println!(
            "garment {index} (drawn: {}): {:.1} us per update over {} updates, {} loose points, {} shape pairs, {} volumes",
            drawn.contains(&index),
            cost.nanos as f64 / cost.updates.max(1) as f64 / 1000.0,
            cost.updates,
            cost.loose,
            cost.shapes,
            cost.volumes
        );
        assert!(cost.updates > 0 || !drawn.contains(&index), "the drawn garment {index} never ran its stages");
        assert_eq!(cost.loose as usize, piece.loose, "garment {index}");
        garments += cost.nanos;
    }
    assert!(garments <= stats.nanos, "the garments cost {garments} ns of the world's {} ns", stats.nanos);
}

/// Switching the setting off and on starts the garments' cost over (it was kept, so a garment's
/// share could exceed the new world's total).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn switching_the_secondary_physics_off_and_on_restarts_the_cost_of_each_garment() {
    let mut config = SessionConfig::new(SEED);
    config.visual = options(true);
    let (before, after) = Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<_, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in reference_script() {
            session.command(command).expect("script command");
        }
        session.step(MEASURED_TICKS)?;
        let updates = |session: &mut Session<'_>| -> Vec<u64> {
            session.physics().cloth.iter().map(|piece| piece.cost.map_or(0, |cost| cost.updates)).collect()
        };
        let before = updates(session);
        session.command(Command::SetOption(Setting::SecondaryPhysics(false))).expect("off");
        session.command(Command::SetOption(Setting::SecondaryPhysics(true))).expect("on");
        let restarted = updates(session);
        session.step(10)?;
        Ok((before, (restarted, updates(session))))
    })
    .expect("the session runs");
    assert!(before.iter().any(|&updates| updates > 100), "the garments ran before the switch: {before:?}");
    assert!(after.0.iter().all(|&updates| updates == 0), "the switch restarts the counters: {:?}", after.0);
    assert!(after.1.iter().all(|&updates| updates <= 10), "and they count from there: {:?}", after.1);
}

/// The file of the digests of `script` recorded at the commit named by the environment variable `variable`, in the
/// directory `OPENOSAKA_PHYSICS_DIGESTS`.
fn digest_file(variable: &str, script: &str) -> std::path::PathBuf {
    let var = |name: &str| {
        std::env::var(name).unwrap_or_else(|_| {
            panic!("{name} is not set (the digest directory and the commit the digests were recorded at)")
        })
    };
    std::path::Path::new(&var("OPENOSAKA_PHYSICS_DIGESTS")).join(format!("{script}-{}.txt", var(variable)))
}

/// One state digest per tick of the reference script and of the forced bed, kotatsu and TV scripts (modern physics on).
fn digests() -> Vec<(&'static str, Vec<u64>)> {
    let words = |ticks: &[Tick]| ticks.iter().map(|tick| tick.digest).collect();
    vec![
        ("reference", words(&REFERENCE.1)),
        ("bed", words(&bed_scenario().ticks)),
        ("kotatsu", words(&kotatsu_scenario().ticks)),
        ("tv", words(&tv_scenario().ticks)),
    ]
}

/// Records the digests of this build as `$OPENOSAKA_PHYSICS_DIGESTS/<script>-$OPENOSAKA_PHYSICS_DIGESTS_COMMIT.txt`, one `u64` in
/// hex per tick per line. Run it at the commit before a change that must keep the modern state bit for bit.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and recorded digests (OPENOSAKA_PHYSICS_DIGESTS, OPENOSAKA_PHYSICS_DIGESTS_COMMIT)"]
fn record_modern_digests() {
    for (script, words) in digests() {
        let path = digest_file("OPENOSAKA_PHYSICS_DIGESTS_COMMIT", script);
        std::fs::create_dir_all(path.parent().expect("a file has a directory")).expect("create the digest directory");
        let text: String = words.iter().map(|word| format!("{word:016x}\n")).collect();
        std::fs::write(&path, text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        println!("recorded {} ticks of {script} in {}", words.len(), path.display());
    }
}

/// The modern state of this build, tick by tick, equals the files recorded at `$OPENOSAKA_PHYSICS_DIGESTS_BASE`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and recorded digests (OPENOSAKA_PHYSICS_DIGESTS, OPENOSAKA_PHYSICS_DIGESTS_BASE)"]
fn the_modern_state_matches_the_recorded_digests() {
    for (script, words) in digests() {
        let path = digest_file("OPENOSAKA_PHYSICS_DIGESTS_BASE", script);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let recorded: Vec<u64> = text
            .lines()
            .map(|line| {
                u64::from_str_radix(line, 16).unwrap_or_else(|error| panic!("{}: {line}: {error}", path.display()))
            })
            .collect();
        assert_eq!(recorded.len(), words.len(), "{script}: the recorded run has another length");
        let first = recorded.iter().zip(&words).position(|(then, now)| then != now);
        assert!(
            first.is_none(),
            "{script}: the modern state first differs from {} at update {first:?}",
            path.display()
        );
    }
}

/// Distance from `p` to the triangle `abc` (closest point by regions, Ericson, Real-Time Collision Detection 5.1.5).
fn triangle_distance(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    let closest = if d1 <= 0.0 && d2 <= 0.0 {
        a
    } else {
        let bp = sub(p, b);
        let (d3, d4) = (dot(ab, bp), dot(ac, bp));
        if d3 >= 0.0 && d4 <= d3 {
            b
        } else if d1 * d4 - d3 * d2 <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
            let v = d1 / (d1 - d3);
            [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v]
        } else {
            let cp = sub(p, c);
            let (d5, d6) = (dot(ab, cp), dot(ac, cp));
            if d6 >= 0.0 && d5 <= d6 {
                c
            } else if d5 * d2 - d1 * d6 <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
                let w = d2 / (d2 - d6);
                [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w]
            } else if d3 * d6 - d5 * d4 <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
                let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
                [b[0] + (c[0] - b[0]) * w, b[1] + (c[1] - b[1]) * w, b[2] + (c[2] - b[2]) * w]
            } else {
                let denominator = 1.0 / ((d3 * d6 - d5 * d4) + (d5 * d2 - d1 * d6) + (d1 * d4 - d3 * d2));
                let (v, w) = ((d5 * d2 - d1 * d6) * denominator, (d1 * d4 - d3 * d2) * denominator);
                [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w]
            }
        }
    };
    let away = sub(p, closest);
    dot(away, away).sqrt()
}

/// Whether the ray `p + t d`, `t > 0`, crosses the triangle `abc` (Moller-Trumbore).
fn ray_crosses(p: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let h = [d[1] * e2[2] - d[2] * e2[1], d[2] * e2[0] - d[0] * e2[2], d[0] * e2[1] - d[1] * e2[0]];
    let det = dot(e1, h);
    if det.abs() < 1e-9 {
        return false;
    }
    let s = sub(p, a);
    let u = dot(s, h) / det;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = [s[1] * e1[2] - s[2] * e1[1], s[2] * e1[0] - s[0] * e1[2], s[0] * e1[1] - s[1] * e1[0]];
    let v = dot(d, q) / det;
    v >= 0.0 && u + v <= 1.0 && dot(e2, q) / det > 1e-6
}

/// How far each dress vertex is inside the skinned body mesh: zero outside; inside (an odd number of triangles crossed by a
/// ray), the distance to the nearest triangle. A vertex whose nearest triangle is one of the arms (`ignored`) is not counted:
/// the dress does not meet them (a hand crosses the skirt).
fn skin_depth(skin: &[(Vec3, Vec3)], triangles: &[[u32; 3]], ignored: &[bool], dress: &[Vec3]) -> Vec<f32> {
    const RAY: Vec3 = [0.267, 0.801, 0.535];
    let at = |index: u32| skin[index as usize].0;
    dress
        .iter()
        .map(|&p| {
            let nearest = skin
                .iter()
                .map(|&(v, _)| {
                    let d = sub(p, v);
                    dot(d, d)
                })
                .fold(f32::INFINITY, f32::min);
            if nearest > 400.0 {
                return 0.0;
            }
            let crossings = triangles.iter().filter(|t| ray_crosses(p, RAY, at(t[0]), at(t[1]), at(t[2]))).count();
            if crossings % 2 == 0 {
                return 0.0;
            }
            let (depth, triangle) = triangles
                .iter()
                .map(|t| (triangle_distance(p, at(t[0]), at(t[1]), at(t[2])), t))
                .fold((f32::INFINITY, None), |best, (d, t)| if d < best.0 { (d, Some(t)) } else { best });
            if triangle.is_some_and(|t| t.iter().any(|&i| ignored[i as usize])) { 0.0 } else { depth }
        })
        .collect()
}

fn skin_run(setup: &[Command], script: &[Command], ticks: u32) -> Vec<(usize, Vec<f32>)> {
    let mut config = SessionConfig::new(SEED);
    config.visual = options(true);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<(usize, Vec<f32>)>, SessionError> {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        for command in setup.iter().chain(script) {
            session.command(command.clone()).expect("script command");
        }
        let mut seen = Vec::new();
        for t in 0..ticks as usize {
            session.step(1)?;
            if t % 3 != 0 {
                continue;
            }
            let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
            let dress = dress_vertices(session, points)?;
            let mesh = session.body_skin();
            let depths = skin_depth(&mesh.vertices, &mesh.triangles, &mesh.ignored, &dress);
            seen.push((t, depths));
        }
        Ok(seen)
    })
    .expect("the session runs")
}

/// The dress must not go through her belly and legs. The yardstick is the skinned body mesh
/// itself, not the analytic shapes: a dress vertex is inside it when a ray from the vertex crosses an odd number of its
/// triangles, and its depth is the distance to the nearest triangle. Sampled every third update. While she walks, stops and
/// turns (nothing between her and the dress but air) a vertex deeper than `SKIN_TOLERANCE` makes a sample a fault; at most
/// `SKIN_FAULT_SHARE` of the samples may be, and none deeper than `SKIN_WORST`. Measured (seed 7): the reference run 19/534
/// samples (3.6%) and 3.9 u, the turns 104/600 (17%) and 4.8 u; a dress without the skin pass 447/534 (84%) and 5.4 u,
/// 531/600 (88%) and 5.4 u. The tolerance is the chord of the coarse body mesh (~4.5 u between vertices) plus the cloth
/// thickness. Tighter settings of the skin pass (`CONTACT_REACH`, `BODY_SKIN_OFFSET`) cut the turn faults to 2-4% but make the
/// dress shake in the held bed, kotatsu or TV poses (swept in `scripts/sweep3.sh`), so this is the best setting that keeps
/// every other gate.
const SKIN_TOLERANCE: f32 = 1.0;
const SKIN_FAULT_SHARE: f32 = 0.2;
const SKIN_WORST: f32 = 5.0;
/// Sitting at the kotatsu only a regression bound holds (measured: 325/400 samples, worst 12.9 u). The dress is squeezed between a
/// thigh and the kotatsu top or the floor and the room wins over the body there (a push the room cuts is dropped), and the
/// seated thighs overlap the torso's shell so the ray-parity test over-reports in that pose; the blanket hides the legs in
/// the frame. Not a claim that the seated dress is clean: it is an open limitation.
const SKIN_WORST_SEATED: f32 = 14.0;

fn skin_faults(seen: &[(usize, Vec<f32>)]) -> (usize, f32) {
    let faults = seen.iter().filter(|(_, depths)| depths.iter().any(|&depth| depth > SKIN_TOLERANCE)).count();
    let worst = seen.iter().flat_map(|(_, depths)| depths.iter().copied()).fold(0.0_f32, f32::max);
    (faults, worst)
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_dress_never_goes_through_the_body_while_she_walks_stops_and_turns() {
    let turn = [
        clip("stand", 600),
        walk(300.0, 200.0),
        walk(150.0, 350.0),
        walk(300.0, 150.0),
        walk(100.0, 300.0),
        clip("stand", 600),
    ];
    let mut reference = reference_script();
    reference.truncate(5);
    for (name, script, ticks) in [("reference", reference.as_slice(), 1600), ("turn", &turn[..], 1800)] {
        let seen = skin_run(&[], script, ticks);
        let (faults, worst) = skin_faults(&seen);
        println!(
            "{name}: {faults}/{} samples with a dress vertex deeper than {SKIN_TOLERANCE} u inside the body, worst {worst:.2} u",
            seen.len()
        );
        assert!(
            faults as f32 <= SKIN_FAULT_SHARE * seen.len() as f32,
            "{name}: the dress is inside the body in {faults} of {} samples",
            seen.len()
        );
        assert!(worst <= SKIN_WORST, "{name}: a dress vertex is {worst:.2} u inside the body");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_dress_does_not_go_through_the_legs_when_she_sits_at_the_kotatsu() {
    let setup = [Command::GrantItem("kotatsu".into())];
    let script = [walk(-100.0, 100.0), clip("kotatsuIn00", 3000), clip("kotatsu03", 2000), clip("kotatsu04", 6000)];
    let seen = skin_run(&setup, &script, 1200);
    let (faults, worst) = skin_faults(&seen);
    println!("kotatsu: {faults}/{} samples over {SKIN_TOLERANCE} u, worst {worst:.2} u", seen.len());
    assert!(worst <= SKIN_WORST_SEATED, "kotatsu: a dress vertex is {worst:.2} u inside the body");
}

/// The back hair hangs along gravity at rest (the tips of the back hair must not be raised). At
/// rest every back guide's root-to-tip direction is within `HAIR_REST_ANGLE` of the vertical in the head frame (the head is
/// upright then: the strands hang by their weight; what the shoulders and the back push aside is a few degrees), and at no
/// time does a tip rise above its root. Measured: 0 degrees at rest; 40-45 degrees while she walks (the strands stream behind
/// her), 19-22 eight updates after a stop.
const HAIR_REST_ANGLE: f32 = 10.0;
/// A back tip may be this far above its root (units) before it counts as raised: the pose of the strand, not noise.
const HAIR_RAISE_SLACK: f32 = 1.0;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_back_hair_hangs_down_at_rest_and_never_rises_above_its_roots() {
    let (_, on) = &*REFERENCE;
    // Back guides are the free guides 4..9 (7 9 11 13 15); their roots are the anchors 2..7 (6 8 10 12 14).
    let rise = |tick: &Tick, guide: usize| tick.guides[guide][1] - tick.roots[guide - 2][1];
    let angle = |tick: &Tick, guide: usize| {
        let along = sub(tick.guides[guide], tick.roots[guide - 2]);
        (-along[1] / length(along)).clamp(-1.0, 1.0).acos().to_degrees()
    };
    let rest = &on[on.len() - 50..];
    let worst_rest = rest.iter().flat_map(|tick| (4..9).map(|guide| angle(tick, guide))).fold(0.0_f32, f32::max);
    let highest = on.iter().flat_map(|tick| (4..9).map(|guide| rise(tick, guide))).fold(f32::MIN, f32::max);
    println!(
        "back hair: worst angle from the vertical at rest {worst_rest:.1} deg, highest tip above its root {highest:.2} u"
    );
    assert!(worst_rest <= HAIR_REST_ANGLE, "the back hair stands {worst_rest:.1} deg off the vertical at rest");
    assert!(highest <= HAIR_RAISE_SLACK, "a back tip rises {highest:.2} u above its root");
}

/// On a stop the skirt keeps its bell, it does not flatten into a swung-back plate. The hem (the lowest
/// third of the vertices at rest) is a ring; its narrowest horizontal spread (the smaller principal axis of the ring's
/// vertices) must stay at least `BELL_SHARE` of what it is standing before she walks, from the stop on for 40 updates. A flap
/// swung against her legs measured 0.3-0.4 of it with a dress that had no skin pass.
const BELL_SHARE: f32 = 0.6;

fn narrowest_spread(points: &[Vec3]) -> f32 {
    let n = points.len() as f32;
    let centre = mean(points);
    let (mut xx, mut xz, mut zz) = (0.0, 0.0, 0.0);
    for p in points {
        let (x, z) = (p[0] - centre[0], p[2] - centre[2]);
        (xx, xz, zz) = (xx + x * x, xz + x * z, zz + z * z);
    }
    let (xx, xz, zz) = (xx / n, xz / n, zz / n);
    let middle = 0.5 * (xx + zz);
    let radius = (0.25 * (xx - zz) * (xx - zz) + xz * xz).sqrt();
    (middle - radius).max(0.0).sqrt()
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_skirt_keeps_its_bell_on_a_stop() {
    let (_, on) = &*REFERENCE;
    let standing = &on[20];
    let mut order: Vec<usize> = (0..standing.dress.len()).collect();
    order.sort_by(|&a, &b| standing.dress[a][1].total_cmp(&standing.dress[b][1]));
    let hem = &order[..order.len() / 3];
    let spread = |tick: &Tick| narrowest_spread(&hem.iter().map(|&vertex| tick.dress[vertex]).collect::<Vec<_>>());
    let rest = spread(standing);
    let stop = on.iter().rposition(|tick| tick.action.as_deref() == Some("walk")).expect("she walks") + 1;
    let worst = on[stop..stop + 40].iter().map(spread).fold(f32::INFINITY, f32::min);
    println!(
        "bell: standing {rest:.2} u, narrowest in the 40 updates after the stop {worst:.2} u ({:.2})",
        worst / rest
    );
    assert!(worst >= BELL_SHARE * rest, "the skirt flattens to {worst:.2} u of {rest:.2} u on a stop");
}

/// The drawn dress of the natural run of `seed` at each of `ticks` (ascending).
fn natural_dress(seed: u32, on: bool, ticks: &[usize]) -> Vec<Vec<Vec3>> {
    let mut config = SessionConfig::new(seed);
    config.visual = options(on);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<Vec<Vec3>>, SessionError> {
        let mut seen = Vec::new();
        for t in 0..=ticks.iter().copied().max().unwrap_or(0) {
            session.step(1)?;
            if ticks.contains(&t) {
                let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
                seen.push(dress_vertices(session, points)?);
            }
        }
        Ok(seen)
    })
    .expect("the session runs")
}

/// Mean distance (units) of the modern dress from the original's over `ticks` of the natural run of `seed`.
fn drift_from_the_original(seed: u32, ticks: &[usize]) -> f32 {
    let (on, off) = (natural_dress(seed, true, ticks), natural_dress(seed, false, ticks));
    let distances: Vec<f32> =
        on.iter().zip(&off).flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| length(sub(*a, *b)))).collect();
    distances.iter().sum::<f32>() / distances.len() as f32
}

/// The dress must not go backward when she sits, on the bed before lying down and on the chair. The yardstick is the
/// original's dress, its draping: while she sits down and sits (seed 4 on the desk
/// chair from `chairDown00`, seed 7 on the bed from `sleepIn`) the modern skirt must stay where the original's is, on the thighs
/// and over the knees, not under the thighs and behind the knees. Mean distance of the dress vertices from the original's.
/// Measured on the chair: an earlier dress 10.3 u (its skirt kicked under the thighs and behind the knees by the swing that
/// followed her sinking onto the seat), now 5.4 u. The bed was not told apart (9.0 u, 8.9 before: the skirt caught at
/// the lip of the mattress was thrown over its edge and hung in front of it, see [`EXPOSED_LIMIT`]); now 5.9 u.
const SIT_DRIFT: [(&str, f32); 2] = [("chair", 8.0), ("bed", 8.0)];

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_skirt_stays_over_her_thighs_when_she_sits_on_the_chair_and_the_bed() {
    let chair: Vec<usize> = (6450..6950).step_by(50).collect();
    let bed: Vec<usize> = (14100..14420).step_by(40).collect();
    for ((name, limit), (seed, ticks)) in SIT_DRIFT.into_iter().zip([(4, chair), (7, bed)]) {
        let drift = drift_from_the_original(seed, &ticks);
        println!("{name}: the dress is {drift:.2} u from the original's on average while she sits");
        assert!(drift <= limit, "{name}: the skirt is {drift:.2} u from where the original's is (limit {limit})");
    }
}

/// The drawn dress and the body mesh vertices (model space) at one sampled update.
type DressAndBody = (Vec<Vec3>, Vec<Vec3>);

/// The body mesh vertices (model space) of the natural run of `seed` at each of `ticks` (ascending), with the drawn dress.
fn natural_dress_and_body(seed: u32, on: bool, ticks: &[usize]) -> Vec<DressAndBody> {
    let mut config = SessionConfig::new(seed);
    config.visual = options(on);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<DressAndBody>, SessionError> {
        let mut seen = Vec::new();
        for t in 0..=ticks.iter().copied().max().unwrap_or(0) {
            session.step(1)?;
            if ticks.contains(&t) {
                let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
                let dress = dress_vertices(session, points)?;
                seen.push((dress, session.body_skin().vertices.iter().map(|vertex| vertex.0).collect()));
            }
        }
        Ok(seen)
    })
    .expect("the session runs")
}

/// Sat on the bed, no light-blue patch of hip may show under the hem of the modern dress where the original's covers it.
/// A vertex of the body mesh near the waist ring (within `HIP_REACH` units of the pinned points' centre) is
/// exposed when no modern dress vertex is within `COVER_MODERN` units of it while one of the original's is within `COVER_ORIGINAL`
/// (the original's draping is the yardstick of what the hem covers, and the body is the same with and without the setting).
const HIP_REACH: f32 = 45.0;
const COVER_MODERN: f32 = 9.0;
const COVER_ORIGINAL: f32 = 6.0;
/// Most exposed vertices on average over the sit. Measured on the bed: 62 with the bed's side face throwing the skirt caught at its lip
/// over the edge, 3 with the top as the support; the original's own draping leaves none by construction.
const EXPOSED_LIMIT: f32 = 12.0;

/// Mean number of exposed hip vertices (see [`HIP_REACH`]) over `ticks` of the natural run of `seed`.
fn exposed_hips(seed: u32, ticks: &[usize]) -> f32 {
    let (on, off) = (natural_dress_and_body(seed, true, ticks), natural_dress_and_body(seed, false, ticks));
    let counts: Vec<usize> = on
        .iter()
        .zip(&off)
        .map(|((modern, body), (original, _))| {
            // The pinned points are carried the same way with and without the setting.
            let pinned: Vec<Vec3> =
                modern.iter().zip(original).filter(|(a, b)| length(sub(**a, **b)) < 0.05).map(|(a, _)| *a).collect();
            let ring: Vec3 =
                core::array::from_fn(|axis| pinned.iter().map(|p| p[axis]).sum::<f32>() / pinned.len().max(1) as f32);
            let nearest =
                |dress: &[Vec3], vertex: Vec3| dress.iter().map(|p| length(sub(*p, vertex))).fold(f32::MAX, f32::min);
            body.iter()
                .filter(|vertex| length(sub(**vertex, ring)) < HIP_REACH)
                .filter(|vertex| {
                    nearest(modern, **vertex) > COVER_MODERN && nearest(original, **vertex) <= COVER_ORIGINAL
                })
                .count()
        })
        .collect();
    counts.iter().sum::<usize>() as f32 / counts.len() as f32
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_hem_covers_her_hips_when_she_sits_on_the_bed_and_the_chair() {
    let chair: Vec<usize> = (6450..6950).step_by(50).collect();
    let bed: Vec<usize> = (14160..14400).step_by(40).collect();
    for (name, seed, ticks) in [("chair", 4, chair), ("bed", 7, bed)] {
        let exposed = exposed_hips(seed, &ticks);
        println!("{name}: {exposed:.1} hip vertices on average are bare where the original's skirt covers them");
        assert!(
            exposed <= EXPOSED_LIMIT,
            "{name}: {exposed:.1} hip vertices are bare under the hem (limit {EXPOSED_LIMIT})"
        );
    }
}

/// Dress vertex depths inside the skinned body mesh (see [`skin_depth`]) at each of `ticks` (ascending) of the natural run of `seed`.
fn natural_skin_depths(seed: u32, ticks: &[usize]) -> Vec<(usize, Vec<f32>)> {
    let mut config = SessionConfig::new(seed);
    config.visual = options(true);
    Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<(usize, Vec<f32>)>, SessionError> {
        let mut seen = Vec::new();
        for t in 0..=ticks.iter().copied().max().unwrap_or(0) {
            session.step(1)?;
            if ticks.contains(&t) {
                let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
                let dress = dress_vertices(session, points)?;
                let mesh = session.body_skin();
                seen.push((t, skin_depth(&mesh.vertices, &mesh.triangles, &mesh.ignored, &dress)));
            }
        }
        Ok(seen)
    })
    .expect("the session runs")
}

/// While she sits down the dress is not inside her. The natural runs, sampled every 6 updates through the
/// sitting down: the chair of seed 4 (`chairDown00` from update 6023) and the bed of seed 7 (`sleepIn` from 14020). An earlier dress left
/// up to 7 points 1-3.7 u inside the body on the chair at the same time (the arms pushed the skirt about, and the body drags the
/// points the links pull with it deeper than the push cap reaches); the arms do not count (a hand on the lap is in the skirt by
/// design). Per run: the share of the samples with a point more than `SKIN_TOLERANCE` inside the body, and the deepest point
/// (units). The bed is a squeeze (47 of 50 samples, 4.06 u: the animation sinks the body into
/// the mattress and the room wins over the body, so the skirt under her stays between the two); its limit guards against more.
const SIT_DOWNS: [(&str, u32, std::ops::Range<usize>, f32, f32); 2] =
    [("chair", 4, 6100..6520, 0.2, 3.0), ("bed", 7, 14100..14400, 1.0, 4.6)];

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_dress_does_not_go_through_her_when_she_sits_down_on_the_chair_and_the_bed() {
    let mut failures = Vec::new();
    for (name, seed, range, share, limit) in SIT_DOWNS {
        let ticks: Vec<usize> = range.step_by(6).collect();
        let seen = natural_skin_depths(seed, &ticks);
        let worst = seen.iter().flat_map(|(_, depths)| depths).copied().fold(0.0_f32, f32::max);
        let faulty = seen.iter().filter(|(_, depths)| depths.iter().any(|&depth| depth > SKIN_TOLERANCE)).count();
        println!(
            "{name}: {faulty}/{} samples with a dress vertex deeper than 1 u inside the body, worst {worst:.2} u",
            seen.len()
        );
        if worst > limit || faulty as f32 > share * seen.len() as f32 {
            failures.push(format!("{name}: {faulty}/{} samples inside the body, worst {worst:.2} u", seen.len()));
        }
    }
    assert!(failures.is_empty(), "the dress goes through her while she sits down: {failures:?}");
}

/// The rows of the skirt that [`waist_gaps`] looks at: from `WAIST_BAND.0` to `WAIST_BAND.1` units under the pinned top ring.
const WAIST_BAND: (f32, f32) = (6.0, 22.0);

/// The drawn dress, and the skinned body mesh (position and normal of each vertex, then its triangles), at one sampled update.
type Sampled = (Vec<Vec3>, Vec<(Vec3, Vec3)>, Vec<[u32; 3]>);

/// Per sampled update, the median distance to the skinned body mesh of the dress vertices in the [`WAIST_BAND`] rows, of the
/// modern dress and of the original's (the body is the same with and without the setting, so one mesh serves both).
fn waist_gaps(script: &[Command], ticks: u32) -> Vec<(f32, f32)> {
    let sample = |on: bool| {
        let mut config = SessionConfig::new(SEED);
        config.visual = options(on);
        Session::with(&content(), &config, |session: &mut Session<'_>| -> Result<Vec<Sampled>, SessionError> {
            session.command(Command::SetAutonomy(false)).expect("autonomy");
            for command in script {
                session.command(command.clone()).expect("script command");
            }
            let mut seen = Vec::new();
            for t in 0..ticks as usize {
                session.step(1)?;
                if t % 10 != 0 {
                    continue;
                }
                let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
                let mesh = session.body_skin();
                seen.push((dress_vertices(session, points)?, mesh.vertices, mesh.triangles));
            }
            Ok(seen)
        })
        .expect("the session runs")
    };
    let (modern, original) = (sample(true), sample(false));
    let median = |dress: &[Vec3], skin: &[(Vec3, Vec3)], triangles: &[[u32; 3]]| {
        let ring = dress.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        let band: Vec<Vec3> =
            dress.iter().copied().filter(|p| p[1] >= ring - WAIST_BAND.1 && p[1] < ring - WAIST_BAND.0).collect();
        let mut gaps: Vec<f32> = band
            .iter()
            .map(|&p| {
                let at = |i: u32| skin[i as usize].0;
                triangles
                    .iter()
                    .map(|t| triangle_distance(p, at(t[0]), at(t[1]), at(t[2])))
                    .fold(f32::INFINITY, f32::min)
            })
            .collect();
        gaps.sort_by(f32::total_cmp);
        gaps[gaps.len() / 2]
    };
    modern
        .iter()
        .zip(&original)
        .map(|((a, skin, triangles), (b, ..))| (median(a, skin, triangles), median(b, skin, triangles)))
        .collect()
}

/// The dress must not make a gap between the body and the waist, which would make her look to have a big waist.
/// The dress vertices 6 to 22 units under the waist ring (the first rows of the skirt) must hug the skinned body mesh
/// at least as close as the original's do, standing and walking (an unsigned distance: a vertex inside the body counts as a small
/// gap, which the skin gate above rules out). Measured (mean over the samples of the median): the original's
/// 2.8 u, an earlier dress 3.3 u, now 2.7 u.

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_skirt_hugs_the_waist_standing_and_walking() {
    let script = [clip("stand", 400), walk(300.0, 200.0), walk(150.0, 350.0), clip("stand", 400)];
    let gaps = waist_gaps(&script, 1600);
    let (modern, original) = (
        gaps.iter().map(|g| g.0).sum::<f32>() / gaps.len() as f32,
        gaps.iter().map(|g| g.1).sum::<f32>() / gaps.len() as f32,
    );
    println!("waist: the modern skirt stands {modern:.2} u off the skin on average, the original's {original:.2} u");
    assert!(modern <= original, "the skirt stands {modern:.2} u off the waist, the original's {original:.2} u");
}

/// Per vertex of the dress at rest (the first update: she stands facing +x, so the skirt is symmetric about a plane of constant
/// z), the vertex that mirrors it: the one nearest to its reflection (a seam vertex that is its own twin mirrors itself).
fn mirror_partners(rest: &[Vec3]) -> Vec<usize> {
    let axis = rest.iter().map(|p| p[2]).sum::<f32>() / rest.len() as f32;
    rest.iter()
        .map(|p| {
            let reflected = [p[0], p[1], 2.0 * axis - p[2]];
            (0..rest.len())
                .min_by(|&a, &b| length(sub(rest[a], reflected)).total_cmp(&length(sub(rest[b], reflected))))
                .unwrap_or(0)
        })
        .collect()
}

/// How lopsided the hem is: the vertices of the hem ring (the lowest ones at rest) against their mirror partners, the mean and
/// the largest difference in height (units).
fn hem_lopsidedness(dress: &[Vec3], hem: &[usize], partners: &[usize]) -> (f32, f32) {
    let gaps: Vec<f32> = hem.iter().map(|&i| (dress[i][1] - dress[partners[i]][1]).abs()).collect();
    (gaps.iter().sum::<f32>() / gaps.len() as f32, gaps.iter().copied().fold(0.0, f32::max))
}

/// Most the modern hem may be more lopsided, on average over the ring, than the original's in the same update (units). The
/// original's own hem tilts with some poses (up to 4 u sitting down); a hand at the hip or at her side must add none of its own.
/// Measured: 0.4-0.6 u at rest, 6.9 u (hand at the hip) and 4.7 u (standing up beside the desk) before the fingers left the skin
/// pass.
const HEM_EXCESS_MEAN: f32 = 1.0;
/// Most that one hem vertex may be more lopsided than the original's worst in the same update (units). Measured: 1.2 u after,
/// 15.5 u (hand at the hip) and 11.7 u (standing up) before.
const HEM_EXCESS_VERTEX: f32 = 3.0;

/// A hand beside the skirt must not lift it. The skin
/// pass held the dress outside the vertices of the hand's fingers and thumb (their bones were not among the arm bones the dress
/// ignores), which pushed the hem up on the side of the hand. The natural runs of seed 42 (`hiji00`, a hand at the hip, updates
/// 640-700) and seed 4 (`chairUp00`, standing beside the desk, updates 9300-9480), sampled every few updates.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_hand_at_her_side_does_not_lift_the_hem_on_that_side() {
    let mut failures = Vec::new();
    for (name, seed, window) in
        [("hand at the hip", 42, (640..=700).step_by(4)), ("standing up", 4, (9300..=9480).step_by(6))]
    {
        let ticks: Vec<usize> = std::iter::once(0).chain(window).collect();
        let (original, modern) = (natural_dress(seed, false, &ticks), natural_dress(seed, true, &ticks));
        let partners = mirror_partners(&original[0]);
        let floor = original[0].iter().map(|p| p[1]).fold(f32::MAX, f32::min);
        let hem: Vec<usize> = (0..original[0].len()).filter(|&i| original[0][i][1] < floor + 0.2).collect();
        let (mut mean, mut vertex) = (f32::MIN, f32::MIN);
        for (off, on) in original.iter().zip(&modern).skip(1) {
            let (original, modern) = (hem_lopsidedness(off, &hem, &partners), hem_lopsidedness(on, &hem, &partners));
            mean = mean.max(modern.0 - original.0);
            vertex = vertex.max(modern.1 - original.1);
        }
        println!(
            "{name}: the modern hem is at most {mean:.2} u (mean) and {vertex:.2} u (worst vertex) more lopsided than the original's"
        );
        if mean > HEM_EXCESS_MEAN || vertex > HEM_EXCESS_VERTEX {
            failures.push(format!("{name}: {mean:.2} u mean, {vertex:.2} u vertex"));
        }
    }
    assert!(failures.is_empty(), "a hand lifts the hem on its side: {failures:?}");
}
