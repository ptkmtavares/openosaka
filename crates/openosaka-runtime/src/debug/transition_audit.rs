//! Transition audit: discontinuities of the PRESENTED pose (after the visual layer; what hair, cloth and the
//! renderer consume) at every animation boundary, for `smooth_transitions` on and off.
//!
//! ```text
//! openosaka debug audit transitions --out DIR      # flags below; the library entry point is `audit::transition_audit`
//! cargo nextest run -p openosaka-runtime --offline --cargo-profile tier2 --profile tier2 --run-ignored only -E 'test(the_transition_audit_gate_passes)'
//! ```
//!
//! Sources: (1) natural: `--seeds` real-world seeds stepped `--updates` updates each;
//! (2) forced: every ordered pair of the 176 pose-bearing registry objects, driven through the controller as
//! `A, blend(0,N), B` (kind `blend`) and `A, B` (kind `hard`), `--play-ms` of each clip, through the
//! same `Autonomous::pass` (so through the real visual layer). Pairs are chained as Hamiltonian cycles of the
//! complete digraph (`i -> i+d mod 176`), so one persistent world covers all 176*175 transitions per kind; the 168 non-walk repeats
//! `A -> A` (the controller retires the first run and `set` restarts the same object: a source discontinuity; a blend marker
//! between equal names is ignored by the controller, so `blend` and `hard` rows are the same run) are
//! driven as their own two-visit cycles. The forced matrix is informational (its `introduced` and `defect` rows are gated, see `Gate`):
//! (3) natural-sequence: the queues the action builders produce (`openosaka_sim::action::expand_script`, every branch within
//! `SEQUENCE_DRAWS` draws, `SCRIPT_KEYS`), queued whole with their own tokens and blend markers, a walk to the first action when the
//! builder queues none; the transitions are the pairs of pose-bearing commands the builders put next to each other.
//!
//! Per transition (a cluster of controller boundary events, merged while the controller is blending/between
//! actions) over `[event, last event + --window frames]`, per bone of the OSAKA chain: presented
//! world-orientation angular step (scale removed; composite of instance heading and chain), world joint position step (FK through the presented instance), and the second
//! differences of both (rotation-vector difference, position acceleration = velocity discontinuity), plus the
//! local translation step, residual overshoot (presented vs authoritative target) and settle time.
//!
//! Verdict: ratio = peak / max(p99.9 of that bone's metric over ORDINARY frames of the from/to clips, floor).
//! Ordinary frames are single-action (state 1, not blending) frames outside every transition window, plus mid-walk
//! frames (a running `Kind::Walk` is reported as blending but its steady speed is ordinary motion), measured on
//! the `off` run (raw authoritative motion) when present. A transition fails when any judged ratio
//! (rot step, pos step, rot acc, pos acc) exceeds `--threshold`. Rationale: the p99.9 of a bone's own
//! ordinary motion is by definition motion the game already shows; a boundary that stays within
//! `THRESHOLD`x of it adds no more visible/physical kick than the animation itself, while a hard cut produces
//! ratios of tens to thousands. Floors keep near-static bones from turning micro-steps into huge ratios.
//!
//! What is judged per frame (see `Trace::scope`; each exclusion is counted in the report, never silently dropped):
//! - `Full`: a controller boundary event lies in the frame's second-difference window: the presented metrics count
//!   (the layer must remove the source's pop).
//! - `Excess`: no event in the window. A pop inside a controller blend (e.g. the source's own limb swinging through
//!   pi) is source motion the layer passes through; only what the layer ADDS to the authoritative pose counts
//!   (presented minus authoritative world displacement). The full presented peaks over such frames are reported as
//!   `source pops`.
//! - `Reset`: the bone, or an ancestor, was reseeded by a Reset (gate/outfit/room/clothing change), which reseeds
//!   without interpolation by design: excluded and reported as `reset pops`.
//! - Position metrics are scored either on the world series or on it minus the gameplay instance's own step/acceleration
//!   (a bone carried by gameplay motion is not charged for the instance; a source handoff that counter-moves koshi is
//!   scored on the composite). The basis is chosen from the AUTHORITATIVE series (whichever is smaller) and applied to
//!   the presented one, so a layer that double-counts or drops the instance translation cannot pick the favourable form.
//!   A gameplay-instance teleport (step > `--teleport`) removes the position metrics of just the frames whose
//!   second-difference window holds it (rotation is always judged). `--loose` chooses the basis from the scored series and
//!   judges a transition with a teleport on rotation only; `--plain` scores the plain series and judges every frame.
//! - `failing vs global` repeats the verdict with each reference floored at the bone's global (all clips) p99.9.
//! - Gates (`Gate`): the natural groups are `strict` (every uncured or introduced row fails); the forced groups gate
//!   `introduced` and `defect` rows only, their `limit` and `flip` rows are reported (`Shape`). In every group the accepted
//!   exceptions (`ACCEPTED_SOURCE_SNAPS`, the real-teleport cut `TELEPORT_*`, the instance handoff `ARRIVAL_*`, the koshi glide
//!   `GLIDE_*`, the vacuum-pose bed entry `BED_ENTRY_*`) do not fail; the report lists each reason's rows (the first
//!   `ACCEPTED_LISTED` per group) with their numbers.
//!
//! Gate and release check: the tier-2 gate runs a few natural seeds, one forced pair in eight and the natural-sequence
//! group (a few minutes with 8 threads). Before a release run the full audit with 200 natural seeds and every other
//! setting at its default (about 11 minutes of test time), which must also end with 0 enforced failing rows:
//!
//! ```text
//! openosaka --content $OPENOSAKA_RUNTIME/content-import/content debug audit transitions --seeds 200 --threads 8 --out DIR
//! ```
//!
//! A natural-only run (`--forced 0 --sequence 0`) is no substitute: the reference statistics and so the verdicts
//! of some rows depend on the whole population.
//!
//! Options ([`TransitionAuditOptions`]; each is a `--flag` of `debug audit transitions`; all optional): `--modes` (`off,on`), `--seeds` (20), `--updates`
//! (36000 = 10 game minutes at 60 Hz), `--forced` (1; 0 skips), `--forced-stride` (1; k keeps 1/k of the pairs),
//! `--play-ms` (600; 0 queues the forced clips without a duration token, so each plays to its end), `--blend` (30 frames), `--window` (30 frames = 0.5 s),
//! `--sequence` (1; 0 skips the natural-sequence group), `--scripts` (comma list of script keys; default all),
//! `--threshold` (1.5), `--reduction` (0.5), `--teleport` (8 units/frame; the instance step per frame
//! above which position metrics around it are not judged, and a transition containing one is flagged `teleport`:
//! the layer passes instance translation through by design), `--floors` (`rot_step,pos_step,rot_acc,pos_acc`, rad/units; default
//! `ROTATION_FLOOR`, `POSITION_FLOOR` (about 1 px), the same; the report keeps the ratio against the unfloored reference as `ratio_raw`),
//! `--cloth-limit` (80 units; a transition whose garment reach peaks above it is reported as stretched and, in an enforced mode,
//! fails the audit in the strict groups only, the forced groups report it; the report also lists the presented body's largest distance from the authoritative one per transition),
//! `--threads`, `--enforce` (modes that must have zero failures; default `on`; `none`),
//! `--table` (1: full per-pair table in the JSON). The report files are `transition-audit.json` and `transition-audit.md`.
//! Diagnosis: `--plain` (see above), `--pair from,to` (forced: the owning worker's cycles up to the one containing that pair, i.e. the exact world history of the full run with the same threads and stride; or, with 3+ names, that sequence alone),
//! `--dump from,to[:bone][;...]` with `--dump-bone` (index) / `--list-bones` (per-frame dump of that
//! pair, with the per-frame metrics, scope and authoritative orientation), `--dump-frame n` (only the cluster starting at frame n),
//! `--explain from,to` (the reference behind the worst ratio). Always run both modes (`off,on`): the ordinary-motion references come
//! from the `off` run, so an `on`-only run judges against different thresholds.
mod analysis;
mod drivers;
mod gates;
mod reference;
mod report;
mod scoring;
mod sequence;
mod trace;

