//! The fit audit: how well the installed body fits the rig it replaces. A standing run and a walking run measure how
//! high each foot's lowest sole vertex is over the floor and how deep the hair is inside the body; every accessory she
//! wears on her head is measured against the head's surface. The same measures of the base body come beside them. All of
//! it is read from the skinned vertices the frames draw.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use openosaka_content::ContentStore;
use openosaka_core::math::{self, Vec3};
use openosaka_scene::debug::{ActorMesh, ActorRegion};
use serde::Serialize;

use super::audit::{AuditError, AuditOutput};
use crate::world::session::{Command, Session, SessionConfig, SessionError, Timing};

/// Height (world units) up to which a sole counts as touching the floor, which is at height 0.
const SOLE_TOLERANCE: f32 = 1.0;
/// Depth (world units) of the hair inside the body from which an update counts as sunk.
const HAIR_LIMIT: f32 = 0.5;
/// How long she stands, in milliseconds: one loop of the standing clip.
const STAND_TOKEN: &str = "4000t";
/// The `stand` token that only brings her to her feet, before she is placed.
const STAND_UP: &str = "100t";
/// Room X of the two ends of the walk.
const WALK_END: f32 = 50.0;
/// Most updates one run waits for, two minutes of the game clock: a walk that never arrives ends there.
const MAX_UPDATES: u32 = 7200;

/// Options of the fit audit.
#[derive(Clone, Debug)]
pub struct FitAuditOptions {
    /// Seed of every world.
    pub seed: u32,
    /// What is chosen for the options of the installed mods, by `<mod>:<slug>`.
    pub mod_options: BTreeMap<String, String>,
    /// `game.hidden_content`.
    pub hidden_content: bool,
}

impl Default for FitAuditOptions {
    fn default() -> Self {
        Self { seed: 1, mod_options: BTreeMap::new(), hidden_content: false }
    }
}

/// The lowest sole vertex of one foot over the updates of a run.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct Heights {
    min: f32,
    max: f32,
}

/// The hair against the body over the updates of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
struct Hair {
    /// Deepest the hair was inside the body, world units.
    worst: f32,
    /// Share of the updates with the hair deeper than [`HAIR_LIMIT`].
    above: f32,
}

/// One run of the audit.
#[derive(Clone, Debug, Serialize)]
struct Run {
    updates: u32,
    left_sole: Option<Heights>,
    right_sole: Option<Heights>,
    /// Share of the updates in which neither foot is within [`SOLE_TOLERANCE`] of the floor.
    floating: f32,
    hair: Hair,
}

/// An accessory she wears on the head against the head's surface, measured along rays from the middle of the skull.
#[derive(Clone, Debug, Serialize)]
struct Accessory {
    key: String,
    /// The smallest clearance of its vertices over the surface: above 0 the whole piece floats that far off the head,
    /// below 0 its deepest vertex is sunk that far into it. World units.
    gap: f32,
    /// Share of its vertices under the surface.
    inside: f32,
}

/// What one body measures.
#[derive(Clone, Debug, Serialize)]
struct Fit {
    standing: Run,
    walking: Run,
    accessories: Vec<Accessory>,
    /// The accessories that draw nothing when only worn, which are not measured: a clip has to show them.
    undrawn: Vec<String>,
}

/// The report file `fit-audit.json`.
#[derive(Serialize)]
struct Report {
    seed: u32,
    sole_tolerance: f32,
    hair_limit: f32,
    mods: Vec<String>,
    installed: Fit,
    base: Option<Fit>,
}

/// Measures the body of `installed` and, when mods change it, that of `base` (the same content without them); the report
/// is `fit-audit.json` and `fit-audit.md`. It judges nothing: no gate fails.
///
/// # Errors
/// A world does not build or fails while it runs, or refuses one of the drive's commands.
pub fn fit_audit(
    installed: &ContentStore,
    base: Option<&ContentStore>,
    options: &FitAuditOptions,
) -> Result<AuditOutput, AuditError> {
    let measure = |content: &ContentStore, options: &FitAuditOptions, context: &str| {
        let mut config = SessionConfig::new(options.seed);
        // The hair is only tested against the body by the modern physics.
        config.visual.secondary_physics = true;
        config.mod_options.clone_from(&options.mod_options);
        config.hidden_content = options.hidden_content;
        Session::with(content, &config, measure_fit)
            .map_err(|error| AuditError::World { context: context.to_owned(), cause: error.to_string() })
    };
    let report = Report {
        seed: options.seed,
        sole_tolerance: SOLE_TOLERANCE,
        hair_limit: HAIR_LIMIT,
        mods: installed.mods().iter().map(|info| format!("{} {}", info.id, info.version)).collect(),
        installed: measure(installed, options, "the installed body")?,
        // No option of a mod reaches a world without mods.
        base: base
            .map(|base| measure(base, &FitAuditOptions { mod_options: BTreeMap::new(), ..*options }, "the base body"))
            .transpose()?,
    };
    let json = serde_json::to_string_pretty(&report)
        .map_err(|error| AuditError::World { context: "writing the report".into(), cause: error.to_string() })?;
    Ok(AuditOutput {
        files: vec![("fit-audit.json".into(), json + "\n"), ("fit-audit.md".into(), markdown(&report))],
        failures: Vec::new(),
    })
}

