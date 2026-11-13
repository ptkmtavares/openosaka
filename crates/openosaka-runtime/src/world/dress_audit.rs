#![expect(
    clippy::expect_used,
    reason = "the audit probes the scene of a world it just built (the body witness, the dress cloth, its views); a missing one is a bug of the engine or the content and ends the run"
)]
//! Dress visibility audit: what the eye sees of the modern dress on the PRESENTED pose (after the visual layer; what the
//! renderer draws), measured against the body capsules and the skinned body mesh, in `modern`, `modern-nosmooth` and `original`
//! (the yardstick: the original game's dress with its six helper colliders).
//!
//! ```text
//! openosaka debug audit dress --out DIR            # flags below; the library entry point is `audit::dress_audit`
//! cargo test --release -p openosaka-runtime --offline --lib dress_audit -- --ignored --nocapture   # default options
//! ```
//!
//! The existing measure of the dress (`DynamicCloth::penetration`, the gates built on it) looks at dress POINTS against the
//! analytic capsules, with the clearance and the push cap of the solver itself. This tool measures what the eye sees:
//!
//! - M1 point depth: for every loose dress point, its depth inside each body capsule (capsule radius only: no clearance, no
//!   tightness, no cap): how many points are deeper than [`DEPTH_SEEN`] and than the profile's `max_push`, the deepest, and
//!   "stuck", the longest run of consecutive sampled updates one point stays deeper than `max_push` in the same capsule (such a
//!   point is never pushed again). Capsules the dress does not meet, and those it leaves out as pin holders, are rows of their own.
//! - M2 triangle pierce: for every drawn dress triangle, the exact distance between the triangle and the axis of each capsule and
//!   of each of the six helper colliders; depth = radius - distance. Triangles deeper than [`PIERCED_TRIANGLE`], the deepest, and
//!   the "between the vertices" case (every vertex outside its capsule, the triangle pierced all the same), per capsule.
//! - M3 skin exposure: in the standing rest pose after the cold seed, the body-mesh vertices the dress covers are marked (the
//!   ray from the vertex along its outward normal meets a dress triangle within [`COVER_RAY`]); per sampled update the same ray
//!   on the current skinned body and dress says `covered` (hit in front), `pierced` (none in front, but the reverse ray meets a
//!   triangle within [`PIERCE_RAY`]: the cloth is inside the body) or `bare` (neither: the skirt rode up or fell away), per bone
//!   group of the body.
//! - M4 shape: how far the hem (the loose points farthest, in links, from the pins) is from where the body carries it rigidly,
//!   and the garment reach as the transition audit defines it.
//!
//! Corpus (that of the transition audit, so the numbers line up): `--seeds` natural seeds (the audit's seed
//! sequence) stepped `--updates` updates each, sampled every `--every` updates; the natural-sequence
//! group (the builders' own queues, `--sequence`); optionally the forced pairs (`--forced`, blend
//! class, 1/`--forced-stride` of the pairs). The sequence and forced groups read the `--play-ms`,
//! `--blend`, `--window` and `--scripts` knobs of the transition audit. The same seed gives the same
//! gameplay in every mode (the presentation never changes the simulation); the report checks it clip by clip.
//!
//! Options ([`DressAuditOptions`]; each is a `--flag` of `debug audit dress`; all optional): `--seeds` (12),
//! `--updates` (36000), `--every` (4), `--sequence` (1; 0 skips), `--forced` (0; 1 adds the forced pairs), `--forced-stride` (8), `--threads`
//! (the cores, at most 8), `--list` (30: rows of the worst-instant tables), `--modes`
//! (`modern,modern-nosmooth,original`) and `--facts` (only the facts of the dress and the body, no audit). The report
//! files are `dress-audit.json` and `dress-audit.md`.
//!
//! Pictures: `--spots seed:update,...` (with `--canvas`, `small`, `medium` or `big`, the default)
//! writes `dress-spots.json`: for each natural-seed instant the screen box (canvas pixels) of the dress and the lower legs, as the
//! camera of that update projects them, for cropping the frames of the MCP server.
//! `--pairs from>to,...` (the same canvas knob; the first of `--modes`) writes `dress-pairs.json`:
//! the replay of each forced pair as the MCP server does it, 220 ticks, with the reach, L2 and the screen box of every tick.
//! `--dump prefix` also writes the natural-group samples as `<prefix>.<mode>.tsv`, for comparing two audits.
use super::{
    audit::{AuditOutput, DressAuditOptions},
    autonomous::Autonomous,
    build::{WorldSpec, with_world},
    input::CameraPointer,
    physics,
    transition_audit::{
        Cfg as TransitionCfg, FORCED_SEED, Script, Visit, clip_name, cycles, default_threads, drive, drive_script,
        scripts,
    },
};
use openosaka_config::{Pacing, VisualOptions};
use openosaka_content::ContentStore;
use openosaka_scene::scene::BodyWitness;
use openosaka_sim::registry::{ENTRIES, Kind};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The model of the dress that is audited: the pink dress. (Two other garment models are attached to the actor; they hold no
/// type-7 cloth that is drawn in ordinary play.)
const DRESS_MODEL: &str = "DYNAMICSCLOTHPINK";
/// A point deeper than this inside a capsule is counted (world units; 0.5 is about a third of the push cap).
const DEPTH_SEEN: f32 = 0.5;
/// A triangle whose depth inside a capsule is more than this is pierced (world units; 1 unit is about 0.7 px at the default camera).
const PIERCED_TRIANGLE: f32 = 1.0;
/// Length of the ray from a body vertex along its outward normal that meets the dress where it covers the vertex (world units).
const COVER_RAY: f32 = 20.0;
/// Length of the reverse ray that finds the cloth inside the body where nothing covers the vertex (world units).
const PIERCE_RAY: f32 = 12.0;
/// A pierced vertex whose reverse ray meets the cloth within this distance has the cloth just under its skin (world units; a
/// thigh is 10 to 16 thick, so a hit much farther than this may be the far side of the limb, not cloth sunk into it).
const PIERCE_SHALLOW: f32 = 3.0;
/// The body capsules count as not moving when no end of one moved more than this since the previous update (world units).
const STILL_BODY: f32 = 0.05;
/// Smallest `t` of a ray hit (world units): a triangle through the origin is not a hit.
const RAY_EPSILON: f32 = 1e-4;
/// Samples a clip needs for its row of a table.
const MIN_CLIP_SAMPLES: usize = 20;
/// Largest hop distance from the pins a count is kept for (further points share the last bucket).
const HOPS: usize = 16;
/// Upper edges (in samples) of the buckets of the run-length histogram of points held deeper than `max_push`.
const RUN_EDGES: [u32; 5] = [1, 3, 9, 24, 99];
const RUN_BUCKETS: usize = RUN_EDGES.len() + 1;
/// Fraction of the seeds' natural-seed spacing of the transition audit (a prime, so consecutive LCG seeds are not correlated).
const SEED_STEP: u32 = 7919;
/// Distinct instants the JSON lists for the sheets (the markdown shows `--list` of them).
const JSON_LIST: usize = 200;
/// Updates two listed instants of one run must be apart (a pose held for seconds is one instant, not thirty).
const SEPARATION: u32 = 240;
/// Padding of the crop box of a spot around the projected dress and lower legs (fraction of its larger side).
const SPOT_PAD: f32 = 0.18;
/// Ankle clearance added under the lower leg capsules for the crop box (world units): the foot.
const FOOT_DROP: f32 = 14.0;

// ---------------------------------------------------------------- configuration

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
enum Mode {
    Modern,
    ModernNoSmooth,
    Original,
}

impl Mode {
    const ALL: [Mode; 3] = [Mode::Modern, Mode::ModernNoSmooth, Mode::Original];
    fn name(self) -> &'static str {
        match self {
            Mode::Modern => "modern",
            Mode::ModernNoSmooth => "modern-nosmooth",
            Mode::Original => "original",
        }
    }
    fn visual(self) -> VisualOptions {
        match self {
            Mode::Modern => VisualOptions::default(),
            Mode::ModernNoSmooth => VisualOptions { smooth_transitions: false, ..VisualOptions::default() },
            Mode::Original => VisualOptions::original(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
enum Group {
    Natural,
    Sequence,
    Forced,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Group::Natural => "natural",
            Group::Sequence => "natural-sequence",
            Group::Forced => "forced",
        }
    }
}

struct Cfg<'a> {
    /// The imported content every world of the audit is built from.
    content: &'a ContentStore,
    seeds: u32,
    updates: u32,
    every: u32,
    sequence: bool,
    forced: bool,
    forced_stride: usize,
    threads: usize,
    list: usize,
    modes: Vec<Mode>,
    facts_only: bool,
}

impl<'a> Cfg<'a> {
    /// Resolves `options` against `content`; a malformed mode list is an error.
    fn new(content: &'a ContentStore, options: &DressAuditOptions) -> Result<Self, String> {
        let modes = options
            .modes
            .split(',')
            .map(|name| {
                Mode::ALL.into_iter().find(|mode| mode.name() == name.trim()).ok_or_else(|| {
                    format!("`modes` must list modern, modern-nosmooth and/or original, found `{}`", name.trim())
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            content,
            seeds: options.seeds,
            updates: options.updates,
            every: options.every.max(1),
            sequence: options.sequence,
            forced: options.forced,
            forced_stride: options.forced_stride.max(1),
            threads: options.threads.unwrap_or_else(default_threads).max(1),
            list: options.list,
            modes,
            facts_only: options.facts,
        })
    }
}

// ---------------------------------------------------------------- geometry

type V = [f32; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: V, k: f32) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: V) -> V {
    let n = length(a);
    if n > 0.0 { scale(a, 1.0 / n) } else { a }
}

/// Squared length under which a segment is a point.
const POINT_SQUARED: f32 = 1e-12;

/// The point of the segment `a b` nearest to `p`.
fn closest_on_segment(p: V, a: V, b: V) -> V {
    let ab = sub(b, a);
    let squared = dot(ab, ab);
    if squared <= POINT_SQUARED {
        return a;
    }
    add(a, scale(ab, (dot(sub(p, a), ab) / squared).clamp(0.0, 1.0)))
}

fn point_segment_distance(p: V, a: V, b: V) -> f32 {
    length(sub(p, closest_on_segment(p, a, b)))
}

/// The point of the triangle `a b c` nearest to `p` (Ericson, Real-Time Collision Detection 5.1.5); `None` for a degenerate triangle.
fn closest_on_triangle(p: V, a: V, b: V, c: V) -> Option<V> {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return Some(a);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return Some(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return Some(add(a, scale(ab, d1 / (d1 - d3))));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return Some(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return Some(add(a, scale(ac, d2 / (d2 - d6))));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return Some(add(b, scale(sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)))));
    }
    let sum = va + vb + vc;
    if sum == 0.0 || !sum.is_finite() {
        return None;
    }
    let (v, w) = (vb / sum, vc / sum);
    Some(add(a, add(scale(ab, v), scale(ac, w))))
}

/// The distance of `p` to the triangle `a b c`; a degenerate triangle is its three edges.
fn point_triangle_distance(p: V, a: V, b: V, c: V) -> f32 {
    match closest_on_triangle(p, a, b, c) {
        Some(q) => length(sub(p, q)),
        None => {
            [(a, b), (b, c), (c, a)].iter().map(|&(u, v)| point_segment_distance(p, u, v)).fold(f32::INFINITY, f32::min)
        }
    }
}

/// The distance between the segments `p1 q1` and `p2 q2` (Ericson 5.1.9); a segment may be a point.
fn segment_segment_distance(p1: V, q1: V, p2: V, q2: V) -> f32 {
    let (d1, d2, r) = (sub(q1, p1), sub(q2, p2), sub(p1, p2));
    let (a, e, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    if a <= POINT_SQUARED && e <= POINT_SQUARED {
        return length(r);
    }
    let (s, t);
    if a <= POINT_SQUARED {
        (s, t) = (0.0, (f / e).clamp(0.0, 1.0));
    } else {
        let c = dot(d1, r);
        if e <= POINT_SQUARED {
            (s, t) = ((-c / a).clamp(0.0, 1.0), 0.0);
        } else {
            let b = dot(d1, d2);
            let denominator = a * e - b * b;
            let mut s_now =
                if denominator > f32::EPSILON * a * e { ((b * f - c * e) / denominator).clamp(0.0, 1.0) } else { 0.0 };
            let t_now = (b * s_now + f) / e;
            if t_now < 0.0 {
                s_now = (-c / a).clamp(0.0, 1.0);
                (s, t) = (s_now, 0.0);
            } else if t_now > 1.0 {
                s_now = ((b - c) / a).clamp(0.0, 1.0);
                (s, t) = (s_now, 1.0);
            } else {
                (s, t) = (s_now, t_now);
            }
        }
    }
    length(sub(add(p1, scale(d1, s)), add(p2, scale(d2, t))))
}

/// Whether the segment `p q` crosses the triangle `a b c` (a segment in its plane does not: its distance is then the distance to the
/// edges or the ends).
fn segment_crosses_triangle(p: V, q: V, a: V, b: V, c: V) -> bool {
    let n = cross(sub(b, a), sub(c, a));
    let d = sub(q, p);
    let denominator = dot(n, d);
    if denominator == 0.0 {
        return false;
    }
    let t = dot(n, sub(a, p)) / denominator;
    if !(0.0..=1.0).contains(&t) {
        return false;
    }
    let x = add(p, scale(d, t));
    let inside = |u: V, v: V| dot(cross(sub(v, u), sub(x, u)), n) >= 0.0;
    inside(a, b) && inside(b, c) && inside(c, a)
}

/// The exact distance between the segment `p q` and the triangle `a b c`: zero when they cross, else the least of the two ends to the
/// triangle and the segment to its three edges.
fn segment_triangle_distance(p: V, q: V, a: V, b: V, c: V) -> f32 {
    if segment_crosses_triangle(p, q, a, b, c) {
        return 0.0;
    }
    let ends = point_triangle_distance(p, a, b, c).min(point_triangle_distance(q, a, b, c));
    [(a, b), (b, c), (c, a)].iter().fold(ends, |best, &(u, v)| best.min(segment_segment_distance(p, q, u, v)))
}

/// Where the ray `origin + t dir` meets the triangle `a b c`, from either side (Moeller-Trumbore); `t` beyond [`RAY_EPSILON`].
fn ray_triangle(origin: V, dir: V, a: V, b: V, c: V) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inverse = 1.0 / det;
    let from = sub(origin, a);
    let u = dot(from, p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(from, e1);
    let v = dot(dir, q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inverse;
    (t > RAY_EPSILON).then_some(t)
}

type Box3 = [V; 2];

fn box_of(points: &[V]) -> Box3 {
    points.iter().fold([[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]], |[lo, hi], p| {
        [std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k]))]
    })
}