pub(super) use drivers::{cycles, drive};
pub(super) use sequence::{drive_script, scripts};

use super::audit::{AuditError, AuditOutput, TransitionAuditOptions};
use crate::debug::played_entry;
use drivers::{forced, merge, natural, parallel};
use openosaka_content::ContentStore;
use openosaka_core::math::Mat4;
use openosaka_sim::action::Command;
use reference::HIST_FLOOR;
use report::report;
use scoring::score;
use sequence::sequence;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `pos_*` are world-frame joint positions (through the presented gameplay instance); `rel_*` the same joints
/// without the instance (the character pose itself).
const METRICS: [&str; 6] = ["rot_step", "pos_step", "rot_acc", "pos_acc", "rel_step", "rel_acc"];
/// Metrics judged (the `rel_*` ones are reported only).
const JUDGED: [usize; 4] = [0, 1, 2, 3];
/// Judged when the gameplay instance teleports: local rotations only.
const JUDGED_ROTATION: [usize; 2] = [0, 2];
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Full,
    Excess,
    Reset,
}
/// Bins of one [`Hist`]: `reference::BINS_PER_DECADE` per decade above [`HIST_FLOOR`].
const BINS: usize = 192;
/// Samples a clip's histogram of a bone needs before it is that clip's reference; with fewer the bone's global one is.
const MIN_SAMPLES: u64 = 20;
/// The seed of the forced and the sequence worlds, and of the first natural world. Any value would do: it stays fixed so
/// that the reports of two runs describe the same worlds.
pub(super) const FORCED_SEED: u32 = 1_791_895_437;
/// Spacing of the natural seeds, and of the script draws (a prime: consecutive LCG seeds give correlated first draws).
pub(super) const SEED_STEP: u32 = 7919;

/// The seed of the natural run number `index`.
pub(super) fn natural_seed(index: u32) -> u32 {
    FORCED_SEED.wrapping_add(index.wrapping_mul(SEED_STEP))
}

/// Floor of the rotation metrics (rad per frame, and per frame squared for the acceleration): the angle at which a limb
/// bone's tip moves about 1 px, so a bone is not charged for a swing the player cannot see. A forearm, shin or bracelet arm is
/// 30-40 units long (about 21-28 px at 0.7 px per unit, `physics-facts.md`, LIKELY approximate), so 1.5 units (the position
/// floor) at 37 units is 0.04 rad (2.3 degrees). The ordinary rotation noise of the 26 near-static bones of 111 lies below
/// it. The report keeps the ratio against the unfloored reference (`ratio_raw`) next to it.
const ROTATION_FLOOR: f32 = 0.04;
/// Floor of the position metrics (world units per frame, and per frame squared for the acceleration): about 1 px at the
/// default camera, so a bone is not charged for a pop the player cannot see. One unit of the model is about 0.7 px at the
/// default 800x600 camera (`physics-facts.md`; LIKELY, approximate, not a per-bone projection), so 1.5 units is about 1.05 px.
/// The planted foot of a `stand -> stand` slides 0.2 unit per frame and the instance steps 1.2 units (1 px): nothing the layer
/// does to a bone by under 1 px is visible. The report keeps the ratio against the unfloored reference (`ratio_raw`) next to it.
const POSITION_FLOOR: f32 = 1.5;
/// Smallest reference of the unfloored ratio (`ratio_raw`): a bone that never moves in ordinary play would divide by zero.
/// It is the lower edge of the histogram ([`HIST_FLOOR`]), so it never changes a verdict.
const UNFLOORED_REFERENCE: f32 = HIST_FLOOR;
/// Milliseconds each forced clip plays before the next one is queued (`--play-ms`; 0 queues the clips without a
/// duration token, as the builders queue most of them, so each plays to its end).
pub(super) const DEFAULT_PLAY_MS: f32 = 600.0;
/// Rows of one accepted reason listed in the markdown per group (the JSON table keeps every row): the forced matrix has tens of
/// thousands of rows at a relocation, each a source pop the layer passes through.
const ACCEPTED_LISTED: usize = 100;