fn command(session: &mut Session<'_>, command: Command) -> Result<(), SessionError> {
    session.command(command).map_err(|error| SessionError::new(error.to_string()))
}

fn stand(session: &mut Session<'_>, token: &str) -> Result<(), SessionError> {
    let params = vec![token.to_owned()];
    command(session, Command::ForceAction { action: "stand".into(), params, timing: Timing::Next })
}

/// Whether an action runs or waits.
fn busy(session: &Session<'_>) -> bool {
    let state = session.state();
    state.action.is_some() || !state.queue.is_empty()
}

/// Steps until no action runs or waits, handing each update to `sample`.
fn run_out(
    session: &mut Session<'_>,
    mut sample: impl FnMut(&mut Session<'_>) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    for _ in 0..MAX_UPDATES {
        session.step(1)?;
        sample(session)?;
        if !busy(session) {
            break;
        }
    }
    Ok(())
}

/// Puts her on open floor at `x`, on her feet and idle.
fn place(session: &mut Session<'_>, x: f32) -> Result<(), SessionError> {
    stand(session, STAND_UP)?;
    run_out(session, |_| Ok(()))?;
    command(session, Command::PlaceActor { position: Some([x, 0.0]), heading: Some(0.0) })?;
    session.step(1)
}

fn measure_fit(session: &mut Session<'_>) -> Result<Fit, SessionError> {
    command(session, Command::SetAutonomy(false))?;

    place(session, 0.0)?;
    stand(session, STAND_TOKEN)?;
    let mut standing = Tally::default();
    run_out(session, |session| standing.sample(session, "stand"))?;

    place(session, -WALK_END)?;
    for x in [WALK_END, -WALK_END] {
        command(session, Command::WalkTo { x, z: 0.0, timing: Timing::Next })?;
    }
    let mut walking = Tally::default();
    run_out(session, |session| walking.sample(session, "walk"))?;

    place(session, 0.0)?;
    let tables = session.tables();
    let (mut accessories, mut undrawn) = (Vec::new(), Vec::new());
    for def in &tables.ruleset().tables().accessories {
        command(session, Command::WearItem(def.name.clone()))?;
        // The wardrobe follows the items at the next update.
        session.step(2)?;
        session.frame()?;
        let meshes = session.actor_meshes()?;
        if !meshes.iter().any(|mesh| mesh.accessory == Some(def.name.as_str())) {
            undrawn.push(def.name.clone());
        } else if let Some((gap, inside)) = on_head(&meshes, &def.name) {
            accessories.push(Accessory { key: def.name.clone(), gap, inside });
        }
    }
    Ok(Fit { standing: standing.run(), walking: walking.run(), accessories, undrawn })
}

/// The running measures of a run.
#[derive(Default)]
struct Tally {
    updates: u32,
    soles: [Option<Heights>; 2],
    floating: u32,
    worst_hair: f32,
    sunk_hair: u32,
}

impl Tally {
    /// Adds the update the session is at when she is doing `action`.
    fn sample(&mut self, session: &mut Session<'_>, action: &str) -> Result<(), SessionError> {
        if session.state().action.as_deref() != Some(action) {
            return Ok(());
        }
        session.frame()?;
        let meshes = session.actor_meshes()?;
        let soles = [ActorRegion::LeftFoot, ActorRegion::RightFoot].map(|foot| lowest(&meshes, foot));
        let depth = session.physics().hair.penetration.map_or(0.0, |penetration| penetration.body);
        self.add(soles, depth);
        Ok(())
    }

    fn add(&mut self, soles: [Option<f32>; 2], hair_depth: f32) {
        // An update that draws no foot, as while she is out of the room, measures nothing.
        if soles == [None, None] {
            return;
        }
        self.updates += 1;
        for (kept, height) in self.soles.iter_mut().zip(soles) {
            let Some(height) = height else { continue };
            let range = kept.get_or_insert(Heights { min: height, max: height });
            (range.min, range.max) = (range.min.min(height), range.max.max(height));
        }
        self.floating += u32::from(soles.iter().flatten().all(|&height| height > SOLE_TOLERANCE));
        self.worst_hair = self.worst_hair.max(hair_depth);
        self.sunk_hair += u32::from(hair_depth > HAIR_LIMIT);
    }