fn boxes_meet(a: &Box3, b: &Box3) -> bool {
    (0..3).all(|k| a[0][k] <= b[1][k] && a[1][k] >= b[0][k])
}

// ---------------------------------------------------------------- the setup (read-only, shared by the workers)

/// What a collider row of the audit is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// A body capsule the dress meets and does not leave out: the dress collides with it.
    Collider,
    /// A body capsule the dress meets but leaves out, being pinned inside it.
    Excluded,
    /// A body capsule the dress does not meet (arms, the hair's).
    Other,
    /// One of the six helper colliders of the dress.
    Helper,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::Collider => "collider",
            Role::Excluded => "excluded (pin holder)",
            Role::Other => "not a dress collider",
            Role::Helper => "helper",
        }
    }
}

struct Row {
    name: String,
    role: Role,
    /// A row of the leg metric L: the thigh helpers, the shins and the feet.
    leg: bool,
}

/// The facts of the base dress and body, printed with the report.
struct Facts {
    text: String,
    json: String,
}

struct Setup {
    cloth: usize,
    triangles: Vec<[u32; 3]>,
    max_push: f32,
    rows: Vec<Row>,
    /// The real links `(a, b, rest length)` (the zero-length welds left out).
    links: Vec<(u32, u32, f32)>,
    /// Per triangle: no vertex is pinned (the triangles of the leg metric L2).
    free_tri: Vec<bool>,
    /// Per point: loose and at least 2 hops from a pin (the points of the leg metric L1).
    eligible: Vec<bool>,
    /// Hop distance of every point from the nearest pin.
    hops: Vec<u32>,
    /// The loose points of the last row: the largest hop distance.
    hem: Vec<usize>,
    /// The body-mesh vertices the dress covers in the standing rest pose after the cold seed.
    mask: Vec<u32>,
    /// Per body-mesh vertex: its group (an index into `groups`; `GROUP_NONE` for the vertices outside the mask).
    group_of: Vec<u8>,
    groups: Vec<String>,
    facts: Facts,
}

const GROUP_NONE: u8 = u8::MAX;

fn spec<'a>(
    content: &'a ContentStore,
    mode: Mode,
    pointer: &'a CameraPointer,
    seed: u32,
    resolution: u8,
) -> WorldSpec<'a> {
    WorldSpec {
        content,
        seed: Some(seed),
        world_seconds: None,
        pacing: Pacing::Modern,
        visual: mode.visual(),
        resolution: Some(resolution),
        camera_auto: None,
        hirahira: None,
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        headless: true,
        clicks: vec![],
        autobuy_ms: None,
        quiet: true,
        journal: None,
        pointer,
        persistence: None,
    }
}

/// The medium canvas, the one of the transition audit.
const MEDIUM: u8 = 1;

struct Instant<'a> {
    points: &'a [V],
    loose: &'a [bool],
    rigid: &'a [V],
    /// `(a, b, radius)` of every row.
    shapes: Vec<(V, V, f32)>,
    skin: &'a [(V, V)],
}

/// Hop distance of every point from the nearest pin over the links (`u32::MAX` for a point no pin reaches).
fn hop_distances(count: usize, links: &[(u32, u32, f32)], loose: &[bool]) -> Vec<u32> {
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); count];
    for &(a, b, _) in links {
        near[a as usize].push(b as usize);
        near[b as usize].push(a as usize);
    }
    let mut hops = vec![u32::MAX; count];
    let mut queue: std::collections::VecDeque<usize> = (0..count).filter(|&i| !loose[i]).collect();
    for &i in &queue {
        hops[i] = 0;
    }
    while let Some(i) = queue.pop_front() {
        for &j in &near[i] {
            if hops[j] == u32::MAX {
                hops[j] = hops[i] + 1;
                queue.push_back(j);
            }
        }
    }
    hops
}

/// Facing share (the normal along the body's forward) above which a vertex of the hips faces front or back.
const FACING: f32 = 0.35;
/// Share of the normal pointing down above which a vertex of the hips is the underside (the crotch).
const UNDERSIDE: f32 = 0.5;

/// The group of a body-mesh vertex: its bone, the hips and the torso split by where the normal faces (`forward` is the direction
/// the body faces on the floor in the pose the groups are made in).
fn group_label(bone: &str, normal: V, forward: V) -> String {
    let facing = dot(normal, forward);
    let side = |front: &str, back: &str, other: &str| {
        if facing >= FACING {
            front
        } else if facing <= -FACING {
            back
        } else {
            other
        }
        .to_string()
    };
    match bone {
        "koshi" if normal[1] < -UNDERSIDE => "hips: crotch (underside)".to_string(),
        "koshi" => side("hips: front", "hips: back", "hips: side"),
        "spine1" | "spine2" => side("belly/chest (front)", "back", "torso side"),
        "legL1" => "thigh L".to_string(),
        "legR1" => "thigh R".to_string(),
        "LegL2" | "ashiL1" => "shin L".to_string(),
        "LegR2" | "ashiR1" => "shin R".to_string(),
        other => other.to_string(),
    }
}

fn build_setup(content: &ContentStore) -> Result<Setup, String> {
    let pointer = CameraPointer::default();
    let original = with_world(spec(content, Mode::Original, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        Ok(setup_of(&mut world))
    })
    .map_err(|error| format!("the setup world: {error}"))?;
    // The same instant of the modern dress: the coverage of the standing rest pose must not depend on the dress that is worn.
    let modern_covered = with_world(spec(content, Mode::Modern, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        Ok(covered_vertices(&mut world, original.cloth, &original.triangles))
    })
    .map_err(|error| format!("the modern setup world: {error}"))?;
    let mut setup = original;
    let same = setup.mask.iter().filter(|v| modern_covered.contains(v)).count();
    let _ = writeln!(
        setup.facts.text,
        "- coverage of the standing rest pose (mask of M3): {} body vertices; the modern dress covers {} of them at the same instant ({} vertices it covers that the original does not)",
        setup.mask.len(),
        same,
        modern_covered.iter().filter(|v| !setup.mask.contains(v)).count()
    );
    Ok(setup)
}

/// The body-mesh vertices covered by the dress triangles right now (the rest-pose mask rule), for any world.
fn covered_vertices(world: &mut Autonomous<'_>, cloth: usize, triangles: &[[u32; 3]]) -> Vec<u32> {
    let mut witness = world.scene.body_witness().expect("witness");
    world.scene.observe_body(&mut witness).expect("observe");
    let points: Vec<V> = world.scene.cloth_states().nth(cloth).map(|(p, _)| p.to_vec()).unwrap_or_default();
    let boxes = triangle_boxes(&points, triangles);
    let skin = witness.skin();
    let ignored = witness.vertex_bones();
    (0..skin.len())
        .filter(|&v| !ignored[v].1)
        .filter(|&v| hit_ray(skin[v].0, unit(skin[v].1), COVER_RAY, &points, triangles, &boxes))
        .map(|v| v as u32)
        .collect()
}

fn triangle_boxes(points: &[V], triangles: &[[u32; 3]]) -> Vec<Box3> {
    triangles.iter().map(|t| box_of(&t.map(|i| points[i as usize]))).collect()
}

/// The distance at which the ray from `origin` along `dir` first meets a triangle, within `max`.
fn nearest_hit(origin: V, dir: V, max: f32, points: &[V], triangles: &[[u32; 3]], boxes: &[Box3]) -> Option<f32> {
    let end = add(origin, scale(dir, max));
    let window = box_of(&[origin, end]);
    triangles
        .iter()
        .zip(boxes)
        .filter(|(_, b)| boxes_meet(&window, b))
        .filter_map(|(t, _)| {
            ray_triangle(origin, dir, points[t[0] as usize], points[t[1] as usize], points[t[2] as usize])
        })
        .filter(|&hit| hit <= max)
        .reduce(f32::min)
}

/// Whether the ray from `origin` along `dir` meets a triangle within `max`.
fn hit_ray(origin: V, dir: V, max: f32, points: &[V], triangles: &[[u32; 3]], boxes: &[Box3]) -> bool {
    let end = add(origin, scale(dir, max));
    let window = box_of(&[origin, end]);
    triangles.iter().zip(boxes).any(|(t, b)| {
        boxes_meet(&window, b)
            && ray_triangle(origin, dir, points[t[0] as usize], points[t[1] as usize], points[t[2] as usize])
                .is_some_and(|hit| hit <= max)
    })
}

fn setup_of(world: &mut Autonomous<'_>) -> Setup {
    let shapes = world.scene.cloth_shapes();
    let cloth = shapes.iter().position(|shape| shape.model == DRESS_MODEL).expect("the pink dress");
    let shape = &shapes[cloth];
    let view = world.scene.cloth_views().expect("views").swap_remove(cloth);
    let mut witness = world.scene.body_witness().expect("witness");
    world.scene.observe_body(&mut witness).expect("observe");
    let (points, loose): (Vec<V>, Vec<bool>) =
        world.scene.cloth_states().nth(cloth).map(|(p, l)| (p.to_vec(), l.to_vec())).expect("cloth state");
    let held = witness.held_by_pins(&points, &loose);
    let capsules = witness.capsules();
    let mut rows: Vec<Row> = capsules
        .iter()
        .enumerate()
        .map(|(slot, capsule)| {
            let excluded = held >> slot & 1 == 1 && capsule.derivable;
            let role = match (capsule.dress, excluded) {
                (true, false) => Role::Collider,
                (true, true) => Role::Excluded,
                (false, _) => Role::Other,
            };
            Row { name: capsule.name.clone(), role, leg: is_leg_capsule(&capsule.name) }
        })
        .collect();
    let helpers = view.helpers.expect("helper colliders");
    rows.extend((0..helpers.len()).map(|i| Row { name: format!("helper {i}"), role: Role::Helper, leg: i < 2 }));

    let triangles = shape.triangles.clone();
    let hops = hop_distances(points.len(), &shape.links, &loose);
    let farthest = hops.iter().zip(&loose).filter(|(h, l)| **l && **h != u32::MAX).map(|(h, _)| *h).max().unwrap_or(0);
    let hem: Vec<usize> = (0..points.len()).filter(|&i| loose[i] && hops[i] == farthest).collect();

    // The facts.
    let mut text = String::new();
    let mut json = String::new();
    let link_lengths: Vec<f32> = shape.links.iter().map(|l| l.2).filter(|&rest| rest > 0.01).collect();
    let welds = shape.links.len() - link_lengths.len();
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    let edges: Vec<f32> = triangles
        .iter()
        .flat_map(|t| {
            let p = t.map(|i| points[i as usize]);
            [length(sub(p[0], p[1])), length(sub(p[1], p[2])), length(sub(p[2], p[0]))]
        })
        .collect();
    let _ = writeln!(text, "- model `{}`, geometry `{}`", shape.model, shape.geometry);
    let _ = writeln!(
        text,
        "- points {} (pinned {}, loose {}), links {} ({} welds at zero rest length, {} real links), triangles {}",
        points.len(),
        loose.iter().filter(|l| !**l).count(),
        loose.iter().filter(|l| **l).count(),
        shape.links.len(),
        welds,
        link_lengths.len(),
        triangles.len()
    );
    let (lmin, lmax) = link_lengths.iter().fold((f32::INFINITY, 0.0_f32), |(lo, hi), &l| (lo.min(l), hi.max(l)));
    let _ = writeln!(
        text,
        "- link rest length (real links): mean {:.3}, min {:.3}, max {:.3}; mean triangle edge at the cold seed {:.3}",
        mean(&link_lengths),
        lmin,
        lmax,
        mean(&edges)
    );
    let _ = writeln!(
        text,
        "- hop distance from the pins: farthest {} links; the last row (the hem) holds {} loose points",
        farthest,
        hem.len()
    );
    let _ = writeln!(text, "- effective profile of the material: `{:?}`", shape.profile);
    let holders: Vec<&str> =
        capsules.iter().enumerate().filter(|(slot, _)| held >> slot & 1 == 1).map(|(_, c)| c.name.as_str()).collect();
    let _ = writeln!(
        text,
        "- body capsules that hold a pinned point at the cold seed: {} (the dress leaves out those of them whose descriptor left `meets` to the default: {})",
        if holders.is_empty() { "none".to_string() } else { holders.join(", ") },
        capsules.iter().filter(|c| c.derivable).count()
    );
    let _ = writeln!(text, "\n|row|role|radius|axis at the cold seed (a -> b)|\n|---|---|---|---|");
    let helper_shapes: Vec<(V, V, f32)> = helpers.to_vec();
    for (index, row) in rows.iter().enumerate() {
        let (a, b, radius) = if index < capsules.len() {
            (capsules[index].a, capsules[index].b, capsules[index].radius)
        } else {
            helper_shapes[index - capsules.len()]
        };
        let _ = writeln!(
            text,
            "|{}|{}|{:.3}|({:.1}, {:.1}, {:.1}) -> ({:.1}, {:.1}, {:.1})|",
            row.name,
            row.role.name(),
            radius,
            a[0],
            a[1],
            a[2],
            b[0],
            b[1],
            b[2]
        );
    }
    let _ = write!(
        json,
        "{{\"points\":{},\"loose\":{},\"links\":{},\"welds\":{},\"triangles\":{},\"link_mean\":{:.4},\"link_min\":{:.4},\"link_max\":{:.4},\"triangle_edge_mean\":{:.4},\"hem_points\":{},\"hem_hops\":{},\"rows\":[",
        points.len(),
        loose.iter().filter(|l| **l).count(),
        shape.links.len(),
        welds,
        triangles.len(),
        mean(&link_lengths),
        lmin,
        lmax,
        mean(&edges),
        hem.len(),
        farthest
    );
    for (index, row) in rows.iter().enumerate() {
        let radius =
            if index < capsules.len() { capsules[index].radius } else { helper_shapes[index - capsules.len()].2 };
        let _ = write!(
            json,
            "{}{{\"name\":\"{}\",\"role\":\"{}\",\"radius\":{:.4}}}",
            if index == 0 { "" } else { "," },
            row.name,
            row.role.name(),
            radius
        );
    }
    json.push_str("]}");

    // The body groups.
    let skin = witness.skin();
    let bone_names = witness.bone_names();
    let vertex_bones = witness.vertex_bones();
    let forward = forward_of(&witness);
    let boxes = triangle_boxes(&points, &triangles);
    let mask: Vec<u32> = (0..skin.len())
        .filter(|&v| !vertex_bones[v].1)
        .filter(|&v| hit_ray(skin[v].0, unit(skin[v].1), COVER_RAY, &points, &triangles, &boxes))
        .map(|v| v as u32)
        .collect();
    let mut groups: Vec<String> = Vec::new();
    let mut group_of = vec![GROUP_NONE; skin.len()];
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for &v in &mask {
        let label =
            group_label(&bone_names[usize::from(vertex_bones[v as usize].0)], unit(skin[v as usize].1), forward);
        *counts.entry(label.clone()).or_default() += 1;
        let slot = groups.iter().position(|g| *g == label).unwrap_or_else(|| {
            groups.push(label);
            groups.len() - 1
        });
        group_of[v as usize] = u8::try_from(slot).unwrap_or(GROUP_NONE - 1);
    }
    let _ = writeln!(
        text,
        "\n- body mesh: {} vertices, {} triangles, {} bones; the dress covers {} vertices at rest, per group:",
        skin.len(),
        witness.triangles().len(),
        bone_names.len(),
        mask.len()
    );
    for (label, n) in &counts {
        let _ = writeln!(text, "  - {label}: {n}");
    }
    let _ = writeln!(
        text,
        "- forward of the body (from the feet): ({:.2}, {:.2}, {:.2})",
        forward[0], forward[1], forward[2]
    );
    let (low, high) =
        points.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
    let _ = writeln!(text, "- height of the dress points at the cold seed: {low:.1} (lowest) .. {high:.1} (highest)");
    let _ = writeln!(
        text,
        "\n|bone of the body mesh|vertices it carries the most|covered at rest|height of the covered ones (min .. max)|\n|---|---|---|---|"
    );
    for (slot, name) in bone_names.iter().enumerate() {
        let carried: Vec<usize> = (0..skin.len()).filter(|&v| usize::from(vertex_bones[v].0) == slot).collect();
        let covered: Vec<f32> = mask
            .iter()
            .filter(|&&v| usize::from(vertex_bones[v as usize].0) == slot)
            .map(|&v| skin[v as usize].0[1])
            .collect();
        let (lo, hi) = covered.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &y| (lo.min(y), hi.max(y)));
        let _ = writeln!(
            text,
            "|{name}|{}{}|{}|{}|",
            carried.len(),
            if carried.iter().any(|&v| vertex_bones[v].1) { " (ignored by the dress: arm)" } else { "" },
            covered.len(),
            if covered.is_empty() { "-".to_string() } else { format!("{lo:.1} .. {hi:.1}") }
        );
    }
    let links: Vec<(u32, u32, f32)> = shape.links.iter().copied().filter(|l| l.2 > 0.01).collect();
    let free_tri: Vec<bool> = triangles.iter().map(|t| t.iter().all(|&v| loose[v as usize])).collect();
    let eligible: Vec<bool> = (0..points.len()).map(|i| loose[i] && hops[i] >= 2).collect();
    Setup {
        cloth,
        triangles,
        max_push: max_push_of(shape),
        rows,
        links,
        free_tri,
        eligible,
        hops,
        hem,
        mask,
        group_of,
        groups,
        facts: Facts { text, json },
    }
}