/// The worker threads an audit uses unless told otherwise: the cores, at most 8 (the worlds are memory-bound).
pub(super) fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().min(8))
}

/// A comma list of `on` and `off` (the smooth-transition modes).
fn switch_list(name: &'static str, text: &str) -> Result<Vec<bool>, AuditError> {
    text.split(',')
        .map(|part| match part.trim() {
            "on" => Ok(true),
            "off" => Ok(false),
            other => {
                Err(AuditError::BadOption { option: name, expected: "list on and/or off", found: other.to_string() })
            }
        })
        .collect()
}

/// The settings of a run: [`TransitionAuditOptions`] resolved (lists parsed, defaults filled in) next to the content the
/// worlds are built from.
pub(super) struct Cfg<'a> {
    /// The imported content every world of the audit is built from.
    content: &'a ContentStore,
    modes: Vec<bool>,
    seeds: u32,
    updates: u64,
    forced: bool,
    /// Drive the builders' own queues (`natural-sequence`).
    sequence: bool,
    stride: usize,
    play_ms: f32,
    blend: f32,
    window: usize,
    threshold: f32,
    floors: [f32; 6],
    reduction: f32,
    teleport: f32,
    /// Garment reach above which a transition is reported as a stretched garment (world units).
    cloth_limit: f32,
    threads: usize,
    enforce: Vec<bool>,
    table: bool,
    /// The script keys of the natural-sequence group; `None` plays every script.
    scripts: Option<String>,
    /// The pre-scope verdict: every frame judged on the plain series.
    plain: bool,
    /// The earlier position rules, to compare numbers across the tightening.
    loose: bool,
    /// `from,to[:bone][;...]`: pairs whose per-frame metrics are printed.
    dump: Option<String>,
    /// Only the cluster that starts at this frame is dumped.
    dump_frame: Option<usize>,
    /// The bone a dumped pair prints when it names none.
    dump_bone: Option<usize>,
    /// `from,to[;from,to...]`: pairs whose worst ratio is explained.
    explain: Option<String>,
    /// Print every bone's index, name and parent.
    list_bones: bool,
    /// Ensures parallel worlds list the bones once per audit.
    listed_bones: std::sync::Once,
    /// The forced pair (or 3+ clip sequence) to replay alone.
    pair: Option<String>,
}

impl<'a> Cfg<'a> {
    /// Resolves `options` against `content`; a malformed list is an error.
    pub(super) fn new(content: &'a ContentStore, options: &TransitionAuditOptions) -> Result<Self, AuditError> {
        let modes = switch_list("modes", &options.modes)?;
        let enforce = if options.enforce.trim() == "none" { vec![] } else { switch_list("enforce", &options.enforce)? };
        let mut floors =
            [ROTATION_FLOOR, POSITION_FLOOR, ROTATION_FLOOR, POSITION_FLOOR, POSITION_FLOOR, POSITION_FLOOR];
        if let Some(text) = &options.floors {
            let values = text
                .split(',')
                .map(|part| {
                    part.trim().parse::<f32>().ok().filter(|value| value.is_finite() && *value >= 0.0).ok_or_else(
                        || AuditError::BadItem {
                            option: "floors",
                            item: part.trim().to_string(),
                            shape: "a finite number of at least 0",
                        },
                    )
                })
                .collect::<Result<Vec<f32>, _>>()?;
            let [rot_step, pos_step, rot_acc, pos_acc] = values[..] else {
                return Err(AuditError::BadOption {
                    option: "floors",
                    expected: "list four numbers: rot_step,pos_step,rot_acc,pos_acc",
                    found: text.clone(),
                });
            };
            floors[..4].copy_from_slice(&[rot_step, pos_step, rot_acc, pos_acc]);
        }
        Ok(Self {
            content,
            modes,
            seeds: options.seeds,
            updates: options.updates,
            forced: options.forced,
            sequence: options.sequence,
            stride: options.forced_stride.max(1),
            play_ms: options.play_ms,
            blend: options.blend,
            window: options.window,
            threshold: options.threshold,
            floors,
            reduction: options.reduction,
            teleport: options.teleport,
            cloth_limit: options.cloth_limit,
            threads: options.threads.unwrap_or_else(default_threads).max(1),
            enforce,
            table: options.table,
            scripts: options.scripts.clone(),
            plain: options.plain,
            loose: options.loose,
            dump: options.dump.clone(),
            dump_frame: options.dump_frame,
            dump_bone: options.dump_bone,
            explain: options.explain.clone(),
            list_bones: options.list_bones,
            listed_bones: std::sync::Once::new(),
            pair: options.pair.clone(),
        })
    }
    /// The script keys the natural-sequence group plays; `None` plays every script.
    pub(super) fn scripts(&self) -> Option<&str> {
        self.scripts.as_deref()
    }
    fn play_frames(&self) -> usize {
        (self.play_ms / openosaka_sim::scheduler::INTERVAL_MS).ceil() as usize
    }
    /// Frames a forced walk is sized for: the play time, or the default one when clips play to their end (`play_ms` 0).
    fn walk_frames(&self) -> usize {
        (self.play_ms.max(DEFAULT_PLAY_MS) / openosaka_sim::scheduler::INTERVAL_MS).ceil() as usize
    }
    /// Whether `from,to` is one of the pairs listed in `list` (`from,to[;from,to...]`, entries may carry a `:bone` suffix
    /// that this test ignores).
    fn names_pair(list: &str, raw: &Raw) -> bool {
        let pair = format!("{},{}", clip_name(raw.from), clip_name(raw.to));
        list.split(';').any(|entry| entry.split_once(':').map_or(entry, |(pair, _)| pair) == pair)
    }
}