    fn run(&self) -> Run {
        let share = |count: u32| if self.updates == 0 { 0.0 } else { count as f32 / self.updates as f32 };
        let [left_sole, right_sole] = self.soles;
        Run {
            updates: self.updates,
            left_sole,
            right_sole,
            floating: share(self.floating),
            hair: Hair { worst: self.worst_hair, above: share(self.sunk_hair) },
        }
    }
}

/// The corners of the triangles of `mesh`, each with its region.
fn corners<'a>(mesh: &'a ActorMesh<'_>) -> impl Iterator<Item = (Vec3, ActorRegion)> + 'a {
    mesh.triangles.iter().flatten().filter_map(|&index| {
        let index = index as usize;
        Some((*mesh.vertices.get(index)?, *mesh.regions.get(index)?))
    })
}

/// The height of the lowest drawn vertex of `region`.
fn lowest(meshes: &[ActorMesh<'_>], region: ActorRegion) -> Option<f32> {
    meshes.iter().flat_map(corners).filter(|&(_, found)| found == region).map(|(vertex, _)| vertex[1]).reduce(f32::min)
}

fn of_head(region: ActorRegion) -> bool {
    matches!(region, ActorRegion::Skull | ActorRegion::Head)
}

/// `(gap, inside)` of the accessory `key` against the head of her body; `None` when she does not wear it on the head.
fn on_head(meshes: &[ActorMesh<'_>], key: &str) -> Option<(f32, f32)> {
    let worn: Vec<(Vec3, ActorRegion)> =
        meshes.iter().filter(|mesh| mesh.accessory == Some(key)).flat_map(corners).collect();
    if worn.is_empty() || worn.iter().filter(|(_, region)| of_head(*region)).count() * 2 < worn.len() {
        return None;
    }
    let body = || meshes.iter().filter(|mesh| mesh.accessory.is_none());
    let (sum, count) = body()
        .flat_map(corners)
        .filter(|&(_, region)| region == ActorRegion::Skull)
        .fold(([0.0; 3], 0_u32), |(sum, count), (vertex, _)| (math::add(sum, vertex), count + 1));
    if count == 0 {
        return None;
    }
    let centre = math::scale(sum, 1.0 / count as f32);
    let surface: Vec<[Vec3; 3]> = body()
        .flat_map(|mesh| {
            mesh.triangles.iter().filter_map(|triangle| {
                let mut found = [[0.0; 3]; 3];
                for (corner, &index) in found.iter_mut().zip(triangle) {
                    let index = index as usize;
                    if !of_head(*mesh.regions.get(index)?) {
                        return None;
                    }
                    *corner = *mesh.vertices.get(index)?;
                }
                Some(found)
            })
        })
        .collect();
    clearance(worn.iter().map(|&(vertex, _)| vertex), &surface, centre)
}

/// The smallest clearance of `points` over `surface`, each along the ray from `centre` through it to the outermost
/// triangle it meets, and the share of them under it; `None` when no ray meets the surface.
fn clearance(points: impl Iterator<Item = Vec3>, surface: &[[Vec3; 3]], centre: Vec3) -> Option<(f32, f32)> {
    let (mut gap, mut inside, mut measured) = (f32::INFINITY, 0_u32, 0_u32);
    for point in points {
        let away = math::sub(point, centre);
        let distance = math::length(away);
        if distance <= f32::EPSILON {
            continue;
        }
        let direction = math::scale(away, 1.0 / distance);
        let Some(reach) = surface.iter().filter_map(|&triangle| hit(centre, direction, triangle)).reduce(f32::max)
        else {
            continue;
        };
        measured += 1;
        inside += u32::from(distance < reach);
        gap = gap.min(distance - reach);
    }
    (measured > 0).then_some((gap, inside as f32 / measured as f32))
}

/// How far along the unit `direction` from `origin` the triangle is, whichever way it faces (Möller-Trumbore).
fn hit(origin: Vec3, direction: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let (first, second) = (math::sub(b, a), math::sub(c, a));
    let across = math::cross(direction, second);
    let determinant = math::dot(first, across);
    if determinant.abs() <= f32::EPSILON {
        return None;
    }
    let from = math::sub(origin, a);
    let u = math::dot(from, across) / determinant;
    let up = math::cross(from, first);
    let v = math::dot(direction, up) / determinant;
    if u < 0.0 || v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = math::dot(second, up) / determinant;
    (distance > 0.0).then_some(distance)
}

/// The report file `fit-audit.md`.
fn markdown(report: &Report) -> String {
    let bodies: Vec<(&str, &Fit)> =
        [Some(("installed", &report.installed)), report.base.as_ref().map(|fit| ("base", fit))]
            .into_iter()
            .flatten()
            .collect();
    let mut text = String::from("# Fit audit\n\n");
    let mods = if report.mods.is_empty() {
        "none: the installed body is the base body".to_owned()
    } else {
        report.mods.join(", ")
    };
    let _ = writeln!(text, "Seed {}. Mods: {mods}. Lengths are world units; the floor is at height 0.\n", report.seed);
    let _ = writeln!(text, "## Soles and hair\n");
    let _ = writeln!(
        text,
        "A foot touches within {} of the floor. The hair counts as sunk deeper than {} inside the body.\n",
        report.sole_tolerance, report.hair_limit
    );
    let _ = writeln!(
        text,
        "| Body | Run | Updates | Left sole min..max | Right sole min..max | Neither touches | Hair worst | Hair sunk |"
    );
    let _ = writeln!(text, "|---|---|---|---|---|---|---|---|");
    let range = |heights: Option<Heights>| {
        heights.map_or_else(|| "none".to_owned(), |Heights { min, max }| format!("{min:.2}..{max:.2}"))
    };
    for (body, fit) in &bodies {
        for (name, run) in [("standing", &fit.standing), ("walking", &fit.walking)] {
            let _ = writeln!(
                text,
                "| {body} | {name} | {} | {} | {} | {:.1} % | {:.2} | {:.1} % |",
                run.updates,
                range(run.left_sole),
                range(run.right_sole),
                run.floating * 100.0,
                run.hair.worst,
                run.hair.above * 100.0,
            );
        }
    }
    let _ = writeln!(text, "\n## Accessories on the head\n");
    let _ = writeln!(
        text,
        "Gap is the smallest clearance over the head's surface: above 0 the piece floats, below 0 it is sunk that deep. \
         Inside is the share of its vertices under the surface.\n"
    );
    let heads: String = bodies.iter().map(|(body, _)| format!(" Gap, {body} | Inside, {body} |")).collect();
    let _ = writeln!(text, "| Accessory |{heads}");
    let _ = writeln!(text, "|---|{}", "---|---|".repeat(bodies.len()));
    let mut keys: Vec<&str> = Vec::new();
    for accessory in bodies.iter().flat_map(|(_, fit)| &fit.accessories) {
        if !keys.contains(&accessory.key.as_str()) {
            keys.push(&accessory.key);
        }
    }
    for key in keys {
        let _ = write!(text, "| {key} |");
        for (_, fit) in &bodies {
            let _ = match fit.accessories.iter().find(|accessory| accessory.key == key) {
                Some(found) => write!(text, " {:.2} | {:.0} % |", found.gap, found.inside * 100.0),
                None => write!(text, " none | none |"),
            };
        }
        text.push('\n');
    }
    for (body, fit) in &bodies {
        if !fit.undrawn.is_empty() {
            let _ = writeln!(text, "\nNot drawn when worn, so not measured ({body}): {}.", fit.undrawn.join(", "));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of two triangles at height `y`, around the vertical axis.
    fn ceiling(y: f32) -> [[Vec3; 3]; 2] {
        let [a, b, c, d] = [[-10.0, y, -10.0], [10.0, y, -10.0], [10.0, y, 10.0], [-10.0, y, 10.0]];
        [[a, b, c], [a, c, d]]
    }

    #[test]
    fn clearance_is_positive_over_the_surface_and_negative_under_it() {
        let surface = [ceiling(2.0), ceiling(5.0)].concat();
        let measured = |points: &[Vec3]| clearance(points.iter().copied(), &surface, [0.0; 3]);
        // The outermost surface counts: a vertex between the two is under it.
        assert_eq!(measured(&[[0.0, 7.0, 0.0]]), Some((2.0, 0.0)));
        assert_eq!(measured(&[[0.0, 7.0, 0.0], [0.0, 3.0, 0.0]]), Some((-2.0, 0.5)));
        // A ray that meets nothing measures nothing.
        assert_eq!(measured(&[[0.0, -7.0, 0.0]]), None);
    }

    #[test]
    fn a_run_floats_only_when_neither_foot_touches_the_floor() {
        let mut tally = Tally::default();
        tally.add([Some(0.0), Some(4.0)], 0.0);
        tally.add([Some(2.0), Some(3.0)], 0.75);
        tally.add([Some(SOLE_TOLERANCE), None], 0.25);
        tally.add([Some(-0.5), Some(2.0)], 0.0);
        let run = tally.run();
        assert_eq!(run.updates, 4);
        assert_eq!(run.left_sole, Some(Heights { min: -0.5, max: 2.0 }));
        assert_eq!(run.right_sole, Some(Heights { min: 2.0, max: 4.0 }));
        assert_eq!(run.floating, 0.25);
        assert_eq!(run.hair, Hair { worst: 0.75, above: 0.25 });
    }
}