/// The body capsules of the leg metric L: the shins and the feet (the thighs are helpers 0 and 1).
fn is_leg_capsule(name: &str) -> bool {
    matches!(name, "LegL2->ashiL1" | "LegR2->ashiR1" | "ashiL1->ashiL2" | "ashiR1->ashiR2")
}

fn max_push_of(shape: &openosaka_scene::scene::ClothShape) -> f32 {
    shape.profile.max_push
}

/// The direction the body faces on the floor: from the ankle to the mean of the vertices the foot bone carries.
fn forward_of(witness: &BodyWitness) -> V {
    let (skin, bones, names) = (witness.skin(), witness.vertex_bones(), witness.bone_names());
    let mut sum = [0.0_f32; 3];
    for foot in ["ashiL2", "ashiR2"] {
        let Some(slot) = names.iter().position(|n| n == foot) else { continue };
        let ankle =
            witness.capsules().iter().find(|c| c.name.ends_with(&format!("->{foot}"))).map(|c| c.b).unwrap_or([0.0; 3]);
        let carried: Vec<V> = (0..skin.len()).filter(|&v| usize::from(bones[v].0) == slot).map(|v| skin[v].0).collect();
        if carried.is_empty() {
            continue;
        }
        let mean = scale(carried.iter().fold([0.0; 3], |s, p| add(s, *p)), 1.0 / carried.len() as f32);
        sum = add(sum, sub(mean, ankle));
    }
    sum[1] = 0.0;
    unit(sum)
}

// ---------------------------------------------------------------- samples

/// What one row (a capsule or a helper) says of one sampled update.
#[derive(Clone, Copy, Default)]
struct RowSample {
    /// Loose points deeper than [`DEPTH_SEEN`] / than `max_push`, and the deepest.
    pts_seen: u16,
    pts_push: u16,
    pt_max: f32,
    /// Triangles deeper than [`PIERCED_TRIANGLE`], those of them with every vertex outside the capsule, and the deepest.
    tri_over: u16,
    tri_between: u16,
    tri_max: f32,
}

#[derive(Clone)]
struct Sample {
    group: Group,
    id: u32,
    /// Updates of the world run, this one included: `world_step(update)` of the MCP server lands on the same state.
    update: u32,
    clip: u16,
    /// M1 over the collider rows (distinct points).
    pts_seen: u32,
    pts_push: u32,
    depth_max: f32,
    /// Longest run (sampled updates) any point is now deeper than `max_push` in the same collider.
    stuck: u32,
    helper_pts_push: u32,
    helper_depth_max: f32,
    /// What the solver's own measure says (`Penetration::body`; 0 for `original`, which has none).
    solver_depth: f32,
    /// M2 over the collider rows (distinct triangles).
    tris: u32,
    between: u32,
    tri_depth: f32,
    helper_tris: u32,
    helper_tri_depth: f32,
    rows: Vec<RowSample>,
    /// M3 over the mask: counts and shares (percent of the mask).
    covered: u32,
    pierced: u32,
    bare: u32,
    pierced_pct: f32,
    bare_pct: f32,
    bad_pct: f32,
    /// The pierced vertices whose cloth is within [`PIERCE_SHALLOW`] under the skin, percent of the mask.
    shallow_pct: f32,
    by_group: Vec<[u32; 3]>,
    /// M4: the hem against where the body carries it, the garment reach, the presented body's distance from the authoritative one.
    hem_mean: f32,
    hem_max: f32,
    hem_rise: f32,
    reach: f32,
    deviation: f32,
    /// L1 over the leg rows, the points at least 2 hops from a pin: deeper than [`DEPTH_SEEN`] / than `max_push`, the deepest,
    /// the longest run (sampled updates) one is deeper than `max_push` in the same leg row.
    l1_seen: u32,
    l1_push: u32,
    l1_depth: f32,
    l_stuck: u32,
    /// L2: the triangles with no pinned vertex deeper than [`PIERCED_TRIANGLE`] in a leg row, and the deepest.
    l2_tris: u32,
    l2_depth: f32,
    /// Share of the real links (percent) stretched over 1.25x / 1.5x their rest length, and the largest ratio.
    stretch_125: f32,
    stretch_150: f32,
    stretch_max: f32,
    /// The body capsules moved at most [`STILL_BODY`] since the previous update, and then how far the loose points moved in it:
    /// the mean, the largest and the 99th percentile over the points.
    still: bool,
    jit_mean: f32,
    jit_max: f32,
    jit_p99: f32,
    /// The clip that played before the current one (0: none), to name the pair of a forced transition.
    from: u16,
}

/// Run-lengths and depth by distance from the pins of the points held deeper than `max_push`, over a run.
#[derive(Clone, Default)]
struct Deep {
    instances: u64,
    runs: [u64; RUN_BUCKETS],
    by_hop: [u64; HOPS],
    /// Longest run: sampled updates, the point, the capsule, the update it ended at.
    longest: (u32, usize, usize, u32),
    points: std::collections::BTreeSet<usize>,
}

struct RunOut {
    mode: Mode,
    group: Group,
    id: u32,
    samples: Vec<Sample>,
    /// The clip of every update of the run (0: none).
    clips: Vec<u16>,
    hidden: u32,
    deep: Deep,
}

fn bucket(length: u32) -> usize {
    RUN_EDGES.iter().position(|&edge| length <= edge).unwrap_or(RUN_EDGES.len())
}

/// What the previous update left, for the jitter of the dress at rest.
struct Snap {
    update: u32,
    points: Vec<V>,
    bodies: Vec<(V, V, f32)>,
}

struct Observer<'a> {
    setup: &'a Setup,
    every: u32,
    mode: Mode,
    group: Group,
    id: u32,
    witness: Option<BodyWitness>,
    count: u32,
    clips: Vec<u16>,
    samples: Vec<Sample>,
    hidden: u32,
    /// Per (point, row): the run of consecutive sampled updates the point has been deeper than `max_push`.
    runs: Vec<u32>,
    last_sampled: Option<u32>,
    deep: Deep,
    /// The clip playing now and the one before it (0: none).
    cur_clip: u16,
    from_clip: u16,
    snap: Option<Snap>,
}

impl<'a> Observer<'a> {
    fn new(setup: &'a Setup, cfg: &Cfg, mode: Mode, group: Group, id: u32) -> Self {
        Self {
            setup,
            every: cfg.every,
            mode,
            group,
            id,
            witness: None,
            count: 0,
            clips: Vec::new(),
            samples: Vec::new(),
            hidden: 0,
            runs: Vec::new(),
            last_sampled: None,
            deep: Deep::default(),
            cur_clip: 0,
            from_clip: 0,
            snap: None,
        }
    }

    /// One update of the world was run: note its clip and, every `every` updates, measure the dress; the update before a
    /// measured one is snapshotted for the jitter.
    fn after(&mut self, world: &mut Autonomous<'_>) {
        self.count += 1;
        let clip = world.sim.controller().current().map_or(0, |i| u16::try_from(i + 1).unwrap_or(u16::MAX));
        self.clips.push(clip);
        if clip != 0 && clip != self.cur_clip {
            self.from_clip = self.cur_clip;
            self.cur_clip = clip;
        }
        if self.count.is_multiple_of(self.every) {
            self.sample(world);
        }
        if (self.count + 1).is_multiple_of(self.every) {
            self.snapshot(world);
        }
    }

    /// The points of the dress and the body capsules of this update, kept for the next one.
    fn snapshot(&mut self, world: &mut Autonomous<'_>) {
        let mut witness = match self.witness.take() {
            Some(witness) => witness,
            None => world.scene.body_witness().expect("witness"),
        };
        world.scene.observe_body(&mut witness).expect("observe");
        let points: Vec<V> =
            world.scene.cloth_states().nth(self.setup.cloth).map(|(p, _)| p.to_vec()).expect("cloth state");
        let bodies = witness.capsules().iter().map(|c| (c.a, c.b, c.radius)).collect();
        self.witness = Some(witness);
        self.snap = Some(Snap { update: self.count, points, bodies });
    }

    /// Measures the dress now.
    fn sample(&mut self, world: &mut Autonomous<'_>) {
        let setup = self.setup;
        let views = world.scene.cloth_views().expect("cloth views");
        if !views[setup.cloth].drawn {
            self.hidden += 1;
            self.last_sampled = None;
            return;
        }
        let mut witness = match self.witness.take() {
            Some(witness) => witness,
            None => world.scene.body_witness().expect("witness"),
        };
        world.scene.observe_body(&mut witness).expect("observe");
        let (points, loose): (Vec<V>, Vec<bool>) =
            world.scene.cloth_states().nth(setup.cloth).map(|(p, l)| (p.to_vec(), l.to_vec())).expect("cloth state");
        let view = &views[setup.cloth];
        let helpers = view.helpers.expect("helpers");
        let capsules = witness.capsules();
        let mut shapes: Vec<(V, V, f32)> = capsules.iter().map(|c| (c.a, c.b, c.radius)).collect();
        shapes.extend(helpers);
        let instant = Instant { points: &points, loose: &loose, rigid: &view.rigid, shapes, skin: witness.skin() };
        let reach = physics::cloth_pieces(world).get(setup.cloth).map_or(0.0, |piece| piece.reach);
        let solver_depth =
            world.scene.cloth_penetrations().and_then(|found| found.get(setup.cloth).map(|p| p.body)).unwrap_or(0.0);
        let deviation = physics::body_deviation(world).max;
        let continues = self.last_sampled == Some(self.count - self.every);
        self.last_sampled = Some(self.count);
        if !continues || self.runs.len() != points.len() * setup.rows.len() {
            self.close_runs();
            self.runs = vec![0; points.len() * setup.rows.len()];
        }
        let mut sample = measure(setup, &instant, &mut self.runs, &mut self.deep, self.count);
        sample.group = self.group;
        sample.id = self.id;
        sample.update = self.count;
        sample.clip = *self.clips.last().unwrap_or(&0);
        sample.reach = reach;
        sample.solver_depth = solver_depth;
        sample.deviation = deviation;
        sample.from = self.from_clip;
        if let Some(snap) = self.snap.take().filter(|snap| snap.update + 1 == self.count) {
            let bodies: Vec<(V, V, f32)> = capsules.iter().map(|c| (c.a, c.b, c.radius)).collect();
            let body_moved = bodies.len() != snap.bodies.len()
                || bodies.iter().zip(&snap.bodies).any(|(now, before)| {
                    length(sub(now.0, before.0)).max(length(sub(now.1, before.1))).max((now.2 - before.2).abs())
                        > STILL_BODY
                });
            let mut moved: Vec<f32> =
                (0..points.len()).filter(|&i| loose[i]).map(|i| length(sub(points[i], snap.points[i]))).collect();
            if !body_moved && !moved.is_empty() {
                moved.sort_by(f32::total_cmp);
                sample.still = true;
                sample.jit_mean = moved.iter().sum::<f32>() / moved.len() as f32;
                sample.jit_max = moved[moved.len() - 1];
                sample.jit_p99 = moved[(((moved.len() - 1) as f64) * 0.99).round() as usize];
            }
        }
        self.witness = Some(witness);
        self.samples.push(sample);
    }

    /// The runs still open end here (the world, or the continuity of the samples, ended).
    fn close_runs(&mut self) {
        let rows = self.setup.rows.len().max(1);
        for (k, &run) in self.runs.iter().enumerate() {
            if run > 0 && self.setup.rows[k % rows].role == Role::Collider {
                self.deep.runs[bucket(run)] += 1;
            }
        }
        self.runs.clear();
    }

    fn finish(mut self) -> RunOut {
        self.close_runs();
        RunOut {
            mode: self.mode,
            group: self.group,
            id: self.id,
            samples: self.samples,
            clips: self.clips,
            hidden: self.hidden,
            deep: self.deep,
        }
    }
}