#[derive(Clone, Copy, Default)]
struct Info {
    current: Option<usize>,
    state: u8,
    blending: bool,
    event: bool,
    /// The boundary changed the current/pending action (not only walk target/stop state).
    action_event: bool,
}

/// Per-frame, per-bone presented samples (frame-major).
struct Trace {
    bones: usize,
    rv: Vec<[f32; 3]>,
    tl: Vec<[f32; 3]>,
    wp: Vec<[f32; 3]>,
    rp: Vec<[f32; 3]>,
    /// Authoritative (pre-visual-layer) rotation vectors and world positions, same layout.
    trv: Vec<[f32; 3]>,
    twp: Vec<[f32; 3]>,
    /// The layer's own rotation per frame: authoritative^T * presented world orientation (identity when untouched).
    dm: Vec<[f32; 9]>,
    inst: Vec<[f32; 3]>,
    rr: Vec<f32>,
    tr: Vec<f32>,
    info: Vec<Info>,
    /// Per frame/bone: the bone or an ancestor was reseeded by a Reset this frame (gate/outfit/room/clothing).
    reset: Vec<bool>,
    /// Per frame: the largest garment reach (a loose point's distance from its pinned centroid, world units).
    cloth: Vec<f32>,
    /// Per frame: mean and largest joint distance between the presented and the authoritative body, world units.
    body: Vec<[f32; 2]>,
    /// The run's `plain` and `loose` switches: how a frame is scored.
    plain: bool,
    loose: bool,
}

struct Capturer {
    previous: Vec<[f32; 9]>,
    world: Vec<Mat4>,
    relative: Vec<Mat4>,
    previous_target: Vec<[f32; 9]>,
    target_world: Vec<Mat4>,
    gates: Vec<u32>,
    room: Option<u32>,
    clothing: String,
}

#[derive(Clone)]
struct Hist {
    bins: Vec<u32>,
    n: u64,
}

#[derive(Clone, Default)]
struct RefStore {
    clip: HashMap<(usize, usize), [Hist; 6]>,
    global: HashMap<usize, [Hist; 6]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Blend,
    Hard,
    WalkEvent,
}

impl Class {
    fn name(self) -> &'static str {
        match self {
            Class::Blend => "blend",
            Class::Hard => "hard",
            Class::WalkEvent => "walk_event",
        }
    }
}

struct Cluster {
    start: usize,
    end: usize,
    from: Option<usize>,
    to: Option<usize>,
    class: Class,
}

struct Raw {
    from: Option<usize>,
    to: Option<usize>,
    class: Class,
    seed: u32,
    frame: usize,
    peaks: Vec<[f32; 6]>,
    /// Full presented peaks over frames judged only by the layer's own excess (`Scope::Excess`), and over `Scope::Reset`
    /// frames: counted against the threshold for the report, never judged.
    source_peaks: Vec<[f32; 6]>,
    reset_peaks: Vec<[f32; 6]>,
    auth_peaks: Vec<[f32; 4]>,
    /// Authoritative peaks over the same `Scope::Excess` frames: the source pop the layer's excess there is compared with
    /// (class only, never the verdict).
    auth_source_peaks: Vec<[f32; 4]>,
    /// Authoritative position step and acceleration over the `Full` frames whose position metrics a teleport masked: the source
    /// pop that the masked frame holds (a heading snap of the relocated body), which the layer spreads over the frames after it.
    /// Not judged (the presented metrics of those frames are masked too); counted in the authoritative reference of the verdict.
    auth_masked: Vec<[f32; 2]>,
    inst_step: f32,
    tr_peak: f32,
    overshoot_rot: f32,
    overshoot_tr: f32,
    settle_frames: usize,
    unsettled: bool,
    /// Peak garment reach, and peak mean/largest presented-body deviation, over the transition's window.
    cloth_peak: f32,
    body_mean_peak: f32,
    body_max_peak: f32,
}

struct Scored {
    from: String,
    to: String,
    class: Class,
    teleport: bool,
    inst_step: f32,
    seed: u32,
    frame: usize,
    ratio: f32,
    rel_step: f32,
    rel_acc: f32,
    auth_ratio: f32,
    /// `auth_ratio` or, when larger, the authoritative pop of the winning bone/metric over the `Excess` frames (class only).
    class_auth_ratio: f32,
    /// The winning bone/metric's peak against its ordinary p99.9 without the floor (reported, never judged).
    ratio_raw: f32,
    verdict: Verdict,
    metric: &'static str,
    bone: String,
    peak: f32,
    reference: f32,
    tr_peak: f32,
    overshoot_rot: f32,
    overshoot_tr: f32,
    settle_ms: f32,
    unsettled: bool,
    /// Peak ratio over frames outside the layer's responsibility exceeded the threshold (source-internal pop the
    /// layer passes through / intended Reset). Reported, not judged.
    source_pop: bool,
    reset_pop: bool,
    /// Failing when the reference is also floored at the bone's global ordinary p99.9 (all clips pooled).
    fail_global: bool,
    /// Peak garment reach over the window; above `Cfg::cloth_limit` the garment is stretched, not swinging.
    cloth_peak: f32,
    /// Peak mean and largest distance of a presented joint from the authoritative one (`0` with the layer off).
    body_mean_peak: f32,
    body_max_peak: f32,
}

