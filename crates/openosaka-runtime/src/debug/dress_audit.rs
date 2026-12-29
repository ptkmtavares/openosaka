//! Dress visibility audit: what the eye sees of the modern dress on the PRESENTED pose (after the visual layer; what the
//! renderer draws), measured against the body capsules and the skinned body mesh, in `modern`, `modern-nosmooth` and `original`
//! (the yardstick: the original game's dress with its six helper colliders).
//!
//! ```text
//! openosaka debug audit dress --out DIR            # flags below; the library entry point is `audit::dress_audit`
//! cargo nextest run -p openosaka-runtime --offline --cargo-profile tier2 --profile tier2 --run-ignored only -E 'test(the_dress_audit_gate_passes)'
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
//! - M5 sight: whether a camera in the room could see skin the skirt should hide: the share of the hips in sight (front, back
//!   and sides; the underside belongs to nobody's view), and the pierced vertices of M3 in sight. The gate is on it: the audit
//!   fails for each time `modern` leaves the hips in sight for longer than a fold takes to fall.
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

mod drivers;
mod exposure;
mod geometry;
mod pictures;
mod report;
mod sample;
mod setup;
mod stats;
mod tables;
mod worst;

use super::audit::{AuditError, AuditOutput, DressAuditOptions};
use super::transition_audit::{Cfg as TransitionCfg, default_threads};
use drivers::run_all;
use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
use openosaka_scene::physics::BodyWitness;
use pictures::{canvas_of, dump, pairs, spots};
use report::report;
use setup::build_setup;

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
    fn new(content: &'a ContentStore, options: &DressAuditOptions) -> Result<Self, AuditError> {
        let mut modes = options
            .modes
            .split(',')
            .map(|name| {
                Mode::ALL.into_iter().find(|mode| mode.name() == name.trim()).ok_or_else(|| AuditError::BadOption {
                    option: "modes",
                    expected: "list modern, modern-nosmooth and/or original",
                    found: name.trim().to_string(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        // A mode named twice would queue every job twice and double the samples of its tables.
        let mut seen = Vec::new();
        modes.retain(|mode| {
            let new = !seen.contains(mode);
            seen.push(*mode);
            new
        });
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

type V = [f32; 3];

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
    /// Per group: whether the hips metric M5 counts it.
    hips: Vec<bool>,
    facts: Facts,
}

const GROUP_NONE: u8 = u8::MAX;

/// The measured moment of the dress and the body: the points of the dress and the body shapes of one sampled update.
struct Moment<'a> {
    points: &'a [V],
    loose: &'a [bool],
    rigid: &'a [V],
    /// `(a, b, radius)` of every row.
    shapes: Vec<(V, V, f32)>,
    skin: &'a [(V, V)],
    /// The triangles of the body mesh, into `skin`.
    body: &'a [[u32; 3]],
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
    /// M5: the hip vertices in sight, percent of them, and how many pierced vertices of the mask are in sight.
    hips_seen: f32,
    pokes_seen: u32,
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

// ---------------------------------------------------------------- aggregates

#[derive(Clone, Copy, Default)]
struct Stat {
    mean: f32,
    p99: f32,
    max: f32,
}

struct Report<'a> {
    cfg: &'a Cfg<'a>,
    setup: &'a Setup,
    runs: &'a [RunOut],
}

// ---------------------------------------------------------------- the entry points

/// Runs the dress audit (or, with `spots` or `pairs`, the picture helper they select).
pub(super) fn run(content: &ContentStore, options: &DressAuditOptions) -> Result<AuditOutput, AuditError> {
    let cfg = Cfg::new(content, options)?;
    if let Some(prefix) = &options.dump
        && prefix.contains(['/', '\\'])
    {
        return Err(AuditError::DumpPrefix);
    }
    let single = |name: &str, text: String| AuditOutput { files: vec![(name.to_string(), text)], failures: vec![] };
    if let Some(list) = &options.spots {
        return Ok(single("dress-spots.json", spots(content, canvas_of(&options.canvas)?, list)?));
    }
    if let Some(list) = &options.pairs {
        return Ok(single("dress-pairs.json", pairs(content, options, list)?));
    }
    let transition = TransitionCfg::new(content, crate::debug::builtin_tables(), &options.transition)?;
    let started = std::time::Instant::now();
    let setup = build_setup(content)?;
    eprintln!("{}", setup.facts.text);
    if cfg.facts_only {
        return Ok(single("dress-facts.md", setup.facts.text));
    }
    let runs = run_all(&setup, &cfg, &transition)?;
    let (json, md) = report(&cfg, &setup, &runs, started.elapsed());
    let mut files = vec![("dress-audit.json".to_string(), json), ("dress-audit.md".to_string(), md)];
    if let Some(prefix) = &options.dump {
        files.extend(dump(&runs, prefix));
    }
    eprintln!("[dress-audit] done in {:?}", started.elapsed());
    Ok(AuditOutput { files, failures: exposure::failures(&cfg, &runs) })
}

#[cfg(test)]
mod tests {
    //! The dress audit's tests: the gate and the proof that observing changes nothing (tier 2), and the geometry, the hops, the
    //! statistics and the group labels (tier 1).

    use openosaka_core::math::{add, length, scale, sub};

    use super::drivers::{MEDIUM, spec};
    use super::geometry::{
        hit_ray, nearest_hit, point_segment_distance, ray_triangle, segment_segment_distance,
        segment_triangle_distance, triangle_boxes,
    };
    use super::sample::bucket;
    use super::setup::{build_setup, group_label, hop_distances};
    use super::stats::{pearson, stat};
    use super::{Cfg, DressAuditOptions, Group, Mode, Observer, RUN_BUCKETS, V};
    use crate::debug::audit::with_world;
    use crate::debug::transition_audit::FORCED_SEED;
    use crate::world::CameraPointer;

    /// The instrument must not be part of the experiment: the dress of a run that is observed every update ends in the very state of a
    /// run nobody looks at, and the points it measures are the vertices the renderer is given.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn observing_changes_nothing_and_the_points_are_the_drawn_vertices() {
        const UPDATES: u32 = 2500;
        let content = crate::world::test_content();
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
                    observer.after(&mut world)?;
                }
                let drawn: Vec<u8> = world.scene.cloth_outputs().nth(setup.cloth).expect("output").to_vec();
                let points: Vec<V> =
                    world.scene.cloth_states().nth(setup.cloth).map(|(p, _)| p.to_vec()).expect("points");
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