/// Measures one instant (see the module documentation): M1, M2, M3 and M4.
fn measure(setup: &Setup, now: &Instant<'_>, runs: &mut [u32], deep: &mut Deep, update: u32) -> Sample {
    let rows = setup.rows.len();
    let mut sample = Sample {
        group: Group::Natural,
        id: 0,
        update,
        clip: 0,
        pts_seen: 0,
        pts_push: 0,
        depth_max: 0.0,
        stuck: 0,
        helper_pts_push: 0,
        helper_depth_max: 0.0,
        solver_depth: 0.0,
        tris: 0,
        between: 0,
        tri_depth: 0.0,
        helper_tris: 0,
        helper_tri_depth: 0.0,
        rows: vec![RowSample::default(); rows],
        covered: 0,
        pierced: 0,
        bare: 0,
        pierced_pct: 0.0,
        bare_pct: 0.0,
        bad_pct: 0.0,
        shallow_pct: 0.0,
        by_group: vec![[0; 3]; setup.groups.len()],
        hem_mean: 0.0,
        hem_max: 0.0,
        hem_rise: 0.0,
        reach: 0.0,
        deviation: 0.0,
        l1_seen: 0,
        l1_push: 0,
        l1_depth: 0.0,
        l_stuck: 0,
        l2_tris: 0,
        l2_depth: 0.0,
        stretch_125: 0.0,
        stretch_150: 0.0,
        stretch_max: 0.0,
        still: false,
        jit_mean: 0.0,
        jit_max: 0.0,
        jit_p99: 0.0,
        from: 0,
    };
    // M1: points against capsules.
    let mut seen = vec![false; now.points.len()];
    let mut pushed = vec![false; now.points.len()];
    let mut helper_pushed = vec![false; now.points.len()];
    let mut leg_seen = vec![false; now.points.len()];
    let mut leg_pushed = vec![false; now.points.len()];
    for (i, &p) in now.points.iter().enumerate().filter(|(i, _)| now.loose[*i]) {
        for (r, row) in setup.rows.iter().enumerate() {
            let (a, b, radius) = now.shapes[r];
            let depth = radius - point_segment_distance(p, a, b);
            let stat = &mut sample.rows[r];
            stat.pt_max = stat.pt_max.max(depth);
            stat.pts_seen += u16::from(depth > DEPTH_SEEN);
            let is_deep = depth > setup.max_push;
            stat.pts_push += u16::from(is_deep);
            let run = &mut runs[i * rows + r];
            if is_deep {
                *run += 1;
                if row.role == Role::Collider {
                    deep.instances += 1;
                    if *run > deep.longest.0 {
                        deep.longest = (*run, i, r, update);
                    }
                    deep.points.insert(i);
                }
            } else if *run > 0 {
                if row.role == Role::Collider {
                    deep.runs[bucket(*run)] += 1;
                }
                *run = 0;
            }
            match row.role {
                Role::Collider => {
                    seen[i] |= depth > DEPTH_SEEN;
                    pushed[i] |= is_deep;
                    sample.depth_max = sample.depth_max.max(depth);
                    sample.stuck = sample.stuck.max(*run);
                }
                Role::Helper => {
                    helper_pushed[i] |= is_deep;
                    sample.helper_depth_max = sample.helper_depth_max.max(depth);
                }
                Role::Excluded | Role::Other => {}
            }
            if row.leg && setup.eligible[i] {
                leg_seen[i] |= depth > DEPTH_SEEN;
                leg_pushed[i] |= is_deep;
                sample.l1_depth = sample.l1_depth.max(depth);
                sample.l_stuck = sample.l_stuck.max(*run);
            }
        }
    }
    sample.pts_seen = seen.iter().filter(|s| **s).count() as u32;
    sample.pts_push = pushed.iter().filter(|s| **s).count() as u32;
    sample.helper_pts_push = helper_pushed.iter().filter(|s| **s).count() as u32;
    sample.l1_seen = leg_seen.iter().filter(|s| **s).count() as u32;
    sample.l1_push = leg_pushed.iter().filter(|s| **s).count() as u32;
    for (i, _) in pushed.iter().enumerate().filter(|(_, p)| **p) {
        deep.by_hop[(setup.hops[i] as usize).min(HOPS - 1)] += 1;
    }

    // M2: triangles against capsules.
    let boxes = triangle_boxes(now.points, &setup.triangles);
    let mut pierced_tri = vec![false; setup.triangles.len()];
    let mut between_tri = vec![false; setup.triangles.len()];
    let mut helper_tri = vec![false; setup.triangles.len()];
    let mut leg_tri = vec![false; setup.triangles.len()];
    for (r, row) in setup.rows.iter().enumerate() {
        let (a, b, radius) = now.shapes[r];
        let reach = box_of(&[a, b]);
        let capsule_box = [reach[0].map(|v| v - radius), reach[1].map(|v| v + radius)];
        for (t, tri) in setup.triangles.iter().enumerate() {
            if !boxes_meet(&boxes[t], &capsule_box) {
                continue;
            }
            let [pa, pb, pc] = tri.map(|i| now.points[i as usize]);
            let depth = radius - segment_triangle_distance(a, b, pa, pb, pc);
            let stat = &mut sample.rows[r];
            stat.tri_max = stat.tri_max.max(depth);
            if depth <= PIERCED_TRIANGLE {
                continue;
            }
            stat.tri_over += 1;
            let between = [pa, pb, pc].iter().all(|&v| radius - point_segment_distance(v, a, b) <= 0.0);
            stat.tri_between += u16::from(between);
            match row.role {
                Role::Collider => {
                    pierced_tri[t] = true;
                    between_tri[t] |= between;
                    sample.tri_depth = sample.tri_depth.max(depth);
                }
                Role::Helper => {
                    helper_tri[t] = true;
                    sample.helper_tri_depth = sample.helper_tri_depth.max(depth);
                }
                Role::Excluded | Role::Other => {}
            }
            if row.leg && setup.free_tri[t] {
                leg_tri[t] = true;
                sample.l2_depth = sample.l2_depth.max(depth);
            }
        }
    }
    sample.tris = pierced_tri.iter().filter(|t| **t).count() as u32;
    sample.between = between_tri.iter().filter(|t| **t).count() as u32;
    sample.helper_tris = helper_tri.iter().filter(|t| **t).count() as u32;
    sample.l2_tris = leg_tri.iter().filter(|t| **t).count() as u32;

    // Stretch: the links against their rest length.
    let (mut over_125, mut over_150) = (0_u32, 0_u32);
    for &(a, b, rest) in &setup.links {
        let ratio = length(sub(now.points[a as usize], now.points[b as usize])) / rest;
        over_125 += u32::from(ratio > 1.25);
        over_150 += u32::from(ratio > 1.5);
        sample.stretch_max = sample.stretch_max.max(ratio);
    }
    let links = setup.links.len().max(1) as f32;
    sample.stretch_125 = 100.0 * over_125 as f32 / links;
    sample.stretch_150 = 100.0 * over_150 as f32 / links;

    // M3: the vertices the dress covered at rest.
    let mut shallow = 0_u32;
    for &v in &setup.mask {
        let (position, normal) = now.skin[v as usize];
        let normal = unit(normal);
        let behind = scale(normal, -1.0);
        let state = if hit_ray(position, normal, COVER_RAY, now.points, &setup.triangles, &boxes) {
            0
        } else if let Some(depth) = nearest_hit(position, behind, PIERCE_RAY, now.points, &setup.triangles, &boxes) {
            shallow += u32::from(depth <= PIERCE_SHALLOW);
            1
        } else {
            2
        };
        match state {
            0 => sample.covered += 1,
            1 => sample.pierced += 1,
            _ => sample.bare += 1,
        }
        let group = setup.group_of[v as usize];
        if group != GROUP_NONE {
            sample.by_group[usize::from(group)][state] += 1;
        }
    }
    let total = setup.mask.len().max(1) as f32;
    sample.pierced_pct = 100.0 * sample.pierced as f32 / total;
    sample.bare_pct = 100.0 * sample.bare as f32 / total;
    sample.bad_pct = sample.pierced_pct + sample.bare_pct;
    sample.shallow_pct = 100.0 * shallow as f32 / total;

    // M4: the hem.
    if !setup.hem.is_empty() {
        let n = setup.hem.len() as f32;
        for &i in &setup.hem {
            let off = sub(now.points[i], now.rigid[i]);
            let distance = length(off);
            sample.hem_mean += distance / n;
            sample.hem_max = sample.hem_max.max(distance);
            sample.hem_rise += off[1] / n;
        }
    }
    sample
}

// ---------------------------------------------------------------- drivers

/// One observed update: the world pass, then the observer's look at it.
fn observed_pass(world: &mut Autonomous<'_>, observer: &mut Observer<'_>) -> Result<(), String> {
    world.pass(1, false).map_err(|error| format!("a world pass failed: {error}"))?;
    observer.after(world);
    Ok(())
}

fn natural(setup: &Setup, cfg: &Cfg<'_>, mode: Mode, index: u32) -> Result<RunOut, String> {
    let pointer = CameraPointer::default();
    let seed = FORCED_SEED.wrapping_add(index.wrapping_mul(SEED_STEP));
    with_world(spec(cfg.content, mode, &pointer, seed, MEDIUM), |input| {
        let mut world = input.build()?;
        let mut observer = Observer::new(setup, cfg, mode, Group::Natural, seed);
        for _ in 0..cfg.updates {
            observed_pass(&mut world, &mut observer)?;
        }
        Ok(observer.finish())
    })
    .map_err(|error| format!("natural run, seed {seed}, {}: {error}", mode.name()))
}

fn sequence(
    setup: &Setup,
    cfg: &Cfg<'_>,
    transition: &TransitionCfg<'_>,
    mode: Mode,
    worker: usize,
) -> Result<RunOut, String> {
    let pointer = CameraPointer::default();
    with_world(spec(cfg.content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let all: Vec<Script> = scripts(world.sim.action_origins(), transition.scripts());
        let mut observer = Observer::new(setup, cfg, mode, Group::Sequence, worker as u32);
        for script in all.iter().skip(worker).step_by(cfg.threads.max(1)) {
            drive_script(&mut world, &mut |world| observed_pass(world, &mut observer), script, transition)?;
        }
        Ok(observer.finish())
    })
    .map_err(|error| format!("sequence run, worker {worker}, {}: {error}", mode.name()))
}

fn forced(
    setup: &Setup,
    cfg: &Cfg<'_>,
    transition: &TransitionCfg<'_>,
    mode: Mode,
    worker: usize,
) -> Result<RunOut, String> {
    let pointer = CameraPointer::default();
    let pose_entries: Vec<usize> = (0..ENTRIES.len())
        .filter(|&i| matches!(ENTRIES[i].kind, Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper))
        .collect();
    let all = cycles(&pose_entries, cfg.forced_stride);
    with_world(spec(cfg.content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let mut observer = Observer::new(setup, cfg, mode, Group::Forced, worker as u32);
        let mut estimate = openosaka_sim::predicate::actor_position(world.sim.actor());
        for job in (worker..all.len()).step_by(cfg.threads.max(1)) {
            let visits: Vec<Visit> =
                all[job].iter().enumerate().map(|(k, &entry)| Visit { entry, blend: k > 0 }).collect();
            drive(&mut world, &mut |world| observed_pass(world, &mut observer), &visits, transition, &mut estimate)?;
        }
        Ok(observer.finish())
    })
    .map_err(|error| format!("forced run, worker {worker}, {}: {error}", mode.name()))
}

#[derive(Clone, Copy)]
enum Job {
    Natural(u32),
    Sequence(usize),
    Forced(usize),
}

fn run_all(setup: &Setup, cfg: &Cfg<'_>, transition: &TransitionCfg<'_>) -> Result<Vec<RunOut>, String> {
    let mut jobs: Vec<(Mode, Job)> = vec![];
    for &mode in &cfg.modes {
        jobs.extend((0..cfg.seeds).map(|i| (mode, Job::Natural(i))));
        if cfg.sequence {
            jobs.extend((0..cfg.threads).map(|w| (mode, Job::Sequence(w))));
        }
        if cfg.forced {
            jobs.extend((0..cfg.threads).map(|w| (mode, Job::Forced(w))));
        }
    }
    let next = AtomicUsize::new(0);
    let started = std::time::Instant::now();
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..cfg.threads {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(mode, job)) = jobs.get(index) else { break };
                    let out = match job {
                        Job::Natural(i) => natural(setup, cfg, mode, i),
                        Job::Sequence(w) => sequence(setup, cfg, transition, mode, w),
                        Job::Forced(w) => forced(setup, cfg, transition, mode, w),
                    };
                    if let Ok(out) = &out {
                        eprintln!(
                            "[dress-audit] {index}/{} {} {:?} done at {:?}: {} samples",
                            jobs.len(),
                            mode.name(),
                            out.group,
                            started.elapsed(),
                            out.samples.len()
                        );
                    }
                    // A poisoned lock only means a sibling worker panicked; the results already pushed are still whole.
                    results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(out);
                }
            });
        }
    });
    let mut out = results
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    out.sort_by_key(|r| (r.mode, r.group, r.id));
    Ok(out)
}

// ---------------------------------------------------------------- aggregates

#[derive(Clone, Copy, Default)]
struct Stat {
    mean: f32,
    p99: f32,
    max: f32,
}

fn stat(mut values: Vec<f32>) -> Stat {
    if values.is_empty() {
        return Stat::default();
    }
    values.sort_by(f32::total_cmp);
    let n = values.len();
    Stat {
        mean: (values.iter().map(|&v| f64::from(v)).sum::<f64>() / n as f64) as f32,
        p99: values[(((n - 1) as f64) * 0.99).round() as usize],
        max: values[n - 1],
    }
}