pub(super) fn clip_name(index: Option<usize>) -> &'static str {
    index.map_or("-", |i| played_entry(i).map_or("?", |entry| entry.action))
}

/// `Pass`: presented ratio <= threshold. `Introduced`: the authoritative pose is within the threshold, the presentation
/// is not. `Reduced`: the authoritative pose pops and the presentation pops at most `reduction` x as much.
/// `Uncured`: the source pops and the presentation does not reduce it enough.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verdict {
    Pass,
    Reduced,
    Uncured,
    Introduced,
}

impl Verdict {
    fn name(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Reduced => "reduced",
            Verdict::Uncured => "uncured",
            Verdict::Introduced => "introduced",
        }
    }
}

struct Output {
    raws: Vec<Raw>,
    refs: RefStore,
    bones: Vec<String>,
    missing: usize,
    designated: usize,
}

pub(super) struct Visit {
    pub(super) entry: usize,
    pub(super) blend: bool,
}

/// One queue the builders produce for a script key.
pub(super) struct Script {
    pub(super) key: &'static str,
    pub(super) commands: Vec<Command>,
}

/// How the failing rows of a group are gated.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// Every failing row fails the audit, except the accepted exceptions (see [`ACCEPTED_SOURCE_SNAPS`], [`TELEPORT_REASON`],
    /// [`ARRIVAL_REASON`], [`GLIDE_REASON`], [`BED_ENTRY_REASON`]): what the game plays.
    Strict,
    /// Only `introduced` and `defect` rows fail the audit: the pairs of the full forced matrix are
    /// mostly never queued next to each other by the game, so their `limit` and `flip` rows (the layer reduces a source pop
    /// by less than 2x, or passes it through) are reported, not enforced.
    DefectsOnly,
}

impl Gate {
    fn name(self) -> &'static str {
        match self {
            Gate::Strict => "strict",
            Gate::DefectsOnly => "introduced+defect",
        }
    }
}

/// What a failing row is, by how the presentation compares with the source pop.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// The presented peak stays within 0.9-1.25x of the authoritative pop: a source pop the layer passes through.
    Flip,
    /// The layer reduced the pop, but by less than the reduction factor (the cubic's limit).
    Limit,
    /// The layer adds more than 1.25x of the source pop, or pops where the source does not.
    Defect,
}

struct Group {
    name: String,
    rows: Vec<Scored>,
    missing: usize,
    designated: usize,
    gate: Gate,
}

/// What one smooth-transitions mode of the audit collected.
struct ModeRun {
    smooth: bool,
    /// The natural seeds.
    natural: Vec<Output>,
    /// The natural-sequence and forced groups.
    groups: Vec<GroupRun>,
}

/// A natural-sequence or forced group of one mode.
struct GroupRun {
    name: String,
    gate: Gate,
    output: Output,
}

/// Rows of the table of the ordinary motion of the bones that the markdown lists.
const ORDINARY_LISTED: usize = 12;

