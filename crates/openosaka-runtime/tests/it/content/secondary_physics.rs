//! The modern secondary physics (hair and dress) seen through the session driver: how they move, whether they jitter,
//! whether they are inside the body or the room, what they cost and whether the original stays itself.
//!
//! The motion gates state their own physical targets (the original is not the reference for the modern look): the
//! runs with `secondary_physics` off only supply the simulation to compare the body with and the bit-exactness of the
//! original; the gates are the constants below.
mod contacts;
mod contract;
mod fit;
mod motion;
mod skin;

use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
use std::sync::LazyLock;

use openosaka_runtime::session::{ClothPiece, Command, Penetration, Session, SessionConfig, SessionError, Timing};

use crate::support::base_content;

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

/// Observes selected updates of a natural run with the requested secondary-physics setting.
fn natural_samples<T>(
    seed: u32,
    on: bool,
    ticks: &[usize],
    mut read: impl FnMut(usize, &mut Session<'_>) -> Result<T, SessionError>,
) -> Vec<T> {
    let mut config = SessionConfig::new(seed);
    config.visual = options(on);
    Session::with(&content(), &config, |session| {
        let mut seen = Vec::new();
        for tick in 0..=ticks.iter().copied().max().unwrap_or(0) {
            session.step(1)?;
            if ticks.contains(&tick) {
                seen.push(read(tick, session)?);
            }
        }
        Ok(seen)
    })
    .expect("the session runs")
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
                intruded: physics.secondary.map_or(0, |stats| stats.intruded),
            });
        }
        Ok(seen)
    })
    .expect("the session runs")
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