/// A named scalar of a sample.
type Metric = (&'static str, fn(&Sample) -> f32);

/// The scalar metrics of a sample the tables aggregate.
const METRICS: [Metric; 27] = [
    ("M1 points > 0.5", |s| s.pts_seen as f32),
    ("M1 points > max_push", |s| s.pts_push as f32),
    ("M1 deepest point", |s| s.depth_max),
    ("M1 stuck run (samples)", |s| s.stuck as f32),
    ("M1 helper points > max_push", |s| s.helper_pts_push as f32),
    ("solver's own depth", |s| s.solver_depth),
    ("M2 triangles > 1.0", |s| s.tris as f32),
    ("M2 between the vertices", |s| s.between as f32),
    ("M2 deepest triangle", |s| s.tri_depth),
    ("M2 helper triangles > 1.0", |s| s.helper_tris as f32),
    ("M3 pierced %", |s| s.pierced_pct),
    ("M3 bare %", |s| s.bare_pct),
    ("M3 pierced, of which cloth within 3 of the skin %", |s| s.shallow_pct),
    ("M3 pierced + bare %", |s| s.bad_pct),
    ("M4 hem distance mean", |s| s.hem_mean),
    ("M4 hem distance max", |s| s.hem_max),
    ("M4 hem rise (+ = above rigid)", |s| s.hem_rise),
    ("M4 reach", |s| s.reach),
    ("L1 leg points > 0.5", |s| s.l1_seen as f32),
    ("L1 leg points > max_push", |s| s.l1_push as f32),
    ("L1 leg deepest point", |s| s.l1_depth),
    ("L1 leg stuck run (samples)", |s| s.l_stuck as f32),
    ("L2 leg triangles > 1.0", |s| s.l2_tris as f32),
    ("L2 leg deepest triangle", |s| s.l2_depth),
    ("Stretch: links over 1.25x %", |s| s.stretch_125),
    ("Stretch: links over 1.5x %", |s| s.stretch_150),
    ("Stretch: largest link ratio", |s| s.stretch_max),
];

/// The clip of a sample, and for a forced transition the clip before it (`from -> clip`).
fn clip_pair(s: &Sample) -> String {
    if s.group == Group::Forced {
        format!("{} -> {}", clip_label(s.from), clip_label(s.clip))
    } else {
        clip_label(s.clip)
    }
}

fn clip_label(clip: u16) -> String {
    if clip == 0 { "-".to_string() } else { clip_name(Some(usize::from(clip) - 1)) }
}

type Key = (Group, u32, u32);

fn key(sample: &Sample) -> Key {
    (sample.group, sample.id, sample.update)
}

fn pearson(pairs: &[(f32, f32)]) -> f32 {
    let n = pairs.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let (mx, my) =
        (pairs.iter().map(|p| f64::from(p.0)).sum::<f64>() / n, pairs.iter().map(|p| f64::from(p.1)).sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for &(x, y) in pairs {
        let (dx, dy) = (f64::from(x) - mx, f64::from(y) - my);
        (sxy, sxx, syy) = (sxy + dx * dy, sxx + dx * dx, syy + dy * dy);
    }
    if sxx <= 0.0 || syy <= 0.0 { 0.0 } else { (sxy / (sxx * syy).sqrt()) as f32 }
}

struct Report<'a> {
    cfg: &'a Cfg<'a>,
    setup: &'a Setup,
    runs: &'a [RunOut],
}

impl Report<'_> {
    fn samples(&self, mode: Mode) -> impl Iterator<Item = &Sample> {
        self.samples_in(mode, None)
    }

    /// The samples of `mode` of one group of the corpus, or of all of it.
    fn samples_in(&self, mode: Mode, group: Option<Group>) -> impl Iterator<Item = &Sample> {
        self.runs
            .iter()
            .filter(move |r| r.mode == mode && group.is_none_or(|g| r.group == g))
            .flat_map(|r| r.samples.iter())
    }

    fn index(&self, mode: Mode) -> HashMap<Key, &Sample> {
        self.samples(mode).map(|s| (key(s), s)).collect()
    }

    fn present_modes(&self) -> Vec<Mode> {
        Mode::ALL.into_iter().filter(|m| self.runs.iter().any(|r| r.mode == *m)).collect()
    }

    /// The same seed gives the same gameplay in every mode: the clip sequences of the runs of one `(group, id)` agree.
    fn corpus_check(&self, md: &mut String) -> bool {
        let mut by_run: BTreeMap<(Group, u32), Vec<(Mode, &RunOut)>> = BTreeMap::new();
        for r in self.runs {
            by_run.entry((r.group, r.id)).or_default().push((r.mode, r));
        }
        let (mut same, mut different) = (0, 0);
        let mut details = Vec::new();
        for ((group, id), modes) in &by_run {
            let Some((_, first)) = modes.first() else { continue };
            for (mode, other) in &modes[1..] {
                let at = first.clips.iter().zip(&other.clips).position(|(a, b)| a != b);
                if at.is_none() && first.clips.len() == other.clips.len() {
                    same += 1;
                } else {
                    different += 1;
                    details.push(format!(
                        "{} {id}: {} vs {}: first difference at update {:?}, lengths {} / {}",
                        group.name(),
                        modes[0].0.name(),
                        mode.name(),
                        at.map(|a| a + 1),
                        first.clips.len(),
                        other.clips.len()
                    ));
                }
            }
        }
        let _ = writeln!(
            md,
            "- same seed, same gameplay: {same} (group, id) pairs of modes have an identical clip sequence update by update, {different} differ{}",
            if different == 0 { " (the claim holds)" } else { " (THE CLAIM DOES NOT HOLD for these)" }
        );
        for line in details.iter().take(20) {
            let _ = writeln!(md, "  - {line}");
        }
        different == 0
    }

    fn overall(&self, md: &mut String, json: &mut String) {
        let modes = self.present_modes();
        let groups: Vec<Option<Group>> = std::iter::once(None)
            .chain(
                [Group::Natural, Group::Sequence, Group::Forced]
                    .into_iter()
                    .filter(|g| self.runs.iter().any(|r| r.group == *g))
                    .map(Some),
            )
            .collect();
        json.push_str("\"overall\":{");
        for (k, group) in groups.iter().enumerate() {
            let title = group.map_or("whole corpus", Group::name);
            let _ = writeln!(md, "## Overall per mode, {title} (mean / p99 / max over the sampled updates)\n");
            let _ = write!(md, "|metric|");
            for m in &modes {
                let _ = write!(md, "{} ({} samples)|", m.name(), self.samples_in(*m, *group).count());
            }
            let _ = writeln!(md, "\n|---|{}", "---|".repeat(modes.len()));
            for (name, f) in METRICS {
                let _ = write!(md, "|{name}|");
                for m in &modes {
                    let s = stat(self.samples_in(*m, *group).map(f).collect());
                    let _ = write!(md, "{:.2} / {:.2} / {:.2}|", s.mean, s.p99, s.max);
                }
                md.push('\n');
            }
            md.push('\n');
            let _ = write!(json, "{}\"{}\":{{", if k == 0 { "" } else { "," }, title.replace(' ', "-"));
            for (j, m) in modes.iter().enumerate() {
                let _ = write!(
                    json,
                    "{}\"{}\":{{\"samples\":{}",
                    if j == 0 { "" } else { "," },
                    m.name(),
                    self.samples_in(*m, *group).count()
                );
                for (name, f) in METRICS {
                    let s = stat(self.samples_in(*m, *group).map(f).collect());
                    let _ = write!(
                        json,
                        ",\"{name}\":{{\"mean\":{:.4},\"p99\":{:.4},\"max\":{:.4}}}",
                        s.mean, s.p99, s.max
                    );
                }
                json.push('}');
            }
            json.push('}');
        }
        json.push('}');
    }

    /// Per mode, how often a point is held deeper than `max_push` and for how long.
    fn deep(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Points deeper than max_push ({:.2}), which the solver never pushes again\n",
            self.setup.max_push
        );
        let _ = writeln!(
            md,
            "Counted on the collider rows (the capsules the dress meets and does not leave out). A run is consecutive sampled updates (every {} updates) one point stays deeper in the same capsule.\n",
            self.cfg.every
        );
        let _ = writeln!(
            md,
            "|mode|samples|samples with a point > max_push|share|mean points per such sample|point-capsule instances|distinct points ever|longest run (samples)|runs 1|2-3|4-9|10-24|25-99|100+|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        for mode in self.present_modes() {
            let samples: Vec<&Sample> = self.samples(mode).collect();
            let with = samples.iter().filter(|s| s.pts_push > 0).count();
            let mean = samples.iter().filter(|s| s.pts_push > 0).fold(0.0, |sum, s| sum + f64::from(s.pts_push))
                / with.max(1) as f64;
            let mut deep = Deep::default();
            for r in self.runs.iter().filter(|r| r.mode == mode) {
                deep.instances += r.deep.instances;
                for k in 0..RUN_BUCKETS {
                    deep.runs[k] += r.deep.runs[k];
                }
                if r.deep.longest.0 > deep.longest.0 {
                    deep.longest = r.deep.longest;
                }
                deep.points.extend(r.deep.points.iter().copied());
            }
            let _ = writeln!(
                md,
                "|{}|{}|{}|{:.2}%|{:.2}|{}|{}|{} (at update {}, row {})|{}|",
                mode.name(),
                samples.len(),
                with,
                100.0 * with as f64 / samples.len().max(1) as f64,
                mean,
                deep.instances,
                deep.points.len(),
                deep.longest.0,
                deep.longest.3,
                self.setup.rows.get(deep.longest.2).map_or("-", |r| r.name.as_str()),
                deep.runs.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("|"),
            );
        }
        let _ = writeln!(
            md,
            "\nPoints deeper than max_push by hop distance from the pins (sampled instances, all runs):\n"
        );
        let _ = writeln!(
            md,
            "|mode|{}|\n|---|{}",
            (0..HOPS).map(|h| h.to_string()).collect::<Vec<_>>().join("|"),
            "---|".repeat(HOPS)
        );
        for mode in self.present_modes() {
            let mut by_hop = [0_u64; HOPS];
            for r in self.runs.iter().filter(|r| r.mode == mode) {
                for (total, n) in by_hop.iter_mut().zip(&r.deep.by_hop) {
                    *total += n;
                }
            }
            let _ = writeln!(
                md,
                "|{}|{}|",
                mode.name(),
                by_hop.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("|")
            );
        }
    }

    /// Per capsule or helper (row): M1 and M2 over every sampled update.
    fn rows(&self, md: &mut String) {
        let _ = writeln!(md, "\n## Per capsule (rows: the body capsules, then the six helpers of the dress)\n");
        for mode in self.present_modes() {
            let samples: Vec<&Sample> = self.samples(mode).collect();
            let n = samples.len().max(1) as f64;
            let _ = writeln!(md, "### {}\n", mode.name());
            let _ = writeln!(
                md,
                "|row|role|M1 points>0.5 mean|M1 points>max_push mean|M1 samples with one|M1 deepest|M2 triangles>1.0 mean|M2 samples with one|M2 deepest|M2 between mean|M2 between max|\n|---|---|---|---|---|---|---|---|---|---|"
            );
            for (r, row) in self.setup.rows.iter().enumerate() {
                let col = |f: fn(&RowSample) -> f64| samples.iter().fold(0.0, |sum, s| sum + f(&s.rows[r])) / n;
                let with =
                    |f: fn(&RowSample) -> bool| samples.iter().filter(|s| f(&s.rows[r])).count() as f64 * 100.0 / n;
                let max = |f: fn(&RowSample) -> f32| samples.iter().map(|s| f(&s.rows[r])).fold(0.0, f32::max);
                let _ = writeln!(
                    md,
                    "|{}|{}|{:.2}|{:.2}|{:.2}%|{:.2}|{:.2}|{:.2}%|{:.2}|{:.3}|{}|",
                    row.name,
                    row.role.name(),
                    col(|s| f64::from(s.pts_seen)),
                    col(|s| f64::from(s.pts_push)),
                    with(|s| s.pts_push > 0),
                    max(|s| s.pt_max),
                    col(|s| f64::from(s.tri_over)),
                    with(|s| s.tri_over > 0),
                    max(|s| s.tri_max),
                    col(|s| f64::from(s.tri_between)),
                    samples.iter().map(|s| s.rows[r].tri_between).max().unwrap_or(0),
                );
            }
            md.push('\n');
        }
    }

    /// How much of the piercing is between the vertices: triangles pierced deeper than 1.0 while every vertex is outside.
    fn between(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Piercing between the vertices (M2): triangle-capsule piercings deeper than {PIERCED_TRIANGLE} while all three vertices are outside the capsule\n"
        );
        let _ = writeln!(
            md,
            "|mode|role|piercings (sum over the samples)|of them between the vertices|share|samples with one between|\n|---|---|---|---|---|---|"
        );
        for mode in self.present_modes() {
            for role in [Role::Collider, Role::Helper, Role::Excluded, Role::Other] {
                let rows: Vec<usize> =
                    self.setup.rows.iter().enumerate().filter(|(_, r)| r.role == role).map(|(i, _)| i).collect();
                if rows.is_empty() {
                    continue;
                }
                let (mut over, mut between, mut with) = (0_u64, 0_u64, 0_u64);
                for s in self.samples(mode) {
                    let b: u64 = rows.iter().map(|&r| u64::from(s.rows[r].tri_between)).sum();
                    over += rows.iter().map(|&r| u64::from(s.rows[r].tri_over)).sum::<u64>();
                    between += b;
                    with += u64::from(b > 0);
                }
                let _ = writeln!(
                    md,
                    "|{}|{}|{over}|{between}|{:.3}%|{with}|",
                    mode.name(),
                    role.name(),
                    100.0 * between as f64 / over.max(1) as f64
                );
            }
        }
    }

    /// M3 per body group.
    fn groups(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Skin exposure per body group (M3; share of the group's covered-at-rest vertices; mean / p99 of the per-update share)\n"
        );
        let mut totals = vec![0_u32; self.setup.groups.len()];
        for &v in &self.setup.mask {
            let g = self.setup.group_of[v as usize];
            if g != GROUP_NONE {
                totals[usize::from(g)] += 1;
            }
        }
        let _ = writeln!(
            md,
            "|group|vertices|{}|",
            self.present_modes()
                .iter()
                .map(|m| format!("{} pierced %|{} bare %|{} bad p99 %", m.name(), m.name(), m.name()))
                .collect::<Vec<_>>()
                .join("|")
        );
        let _ = writeln!(md, "|---|---|{}", "---|---|---|".repeat(self.present_modes().len()));
        for (g, label) in self.setup.groups.iter().enumerate() {
            let _ = write!(md, "|{label}|{}|", totals[g]);
            for mode in self.present_modes() {
                let share = |state: usize| -> Vec<f32> {
                    self.samples(mode).map(|s| 100.0 * s.by_group[g][state] as f32 / totals[g].max(1) as f32).collect()
                };
                let bad: Vec<f32> = self
                    .samples(mode)
                    .map(|s| 100.0 * (s.by_group[g][1] + s.by_group[g][2]) as f32 / totals[g].max(1) as f32)
                    .collect();
                let _ = write!(md, "{:.2}|{:.2}|{:.2}|", stat(share(1)).mean, stat(share(2)).mean, stat(bad).p99);
            }
            md.push('\n');
        }
    }

    fn clip_stats(&self, mode: Mode, natural_only: bool) -> BTreeMap<u16, Vec<&Sample>> {
        let mut by: BTreeMap<u16, Vec<&Sample>> = BTreeMap::new();
        for s in self.samples_in(mode, natural_only.then_some(Group::Natural)) {
            by.entry(s.clip).or_default().push(s);
        }
        by
    }

    /// Per clip per mode: the mean and the maximum of every metric (for tools that read the JSON).
    fn clips_json(&self, json: &mut String) {
        json.push_str("\"clips\":{");
        for (k, mode) in self.present_modes().iter().enumerate() {
            let _ = write!(json, "{}\"{}\":{{", if k == 0 { "" } else { "," }, mode.name());
            let mut first = true;
            for (clip, v) in self.clip_stats(*mode, false) {
                if v.len() < MIN_CLIP_SAMPLES {
                    continue;
                }
                let _ =
                    write!(json, "{}\"{}\":{{\"samples\":{}", if first { "" } else { "," }, clip_label(clip), v.len());
                first = false;
                for (name, f) in METRICS {
                    let s = stat(v.iter().map(|x| f(x)).collect());
                    let _ = write!(json, ",\"{name}\":[{:.3},{:.3}]", s.mean, s.max);
                }
                json.push('}');
            }
            json.push('}');
        }
        json.push('}');
    }

    /// Per clip per mode, sorted by the M3 pierced + bare share in `modern`.
    fn clips(&self, md: &mut String) {
        let modes = self.present_modes();
        let sort_mode = modes.first().copied().unwrap_or(Mode::Modern);
        let _ = writeln!(
            md,
            "\n## Per clip (sorted by the mean M3 pierced + bare share in `{}`; clips with at least {MIN_CLIP_SAMPLES} samples)\n",
            sort_mode.name()
        );
        let mut order: Vec<(u16, f32)> = self
            .clip_stats(sort_mode, false)
            .into_iter()
            .filter(|(_, v)| v.len() >= MIN_CLIP_SAMPLES)
            .map(|(clip, v)| (clip, stat(v.iter().map(|s| s.bad_pct).collect()).mean))
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        for mode in &modes {
            let stats = self.clip_stats(*mode, false);
            let _ = writeln!(md, "### {}\n", mode.name());
            let _ = writeln!(
                md,
                "|clip|samples|M3 bad % mean|M3 pierced %|of it within 3|M3 bare %|M3 bad % max|M2 tris mean|M2 tris max|M2 between mean|M1 >max_push mean|M1 >max_push max|M1 deepest max|stuck max|hem dist mean|hem rise mean|reach max|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
            );
            for &(clip, _) in &order {
                let Some(v) = stats.get(&clip) else { continue };
                let s = |f: fn(&Sample) -> f32| stat(v.iter().map(|x| f(x)).collect());
                let _ = writeln!(
                    md,
                    "|{}|{}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.1}|{:.0}|{:.1}|{:.2}|{:.0}|{:.2}|{}|{:.2}|{:+.2}|{:.1}|",
                    clip_label(clip),
                    v.len(),
                    s(|x| x.bad_pct).mean,
                    s(|x| x.pierced_pct).mean,
                    s(|x| x.shallow_pct).mean,
                    s(|x| x.bare_pct).mean,
                    s(|x| x.bad_pct).max,
                    s(|x| x.tris as f32).mean,
                    s(|x| x.tris as f32).max,
                    s(|x| x.between as f32).mean,
                    s(|x| x.pts_push as f32).mean,
                    s(|x| x.pts_push as f32).max,
                    s(|x| x.depth_max).max,
                    v.iter().map(|x| x.stuck).max().unwrap_or(0),
                    s(|x| x.hem_mean).mean,
                    s(|x| x.hem_rise).mean,
                    s(|x| x.reach).max,
                );
            }
            md.push('\n');
        }
    }

    /// `modern` against `original` per clip.
    fn compare(&self, md: &mut String, natural_only: bool) {
        let (modern, original) =
            (self.clip_stats(Mode::Modern, natural_only), self.clip_stats(Mode::Original, natural_only));
        if modern.is_empty() || original.is_empty() {
            return;
        }
        let which = if natural_only { "natural seeds only" } else { "whole corpus" };
        let _ = writeln!(
            md,
            "\n## `modern` against `original` per clip, {which} (the same instants: mean over the clip's samples; difference = modern - original)\n"
        );
        let _ = writeln!(
            md,
            "|clip|samples m/o|M3 bad % m|o|diff|M2 tris m|o|diff|M2 between m|o|M1 >max_push m|o|hem rise m|o|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        let mut rows: Vec<(String, String, f32)> = Vec::new();
        for (clip, m) in &modern {
            let Some(o) = original.get(clip) else { continue };
            if m.len() < MIN_CLIP_SAMPLES || o.len() < MIN_CLIP_SAMPLES {
                continue;
            }
            let mean = |v: &Vec<&Sample>, f: fn(&Sample) -> f32| stat(v.iter().map(|x| f(x)).collect()).mean;
            let bad = (mean(m, |x| x.bad_pct), mean(o, |x| x.bad_pct));
            let tris = (mean(m, |x| x.tris as f32), mean(o, |x| x.tris as f32));
            let between = (mean(m, |x| x.between as f32), mean(o, |x| x.between as f32));
            let deep = (mean(m, |x| x.pts_push as f32), mean(o, |x| x.pts_push as f32));
            let rise = (mean(m, |x| x.hem_rise), mean(o, |x| x.hem_rise));
            rows.push((
                clip_label(*clip),
                format!(
                    "|{}|{}/{}|{:.2}|{:.2}|{:+.2}|{:.1}|{:.1}|{:+.1}|{:.1}|{:.1}|{:.2}|{:.2}|{:+.2}|{:+.2}|",
                    clip_label(*clip),
                    m.len(),
                    o.len(),
                    bad.0,
                    bad.1,
                    bad.0 - bad.1,
                    tris.0,
                    tris.1,
                    tris.0 - tris.1,
                    between.0,
                    between.1,
                    deep.0,
                    deep.1,
                    rise.0,
                    rise.1
                ),
                bad.0 - bad.1,
            ));
        }
        rows.sort_by(|a, b| b.2.total_cmp(&a.2));
        for (_, line, _) in rows {
            let _ = writeln!(md, "{line}");
        }
    }

    fn instant_line(&self, s: &Sample, others: &[(Mode, Option<&Sample>)]) -> String {
        let one = |s: &Sample| {
            format!(
                "M1 {}/{} d{:.2} stuck {}; M2 {} (between {}) d{:.2}; M3 {:.1}% (p {:.1} b {:.1}); M4 hem {:.1} rise {:+.1} reach {:.1}; L1 {}/{} d{:.2} stuck {}; L2 {} d{:.2}",
                s.pts_seen,
                s.pts_push,
                s.depth_max,
                s.stuck,
                s.tris,
                s.between,
                s.tri_depth,
                s.bad_pct,
                s.pierced_pct,
                s.bare_pct,
                s.hem_mean,
                s.hem_rise,
                s.reach,
                s.l1_seen,
                s.l1_push,
                s.l1_depth,
                s.l_stuck,
                s.l2_tris,
                s.l2_depth
            )
        };
        let mut line = format!("|{} {}|{}|`{}`|modern: {}|", s.group.name(), s.id, s.update, clip_pair(s), one(s));
        for (mode, other) in others {
            match other {
                Some(o) if o.clip == s.clip => {
                    let _ = write!(line, "{}: {}|", mode.name(), one(o));
                }
                Some(o) => {
                    let _ = write!(line, "{}: CLIP DIFFERS (`{}`) {}|", mode.name(), clip_label(o.clip), one(o));
                }
                None => {
                    let _ = write!(line, "{}: no sample|", mode.name());
                }
            }
        }
        line
    }

    fn worst_table(&self, md: &mut String, title: &str, picks: &[&Sample]) {
        let _ = writeln!(md, "\n### {title}\n");
        let modes: Vec<Mode> = self.present_modes().into_iter().filter(|m| *m != Mode::Modern).collect();
        let _ = writeln!(
            md,
            "|run|update|clip|{}|\n|---|---|---|---|{}",
            std::iter::once("modern".to_string())
                .chain(modes.iter().map(|m| m.name().to_string()))
                .collect::<Vec<_>>()
                .join("|"),
            "---|".repeat(modes.len())
        );
        let indexes: Vec<(Mode, HashMap<Key, &Sample>)> = modes.iter().map(|m| (*m, self.index(*m))).collect();
        for s in picks {
            let others: Vec<(Mode, Option<&Sample>)> =
                indexes.iter().map(|(m, idx)| (*m, idx.get(&key(s)).copied())).collect();
            let _ = writeln!(md, "{}", self.instant_line(s, &others));
        }
    }

    /// The worst instants of `modern` (by `f`), and where `modern` is worst relative to `original`.
    fn worst(&self, md: &mut String, json: &mut String) {
        let modern: Vec<&Sample> = self.samples(Mode::Modern).collect();
        if modern.is_empty() {
            return;
        }
        let original = self.index(Mode::Original);
        fn top<'s>(mut v: Vec<&'s Sample>, by: &dyn Fn(&Sample) -> f32, n: usize) -> Vec<&'s Sample> {
            v.sort_by(|a, b| by(b).total_cmp(&by(a)).then(key(a).cmp(&key(b))));
            let mut picked: Vec<&Sample> = Vec::new();
            for s in v {
                if picked.len() == n {
                    break;
                }
                if picked.iter().all(|p| {
                    (p.group, p.id) != (s.group, s.id)
                        || if s.group == Group::Forced {
                            (p.from, p.clip) != (s.from, s.clip)
                        } else {
                            p.update.abs_diff(s.update) >= SEPARATION
                        }
                }) {
                    picked.push(s);
                }
            }
            picked
        }
        let natural: Vec<&Sample> = modern.iter().copied().filter(|s| s.group == Group::Natural).collect();
        let m2 = |s: &Sample| s.tris as f32 + s.tri_depth * 0.001;
        let m3 = |s: &Sample| s.bad_pct;
        let l2 = |s: &Sample| s.l2_tris as f32 + s.l2_depth * 0.001;
        let forced: Vec<&Sample> = modern.iter().copied().filter(|s| s.group == Group::Forced).collect();
        let delta =
            |f: &dyn Fn(&Sample) -> f32, s: &Sample| original.get(&key(s)).map_or(f32::NEG_INFINITY, |o| f(s) - f(o));
        let lists: [(&str, &str, Vec<&Sample>); 9] = [
            (
                "worst_m2",
                "Worst instants in `modern` by M2 (triangles pierced deeper than 1.0 in a collider, then the depth)",
                top(modern.clone(), &m2, JSON_LIST),
            ),
            (
                "worst_m3",
                "Worst instants in `modern` by M3 (pierced + bare share of the covered-at-rest vertices)",
                top(modern.clone(), &m3, JSON_LIST),
            ),
            (
                "worst_m2_natural",
                "Worst instants in `modern` by M2, natural seeds only (the ones a picture can replay)",
                top(natural.clone(), &m2, JSON_LIST),
            ),
            (
                "worst_m3_natural",
                "Worst instants in `modern` by M3, natural seeds only (the ones a picture can replay)",
                top(natural.clone(), &m3, JSON_LIST),
            ),
            (
                "worst_vs_original_m3",
                "Instants where `modern` is worst relative to `original` by M3 (modern - original, same seed and update)",
                top(modern.clone(), &|s| delta(&m3, s), JSON_LIST),
            ),
            (
                "worst_vs_original_m2",
                "Instants where `modern` is worst relative to `original` by M2 (modern - original, same seed and update)",
                top(modern.clone(), &|s| delta(&m2, s), JSON_LIST),
            ),
            (
                "worst_l2",
                "Worst instants in `modern` by L2 (triangles with no pinned vertex deeper than 1.0 in a leg row, then the depth)",
                top(modern.clone(), &l2, JSON_LIST),
            ),
            (
                "worst_l2_natural",
                "Worst instants in `modern` by L2, natural seeds only (the ones a picture can replay)",
                top(natural.clone(), &l2, JSON_LIST),
            ),
            (
                "worst_l2_forced",
                "Worst instants in `modern` by L2, forced pairs only (`from -> clip`; one instant per pair)",
                top(forced, &l2, JSON_LIST),
            ),
        ];
        let indexes: Vec<(Mode, HashMap<Key, &Sample>)> =
            self.present_modes().into_iter().map(|m| (m, self.index(m))).collect();
        json.push_str("\"lists\":{");
        for (k, (name, title, picks)) in lists.iter().enumerate() {
            let shown: Vec<&Sample> = picks.iter().take(self.cfg.list).copied().collect();
            self.worst_table(md, title, &shown);
            let _ = write!(json, "{}\"{name}\":[", if k == 0 { "" } else { "," });
            for (j, s) in picks.iter().enumerate() {
                let _ = write!(json, "{}{}", if j == 0 { "" } else { "," }, instant_json(s, &indexes));
            }
            json.push(']');
        }
        // Ordinary instants (natural seeds): the clips by frequency, one instant each: the sample at the clip's median M3 share.
        let mut by_clip: BTreeMap<u16, Vec<&Sample>> = BTreeMap::new();
        for s in &natural {
            by_clip.entry(s.clip).or_default().push(s);
        }
        let mut frequent: Vec<(u16, Vec<&Sample>)> = by_clip.into_iter().filter(|(clip, _)| *clip != 0).collect();
        frequent.sort_by_key(|(clip, v)| (std::cmp::Reverse(v.len()), *clip));
        let _ = write!(json, ",\"ordinary\":[");
        for (j, (clip, v)) in frequent.iter().take(JSON_LIST).enumerate() {
            let mut sorted: Vec<&Sample> = v.clone();
            sorted.sort_by(|a, b| a.bad_pct.total_cmp(&b.bad_pct));
            let middle = sorted[sorted.len() / 2];
            let _ = write!(
                json,
                "{}{{\"clip\":\"{}\",\"samples\":{},\"pick\":{}}}",
                if j == 0 { "" } else { "," },
                clip_label(*clip),
                v.len(),
                instant_json(middle, &indexes)
            );
        }
        json.push_str("]}");
    }

    /// Per clip per mode: the leg metric L, sorted by the mean L2 in the first mode.
    fn clips_leg(&self, md: &mut String) {
        let modes = self.present_modes();
        let sort_mode = modes.first().copied().unwrap_or(Mode::Modern);
        let _ = writeln!(
            md,
            "\n## Leg metric L per clip (sorted by the mean L2 in `{}`; clips with at least {MIN_CLIP_SAMPLES} samples)\n",
            sort_mode.name()
        );
        let mut order: Vec<(u16, f32)> = self
            .clip_stats(sort_mode, false)
            .into_iter()
            .filter(|(_, v)| v.len() >= MIN_CLIP_SAMPLES)
            .map(|(clip, v)| (clip, stat(v.iter().map(|s| s.l2_tris as f32).collect()).mean))
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        for mode in &modes {
            let stats = self.clip_stats(*mode, false);
            let _ = writeln!(md, "### {}\n", mode.name());
            let _ = writeln!(
                md,
                "|clip|samples|L1 >0.5 mean|L1 >max_push mean|L1 >max_push max|L1 deepest max|L stuck max|L2 tris mean|L2 tris max|L2 deepest max|stretch >1.25x % mean|reach max|\n|---|---|---|---|---|---|---|---|---|---|---|---|"
            );
            for &(clip, _) in &order {
                let Some(v) = stats.get(&clip) else { continue };
                let s = |f: fn(&Sample) -> f32| stat(v.iter().map(|x| f(x)).collect());
                let _ = writeln!(
                    md,
                    "|{}|{}|{:.2}|{:.2}|{:.0}|{:.2}|{}|{:.1}|{:.0}|{:.2}|{:.2}|{:.1}|",
                    clip_label(clip),
                    v.len(),
                    s(|x| x.l1_seen as f32).mean,
                    s(|x| x.l1_push as f32).mean,
                    s(|x| x.l1_push as f32).max,
                    s(|x| x.l1_depth).max,
                    v.iter().map(|x| x.l_stuck).max().unwrap_or(0),
                    s(|x| x.l2_tris as f32).mean,
                    s(|x| x.l2_tris as f32).max,
                    s(|x| x.l2_depth).max,
                    s(|x| x.stretch_125).mean,
                    s(|x| x.reach).max,
                );
            }
            md.push('\n');
        }
    }

    /// The jitter of the dress at rest: samples whose body capsules did not move more than [`STILL_BODY`] since the previous update.
    fn shake(&self, md: &mut String) {
        let _ = writeln!(
            md,
            "\n## Shake: how far the loose points move in one update while the body capsules move at most {STILL_BODY}\n"
        );
        let _ = writeln!(
            md,
            "|mode|scope|samples at rest|share of the samples|per-sample mean displacement: mean / p99 / max|per-sample 99th-percentile point: mean / max|per-sample largest point: mean / max|\n|---|---|---|---|---|---|---|"
        );
        for mode in self.present_modes() {
            for scope in [None, Some(Group::Natural)] {
                let all = self.samples_in(mode, scope).count();
                let still: Vec<&Sample> = self.samples_in(mode, scope).filter(|s| s.still).collect();
                let mean = stat(still.iter().map(|s| s.jit_mean).collect());
                let p99 = stat(still.iter().map(|s| s.jit_p99).collect());
                let max = stat(still.iter().map(|s| s.jit_max).collect());
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{:.1}%|{:.4} / {:.4} / {:.4}|{:.4} / {:.4}|{:.4} / {:.4}|",
                    mode.name(),
                    scope.map_or("whole corpus", Group::name),
                    still.len(),
                    100.0 * still.len() as f64 / all.max(1) as f64,
                    mean.mean,
                    mean.p99,
                    mean.max,
                    p99.mean,
                    p99.max,
                    max.mean,
                    max.max
                );
            }
        }
    }

    fn hem(&self, md: &mut String) {
        let _ = writeln!(md, "\n## Does the exposure come with the skirt riding up? (M4 against M3 per sample)\n");
        let _ = writeln!(
            md,
            "|mode|corr(hem rise, M3 bad %)|corr(hem distance mean, M3 bad %)|corr(reach, M3 bad %)|\n|---|---|---|---|"
        );
        for mode in self.present_modes() {
            let v: Vec<&Sample> = self.samples(mode).collect();
            let c = |f: fn(&Sample) -> f32| pearson(&v.iter().map(|s| (f(s), s.bad_pct)).collect::<Vec<_>>());
            let _ = writeln!(
                md,
                "|{}|{:.3}|{:.3}|{:.3}|",
                mode.name(),
                c(|s| s.hem_rise),
                c(|s| s.hem_mean),
                c(|s| s.reach)
            );
        }
    }
}