/// Runs the audit for every mode of `cfg`: the natural seeds, the natural-sequence group and the forced matrix, scores them
/// against the ordinary-motion references, and returns the report files and the failed gates.
pub(super) fn run(cfg: &Cfg<'_>) -> Result<AuditOutput, AuditError> {
    let started = std::time::Instant::now();
    let mut collected: Vec<ModeRun> = vec![];
    // Reference motion comes from the original (`off`) run when it is part of this audit.
    let mut order = cfg.modes.clone();
    order.sort_by_key(|&smooth| smooth);
    order.dedup();
    for &smooth in &order {
        let seeds = AtomicUsize::new(0);
        let natural_out = parallel(cfg.threads, |_| {
            let mut parts = vec![];
            loop {
                let index = seeds.fetch_add(1, Ordering::Relaxed);
                if index >= cfg.seeds as usize {
                    break;
                }
                parts.push(natural(cfg, smooth, natural_seed(index as u32))?);
            }
            Ok(merge(parts))
        })?;
        eprintln!("[audit] smooth={smooth} natural done at {:?}", started.elapsed());
        let mut groups = vec![];
        if cfg.sequence {
            let out = merge(parallel(cfg.threads, |worker| sequence(cfg, smooth, worker, cfg.threads))?);
            eprintln!(
                "[audit] smooth={smooth} natural-sequence done at {:?}: {} pairs queued, {} transitions",
                started.elapsed(),
                out.designated,
                out.raws.len()
            );
            groups.push(GroupRun { name: "natural-sequence".to_string(), gate: Gate::Strict, output: out });
        }
        if cfg.forced {
            for class in [Class::Blend, Class::Hard] {
                let out = parallel(cfg.threads, |worker| forced(cfg, smooth, class, worker, cfg.threads))?;
                groups.push(GroupRun {
                    name: format!("forced/{}", class.name()),
                    gate: Gate::DefectsOnly,
                    output: merge(out),
                });
                eprintln!("[audit] smooth={smooth} forced {class:?} done at {:?}", started.elapsed());
            }
        }
        collected.push(ModeRun { smooth, natural: natural_out, groups });
    }
    // The mode whose run supplies the ordinary-motion reference of `smooth`: the `off` run when there is one.
    let source_of = |smooth: bool| {
        collected
            .iter()
            .find(|run| !run.smooth)
            .or_else(|| collected.iter().find(|run| run.smooth == smooth))
            .map(|run| run.smooth)
            .ok_or(AuditError::NoMode)
    };
    // One reference per source, built once: it is a merge of every histogram the source's workers filled.
    let mut references: HashMap<bool, RefStore> = HashMap::new();
    for run in &collected {
        let source = source_of(run.smooth)?;
        if let std::collections::hash_map::Entry::Vacant(entry) = references.entry(source) {
            let from = collected.iter().find(|run| run.smooth == source).ok_or(AuditError::NoMode)?;
            let mut refs = RefStore::default();
            for output in from.natural.iter().chain(from.groups.iter().map(|group| &group.output)) {
                refs.merge(&output.refs);
            }
            entry.insert(refs);
        }
    }
    let bones = collected
        .iter()
        .flat_map(|run| run.natural.iter().chain(run.groups.iter().map(|group| &group.output)))
        .map(|output| &output.bones)
        .find(|bones| !bones.is_empty())
        .cloned()
        .unwrap_or_default();
    let mut results = vec![];
    for run in &collected {
        let refs = &references[&source_of(run.smooth)?];
        let mut groups = vec![];
        let mut natural_rows: Vec<Scored> =
            run.natural.iter().flat_map(|o| o.raws.iter()).map(|r| score(r, refs, cfg, &bones)).collect();
        for class in [Class::Blend, Class::Hard, Class::WalkEvent] {
            let (rows, rest): (Vec<_>, Vec<_>) = natural_rows.into_iter().partition(|r| r.class == class);
            natural_rows = rest;
            groups.push(Group {
                name: format!("natural/{}", class.name()),
                rows,
                missing: 0,
                designated: 0,
                gate: Gate::Strict,
            });
        }
        for group in &run.groups {
            let rows = group.output.raws.iter().map(|r| score(r, refs, cfg, &bones)).collect();
            groups.push(Group {
                name: group.name.clone(),
                rows,
                missing: group.output.missing,
                designated: group.output.designated,
                gate: group.gate,
            });
        }
        results.push((run.smooth, groups));
    }
    let (mut json, mut md) = report(cfg, &results);
    // The ordinary-motion distribution the ratios are measured against (global per bone, all clips pooled).
    let ordinary = &references[&source_of(order.first().copied().ok_or(AuditError::NoMode)?)?];
    let mut table: Vec<(usize, [f32; 4], u64)> = (0..bones.len())
        .filter_map(|bone| {
            ordinary.global.get(&bone).map(|h| (bone, std::array::from_fn(|m| h[m].quantile(0.999)), h[0].n))
        })
        .collect();
    let fragment = table
        .iter()
        .map(|(bone, v, n)| {
            format!(
                "\"{}\":{{\"n\":{n},\"rot_step\":{:.5},\"pos_step\":{:.4},\"rot_acc\":{:.5},\"pos_acc\":{:.4}}}",
                bones[*bone], v[0], v[1], v[2], v[3]
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    json.insert_str(1, &format!("\"ordinary_p999\":{{{fragment}}},"));
    table.sort_by(|a, b| b.1[1].total_cmp(&a.1[1]));
    let _ = writeln!(
        md,
        "## Ordinary motion p99.9 per frame (global per bone; {ORDINARY_LISTED} largest pos_step of {} bones)\n\n|bone|samples|rot_step|pos_step|rot_acc|pos_acc|\n|---|---|---|---|---|---|",
        bones.len()
    );
    for (bone, v, n) in table.iter().take(ORDINARY_LISTED) {
        let _ = writeln!(md, "|{}|{n}|{:.4}|{:.3}|{:.4}|{:.3}|", bones[*bone], v[0], v[1], v[2], v[3]);
    }
    let files = vec![("transition-audit.json".to_string(), json), ("transition-audit.md".to_string(), md)];
    eprintln!("[audit] transition audit done in {:?}", started.elapsed());
    // Every failing group is listed, not only the first: the groups are independent gates.
    let mut failures: Vec<String> = vec![];
    for (smooth, groups) in &results {
        if cfg.enforce.contains(smooth) {
            for group in groups {
                // The forced groups hold pairs the game never queues next to each other (a forced hard cut has the authoritative
                // pose jumping by hundreds of units with no controller blend): their garment reach is reported, not enforced.
                if let Some(row) =
                    group.rows.iter().find(|row| group.gate == Gate::Strict && row.cloth_peak > cfg.cloth_limit)
                {
                    failures.push(format!(
                        "smooth={smooth} {}: garment reach {:?} over {}",
                        group.name,
                        (&row.from, &row.to, row.cloth_peak, row.seed, row.frame),
                        cfg.cloth_limit
                    ));
                }
                let gated = group.gated();
                if let Some(row) = gated.first() {
                    failures.push(format!(
                        "smooth={smooth} {} (gate {}): {} transitions fail, first {:?} (threshold {}x ordinary motion)",
                        group.name,
                        group.gate.name(),
                        gated.len(),
                        (&row.from, &row.to, &row.bone, row.metric, row.ratio, row.seed, row.frame),
                        cfg.threshold
                    ));
                }
            }
        }
    }
    Ok(AuditOutput { files, failures })
}

#[cfg(test)]
mod tests {
    //! The transition audit's tests: the option lists, the rotation helpers, the script pairs and the accepted exceptions.

    use crate::debug::builtin_entries;
    use openosaka_core::math::length;
    use openosaka_sim::action::{Command, Params};

    use super::gates::{
        ARRIVAL_MAX_INSTANCE_STEP, ARRIVAL_MAX_RATIO, ARRIVAL_REASON, BED_ENTRY_MAX_VS_AUTH, BED_ENTRY_REASON,
        GLIDE_BONE, GLIDE_MAX_RATIO, GLIDE_PAIRS, GLIDE_REASON, TELEPORT_REASON,
    };
    use super::sequence::script_pairs;
    use super::trace::{rel_vec, rot3, unit_scale};
    use super::{Class, Hist, POSITION_FLOOR, Scored, Script, Verdict, clip_name, switch_list};

    #[test]
    fn mode_lists_take_on_and_off_only() {
        assert_eq!(switch_list("modes", "off,on").unwrap(), [false, true]);
        assert_eq!(switch_list("modes", " on ").unwrap(), [true]);
        for bad in ["", "on,maybe", "none", "on,,off"] {
            let error = switch_list("modes", bad).unwrap_err().to_string();
            assert!(error.contains("`modes` must list on and/or off"), "{bad:?}: {error}");
        }
    }

    /// A world of the audit may play the hidden clips, which come after the original layer's entries.
    #[test]
    fn every_clip_a_world_can_play_has_a_name() {
        let tables = crate::debug::builtin_tables();
        let (base, hidden) = (tables.base_entries(), tables.hidden_entries());
        assert_eq!(clip_name(None), "-");
        assert_eq!(clip_name(Some(0)), base[0].action);
        assert_eq!(clip_name(Some(base.len())), hidden[0].action);
        assert_eq!(clip_name(Some(base.len() + hidden.len())), "?");
    }

    #[test]
    fn rotation_vector_and_histogram_helpers() {
        let a = rot3(&unit_scale(&[0.0; 9]));
        let b = rot3(&unit_scale(&[0.0, 0.0, 0.0, 0.3, 0.0, 0.0, 1.0, 1.0, 1.0]));
        assert!((length(rel_vec(&a, &b)) - 0.3).abs() < 1e-5);
        assert!(length(rel_vec(&b, &b)) < 1e-6);
        let mut hist = Hist::new();
        for v in 1..=1000 {
            hist.add(v as f32 * 0.001);
        }
        let q = hist.quantile(0.999);
        assert!((0.999..1.2).contains(&q), "{q}");
    }

    #[test]
    fn script_pairs_join_the_pose_bearing_commands_only() {
        let command = |name: &'static str| Command { name: name.into(), params: Params::NONE };
        let script = Script {
            key: "test",
            commands: ["blend", "walk", "blend", "washHands00", "changeAcce", "washHands01", "wait"]
                .map(command)
                .to_vec(),
        };
        let named: Vec<(&str, &str)> = script_pairs(&script)
            .into_iter()
            .map(|(from, to)| (builtin_entries()[from].action, builtin_entries()[to].action))
            .collect();
        assert_eq!(named, [("walk", "washHands00"), ("washHands00", "washHands01"), ("washHands01", "wait")]);
    }

    #[test]
    fn the_walk_arrival_exception_is_narrow() {
        let row = |from: &str, metric: &'static str, bone: &str, inst_step: f32| Scored {
            from: from.to_string(),
            to: "box00".to_string(),
            class: Class::Blend,
            teleport: false,
            inst_step,
            seed: 0,
            frame: 0,
            ratio: 2.0,
            rel_step: 0.0,
            rel_acc: 0.0,
            auth_ratio: 3.5,
            class_auth_ratio: 3.5,
            ratio_raw: 2.0,
            verdict: Verdict::Uncured,
            metric,
            bone: bone.to_string(),
            peak: 0.0,
            reference: 0.0,
            tr_peak: 0.0,
            overshoot_rot: 0.0,
            overshoot_tr: 0.0,
            settle_ms: 0.0,
            unsettled: false,
            source_pop: false,
            reset_pop: false,
            fail_global: false,
            cloth_peak: 0.0,
            body_mean_peak: 0.0,
            body_max_peak: 0.0,
        };
        assert_eq!(row("walk", "pos_acc", "ashiL1", 3.2).accepted(), Some(ARRIVAL_REASON));
        assert_eq!(row("walk", "pos_acc", "etonaBraceletL", 3.2).accepted(), Some(ARRIVAL_REASON));
        assert_eq!(row("stand", "pos_acc", "ashiR2", 2.46).accepted(), Some(ARRIVAL_REASON));
        assert_eq!(row("walk", "pos_acc", "ashiL1", 0.5).accepted(), None, "no instance step: not this artifact");
        let teleport = |to: &str, metric: &'static str, bone: &str, inst_step: f32| {
            let mut r = row("walk", metric, bone, inst_step);
            r.to = to.to_string();
            r
        };
        assert_eq!(
            teleport("doorOut00", "pos_acc", "ashiL1", 369.0).accepted(),
            Some(TELEPORT_REASON),
            "a door exit is cut"
        );
        assert_eq!(
            teleport("doorOut00", "rot_acc", "udeR1", 369.0).accepted(),
            Some(TELEPORT_REASON),
            "any bone and metric"
        );
        assert_eq!(
            teleport("teleporter00", "rot_acc", "udeR2", 236.0).accepted(),
            Some(TELEPORT_REASON),
            "the teleporter"
        );
        assert_eq!(
            teleport("sleepIn", "rot_acc", "osaka2002", 325.0).accepted(),
            None,
            "the bed is no teleport: judged as before"
        );
        assert_eq!(teleport("chairDown00", "rot_acc", "osaka2002", 289.0).accepted(), None, "nor is a chair");
        let mut off_stage = teleport("doorIn00", "pos_acc", "nenekoBoneRe", 0.0);
        off_stage.tr_peak = 2993.0;
        assert_eq!(off_stage.accepted(), Some(TELEPORT_REASON), "koshi out of the room with the instance in place");
        let mut lagging = teleport("doorOut00", "rot_acc", "udeR1", 369.0);
        lagging.ratio = 4.0 * lagging.class_auth_ratio;
        assert_eq!(lagging.accepted(), None, "a presentation far above the source pop is not the cut");
        assert_eq!(
            teleport("doorOut00", "rot_acc", "udeR1", 90.0).accepted(),
            None,
            "a step below room size is not a relocation"
        );
        // The handoff exception names no bone: every bone under koshi shows the same kick and the arg-max bone varies. Anything else
        // about it stays narrow: the metric, the source clip, the instance step range (above the position floor, below a relocation)
        // and the ratio cap.
        for bone in ["ashiL1", "etonaWing", "etonaKubiwa", "DynamicsBone", "kata_L"] {
            assert_eq!(row("walk", "pos_acc", bone, 3.2).accepted(), Some(ARRIVAL_REASON), "any bone: {bone}");
            assert_eq!(row("stand", "pos_acc", bone, 3.2).accepted(), Some(ARRIVAL_REASON), "a stand source: {bone}");
            for metric in ["pos_step", "rot_step", "rot_acc"] {
                assert_eq!(row("walk", metric, bone, 3.2).accepted(), None, "another metric {metric}: {bone}");
            }
            for source in ["wait", "teijin00", "sleepOut09"] {
                assert_eq!(row(source, "pos_acc", bone, 3.2).accepted(), None, "another source {source}: {bone}");
            }
            for step in [0.0, POSITION_FLOOR, ARRIVAL_MAX_INSTANCE_STEP, 2.0 * ARRIVAL_MAX_INSTANCE_STEP] {
                assert_eq!(
                    row("walk", "pos_acc", bone, step).accepted(),
                    None,
                    "instance step {step} is outside the range: {bone}"
                );
            }
            let mut big = row("walk", "pos_acc", bone, 3.2);
            big.ratio = ARRIVAL_MAX_RATIO + 0.01;
            assert_eq!(big.accepted(), None, "a ratio over the cap is a new kind of row: {bone}");
        }
        let mut big = row("walk", "pos_acc", "ashiL1", 3.2);
        big.ratio = 2.0 * ARRIVAL_MAX_RATIO;
        assert_eq!(big.accepted(), None, "a larger ratio than observed is a new kind of row");
        let mut passing = row("walk", "pos_acc", "ashiL1", 3.2);
        passing.verdict = Verdict::Reduced;
        assert_eq!(passing.accepted(), None, "only failing rows are exceptions");
        // The glide pairs are data. Their rows are tested before the handoff rule, so they keep the glide reason at any instance step;
        // the narrowness checks use an instance step of 0, where the handoff rule cannot take the row.
        let glide = |to: &str, metric: &'static str, bone: &str, ratio: f32, inst_step: f32| {
            let mut r = row("walk", metric, bone, inst_step);
            r.to = to.to_string();
            r.ratio = ratio;
            r
        };
        for (to, ratio) in
            [("furo01", 1.73), ("furo01", 1.97), ("furo01", 2.45), ("otama01", 2.10), ("otama01", GLIDE_MAX_RATIO)]
        {
            for step in [0.0, 6.5, 19.7] {
                assert_eq!(
                    glide(to, "pos_acc", GLIDE_BONE, ratio, step).accepted(),
                    Some(GLIDE_REASON),
                    "walk -> {to} ratio {ratio} step {step}"
                );
            }
        }
        for (from, to) in GLIDE_PAIRS {
            assert!(
                [from, to].iter().all(|name| builtin_entries().iter().any(|entry| entry.action == *name)),
                "{from} -> {to}: a pair of GLIDE_PAIRS that is no action of the table"
            );
        }
        for to in ["furo02", "otama00", "box00", "furo00"] {
            assert_eq!(glide(to, "pos_acc", GLIDE_BONE, 2.1, 0.0).accepted(), None, "an unlisted pair walk -> {to}");
        }
        let mut stand = glide("otama01", "pos_acc", GLIDE_BONE, 2.1, 0.0);
        stand.from = "stand".to_string();
        assert_eq!(stand.accepted(), None, "another source");
        assert_eq!(glide("otama01", "pos_acc", "etonaWing", 2.1, 0.0).accepted(), None, "another bone");
        assert_eq!(glide("otama01", "pos_step", GLIDE_BONE, 2.1, 0.0).accepted(), None, "another metric");
        assert_eq!(
            glide("otama01", "pos_acc", GLIDE_BONE, GLIDE_MAX_RATIO + 0.01, 0.0).accepted(),
            None,
            "a larger overshoot than observed is a new kind of row"
        );
        let mut bed = row("bodyVacRelease00", "pos_acc", "teL_e", 368.5);
        bed.to = "sleep03".to_string();
        bed.ratio = 70.5;
        bed.class_auth_ratio = 51.1;
        assert_eq!(bed.accepted(), Some(BED_ENTRY_REASON));
        bed.to = "sleepUp00".to_string();
        assert_eq!(bed.accepted(), Some(BED_ENTRY_REASON), "the three sleep targets");
        bed.to = "stand".to_string();
        assert_eq!(bed.accepted(), None, "another pair");
        bed.to = "sleep03".to_string();
        bed.bone = "kata_L".to_string();
        assert_eq!(bed.accepted(), None, "another bone");
        bed.bone = "teL_e".to_string();
        bed.ratio = 2.0 * BED_ENTRY_MAX_VS_AUTH * bed.class_auth_ratio;
        assert_eq!(bed.accepted(), None, "a larger excess than observed is a new kind of row");
    }
}