fn instant_json(s: &Sample, indexes: &[(Mode, HashMap<Key, &Sample>)]) -> String {
    let one = |s: &Sample| {
        format!(
            "{{\"clip\":\"{}\",\"from\":\"{}\",\"m1_seen\":{},\"m1_push\":{},\"m1_depth\":{:.3},\"stuck\":{},\"m2_tris\":{},\"m2_between\":{},\"m2_depth\":{:.3},\"m3_pierced\":{:.3},\"m3_bare\":{:.3},\"m3_bad\":{:.3},\"m3_shallow\":{:.3},\"hem\":{:.3},\"rise\":{:.3},\"reach\":{:.3},\"solver_depth\":{:.4},\"l1_seen\":{},\"l1_push\":{},\"l1_depth\":{:.3},\"l_stuck\":{},\"l2_tris\":{},\"l2_depth\":{:.3},\"stretch_125\":{:.3},\"stretch_150\":{:.3},\"stretch_max\":{:.3},\"still\":{},\"jit_mean\":{:.5},\"jit_p99\":{:.5},\"jit_max\":{:.5}}}",
            clip_label(s.clip),
            clip_label(s.from),
            s.pts_seen,
            s.pts_push,
            s.depth_max,
            s.stuck,
            s.tris,
            s.between,
            s.tri_depth,
            s.pierced_pct,
            s.bare_pct,
            s.bad_pct,
            s.shallow_pct,
            s.hem_mean,
            s.hem_rise,
            s.reach,
            s.solver_depth,
            s.l1_seen,
            s.l1_push,
            s.l1_depth,
            s.l_stuck,
            s.l2_tris,
            s.l2_depth,
            s.stretch_125,
            s.stretch_150,
            s.stretch_max,
            s.still,
            s.jit_mean,
            s.jit_p99,
            s.jit_max
        )
    };
    let mut out = format!(
        "{{\"group\":\"{}\",\"id\":{},\"update\":{},\"clip\":\"{}\",\"from\":\"{}\"",
        s.group.name(),
        s.id,
        s.update,
        clip_label(s.clip),
        clip_label(s.from)
    );
    for (mode, index) in indexes {
        match index.get(&key(s)) {
            Some(o) => {
                let _ = write!(out, ",\"{}\":{}", mode.name(), one(o));
            }
            None => {
                let _ = write!(out, ",\"{}\":null", mode.name());
            }
        }
    }
    out.push('}');
    out
}

fn report(cfg: &Cfg<'_>, setup: &Setup, runs: &[RunOut], elapsed: std::time::Duration) -> (String, String) {
    let r = Report { cfg, setup, runs };
    let mut md = String::new();
    let mut json = String::from("{");
    let _ = writeln!(md, "# Dress visibility audit\n");
    let _ = writeln!(
        md,
        "Corpus: {} natural seeds x {} updates (seed sequence of the transition audit), sampled every {} updates; natural-sequence {}; forced pairs {}; {} threads; {:.0?} of wall time.\n",
        cfg.seeds,
        cfg.updates,
        cfg.every,
        if cfg.sequence { "on" } else { "off" },
        if cfg.forced { format!("on (1/{} of the pairs, blend class)", cfg.forced_stride) } else { "off".to_string() },
        cfg.threads,
        elapsed
    );
    let _ = writeln!(md, "## Facts of the dress and the body\n\n{}", setup.facts.text);
    let _ = writeln!(md, "## Corpus check\n");
    let holds = r.corpus_check(&mut md);
    let hidden: Vec<String> = Mode::ALL
        .into_iter()
        .map(|m| format!("{}: {}", m.name(), runs.iter().filter(|x| x.mode == m).map(|x| x.hidden).sum::<u32>()))
        .collect();
    let _ = writeln!(md, "- sampled updates skipped because the dress was not drawn: {}\n", hidden.join(", "));
    let _ = write!(
        json,
        "\"config\":{{\"seeds\":{},\"updates\":{},\"every\":{},\"sequence\":{},\"forced\":{},\"threads\":{},\"same_gameplay\":{holds}}},\"facts\":{},",
        cfg.seeds, cfg.updates, cfg.every, cfg.sequence, cfg.forced, cfg.threads, setup.facts.json
    );
    r.overall(&mut md, &mut json);
    json.push(',');
    r.deep(&mut md);
    r.hem(&mut md);
    r.rows(&mut md);
    r.between(&mut md);
    r.groups(&mut md);
    r.clips(&mut md);
    r.compare(&mut md, false);
    r.compare(&mut md, true);
    r.clips_leg(&mut md);
    r.shake(&mut md);
    r.clips_json(&mut json);
    json.push(',');
    let _ = writeln!(md, "\n## Worst instants\n");
    r.worst(&mut md, &mut json);
    json.push('}');
    (json, md)
}

// ---------------------------------------------------------------- spots (the screen box of the dress for the pictures)

/// Screen box `[x0, y0, x1, y1]` in canvas pixels of `points` seen by the camera of `pv_rows` (`None` when a point is behind it).
fn screen_box(pv_rows: &[[f32; 4]; 4], viewport: (u32, u32), points: &[V]) -> Option<[f32; 4]> {
    let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in points {
        let clip: [f32; 4] = std::array::from_fn(|row| {
            pv_rows[row][0] * p[0] + pv_rows[row][1] * p[1] + pv_rows[row][2] * p[2] + pv_rows[row][3]
        });
        if clip[3] <= 0.0 {
            return None;
        }
        let (x, y) = (clip[0] / clip[3], clip[1] / clip[3]);
        let (px, py) = ((x * 0.5 + 0.5) * viewport.0 as f32, (0.5 - y * 0.5) * viewport.1 as f32);
        out = [out[0].min(px), out[1].min(py), out[2].max(px), out[3].max(py)];
    }
    Some(out)
}

fn spots(content: &ContentStore, resolution: u8, list: &str) -> Result<String, String> {
    let mut wanted: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for item in list.split(',').filter(|i| !i.trim().is_empty()) {
        let bad = || format!("`spots`: `{}` is not seed:update", item.trim());
        let (seed, update) = item.trim().split_once(':').ok_or_else(bad)?;
        wanted.entry(seed.parse().map_err(|_| bad())?).or_default().push(update.parse().map_err(|_| bad())?);
    }
    let mut out = String::from("{");
    let mut first = true;
    for (seed, updates) in wanted {
        let pointer = CameraPointer::default();
        let found = with_world(spec(content, Mode::Modern, &pointer, seed, resolution), |input| {
            let mut world = input.build()?;
            world.set_prepare_presentation(true);
            let mut found = Vec::new();
            let last = updates.iter().copied().max().unwrap_or(0);
            let mut witness = None;
            for update in 1..=last {
                world.pass(1, false)?;
                if !updates.contains(&update) {
                    continue;
                }
                let shapes = world.scene.cloth_shapes();
                let cloth = shapes.iter().position(|s| s.model == DRESS_MODEL).expect("the dress");
                let points: Vec<V> = world.scene.cloth_states().nth(cloth).map(|(p, _)| p.to_vec()).unwrap_or_default();
                if witness.is_none() {
                    witness = Some(world.scene.body_witness()?);
                }
                let witness = witness.as_mut().expect("witness");
                world.scene.observe_body(witness)?;
                let mut around = points;
                for capsule in witness
                    .capsules()
                    .iter()
                    .filter(|c| c.name.contains("ashiL1->ashiL2") || c.name.contains("ashiR1->ashiR2"))
                {
                    around.push(capsule.a);
                    around.push([capsule.b[0], capsule.b[1] - FOOT_DROP, capsule.b[2]]);
                }
                let _ = &world.presentation;
                let Some(frame) = world.presentation.as_ref() else { continue };
                let canvas_size = match resolution {
                    0 => (640, 480),
                    1 => (800, 600),
                    _ => (1280, 1024),
                };
                if let Some(b) = screen_box(&frame.pv_rows, canvas_size, &around) {
                    found.push((update, b));
                }
            }
            Ok(found)
        })
        .map_err(|error| format!("spot world, seed {seed}: {error}"))?;
        for (update, b) in found {
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            let side = w.max(h) * (1.0 + 2.0 * SPOT_PAD);
            let (cx, cy) = ((b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5);
            let _ = write!(
                out,
                "{}\"{seed}:{update}\":{{\"box\":[{:.1},{:.1},{:.1},{:.1}],\"square\":[{:.1},{:.1},{:.1}]}}",
                if first { "" } else { "," },
                b[0],
                b[1],
                b[2],
                b[3],
                cx,
                cy,
                side
            );
            first = false;
        }
    }
    out.push('}');
    Ok(out)
}

/// One tick of a replayed pair, as a JSON object: the clip, the garment reach, L2 and the screen box of the dress and the lower legs.
fn pair_tick(
    world: &mut Autonomous<'_>,
    observer: &mut Observer<'_>,
    witness: &mut BodyWitness,
    resolution: u8,
    tick: u32,
) -> Result<Option<String>, String> {
    let before = observer.samples.len();
    observed_pass(world, observer)?;
    let Some(sample) = (observer.samples.len() > before).then(|| observer.samples.last().cloned()).flatten() else {
        return Ok(None);
    };
    let cloth = observer.setup.cloth;
    let points: Vec<V> = world.scene.cloth_states().nth(cloth).map(|(p, _)| p.to_vec()).unwrap_or_default();
    world.scene.observe_body(witness).map_err(|error| format!("observing the body failed: {error}"))?;
    let mut around = points;
    for capsule in
        witness.capsules().iter().filter(|c| c.name.contains("ashiL1->ashiL2") || c.name.contains("ashiR1->ashiR2"))
    {
        around.push(capsule.a);
        around.push([capsule.b[0], capsule.b[1] - FOOT_DROP, capsule.b[2]]);
    }
    let canvas_size = match resolution {
        0 => (640, 480),
        1 => (800, 600),
        _ => (1280, 1024),
    };
    let found = world.presentation.as_ref().and_then(|frame| screen_box(&frame.pv_rows, canvas_size, &around));
    let boxed = found.map_or("null".to_string(), |b| format!("[{:.1},{:.1},{:.1},{:.1}]", b[0], b[1], b[2], b[3]));
    Ok(Some(format!(
        "{{\"tick\":{tick},\"action\":\"{}\",\"reach\":{:.3},\"l2\":{},\"l2_depth\":{:.3},\"l1_push\":{},\"bare\":{:.3},\"pierced\":{:.3},\"box\":{boxed}}}",
        clip_label(sample.clip),
        sample.reach,
        sample.l2_tris,
        sample.l2_depth,
        sample.l1_push,
        sample.bare_pct,
        sample.pierced_pct
    )))
}

/// Replays forced pairs the way the MCP server does (a fresh world of seed 1, autonomy off, `from` played for the audit's play time
/// with `to` queued behind it, then stepped on) for `PAIR_TICKS` ticks, measuring every tick (`--pairs from>to,...`).
fn pairs(content: &ContentStore, options: &DressAuditOptions, list: &str) -> Result<String, String> {
    const PAIR_TICKS: u32 = 220;
    let resolution = canvas_of(&options.canvas)?;
    let cfg = Cfg { every: 1, ..Cfg::new(content, options)? };
    let mode = cfg.modes.first().copied().unwrap_or(Mode::Modern);
    let transition = TransitionCfg::new(content, &options.transition)?;
    let setup = build_setup(content)?;
    let find = |name: &str| {
        ENTRIES.iter().position(|entry| entry.action == name).ok_or_else(|| format!("`pairs`: no clip named `{name}`"))
    };
    let mut out = String::from("{");
    for (k, item) in list.split(',').filter(|i| !i.trim().is_empty()).enumerate() {
        let (from, to) =
            item.trim().split_once('>').ok_or_else(|| format!("`pairs`: `{}` is not from>to", item.trim()))?;
        let visits = [Visit { entry: find(from)?, blend: false }, Visit { entry: find(to)?, blend: false }];
        let pointer = CameraPointer::default();
        let ticks = with_world(spec(content, mode, &pointer, 1, resolution), |input| {
            let mut world = input.build()?;
            world.set_prepare_presentation(true);
            world.sim.set_scripted_only(true);
            let mut witness = world.scene.body_witness()?;
            let mut observer = Observer::new(&setup, &cfg, mode, Group::Forced, 0);
            let mut estimate = openosaka_sim::predicate::actor_position(world.sim.actor());
            let (mut tick, mut rows) = (0_u32, Vec::new());
            drive(
                &mut world,
                &mut |world| {
                    tick += 1;
                    if tick <= PAIR_TICKS {
                        rows.extend(pair_tick(world, &mut observer, &mut witness, resolution, tick)?);
                    } else {
                        world.pass(1, false).map_err(|error| format!("a world pass failed: {error}"))?;
                    }
                    Ok(())
                },
                &visits,
                &transition,
                &mut estimate,
            )?;
            while tick < PAIR_TICKS {
                tick += 1;
                rows.extend(pair_tick(&mut world, &mut observer, &mut witness, resolution, tick)?);
            }
            Ok(rows)
        })
        .map_err(|error| format!("pair world {from}>{to}: {error}"))?;
        let _ = write!(
            out,
            "{}\"{from}>{to}\":{{\"mode\":\"{}\",\"ticks\":[{}]}}",
            if k == 0 { "" } else { "," },
            mode.name(),
            ticks.join(",")
        );
    }
    out.push('}');
    Ok(out)
}

/// The natural-group samples of every mode as tab-separated files (`--dump prefix`: `<prefix>.<mode>.tsv`), the
/// per-instant data that two audits are compared on (the sheets of an experiment).
fn dump(runs: &[RunOut], prefix: &str) -> Vec<(String, String)> {
    let mut files = vec![];
    for mode in Mode::ALL {
        let mut text = String::from(
            "id\tupdate\tclip\tfrom\tl1_push\tl2_tris\tl2_depth\treach\tbare\tpierced\tm1_push\tm2_tris\tstretch_125\trise\tstill\tjit_mean\n",
        );
        for sample in runs.iter().filter(|r| r.mode == mode && r.group == Group::Natural).flat_map(|r| r.samples.iter())
        {
            let _ = writeln!(
                text,
                "{}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}\t{:.3}\t{:.3}\t{}\t{:.5}",
                sample.id,
                sample.update,
                clip_label(sample.clip),
                clip_label(sample.from),
                sample.l1_push,
                sample.l2_tris,
                sample.l2_depth,
                sample.reach,
                sample.bare_pct,
                sample.pierced_pct,
                sample.pts_push,
                sample.tris,
                sample.stretch_125,
                sample.hem_rise,
                u8::from(sample.still),
                sample.jit_mean
            );
        }
        if runs.iter().any(|r| r.mode == mode && r.group == Group::Natural) {
            files.push((format!("{prefix}.{}.tsv", mode.name()), text));
        }
    }
    files
}

// ---------------------------------------------------------------- the entry points

/// The canvas of `name` (`small`, `medium` or `big`), as the resolution index of a world.
fn canvas_of(name: &str) -> Result<u8, String> {
    match name {
        "small" => Ok(0),
        "medium" => Ok(1),
        "big" => Ok(2),
        other => Err(format!("`canvas` must be small, medium or big, found `{other}`")),
    }
}

/// Runs the dress audit (or, with `spots` or `pairs`, the picture helper they select).
pub(super) fn run(content: &ContentStore, options: &DressAuditOptions) -> Result<AuditOutput, String> {
    let cfg = Cfg::new(content, options)?;
    if let Some(prefix) = &options.dump
        && prefix.contains(['/', '\\'])
    {
        return Err("`dump` is a file-name prefix: it must not contain a directory".to_string());
    }
    let single = |name: &str, text: String| AuditOutput { files: vec![(name.to_string(), text)], failures: vec![] };
    if let Some(list) = &options.spots {
        return Ok(single("dress-spots.json", spots(content, canvas_of(&options.canvas)?, list)?));
    }
    if let Some(list) = &options.pairs {
        return Ok(single("dress-pairs.json", pairs(content, options, list)?));
    }
    let started = std::time::Instant::now();
    let setup = build_setup(content)?;
    eprintln!("{}", setup.facts.text);
    if cfg.facts_only {
        return Ok(single("dress-facts.md", setup.facts.text));
    }
    let transition = TransitionCfg::new(content, &options.transition)?;
    let runs = run_all(&setup, &cfg, &transition)?;
    let (json, md) = report(&cfg, &setup, &runs, started.elapsed());
    let mut files = vec![("dress-audit.json".to_string(), json), ("dress-audit.md".to_string(), md)];
    if let Some(prefix) = &options.dump {
        files.extend(dump(&runs, prefix));
    }
    eprintln!("[dress-audit] done in {:?}", started.elapsed());
    Ok(AuditOutput { files, failures: vec![] })
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see module docs"]
fn dress_audit() {
    let output = super::audit::dress_audit(super::tests::content(), &DressAuditOptions::default()).unwrap();
    super::audit::finish("openosaka-dress-audit", &output);
}

/// The instrument must not be part of the experiment: the dress of a run that is observed every update ends in the very state of a
/// run nobody looks at, and the points it measures are the vertices the renderer is given.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn observing_changes_nothing_and_the_points_are_the_drawn_vertices() {
    const UPDATES: u32 = 2500;
    let content = super::tests::content();
    let setup = build_setup(content).unwrap();
    let cfg = Cfg { every: 1, updates: UPDATES, ..Cfg::new(content, &DressAuditOptions::default()).unwrap() };
    let pointer = CameraPointer::default();
    for mode in [Mode::Modern, Mode::Original] {
        let plain = with_world(spec(content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
            let mut world = input.build()?;
            for _ in 0..UPDATES {
                world.pass(1, false)?;
            }
            Ok(world.scene.secondary_digest())
        })
        .expect("plain run");
        let observed = with_world(spec(content, mode, &pointer, FORCED_SEED, MEDIUM), |input| {
            let mut world = input.build()?;
            let mut observer = Observer::new(&setup, &cfg, mode, Group::Natural, FORCED_SEED);
            for _ in 0..UPDATES {
                world.pass(1, false)?;
                observer.after(&mut world);
            }
            let drawn: Vec<u8> = world.scene.cloth_outputs().nth(setup.cloth).expect("output").to_vec();
            let points: Vec<V> = world.scene.cloth_states().nth(setup.cloth).map(|(p, _)| p.to_vec()).expect("points");
            let stride = drawn.len() / points.len();
            for (i, p) in points.iter().enumerate() {
                let at = |k: usize| {
                    f32::from_le_bytes(
                        drawn[i * stride + k * 4..i * stride + k * 4 + 4].try_into().expect("four bytes"),
                    )
                };
                assert_eq!([at(0), at(1), at(2)], *p, "point {i} is not the vertex that is drawn");
            }
            assert!(
                observer.samples.len() > 100,
                "the dress was drawn too rarely to prove anything: {}",
                observer.samples.len()
            );
            Ok(world.scene.secondary_digest())
        })
        .expect("observed run");
        assert_eq!(
            plain,
            observed,
            "{}: observing every update changed the state of the hair or the dress",
            mode.name()
        );
    }
}

// ---------------------------------------------------------------- tier 1: the geometry

#[cfg(test)]
mod tests {
    use super::*;

    const A: V = [0.0, 0.0, 0.0];
    const B: V = [4.0, 0.0, 0.0];
    const C: V = [0.0, 4.0, 0.0];

    fn near(got: f32, want: f32) {
        assert!((got - want).abs() < 1e-4, "got {got}, want {want}");
    }

    #[test]
    fn a_segment_through_the_triangle_is_at_distance_zero() {
        near(segment_triangle_distance([1.0, 1.0, -2.0], [1.0, 1.0, 3.0], A, B, C), 0.0);
    }

    #[test]
    fn a_segment_above_the_face_is_at_the_height() {
        near(segment_triangle_distance([0.5, 0.5, 2.0], [1.5, 0.5, 2.0], A, B, C), 2.0);
        // Parallel to the plane and wholly beside the triangle: the distance is to its edge.
        near(segment_triangle_distance([5.0, 0.0, 3.0], [8.0, 0.0, 3.0], A, B, C), (1.0_f32 + 9.0).sqrt());
    }

    #[test]
    fn a_segment_ending_short_of_the_plane_is_at_the_distance_of_its_end() {
        near(segment_triangle_distance([1.0, 1.0, 5.0], [1.0, 1.0, 1.5], A, B, C), 1.5);
    }

    #[test]
    fn two_skew_edges_are_at_the_distance_between_the_lines() {
        // The segment runs under the hypotenuse, crossing its line at a height of 1.
        near(
            segment_triangle_distance(
                [3.0, 3.0, 1.0],
                [-1.0, -1.0, 1.0],
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 4.0, 0.0],
            ),
            1.0,
        );
        near(segment_segment_distance([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, -1.0, 3.0], [1.0, 1.0, 3.0]), 3.0);
    }

    #[test]
    fn a_point_is_a_segment_and_a_sphere_is_a_capsule_without_length() {
        near(segment_triangle_distance([1.0, 1.0, 2.0], [1.0, 1.0, 2.0], A, B, C), 2.0);
        near(segment_segment_distance([0.0; 3], [0.0; 3], [3.0, 4.0, 0.0], [3.0, 4.0, 0.0]), 5.0);
        near(point_segment_distance([0.0, 3.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 3.0);
        near(point_segment_distance([5.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 4.0);
    }

    #[test]
    fn the_exact_distance_matches_a_brute_force_sampling() {
        // A deterministic pseudo-random set of segments and triangles: the sampled distance can only be larger than the exact one,
        // and close to it.
        let mut state = 0x2545_F491_u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 24) as f32 * 10.0 - 5.0
        };
        for _ in 0..200 {
            let mut v = || [next(), next(), next()];
            let (p, q, a, b, c) = (v(), v(), v(), v(), v());
            let exact = segment_triangle_distance(p, q, a, b, c);
            let mut brute = f32::INFINITY;
            const STEPS: usize = 60;
            for i in 0..=STEPS {
                let s = add(p, scale(sub(q, p), i as f32 / STEPS as f32));
                for j in 0..=STEPS {
                    for k in 0..=STEPS - j {
                        let (u, w) = (j as f32 / STEPS as f32, k as f32 / STEPS as f32);
                        let t = add(add(scale(a, 1.0 - u - w), scale(b, u)), scale(c, w));
                        brute = brute.min(length(sub(s, t)));
                    }
                }
            }
            assert!(exact <= brute + 1e-3, "exact {exact} above the sampled {brute}");
            assert!(brute - exact < 0.4, "exact {exact} far below the sampled {brute}");
        }
    }

    #[test]
    fn a_ray_hits_a_triangle_from_either_side_and_never_behind_it() {
        near(ray_triangle([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], A, B, C).expect("front"), 5.0);
        near(ray_triangle([1.0, 1.0, -5.0], [0.0, 0.0, 1.0], A, B, C).expect("back"), 5.0);
        assert_eq!(ray_triangle([1.0, 1.0, 5.0], [0.0, 0.0, 1.0], A, B, C), None, "the triangle is behind the origin");
        assert_eq!(ray_triangle([3.5, 3.5, 5.0], [0.0, 0.0, -1.0], A, B, C), None, "beside the triangle");
        assert_eq!(ray_triangle([1.0, 1.0, 5.0], [1.0, 0.0, 0.0], A, B, C), None, "parallel to the plane");
    }

    #[test]
    fn a_hit_is_within_the_ray_only() {
        let points = [A, B, C];
        let triangles = [[0, 1, 2]];
        let boxes = triangle_boxes(&points, &triangles);
        assert!(hit_ray([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 6.0, &points, &triangles, &boxes));
        assert!(!hit_ray([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 4.0, &points, &triangles, &boxes));
        near(nearest_hit([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 6.0, &points, &triangles, &boxes).expect("within"), 5.0);
        assert_eq!(nearest_hit([1.0, 1.0, 5.0], [0.0, 0.0, -1.0], 4.0, &points, &triangles, &boxes), None);
    }

    #[test]
    fn the_hops_count_links_from_the_pins() {
        // 0 pinned, 0-1-2-3 a chain, 4 alone.
        let links = [(0, 1, 1.0), (1, 2, 1.0), (2, 3, 1.0)];
        let hops = hop_distances(5, &links, &[false, true, true, true, true]);
        assert_eq!(hops, [0, 1, 2, 3, u32::MAX]);
    }

    #[test]
    fn the_statistics_of_a_sample_set() {
        let s = stat((1..=100).map(|v| v as f32).collect());
        near(s.mean, 50.5);
        near(s.max, 100.0);
        near(s.p99, 99.0);
        assert_eq!(stat(vec![]).max, 0.0);
        near(pearson(&[(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]), 1.0);
        assert_eq!(bucket(1), 0);
        assert_eq!(bucket(4), 2);
        assert_eq!(bucket(500), RUN_BUCKETS - 1);
    }

    #[test]
    fn a_point_in_a_capsule_is_deeper_by_the_radius_less_its_distance() {
        near(3.0 - point_segment_distance([1.0, 2.0, 0.0], [0.0; 3], [0.0, 10.0, 0.0]), 2.0);
        assert_eq!(group_label("koshi", [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]), "hips: front");
        assert_eq!(group_label("koshi", [0.0, 0.0, -1.0], [0.0, 0.0, 1.0]), "hips: back");
        assert_eq!(group_label("koshi", [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), "hips: side");
        assert_eq!(group_label("koshi", [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]), "hips: crotch (underside)");
        assert_eq!(group_label("spine1", [0.0, 0.0, -1.0], [0.0, 0.0, 1.0]), "back");
        assert_eq!(group_label("legL1", [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]), "thigh L");
    }

    #[test]
    fn a_triangle_between_the_vertices_of_a_capsule_is_pierced_with_every_vertex_outside() {
        // A thin capsule (radius 1) along the y axis through the middle of a wide triangle: no vertex is inside, the face is.
        let (a, b, radius) = ([0.0, -3.0, 0.0], [0.0, 3.0, 0.0], 1.0_f32);
        let (pa, pb, pc) = ([-6.0, 0.0, -2.0], [6.0, 0.0, -2.0], [0.0, 0.0, 6.0]);
        let depth = radius - segment_triangle_distance(a, b, pa, pb, pc);
        near(depth, 1.0);
        for v in [pa, pb, pc] {
            assert!(radius - point_segment_distance(v, a, b) <= 0.0);
        }
    }
}
