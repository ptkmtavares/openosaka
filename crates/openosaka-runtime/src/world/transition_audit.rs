//! Transition audit: discontinuities of the PRESENTED pose (after the visual layer; what hair, cloth and the
//! renderer consume) at every animation boundary, for `smooth_transitions` on and off.
//!
//! ```text
//! openosaka debug audit transitions --out DIR      # flags below; the library entry point is `audit::transition_audit`
//! cargo test --release -p openosaka-runtime transition_audit -- --ignored --nocapture   # the gate: default options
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
//!   second-difference window holds it (rotation is always judged). `--loose` restores the earlier rules (basis chosen
//!   from the scored series, whole transition rotation-only on a teleport) to compare numbers across the tightening;
//!   `--legacy` restores the plain series and judges every frame
//!   (the pre-scope verdict; with `--modes off` it reproduces the numbers of the first audit).
//! - `failing vs global` repeats the verdict with each reference floored at the bone's global (all clips) p99.9.
//! - Gates (`Gate`): the natural groups are `strict` (every uncured or introduced row fails); the forced groups gate
//!   `introduced` and `defect` rows only, their `limit` and `flip` rows are reported (`Shape`). In every group the accepted
//!   exceptions (`ACCEPTED_SOURCE_SNAPS`, the real-teleport cut `TELEPORT_*`, the instance handoff `ARRIVAL_*`, the koshi glide
//!   `GLIDE_*`, the vacuum-pose bed entry `BED_ENTRY_*`) do not fail; the report lists each reason's rows (the first
//!   `ACCEPTED_LISTED` per group) with their numbers.
//!
//! Gate and release check: the gate is the default run, 20 natural seeds with the forced
//! matrix and the natural-sequence group (about 6 minutes of test time with 8 threads, after the build). Before a release run the
//! full audit with 200 natural seeds and every other setting at its default (about 11 minutes of test time), which
//! must also end with 0 enforced failing rows:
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
//! Diagnosis: `--legacy` (see above), `--pair from,to` (forced: the owning worker's cycles up to the one containing that pair, i.e. the exact world history of the full run with the same threads and stride; or, with 3+ names, that sequence alone),
//! `--dump from,to[:bone][;...]` with `--dump-bone` (index) / `--list-bones` (per-frame dump of that
//! pair, with the per-frame metrics, scope and authoritative orientation), `--dump-frame n` (only the cluster starting at frame n),
//! `--explain from,to` (the reference behind the worst ratio). Always run both modes (`off,on`): the ordinary-motion references come
//! from the `off` run, so an `on`-only run judges against different thresholds.
use super::{
    audit::{AuditOutput, TransitionAuditOptions},
    autonomous::Autonomous,
    build::{WorldSpec, with_world},
    input::CameraPointer,
    physics,
    transition::{OFF_STAGE_MIN, PoseBoundary, RELOCATION_MIN},
};
use openosaka_config::Pacing;
use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
use openosaka_core::math::{Mat4, local_matrix, multiply};
use openosaka_sim::action::Command;
use openosaka_sim::registry::{ENTRIES, Kind};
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
const BINS: usize = 192;
const MIN_SAMPLES: u64 = 20;
pub(super) const FORCED_SEED: u32 = 1791895437;
/// Floor of the rotation metrics (rad per frame, and per frame squared for the acceleration): the angle at which a limb
/// bone's tip moves about 1 px, so a bone is not charged for a swing the player cannot see. A forearm, shin or bracelet arm is
/// 30-40 units long (about 21-28 px at 0.7 px per unit, `physics-facts.md`, LIKELY approximate), so 1.5 units (the position
/// floor) at 37 units is 0.04 rad (2.3 degrees). Measured ordinary rotation noise (global p99.9 per bone, 111 bones, 3.9 million
/// frames, `transition-audit-0031/final`): `rot_step` 0.14-0.25 (no bone below the floor), `rot_acc` median 0.063, 0.056-0.126 for
/// the limbs, and 26 of 111 near-static bones below 0.04 (7 below the earlier 0.01). Evidence for the move from 0.01: `walk ->
/// furo01`, forearm `rot_acc` 0.036 (1.45x the walking swing's 0.025, below the limb ordinary p99.9 of 0.06-0.13) failed against
/// 0.01 with a ratio of 3.6. The report keeps the ratio against the unfloored reference (`ratio_raw`) next to it.
const ROTATION_FLOOR: f32 = 0.04;
/// Floor of the position metrics (world units per frame, and per frame squared for the acceleration): about 1 px at the
/// default camera, so a bone is not charged for a pop the player cannot see. One unit of the model is about 0.7 px at the
/// default 800x600 camera (`physics-facts.md`; LIKELY, approximate, not a per-bone projection), so 1.5 units is about 1.05 px.
/// Evidence for the value: the `stand -> stand` rows (the planted foot slides 0.2 unit per frame and the
/// instance steps 1.2 units, 1 px) failed against the earlier 0.25 floor with a ratio of 4.9, and nothing the layer does
/// to a bone by under 1 px is visible. The report keeps the ratio against the unfloored reference (`ratio_raw`) next to it.
const POSITION_FLOOR: f32 = 1.5;
/// Smallest reference of the unfloored ratio (`ratio_raw`): a bone that never moves in ordinary play would divide by zero.
/// It is the lower edge of the histogram (`Hist::bin` treats anything under 1e-5 as empty), so it never changes a verdict.
const UNFLOORED_REFERENCE: f32 = 1e-5;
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
fn switch_list(name: &str, text: &str) -> Result<Vec<bool>, String> {
    text.split(',')
        .map(|part| match part.trim() {
            "on" => Ok(true),
            "off" => Ok(false),
            other => Err(format!("`{name}` must list on and/or off, found `{other}`")),
        })
        .collect()
}

/// The settings of a run: [`TransitionAuditOptions`] resolved (lists parsed, defaults filled in) next to the content the
/// worlds are built from.
#[derive(Clone)]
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
    legacy: bool,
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
    /// The forced pair (or 3+ clip sequence) to replay alone.
    pair: Option<String>,
}

impl<'a> Cfg<'a> {
    /// Resolves `options` against `content`; a malformed list is an error.
    pub(super) fn new(content: &'a ContentStore, options: &TransitionAuditOptions) -> Result<Self, String> {
        let modes = switch_list("modes", &options.modes)?;
        let enforce = if options.enforce.trim() == "none" { vec![] } else { switch_list("enforce", &options.enforce)? };
        let mut floors =
            [ROTATION_FLOOR, POSITION_FLOOR, ROTATION_FLOOR, POSITION_FLOOR, POSITION_FLOOR, POSITION_FLOOR];
        if let Some(text) = &options.floors {
            for (slot, part) in floors.iter_mut().zip(text.split(',')) {
                *slot = part.trim().parse().map_err(|_| format!("`floors`: `{}` is not a number", part.trim()))?;
            }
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
            legacy: options.legacy,
            loose: options.loose,
            dump: options.dump.clone(),
            dump_frame: options.dump_frame,
            dump_bone: options.dump_bone,
            explain: options.explain.clone(),
            list_bones: options.list_bones,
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

// ---------------------------------------------------------------- trace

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
    /// The run's `legacy` and `loose` switches: how a frame is scored.
    legacy: bool,
    loose: bool,
}

impl Trace {
    fn new(bones: usize, cfg: &Cfg<'_>) -> Self {
        Self {
            bones,
            rv: vec![],
            tl: vec![],
            wp: vec![],
            rp: vec![],
            trv: vec![],
            twp: vec![],
            dm: vec![],
            inst: vec![],
            rr: vec![],
            tr: vec![],
            info: vec![],
            reset: vec![],
            cloth: vec![],
            body: vec![],
            legacy: cfg.legacy,
            loose: cfg.loose,
        }
    }
    fn clear(&mut self) {
        for v in [&mut self.rv, &mut self.tl, &mut self.wp, &mut self.rp, &mut self.inst, &mut self.trv, &mut self.twp]
        {
            v.clear();
        }
        self.dm.clear();
        self.rr.clear();
        self.tr.clear();
        self.info.clear();
        self.reset.clear();
        self.cloth.clear();
        self.body.clear();
    }
    fn frames(&self) -> usize {
        self.info.len()
    }
    /// How frame `frame` (>= 2) of `bone` is judged. `Full`: a boundary event lies in the second-difference window, so the
    /// layer must have removed the source's pop: the presented metrics count. `Excess`: no event; any source
    /// discontinuity here is motion the layer passes through by design (e.g. the source's own glitch inside a
    /// controller blend), so only what the layer ADDS to the authoritative pose counts ([`Self::excess`]). `Reset`: an
    /// intended reseed without interpolation (gate/outfit/room/clothing change) is in the window: excluded, counted.
    fn scope(&self, frame: usize, bone: usize) -> Scope {
        if self.legacy {
            return Scope::Full;
        }
        if self.reset[self.at(frame, bone)] || self.reset[self.at(frame - 1, bone)] {
            return Scope::Reset;
        }
        if (frame - 2..=frame).any(|f| self.info[f].event) { Scope::Full } else { Scope::Excess }
    }
    /// rot_step, pos_step, rot_acc, pos_acc of the layer's displacement alone (presented minus authoritative); the
    /// rotation part uses the displacement rotation itself, so a source step near pi (where rotation vectors flip) cancels.
    fn excess(&self, frame: usize, bone: usize) -> [f32; 4] {
        let (i, p, pp) = (self.at(frame, bone), self.at(frame - 1, bone), self.at(frame - 2, bone));
        let (spin, before) = (rel_vec(&self.dm[p], &self.dm[i]), rel_vec(&self.dm[pp], &self.dm[p]));
        let shift = |k: usize| sub(self.wp[k], self.twp[k]);
        let (step, previous) = (sub(shift(i), shift(p)), sub(shift(p), shift(pp)));
        [norm(spin), norm(step), norm(sub(spin, before)), norm(sub(step, previous))]
    }
    fn at(&self, frame: usize, bone: usize) -> usize {
        frame * self.bones + bone
    }
    /// rot_step, pos_step, rot_acc, pos_acc of a rotation-vector/world-position series at `frame` (>= 2). The layer
    /// passes the gameplay instance translation through, so a position step/acceleration is scored either on the world
    /// series or on the series minus the instance's own step/acceleration: a bone carried by gameplay motion (walk
    /// start, riding) is not charged for it, while a source handoff that counter-moves koshi (composite continuous) is
    /// scored on the composite. Which of the two is decided by the AUTHORITATIVE pose (`rest_basis`: whichever of its two
    /// series is smaller, per step and per acceleration), never by the series being scored: choosing the smaller of the
    /// two on the presented series itself would hide a layer that double-counts or drops the instance translation.
    /// `legacy` keeps the plain series.
    fn series(
        &self,
        rv: &[[f32; 3]],
        wp: &[[f32; 3]],
        frame: usize,
        bone: usize,
        rest_basis: (bool, bool),
    ) -> [f32; 4] {
        let (i, p, pp) = (self.at(frame, bone), self.at(frame - 1, bone), self.at(frame - 2, bone));
        let step = sub(wp[i], wp[p]);
        let before = sub(wp[p], wp[pp]);
        let (carried, carried_before) =
            (sub(self.inst[frame], self.inst[frame - 1]), sub(self.inst[frame - 1], self.inst[frame - 2]));
        let (rest, rest_before) = (sub(step, carried), sub(before, carried_before));
        let (pos_step, pos_acc) = if self.legacy {
            (norm(step), norm(sub(step, before)))
        } else if self.loose {
            (norm(step).min(norm(rest)), norm(sub(step, before)).min(norm(sub(rest, rest_before))))
        } else {
            (
                norm(if rest_basis.0 { rest } else { step }),
                norm(if rest_basis.1 { sub(rest, rest_before) } else { sub(step, before) }),
            )
        };
        [norm(rv[i]), pos_step, norm(sub(rv[i], rv[p])), pos_acc]
    }
    /// For each position metric (step, acceleration) of `bone` at `frame`: whether the authoritative pose is quieter
    /// without the gameplay instance's own motion (the basis [`Self::series`] scores both poses on).
    fn rest_basis(&self, frame: usize, bone: usize) -> (bool, bool) {
        let (i, p, pp) = (self.at(frame, bone), self.at(frame - 1, bone), self.at(frame - 2, bone));
        let (step, before) = (sub(self.twp[i], self.twp[p]), sub(self.twp[p], self.twp[pp]));
        let (carried, carried_before) =
            (sub(self.inst[frame], self.inst[frame - 1]), sub(self.inst[frame - 1], self.inst[frame - 2]));
        let (rest, rest_before) = (sub(step, carried), sub(before, carried_before));
        (norm(rest) < norm(step), norm(sub(rest, rest_before)) < norm(sub(step, before)))
    }
    /// The authoritative pose's [`Self::series`].
    fn authoritative(&self, frame: usize, bone: usize) -> [f32; 4] {
        self.series(&self.trv, &self.twp, frame, bone, self.rest_basis(frame, bone))
    }
    /// [`METRICS`] and the local translation step of `bone` at `frame` (>= 2).
    fn metrics(&self, frame: usize, bone: usize) -> ([f32; 6], f32) {
        let (i, p, pp) = (self.at(frame, bone), self.at(frame - 1, bone), self.at(frame - 2, bone));
        let [rot_step, pos_step, rot_acc, pos_acc] =
            self.series(&self.rv, &self.wp, frame, bone, self.rest_basis(frame, bone));
        let rel = sub(self.rp[i], self.rp[p]);
        let rel_before = sub(self.rp[p], self.rp[pp]);
        (
            [rot_step, pos_step, rot_acc, pos_acc, norm(rel), norm(sub(rel, rel_before))],
            norm(sub(self.tl[i], self.tl[p])),
        )
    }
    /// Gameplay-instance translation step of `frame` (>= 1).
    fn instance_step(&self, frame: usize) -> f32 {
        norm(sub(self.inst[frame], self.inst[frame - 1]))
    }
    /// The gameplay instance teleports within the second-difference window of `frame` (>= 2): the layer passes instance
    /// translation through by design, so position metrics of just these frames are not judged (rotation still is).
    fn teleporting(&self, frame: usize, limit: f32) -> bool {
        (frame - 2..=frame).any(|f| self.instance_step(f.max(1)) > limit)
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn norm(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn rot3(m: &Mat4) -> [f32; 9] {
    [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]]
}
/// `a^T b` of orthonormal row-major 3x3 matrices.
fn rel_mat(a: &[f32; 9], b: &[f32; 9]) -> [f32; 9] {
    std::array::from_fn(|k| (0..3).map(|j| a[j * 3 + k / 3] * b[j * 3 + k % 3]).sum())
}

/// Orientation of a world matrix with the scale removed (rows normalised).
fn world_rotation(m: &Mat4) -> [f32; 9] {
    let row = |r: usize| {
        let v = [m[r * 4], m[r * 4 + 1], m[r * 4 + 2]];
        let n = norm(v).max(1e-12);
        [v[0] / n, v[1] / n, v[2] / n]
    };
    let (a, b, c) = (row(0), row(1), row(2));
    [a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]]
}

/// Rotation vector (axis * angle) of `a^T b` for orthonormal row-major 3x3 matrices.
fn rel_vec(a: &[f32; 9], b: &[f32; 9]) -> [f32; 3] {
    let rel = |r: usize, c: usize| (0..3).map(|k| a[k * 3 + r] * b[k * 3 + c]).sum::<f32>();
    let trace = rel(0, 0) + rel(1, 1) + rel(2, 2);
    let s = [(rel(1, 2) - rel(2, 1)) * 0.5, (rel(2, 0) - rel(0, 2)) * 0.5, (rel(0, 1) - rel(1, 0)) * 0.5];
    let sin = norm(s);
    let theta = sin.atan2((trace - 1.0) * 0.5);
    if sin > 1e-7 { [s[0] * theta / sin, s[1] * theta / sin, s[2] * theta / sin] } else { s }
}

fn unit_scale(s: &[f32; 9]) -> Mat4 {
    local_matrix(&[s[0], s[1], s[2], s[3], s[4], s[5], 1.0, 1.0, 1.0])
}

struct Capturer {
    previous: Vec<[f32; 9]>,
    world: Vec<Mat4>,
    relative: Vec<Mat4>,
    previous_target: Vec<[f32; 9]>,
    target_world: Vec<Mat4>,
    gates: Vec<u32>,
    room: Option<u32>,
    clothing: &'static str,
}

impl Capturer {
    fn new(bones: usize) -> Self {
        Self {
            previous: vec![[0.0; 9]; bones],
            world: vec![[0.0; 16]; bones],
            relative: vec![[0.0; 16]; bones],
            previous_target: vec![[0.0; 9]; bones],
            target_world: vec![[0.0; 16]; bones],
            gates: vec![0; bones],
            room: None,
            clothing: "",
        }
    }

    /// Append the presented pose of the last callback (`Transition::samples`) and its controller info.
    /// World positions compose the gameplay instance, translation included: at walk arrivals and door handoffs the
    /// source moves the instance and counter-moves koshi, so only the composite is meaningful.
    fn capture(&mut self, world: &Autonomous<'_>, info: Info, trace: &mut Trace) {
        let actor = world.sim.actor();
        let pose = &actor.pose;
        let instance =
            if world.visual.smooth_transitions { world.transition.presented_instance() } else { actor.instance };
        trace.inst.push([instance[0], instance[1], instance[2]]);
        let (target_instance, instance) = (local_matrix(&actor.instance), local_matrix(&instance));
        let first = trace.info.is_empty();
        let frame = trace.info.len();
        let room = world.room_gate;
        let clothing = world.sim.clothing();
        let all_reset = !first && (room != self.room || clothing != self.clothing);
        self.room = room;
        self.clothing = clothing;
        for (bone, (target, sample)) in pose.osaka().iter().zip(world.transition.samples()).enumerate() {
            let gate = target.render_gate().to_bits();
            let reset = all_reset || (!first && gate != self.gates[bone]);
            self.gates[bone] = gate;
            let s = sample.scalars;
            let parent_reset = pose.parent(bone).is_some_and(|p| trace.reset[trace.at(frame, p)]);
            trace.reset.push(parent_reset || reset);
            let local = local_matrix(&s);
            let (parent, relative_parent) = match pose.parent(bone) {
                Some(p) => {
                    assert!(p < bone, "bone {bone} parent {p} not evaluated first");
                    (self.world[p], self.relative[p])
                }
                None => (instance, openosaka_core::math::identity()),
            };
            let matrix = multiply(&local, &parent);
            self.world[bone] = matrix;
            let relative = multiply(&local, &relative_parent);
            self.relative[bone] = relative;
            trace.rp.push([relative[12], relative[13], relative[14]]);
            let rotation = world_rotation(&matrix);
            trace.rv.push(if first { [0.0; 3] } else { rel_vec(&self.previous[bone], &rotation) });
            self.previous[bone] = rotation;
            trace.tl.push([s[0], s[1], s[2]]);
            trace.wp.push([matrix[12], matrix[13], matrix[14]]);
            let t = target.scalars();
            let target_parent = pose.parent(bone).map_or(target_instance, |p| self.target_world[p]);
            let target_matrix = multiply(&local_matrix(t), &target_parent);
            self.target_world[bone] = target_matrix;
            let target_rotation = world_rotation(&target_matrix);
            trace.trv.push(if first { [0.0; 3] } else { rel_vec(&self.previous_target[bone], &target_rotation) });
            trace.dm.push(rel_mat(&target_rotation, &rotation));
            self.previous_target[bone] = target_rotation;
            trace.twp.push([target_matrix[12], target_matrix[13], target_matrix[14]]);
            trace.rr.push(norm(rel_vec(&rot3(&unit_scale(t)), &rot3(&unit_scale(&s)))));
            trace.tr.push(norm(sub([s[0], s[1], s[2]], [t[0], t[1], t[2]])));
        }
        trace.cloth.push(physics::cloth_pieces(world).iter().map(|piece| piece.reach).fold(0.0, f32::max));
        let body = physics::body_deviation(world);
        trace.body.push([body.mean, body.max]);
        trace.info.push(info);
    }
}

/// One callback of the world, with its boundary info, appended to `trace`.
fn step(world: &mut Autonomous<'_>, capturer: &mut Capturer, trace: &mut Trace) -> Result<(), String> {
    let before = PoseBoundary::read(&world.sim);
    world.pass(1, false).map_err(|error| format!("a world pass failed: {error}"))?;
    let after = PoseBoundary::read(&world.sim);
    let c = world.sim.controller();
    let info = Info {
        current: c.current(),
        state: c.state(),
        blending: c.blending(),
        event: before != after,
        action_event: before.current != after.current || before.pending != after.pending,
    };
    capturer.capture(world, info, trace);
    Ok(())
}

// ---------------------------------------------------------------- reference distribution

#[derive(Clone)]
struct Hist {
    bins: Vec<u32>,
    n: u64,
}

impl Hist {
    fn new() -> Self {
        Self { bins: vec![0; BINS], n: 0 }
    }
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
    fn bin(value: f32) -> usize {
        if !(value > 1e-5) { 0 } else { (((value.log10() + 5.0) * 20.0) as usize).min(BINS - 1) }
    }
    fn add(&mut self, value: f32) {
        self.bins[Self::bin(value)] += 1;
        self.n += 1;
    }
    /// Upper edge of the bin holding quantile `q`.
    fn quantile(&self, q: f64) -> f32 {
        let want = (q * self.n as f64).ceil().max(1.0) as u64;
        let mut seen = 0;
        for (index, &count) in self.bins.iter().enumerate() {
            seen += u64::from(count);
            if seen >= want {
                return 10f32.powf((index + 1) as f32 / 20.0 - 5.0);
            }
        }
        10f32.powf(BINS as f32 / 20.0 - 5.0)
    }
    fn merge(&mut self, other: &Hist) {
        for (a, b) in self.bins.iter_mut().zip(&other.bins) {
            *a += b;
        }
        self.n += other.n;
    }
}

#[derive(Clone, Default)]
struct RefStore {
    clip: HashMap<(usize, usize), [Hist; 6]>,
    global: HashMap<usize, [Hist; 6]>,
}

impl RefStore {
    fn add(&mut self, clip: Option<usize>, bone: usize, values: [f32; 6]) {
        let blank = || std::array::from_fn(|_| Hist::new());
        if let Some(clip) = clip {
            let hists = self.clip.entry((clip, bone)).or_insert_with(blank);
            for (h, v) in hists.iter_mut().zip(values) {
                h.add(v);
            }
        }
        let hists = self.global.entry(bone).or_insert_with(blank);
        for (h, v) in hists.iter_mut().zip(values) {
            h.add(v);
        }
    }
    fn merge(&mut self, other: RefStore) {
        for (key, hists) in other.clip {
            match self.clip.get_mut(&key) {
                Some(mine) => {
                    for (a, b) in mine.iter_mut().zip(&hists) {
                        a.merge(b);
                    }
                }
                None => {
                    self.clip.insert(key, hists);
                }
            }
        }
        for (key, hists) in other.global {
            match self.global.get_mut(&key) {
                Some(mine) => {
                    for (a, b) in mine.iter_mut().zip(&hists) {
                        a.merge(b);
                    }
                }
                None => {
                    self.global.insert(key, hists);
                }
            }
        }
    }
    /// p99.9 of `metric` for `bone` in `clip` (global bone distribution when the clip has too few samples).
    fn p999(&self, clip: Option<usize>, bone: usize, metric: usize) -> f32 {
        clip.and_then(|clip| self.clip.get(&(clip, bone)))
            .filter(|h| h[metric].n >= MIN_SAMPLES)
            .or_else(|| self.global.get(&bone))
            .map_or(0.0, |h| h[metric].quantile(0.999))
    }
}

// ---------------------------------------------------------------- transitions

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

/// Boundary events merged while the controller is mid-transition; classes by what the frames show.
fn clusters(trace: &Trace) -> Vec<Cluster> {
    let info = &trace.info;
    let steady = |f: usize| info[f].state == 1 && !info[f].blending;
    // The action named by the controller as of each frame (state 0 keeps the previous one).
    let mut named = Vec::with_capacity(info.len());
    let mut last = None;
    for i in info {
        if i.current.is_some() {
            last = i.current;
        }
        named.push(last);
    }
    let events: Vec<usize> = (3..info.len()).filter(|&f| info[f].event).collect();
    let mut out: Vec<Cluster> = Vec::new();
    let mut index = 0;
    while index < events.len() {
        let start = events[index];
        let mut end = start;
        index += 1;
        while index < events.len() && (events[index] - end <= 2 || (end + 1..events[index]).all(|f| !steady(f))) {
            end = events[index];
            index += 1;
        }
        let (from, to) = (named[start - 1], named[end]);
        let blending = (start..=end).any(|f| info[f].blending);
        let actions = (start..=end).any(|f| info[f].action_event);
        let class = if blending {
            Class::Blend
        } else if actions {
            Class::Hard
        } else {
            Class::WalkEvent
        };
        out.push(Cluster { start, end, from, to, class });
    }
    out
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

/// Ordinary samples go to `refs`; each cluster becomes a `Raw`. `wanted`: the designated forced transitions `(from, to)`; other
/// clusters are dropped when `wanted` is `Some`.
#[expect(clippy::needless_range_loop, reason = "index loop over parallel fixed-size arrays")]
fn analyze(
    trace: &Trace,
    cfg: &Cfg,
    smooth: bool,
    seed: u32,
    wanted: Option<&[(usize, usize)]>,
    refs: &mut RefStore,
    out: &mut Vec<Raw>,
) -> usize {
    let found = clusters(trace);
    let frames = trace.frames();
    let mut covered = vec![false; frames];
    let mut windows = Vec::with_capacity(found.len());
    for (k, cluster) in found.iter().enumerate() {
        let next = found.get(k + 1).map_or(frames, |n| n.start);
        let end = (cluster.end + cfg.window).min(next.saturating_sub(1)).min(frames - 1);
        // Ordinary motion excludes the transition itself and, with the smoother on, its residual window; the
        // raw (`off`) presentation has no residual, so only a short guard is needed.
        let guard = if smooth { end } else { (cluster.end + 3).min(end) };
        for f in cluster.start.saturating_sub(2)..=guard {
            covered[f] = true;
        }
        windows.push(end);
    }
    for f in 3..frames {
        let i = trace.info[f];
        // A running walk (`Kind::Walk`, state 2; the controller reports it as blending) is ordinary motion at walking
        // speed even though its start and end events merge into one cluster: only frames near an event are excluded.
        let walking = i.state == 2
            && i.current.is_some_and(|c| matches!(ENTRIES[c].kind, Kind::Walk { .. }))
            && !(f - 3..=f).any(|g| trace.info[g].event);
        if !walking && (covered[f] || i.event || i.state != 1 || i.blending) {
            continue;
        }
        for bone in 0..trace.bones {
            refs.add(i.current, bone, trace.metrics(f, bone).0);
        }
    }
    let mut matched = 0;
    for (cluster, &end) in found.iter().zip(&windows) {
        if let Some(pairs) = wanted {
            let (Some(from), Some(to)) = (cluster.from, cluster.to) else { continue };
            if !pairs.contains(&(from, to)) {
                continue;
            }
            matched += 1;
        }
        let mut raw = Raw {
            from: cluster.from,
            to: cluster.to,
            class: cluster.class,
            seed,
            frame: cluster.start,
            peaks: vec![[0.0; 6]; trace.bones],
            source_peaks: vec![[0.0; 6]; trace.bones],
            reset_peaks: vec![[0.0; 6]; trace.bones],
            auth_peaks: vec![[0.0; 4]; trace.bones],
            auth_source_peaks: vec![[0.0; 4]; trace.bones],
            auth_masked: vec![[0.0; 2]; trace.bones],
            inst_step: 0.0,
            tr_peak: 0.0,
            overshoot_rot: 0.0,
            overshoot_tr: 0.0,
            settle_frames: 0,
            unsettled: false,
            cloth_peak: 0.0,
            body_mean_peak: 0.0,
            body_max_peak: 0.0,
        };
        let f0 = cluster.start;
        for f in f0..=end {
            raw.cloth_peak = raw.cloth_peak.max(trace.cloth[f]);
            raw.body_mean_peak = raw.body_mean_peak.max(trace.body[f][0]);
            raw.body_max_peak = raw.body_max_peak.max(trace.body[f][1]);
        }
        // `--dump from,to[:bone];from,to[:bone]...` (bone index; default the largest position acceleration).
        let dump_bone = cfg.dump.as_deref().and_then(|list| {
            list.split(';').find_map(|entry| {
                let (pair, bone) = entry.split_once(':').map_or((entry, None), |(p, b)| (p, b.parse().ok()));
                (pair == format!("{},{}", clip_name(cluster.from), clip_name(cluster.to))).then_some(bone)
            })
        });
        if let Some(chosen) = dump_bone
            && cfg.dump_frame.is_none_or(|frame| frame == cluster.start)
        {
            // Per-frame presented state of one bone for diagnosing a pair; `--list-bones` lists indices, names and parents.
            let bone = chosen.or(cfg.dump_bone).unwrap_or_else(|| {
                (0..trace.bones)
                    .max_by(|&a, &b| {
                        let peak =
                            |bone: usize| (f0.max(2)..=end).map(|f| trace.metrics(f, bone).0[3]).fold(0.0, f32::max);
                        peak(a).total_cmp(&peak(b))
                    })
                    .unwrap_or(0)
            });
            let mut text = format!(
                "[dump] {}->{} frame0 {f0} bone index {bone}\n",
                clip_name(cluster.from),
                clip_name(cluster.to)
            );
            for f in f0.saturating_sub(3).max(3)..=end {
                let i = trace.at(f, bone);
                let (metrics, _) = trace.metrics(f, bone);
                let scope = match trace.scope(f, bone) {
                    Scope::Full => "full",
                    Scope::Excess => "excess",
                    Scope::Reset => "reset",
                };
                let _ = writeln!(
                    text,
                    "[dump] frame {f} {scope} m {:.4?} ex {:.3?} state {}{} blend {} wp {:?} auth_wp {:?} tl {:?} rv {:?} auth_rv {:?} res_rot {:.4} res_tr {:.3} inst {:?}",
                    &metrics[..4],
                    trace.excess(f, bone),
                    trace.info[f].state,
                    if trace.info[f].event { "E" } else { "" },
                    trace.info[f].blending,
                    trace.wp[i],
                    trace.twp[i],
                    trace.tl[i],
                    trace.rv[i],
                    trace.trv[i],
                    trace.rr[i],
                    trace.tr[i],
                    trace.inst[f]
                );
            }
            // Bones whose presented orientation steps by more than 1 rad in a frame (source flips).
            for f in f0..=end {
                let flips: Vec<_> = (0..trace.bones).filter(|&b| trace.metrics(f, b).0[0] > 1.0).collect();
                if !flips.is_empty() {
                    let _ = writeln!(text, "[dump] flips frame {f}: {flips:?}");
                }
            }
            eprint!("{text}");
        }
        raw.inst_step = (f0..=end).map(|f| trace.instance_step(f)).fold(0.0, f32::max);
        let mut last_unsettled = None;
        for bone in 0..trace.bones {
            let start_rot = (f0..=(f0 + 1).min(end)).map(|f| trace.rr[trace.at(f, bone)]).fold(0.0, f32::max);
            let start_tr = (f0..=(f0 + 1).min(end)).map(|f| trace.tr[trace.at(f, bone)]).fold(0.0, f32::max);
            for f in f0..=end {
                let (mut values, tl) = trace.metrics(f, bone);
                // Per frame, not per transition: only the frames whose window holds an instance teleport lose their position metrics.
                let skip_position = !cfg.legacy && !cfg.loose && trace.teleporting(f, cfg.teleport);
                if skip_position {
                    values[1] = 0.0;
                    values[3] = 0.0;
                }
                let scope = trace.scope(f, bone);
                let sink = match scope {
                    Scope::Reset => &mut raw.reset_peaks[bone],
                    Scope::Excess => &mut raw.source_peaks[bone],
                    Scope::Full => &mut raw.peaks[bone],
                };
                for (peak, value) in sink.iter_mut().zip(values) {
                    *peak = peak.max(value);
                }
                if scope == Scope::Excess {
                    let mut layer = trace.excess(f, bone);
                    if skip_position {
                        layer[1] = 0.0;
                        layer[3] = 0.0;
                    }
                    for (peak, value) in raw.peaks[bone].iter_mut().zip(layer.into_iter().chain([values[4], values[5]]))
                    {
                        *peak = peak.max(value);
                    }
                }
                raw.tr_peak = raw.tr_peak.max(tl);
                let auth_full = trace.authoritative(f, bone);
                let auth = if skip_position { [auth_full[0], 0.0, auth_full[2], 0.0] } else { auth_full };
                if skip_position && scope == Scope::Full {
                    raw.auth_masked[bone][0] = raw.auth_masked[bone][0].max(auth_full[1]);
                    raw.auth_masked[bone][1] = raw.auth_masked[bone][1].max(auth_full[3]);
                }
                match scope {
                    Scope::Full => {
                        for (peak, value) in raw.auth_peaks[bone].iter_mut().zip(auth) {
                            *peak = peak.max(value);
                        }
                    }
                    Scope::Excess => {
                        for (peak, value) in raw.auth_source_peaks[bone].iter_mut().zip(auth) {
                            *peak = peak.max(value);
                        }
                    }
                    Scope::Reset => {}
                }
                let (rr, tr) = (trace.rr[trace.at(f, bone)], trace.tr[trace.at(f, bone)]);
                if f > f0 + 1 {
                    raw.overshoot_rot = raw.overshoot_rot.max(rr - start_rot);
                    raw.overshoot_tr = raw.overshoot_tr.max(tr - start_tr);
                }
                if rr > 0.005 || tr > 0.05 {
                    last_unsettled = Some(last_unsettled.map_or(f, |l: usize| l.max(f)));
                }
            }
        }
        if let Some(last) = last_unsettled {
            raw.settle_frames = (last + 1).saturating_sub(cluster.end);
            raw.unsettled = last == end && end - f0 + 1 >= cfg.window;
        }
        out.push(raw);
    }
    matched
}

// ---------------------------------------------------------------- scoring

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

pub(super) fn clip_name(index: Option<usize>) -> String {
    index.map_or_else(|| "-".to_string(), |i| ENTRIES[i].action.to_string())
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

fn score(raw: &Raw, refs: &RefStore, cfg: &Cfg, bones: &[String]) -> Scored {
    let mut best = (0.0_f32, 0, 0, 0.0_f32, 0.0_f32);
    let mut auth = 0.0_f32;
    let teleport = raw.inst_step > cfg.teleport;
    // Position frames near a teleport were already left out per frame in `analyze`; only the legacy verdict drops them wholesale.
    let judged: &[usize] = if teleport && (cfg.legacy || cfg.loose) { &JUDGED_ROTATION } else { &JUDGED };
    let excluded = |all: &[[f32; 6]]| {
        all.iter().enumerate().any(|(bone, peaks)| {
            judged.iter().any(|&metric| {
                peaks[metric]
                    / refs.p999(raw.from, bone, metric).max(refs.p999(raw.to, bone, metric)).max(cfg.floors[metric])
                    > cfg.threshold
            })
        })
    };
    let (mut best_global, mut auth_global) = (0.0_f32, 0.0_f32);
    for (bone, peaks) in raw.peaks.iter().enumerate() {
        for &metric in judged {
            let peak = peaks[metric];
            let reference =
                refs.p999(raw.from, bone, metric).max(refs.p999(raw.to, bone, metric)).max(cfg.floors[metric]);
            let ratio = peak / reference;
            if ratio > best.0 {
                best = (ratio, bone, metric, peak, reference);
            }
            let hidden = match metric {
                1 => raw.auth_masked[bone][0],
                3 => raw.auth_masked[bone][1],
                _ => 0.0,
            };
            auth = auth.max(raw.auth_peaks[bone][metric].max(hidden) / reference);
            // The same against the bone's global ordinary p99.9 (all clips pooled) when that is the larger.
            let wide = reference.max(refs.global.get(&bone).map_or(0.0, |h| h[metric].quantile(0.999)));
            best_global = best_global.max(peak / wide);
            auth_global = auth_global.max(raw.auth_peaks[bone][metric].max(hidden) / wide);
        }
    }
    let fail_global =
        best_global > cfg.threshold && (auth_global <= cfg.threshold || best_global > auth_global * cfg.reduction);
    let explained = cfg.explain.as_deref().is_some_and(|list| Cfg::names_pair(list, raw));
    if explained && best.0 > cfg.threshold {
        let n = |clip: Option<usize>| clip.and_then(|c| refs.clip.get(&(c, best.1))).map(|h| h[best.2].n);
        eprintln!(
            "[explain] {}->{} bone {} {} peak {:.3} ref {:.3}: from p999 {:.3} (n {:?}) to p999 {:.3} (n {:?}) global {:.3}",
            clip_name(raw.from),
            clip_name(raw.to),
            bones[best.1],
            METRICS[best.2],
            best.3,
            best.4,
            refs.p999(raw.from, best.1, best.2),
            n(raw.from),
            refs.p999(raw.to, best.1, best.2),
            n(raw.to),
            refs.global.get(&best.1).map_or(0.0, |h| h[best.2].quantile(0.999))
        );
    }
    if explained {
        // Raw peaks of the judged metrics, largest first (reference-independent, so a single-pair run compares with the full one).
        let mut all: Vec<(f32, usize, usize)> =
            (0..raw.peaks.len()).flat_map(|b| judged.iter().map(move |&m| (raw.peaks[b][m], b, m))).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (peak, bone, metric) in all.into_iter().take(8) {
            eprintln!(
                "[explain] peak {peak:.3} auth {:.3} {} {} (inst step {:.1})",
                raw.auth_peaks[bone][metric], bones[bone], METRICS[metric], raw.inst_step
            );
        }
    }
    let verdict = if best.0 <= cfg.threshold {
        Verdict::Pass
    } else if auth <= cfg.threshold {
        Verdict::Introduced
    } else if best.0 <= auth * cfg.reduction {
        Verdict::Reduced
    } else {
        Verdict::Uncured
    };
    Scored {
        from: clip_name(raw.from),
        to: clip_name(raw.to),
        class: raw.class,
        teleport,
        inst_step: raw.inst_step,
        seed: raw.seed,
        frame: raw.frame,
        ratio: best.0,
        rel_step: raw.peaks.iter().map(|p| p[4]).fold(0.0, f32::max),
        rel_acc: raw.peaks.iter().map(|p| p[5]).fold(0.0, f32::max),
        auth_ratio: auth,
        class_auth_ratio: auth.max(raw.auth_source_peaks[best.1][best.2] / best.4),
        ratio_raw: best.3
            / refs.p999(raw.from, best.1, best.2).max(refs.p999(raw.to, best.1, best.2)).max(UNFLOORED_REFERENCE),
        verdict,
        metric: METRICS[best.2],
        bone: bones[best.1].clone(),
        peak: best.3,
        reference: best.4,
        tr_peak: raw.tr_peak,
        overshoot_rot: raw.overshoot_rot,
        overshoot_tr: raw.overshoot_tr,
        settle_ms: raw.settle_frames as f32 * openosaka_sim::scheduler::INTERVAL_MS,
        unsettled: raw.unsettled,
        source_pop: excluded(&raw.source_peaks),
        reset_pop: excluded(&raw.reset_peaks),
        fail_global,
        cloth_peak: raw.cloth_peak,
        body_mean_peak: raw.body_mean_peak,
        body_max_peak: raw.body_max_peak,
    }
}

// ---------------------------------------------------------------- drivers

struct Output {
    raws: Vec<Raw>,
    refs: RefStore,
    bones: Vec<String>,
    missing: usize,
    designated: usize,
}

/// Worlds start from the original's fresh progression (no profile): the audit reads only the imported content.
fn spec<'a>(cfg: &Cfg<'a>, pointer: &'a CameraPointer, smooth: bool, seed: u32) -> WorldSpec<'a> {
    let mut visual = VisualOptions::original();
    visual.smooth_transitions = smooth;
    WorldSpec {
        content: cfg.content,
        seed: Some(seed),
        world_seconds: None,
        pacing: Pacing::Modern,
        visual,
        resolution: Some(1),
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

fn bone_names(world: &Autonomous<'_>, cfg: &Cfg<'_>) -> Vec<String> {
    if cfg.list_bones {
        let pose = &world.sim.actor().pose;
        for (i, t) in pose.osaka().iter().enumerate() {
            eprintln!("[bone] {i} {} parent {:?}", t.name(), pose.parent(i).map(|p| pose.osaka()[p].name()));
        }
    }
    world.sim.actor().pose.osaka().iter().map(|t| t.name().to_string()).collect()
}

fn natural(cfg: &Cfg<'_>, smooth: bool, seed: u32) -> Result<Output, String> {
    let pointer = CameraPointer::default();
    with_world(spec(cfg, &pointer, smooth, seed), |input| {
        let mut world = input.build()?;
        let bones = bone_names(&world, cfg);
        let mut trace = Trace::new(bones.len(), cfg);
        let mut capturer = Capturer::new(bones.len());
        for _ in 0..cfg.updates {
            step(&mut world, &mut capturer, &mut trace)?;
        }
        let (mut refs, mut raws) = (RefStore::default(), vec![]);
        analyze(&trace, cfg, smooth, seed, None, &mut refs, &mut raws);
        Ok(Output { raws, refs, bones, missing: 0, designated: 0 })
    })
    .map_err(|error| format!("natural run, seed {seed}: {error}"))
}

pub(super) struct Visit {
    pub(super) entry: usize,
    pub(super) blend: bool,
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// One Hamiltonian-cycle visit list per `(d, start)`: transitions `i -> i+d (mod n)`.
pub(super) fn cycles(pose: &[usize], stride: usize) -> Vec<Vec<usize>> {
    let n = pose.len();
    let mut out = vec![];
    for d in (1..n).filter(|d| (d - 1) % stride == 0) {
        let g = gcd(n, d);
        for start in 0..g {
            out.push((0..=n / g).map(|j| pose[(start + j * d) % n]).collect());
        }
    }
    // The repeats `A -> A` are no `i -> i+d` step (d = 0): one two-visit cycle each. Walks are left to the natural run (walk ->
    // walk waypoint chains): a forced second walk to a scripted target can stall in the same state.
    out.extend(
        pose.iter()
            .step_by(stride)
            .filter(|&&entry| !matches!(ENTRIES[entry].kind, Kind::Walk { .. }))
            .map(|&entry| vec![entry, entry]),
    );
    out
}

/// Plays `visits` (first is a hard cut from whatever runs) and returns once the last one has run `window` frames. `advance` steps
/// the world by one update (and may observe it).
pub(super) fn drive(
    world: &mut Autonomous<'_>,
    advance: &mut dyn FnMut(&mut Autonomous<'_>) -> Result<(), String>,
    visits: &[Visit],
    cfg: &Cfg<'_>,
    estimate: &mut [f32; 3],
) -> Result<(), String> {
    let play = cfg.walk_frames() as f32;
    let mut pushed = 0;
    let push = |world: &mut Autonomous<'_>, visit: &Visit, estimate: &mut [f32; 3]| -> Result<usize, String> {
        let walk_target = match ENTRIES[visit.entry].kind {
            Kind::Walk { rate } => {
                let distance = f32::from_bits(rate) * play;
                // Walk back toward the origin so repeated walk visits stay inside the room.
                Some([estimate[0] + if estimate[0] > 0.0 { -distance } else { distance }, 0.0, estimate[2]])
            }
            _ => None,
        };
        if visit.blend
            && !world.sim.push_command(&Command { name: "blend", params: vec!["0".into(), format!("{}", cfg.blend)] })
        {
            return Err("the blend marker was rejected".to_string());
        }
        let name = ENTRIES[visit.entry].action;
        // A walk takes its target, every other clip the play time (none: it plays to its end).
        let params = match walk_target {
            Some(target) => vec![format!("{:.6}", target[0]), format!("{:.6}", target[2])],
            None if cfg.play_ms <= 0.0 => vec![],
            None => vec![format!("{}t", cfg.play_ms as i32)],
        };
        if !world.sim.push_command(&Command { name, params }) {
            return Err(format!("{name} was rejected"));
        }
        // A clip leaves the root where the previous action ended; only walks move the estimate.
        if let Some(target) = walk_target {
            *estimate = target;
        }
        Ok(1 + usize::from(visit.blend))
    };
    // The queue stays one visit ahead so the blend marker and the next clip are queued before the current one ends. (A waypoint
    // the controller inserts before a walk is dispatched ahead of it and leaves the walk queued, so that visit counts as started
    // when the walk itself starts.) A visit
    // has started once its clip left the queue: counting commands, not watching `current`, because a clip queued without a
    // duration token can be as short as one update (the `Handle` clips of the props) and is never seen current.
    let mut queued = 0;
    let mut ends = Vec::with_capacity(visits.len());
    for visit in visits.iter().take(2) {
        queued += push(world, visit, estimate)?;
        ends.push(queued);
        pushed += 1;
    }
    let (mut started, mut tail, mut history) = (0, 0, vec![]);
    // A visit may take this long since the previous one started: clips queued without a duration token (`play_ms` 0) play to
    // their end, so a total budget scaled by the play time would run out in the middle of a cycle. The floor lets a still-running
    // slow walk of the previous cycle finish before a two-visit cycle starts.
    let stall = 4 * (cfg.play_frames() + cfg.blend as usize + 40) + 6000;
    let mut since_start = 0;
    while since_start <= stall {
        since_start += 1;
        advance(world)?;
        let c = world.sim.controller();
        let now = (c.state(), c.blending(), clip_name(c.current()), c.queue_names().join(","));
        if history.last() != Some(&now) {
            history.push(now);
        }
        let taken = queued - c.queue_len();
        while started < pushed && ends[started] <= taken {
            started += 1;
            since_start = 0;
            if pushed < visits.len() {
                queued += push(world, &visits[pushed], estimate)?;
                ends.push(queued);
                pushed += 1;
            }
        }
        if started == visits.len() {
            tail += 1;
            if tail >= cfg.window {
                return Ok(());
            }
        }
    }
    let c = world.sim.controller();
    eprintln!("{history:?}");
    if let Some(i) = c.current() {
        eprintln!(
            "words {:?} dt {} shop {} ",
            world.sim.objects().snapshot(i).map(f32::from_bits),
            world.sim.last_dt(),
            world.sim.shop().open
        );
    }
    Err(format!(
        "forced drive did not finish ({} of {} visits): state {} current {:?} pending {:?} blending {} queue {:?}, last visit {}",
        pushed,
        visits.len(),
        c.state(),
        clip_name(c.current()),
        c.pending(),
        c.blending(),
        c.queue_names(),
        ENTRIES[visits[pushed - 1].entry].action
    ))
}

fn forced(cfg: &Cfg<'_>, smooth: bool, class: Class, worker: usize, workers: usize) -> Result<Output, String> {
    let pointer = CameraPointer::default();
    let pose_entries: Vec<usize> = (0..ENTRIES.len())
        .filter(|&i| matches!(ENTRIES[i].kind, Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper))
        .collect();
    let mut all = cycles(&pose_entries, cfg.stride);
    // Worker `w` runs cycles `w, w + workers, ...` in order on one persistent world, so a run is deterministic for a thread
    // count (a cycle's context is the cycles before it on its worker). `--pair from,to` replays exactly the owning
    // worker's cycles up to the pair's (same `--threads` and `--forced-stride` as the run being reproduced);
    // with 3+ names, that sequence alone on a fresh world.
    let mut jobs: Vec<usize> = (worker..all.len()).step_by(workers.max(1)).collect();
    if let Some(pair) = &cfg.pair {
        let find = |name: &str| {
            pose_entries
                .iter()
                .copied()
                .find(|&i| ENTRIES[i].action == name)
                .ok_or_else(|| format!("`pair`: no pose-bearing clip named `{name}`"))
        };
        let names = pair.split(',').map(find).collect::<Result<Vec<_>, _>>()?;
        if let [from, to] = names[..] {
            let owner = all
                .iter()
                .position(|c| c.windows(2).any(|w| w == [from, to]))
                .ok_or_else(|| format!("`pair`: {pair} is in no forced cycle (is `forced-stride` too large?)"))?;
            jobs.retain(|&j| j % workers.max(1) == owner % workers.max(1) && j <= owner);
        } else {
            all = vec![names];
            jobs = if worker == 0 { vec![0] } else { vec![] };
        }
        if jobs.is_empty() {
            return Ok(Output { raws: vec![], refs: RefStore::default(), bones: vec![], missing: 0, designated: 0 });
        }
    }
    with_world(spec(cfg, &pointer, smooth, FORCED_SEED), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let bones = bone_names(&world, cfg);
        for (i, entry) in ENTRIES.iter().enumerate() {
            if world.sim.objects().name(i) != entry.action {
                return Err(format!("object order differs from the registry table at {i} ({})", entry.action).into());
            }
        }
        let (mut trace, mut capturer) = (Trace::new(bones.len(), cfg), Capturer::new(bones.len()));
        let mut estimate = openosaka_sim::predicate::actor_position(world.sim.actor());
        let (mut refs, mut raws, mut missing, mut designated) = (RefStore::default(), vec![], 0, 0);
        for &job in &jobs {
            let cycle = &all[job];
            trace.clear();
            let visits: Vec<Visit> = cycle
                .iter()
                .enumerate()
                .map(|(k, &entry)| Visit { entry, blend: class == Class::Blend && k > 0 })
                .collect();
            drive(&mut world, &mut |world| step(world, &mut capturer, &mut trace), &visits, cfg, &mut estimate)?;
            let pairs: Vec<(usize, usize)> = cycle.windows(2).map(|w| (w[0], w[1])).collect();
            designated += pairs.len();
            let matched = analyze(&trace, cfg, smooth, FORCED_SEED, Some(&pairs), &mut refs, &mut raws);
            missing += pairs.len().saturating_sub(matched);
        }
        Ok(Output { raws, refs, bones, missing, designated })
    })
    .map_err(|error| format!("forced run, worker {worker}: {error}"))
}

// ---------------------------------------------------------------- natural-sequence

/// The script keys `expand_script` builds a queue for (the original's dispatch `00445990`): what the game queues, whole, when
/// its supplier picks one of them.
const SCRIPT_KEYS: &[&str] = &[
    "stand",
    "wash",
    "hiji",
    "hechyo",
    "senti",
    "dance",
    "box",
    "roll",
    "chair",
    "eat",
    "furo",
    "punchingBag",
    "bodyBlade",
    "lightSaber",
    "bodyVibrator",
    "bodyVac",
    "domohornWinkle",
    "teleporter",
    "senpuki",
    "milk",
    "iceCream",
    "otama",
    "segway",
    "kotatsu",
    "papaMakura",
    "japanet",
    // `japanet_ed` is left out: its tail follows the `ending` callback, which ends the game.
    "change",
    "sleep",
    "resleep",
    "wakeup",
    "sleeping",
    "sleepingmove",
    "osageChiyo",
    "halfsleeping",
    "houchou",
    "conga",
];
/// The keys the first supplier only picks while the actor sleeps (`supplier.rs`, `inputs.sleeping`): built with the sleeping
/// flag, so their walks are `walkSleep00`. Every other key is built awake.
const SLEEPING_KEYS: &[&str] =
    &["resleep", "wakeup", "sleeping", "sleepingmove", "osageChiyo", "halfsleeping", "houchou"];
/// Callback commands the audit does not queue: `japanet` opens the TV shop and `ending` starts the ending scene, which freeze
/// the actor, so the scripts are driven without them (the clips around them stay).
const FROZEN_BY: &[&str] = &["japanet", "ending"];
/// RNG draws tried per script key and per `byte_5d` value (the branches of the builders: a variant clip, a count, the walk
/// targets). Draws that build the same command structure (names and tokens, walk targets aside) are one script
/// ([`SEQUENCE_SAMPLES`]). The kotatsu is never active here: it only moves the walk targets of a few keys.
const SEQUENCE_DRAWS: u32 = 32;
/// Scripts kept per distinct command structure: a second draw changes the walk targets, hence the walk lengths into the action.
const SEQUENCE_SAMPLES: usize = 2;
/// Seed spacing of the script draws (a prime, as the natural seeds): consecutive LCG seeds give correlated first draws.
const SEQUENCE_SEED_STEP: u32 = 7919;
/// Idle updates before a script is queued, so the first boundary event lies past the frames the metrics need (`clusters` starts at 3).
const SEQUENCE_LEAD_FRAMES: usize = 4;
/// Updates a script may take (about 17 minutes of play): the longest builders queue under 2 minutes of clips and waits.
const SEQUENCE_MAX_FRAMES: usize = 60_000;

/// One queue the builders produce for a script key.
pub(super) struct Script {
    pub(super) key: &'static str,
    pub(super) commands: Vec<Command>,
}

fn entry_of(name: &str) -> Option<usize> {
    ENTRIES.iter().position(|entry| entry.action == name)
}

/// Registry entries that carry or hold the actor's pose: the ones a transition is judged between.
fn pose_bearing(entry: usize) -> bool {
    matches!(ENTRIES[entry].kind, Kind::Clip { .. } | Kind::Walk { .. } | Kind::Wrapper | Kind::Wait)
}

/// The builders' own queues, every branch they take within [`SEQUENCE_DRAWS`] draws. A script that does not start with a walk gets
/// a walk to the origin of its first action first (the way the builders bring the actor to every action they queue; a sleeping
/// script starts where the actor lies and gets none).
pub(super) fn scripts(origins: &[openosaka_sim::action::ActionOrigin<'_>], only: Option<&str>) -> Vec<Script> {
    let mut out = vec![];
    for &key in SCRIPT_KEYS.iter().filter(|key| only.is_none_or(|list| list.split(',').any(|k| k == **key))) {
        let sleeping = SLEEPING_KEYS.contains(&key);
        let mut seen: HashMap<Vec<(&'static str, Vec<String>)>, usize> = HashMap::new();
        for byte_5d in [false, true] {
            for draw in 0..SEQUENCE_DRAWS {
                let actor = openosaka_sim::action::Actor {
                    sleeping,
                    f50: 0.0,
                    byte_5d,
                    latest_history: None,
                    kotatsu_active: false,
                    action_origins: origins,
                };
                let mut rng = openosaka_sim::Rng::new(FORCED_SEED.wrapping_add(draw * SEQUENCE_SEED_STEP));
                let mut commands = match openosaka_sim::action::expand_script(key, &actor, &mut rng) {
                    Ok(commands) => commands,
                    Err(error) => {
                        eprintln!("[audit] script {key} skipped: {error}");
                        continue;
                    }
                };
                commands.retain(|command| !FROZEN_BY.contains(&command.name));
                let structure = commands
                    .iter()
                    .map(|c| {
                        let walk = entry_of(c.name).is_some_and(|i| matches!(ENTRIES[i].kind, Kind::Walk { .. }));
                        (c.name, if walk { vec![] } else { c.params.clone() })
                    })
                    .collect();
                let count = seen.entry(structure).or_insert(0);
                *count += 1;
                if *count > SEQUENCE_SAMPLES {
                    continue;
                }
                let first = commands.iter().find(|c| entry_of(c.name).is_some_and(pose_bearing));
                if let Some(first) = first
                    && !sleeping
                    && !entry_of(first.name).is_some_and(|i| matches!(ENTRIES[i].kind, Kind::Walk { .. }))
                    && let Some(origin) = origins.iter().find(|o| o.action_name == first.name)
                {
                    let [x, _, z] = origin.stored_origin;
                    let lead = [
                        Command { name: "blend", params: vec![format!("{:.6}", 0.0), format!("{:.6}", 30.0)] },
                        Command { name: "walk", params: vec![format!("{x:.6}"), format!("{z:.6}")] },
                        Command { name: "blend", params: vec![format!("{:.6}", 0.0), format!("{:.6}", 15.0)] },
                    ];
                    commands.splice(0..0, lead);
                }
                out.push(Script { key, commands });
            }
        }
    }
    out
}

/// The transitions a script holds: its pose-bearing commands in queue order, each with the next.
fn script_pairs(script: &Script) -> Vec<(usize, usize)> {
    let entries: Vec<usize> =
        script.commands.iter().filter_map(|c| entry_of(c.name)).filter(|&entry| pose_bearing(entry)).collect();
    entries.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Queues `script` whole, as the supplier does, and steps until the controller is idle again plus one window. `advance` steps
/// the world by one update (and may observe it).
pub(super) fn drive_script(
    world: &mut Autonomous<'_>,
    advance: &mut dyn FnMut(&mut Autonomous<'_>) -> Result<(), String>,
    script: &Script,
    cfg: &Cfg<'_>,
) -> Result<(), String> {
    for _ in 0..SEQUENCE_LEAD_FRAMES {
        advance(world)?;
    }
    for command in &script.commands {
        if !world.sim.push_command(command) {
            return Err(format!("{}: {} was rejected", script.key, command.name));
        }
    }
    let (mut busy, mut tail) = (false, 0);
    for _ in 0..SEQUENCE_MAX_FRAMES {
        advance(world)?;
        let controller = world.sim.controller();
        let idle = controller.current().is_none() && controller.queue_is_empty();
        busy |= !idle;
        if busy && idle {
            tail += 1;
            if tail >= cfg.window {
                return Ok(());
            }
        }
    }
    let controller = world.sim.controller();
    Err(format!(
        "script {} did not finish in {SEQUENCE_MAX_FRAMES} updates: state {} current {:?} queue {:?}",
        script.key,
        controller.state(),
        clip_name(controller.current()),
        controller.queue_names()
    ))
}

/// Every pair the builders put next to each other, driven as the builders queue them (their tokens, their blend markers, a walk
/// into each action), on one persistent world per worker: worker `w` plays scripts `w, w + workers, ...` in order.
fn sequence(cfg: &Cfg<'_>, smooth: bool, worker: usize, workers: usize) -> Result<Output, String> {
    let pointer = CameraPointer::default();
    with_world(spec(cfg, &pointer, smooth, FORCED_SEED), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        let bones = bone_names(&world, cfg);
        let all = scripts(world.sim.action_origins(), cfg.scripts());
        let (mut trace, mut capturer) = (Trace::new(bones.len(), cfg), Capturer::new(bones.len()));
        let (mut refs, mut raws, mut missing, mut designated) = (RefStore::default(), vec![], 0, 0);
        for script in all.iter().skip(worker).step_by(workers.max(1)) {
            trace.clear();
            drive_script(&mut world, &mut |world| step(world, &mut capturer, &mut trace), script, cfg)?;
            let pairs = script_pairs(script);
            designated += pairs.len();
            let matched = analyze(&trace, cfg, smooth, FORCED_SEED, Some(&pairs), &mut refs, &mut raws);
            missing += pairs.len().saturating_sub(matched);
        }
        Ok(Output { raws, refs, bones, missing, designated })
    })
    .map_err(|error| format!("natural-sequence run, worker {worker}: {error}"))
}

/// Runs `work(0..threads)` on scoped threads; the first error of a worker is the error of the run.
fn parallel<F: Fn(usize) -> Result<Output, String> + Sync>(threads: usize, work: F) -> Result<Vec<Output>, String> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let work = &work;
                scope.spawn(move || work(t))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_else(|_| Err("an audit worker panicked".to_string())))
            .collect()
    })
}

fn merge(outputs: Vec<Output>) -> Output {
    let mut merged = Output { raws: vec![], refs: RefStore::default(), bones: vec![], missing: 0, designated: 0 };
    for o in outputs {
        merged.raws.extend(o.raws);
        merged.refs.merge(o.refs);
        merged.missing += o.missing;
        merged.designated += o.designated;
        if merged.bones.is_empty() {
            merged.bones = o.bones;
        }
    }
    merged
}

// ---------------------------------------------------------------- report

fn quantile(sorted: &[f32], q: f64) -> f32 {
    if sorted.is_empty() { 0.0 } else { sorted[(((sorted.len() - 1) as f64) * q).round() as usize] }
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

/// Pairs where the source itself relocates the body, so that the presented pose equals the authoritative one (fidelity, not
/// a defect). Listed, never hidden: the report prints every row it excuses, and only a `flip` of
/// one of these pairs is excused (a layer that adds to the snap is still a defect).
///
/// * Leaving the bed or a chair: the original's root snaps 56 units in one frame (the instance teleports
///   285-339 units): `sleepOut09 -> box00`, `sleepOut09 -> stand`, `wait -> chairDown00`. CONFIRMED (presented 56.2 = authoritative,
///   200 seeds). With the 1.5 unit floor and the hidden source pop counted these rows pass as `reduced` (another bone of the same
///   transition pops more); the pairs stay listed so that a `flip` of them is excused rather than a failure. They are no real
///   teleports: the bed and the chair blend.
/// * `wait -> doorIn00` after `teleporter02` (the teleporter item): the clip leaves the body at about (2000, 2070, 70) and `doorIn00`
///   starts at the door, a 2993 unit pop of koshi with the instance in place. CONFIRMED in the authoritative pose (per-frame dump,
///   `--dump`); that the original shows the same snap is LIKELY (its pose is the same clip data; no runtime capture).
///   It is also a real teleport ([`TELEPORT_REASON`]).
const ACCEPTED_SOURCE_SNAPS: [(&str, &str); 4] =
    [("sleepOut09", "box00"), ("sleepOut09", "stand"), ("wait", "chairDown00"), ("wait", "doorIn00")];

/// Real-teleport rows: Osaka leaving through the door, coming back in, or using the teleporter item
/// (`openosaka_sim::registry::Entry::teleports`: the transition's from or to action is one of them). When such a transition relocates
/// the body (the instance steps more than `transition::RELOCATION_MIN`, or koshi pops out of the room, `transition::OFF_STAGE_MIN`)
/// the layer cuts every bone, prop and the instance, so the presented pose is the authoritative one at that update and its pops
/// are the source's own. Such a row is excused when the presentation is at most [`TELEPORT_MAX_VS_AUTH`] times the source pop
/// (the transition's authoritative ratio, floored at 1: ordinary motion counts as a pop of 1; `inst_step` is the largest instance
/// step of the window, which near [`RELOCATION_MIN`] may differ from the layer's per-update test by a walking step): before the
/// cut the presentation may lag the source (a blend in flight, the carried swing of a walk) and the cut lands that lag with the
/// pop. Relocations that are not real teleports (the bed, a chair, the kotatsu) are judged as before the cut existed. Reported
/// with its numbers, never hidden.
const TELEPORT_MAX_VS_AUTH: f32 = 3.0;
const TELEPORT_REASON: &str = "real teleport (door or teleporter): every bone is cut (presented = authoritative)";

/// Instance-handoff rows (no bone list is kept, see below): a `walk` (or a `stand`) handing over to the next action. The gameplay instance steps once by a
/// few units (3.2 against the walking step of 1.6 on `ashiL1`) and stops; the presented bone follows its own smooth world path
/// (steps 0.87, 0.72, 0.45, 0.22) but the position acceleration is judged without the instance's own step, so the instance's stop
/// reads as an acceleration the smoothed bone does not share (presented 3.06 against the authoritative 1.56 on `ashiL1`,
/// `walk -> box00`, seed 1791998384 frame 79). Per-frame dumps (`--dump`) show the same shape on `ashiR2` of
/// `stand -> stand` (the source pops 2.4 units in the world, the presented foot slides to it over 9 frames) and on the thumb `oyaL`
/// of `walk -> hechyo01` (the layer carries the walk's swing). CONFIRMED on `etonaWing` of `walk -> teijin00` (seeds 1793122882
/// frame 79 and 1793297100 frame 256): the presented world acceleration there is 0.14 against the authoritative 1.66, the
/// instance-relative reading is 3.06 (2.67). The kick is shared by every bone under koshi (`etonaWing` and `etonaKubiwa` 3.0605,
/// `ashiL1` 3.056, `ashiL2` 2.996, `DynamicsBone` 3.169 in the same frame), so which bone is the row is the arg-max by a margin of
/// 0.15%: a bone list would not hold, and none is kept. LIKELY a measurement artifact, not a visible defect.
/// Scope, all of: a `walk` or `stand` source; `pos_acc`; an instance step above the position floor and below a room relocation
/// ([`ARRIVAL_MAX_INSTANCE_STEP`], doors and beds move the body 285-370); a ratio at most [`ARRIVAL_MAX_RATIO`] (the worst of 200
/// natural seeds is 4.3). Any other metric, source, a teleport, or a larger ratio still fails. Reported with its numbers and this
/// reason, never hidden.
const ARRIVAL_SOURCES: [&str; 2] = ["walk", "stand"];
const ARRIVAL_METRIC: &str = "pos_acc";
const ARRIVAL_MAX_INSTANCE_STEP: f32 = RELOCATION_MIN;
const ARRIVAL_MAX_RATIO: f32 = 5.0;
const ARRIVAL_REASON: &str = "instance-relative pos_acc artifact; presented world path smooth";
const SNAP_REASON: &str = "source relocates the body (source pop passed through)";
/// Koshi glide overshoot:
/// `walk -> furo01` and `walk -> otama01`, bone `DynamicsBone`, metric `pos_acc`. A forced koshi pop with the instance
/// in place (never reached in natural play: 27 units at most over natural and builder runs) is glided by the layer, as every koshi
/// pop without a relocation is; the next boundary, a walk handoff (instance step 6.5-20 units), restarts the blend from the
/// presented position and velocity and the bone overshoots the target before it settles, a smooth path. CONFIRMED by per-frame dumps
/// (`--dump`, `DynamicsBone` under koshi): `furo01` seed 1791895437 frame 788, a 79 unit offset, overshoot 13.6 units (17%);
/// `otama01` seed 1791895437 frame 55, a 324 unit pop at the cycle's first walk, 24.8 units from its end and still moving 19 units
/// per update at the handoff, overshoot about 10 units. MEASURED `pos_acc` ratios in the 200-seed audit at 83457c0: 1.97 (`furo01`,
/// forced blend), 2.45 (`furo01`, forced hard), 2.10 (`otama01`, forced blend; the authoritative ratio is 1.65). Scope: the pairs of
/// [`GLIDE_PAIRS`] (data: one entry per observed pair), that bone and metric, a ratio at most [`GLIDE_MAX_RATIO`]. Reported with its
/// numbers, never hidden.
const GLIDE_PAIRS: [(&str, &str); 2] = [("walk", "furo01"), ("walk", "otama01")];
const GLIDE_BONE: &str = "DynamicsBone";
const GLIDE_MAX_RATIO: f32 = 2.5;
const GLIDE_REASON: &str = "koshi glide overshoot (a forced koshi pop glided, the handoff restarts it)";
/// Bed entry from a vacuum pose (the last 9 enforced rows of the forced matrix): `bodyVacRelease00`,
/// `bodyVacHandleL00` or `bodyVacReleaseP00` straight into `sleep03`, `sleep04` or `sleepUp00` in the forced `blend` matrix. The
/// instance relocates the body 369 units into the bed; that is no real teleport (see [`TELEPORT_REASON`]), so it blends as before
/// the cut and the layer's own lag lands in the thin `teL_e` tail: `pos_acc` 69.6-70.5 against the authoritative 51.1-51.3 (1.36
/// times). The game never queues these pairs (forced matrix only). Scope: those pairs, that bone and metric, a presentation at most
/// [`BED_ENTRY_MAX_VS_AUTH`] times the authoritative one (just above the observed 1.36). Reported with its numbers, never hidden.
const BED_ENTRY_FROM: [&str; 3] = ["bodyVacRelease00", "bodyVacHandleL00", "bodyVacReleaseP00"];
const BED_ENTRY_TO: [&str; 3] = ["sleep03", "sleep04", "sleepUp00"];
const BED_ENTRY_BONE: &str = "teL_e";
const BED_ENTRY_MAX_VS_AUTH: f32 = 1.5;
const BED_ENTRY_REASON: &str = "forced-only pair, never played; bed entry is not a teleport so it blends";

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

impl Scored {
    fn failing(&self) -> bool {
        matches!(self.verdict, Verdict::Uncured | Verdict::Introduced)
    }
    /// The shape of a failing row.
    fn shape(&self) -> Option<Shape> {
        self.failing().then(|| {
            if self.verdict == Verdict::Introduced || self.ratio > 1.25 * self.class_auth_ratio {
                Shape::Defect
            } else if self.ratio >= 0.9 * self.class_auth_ratio {
                Shape::Flip
            } else {
                Shape::Limit
            }
        })
    }
    /// The transition's from or to action really teleports Osaka (`openosaka_sim::registry::Entry::teleports`).
    fn teleports(&self) -> bool {
        [&self.from, &self.to]
            .into_iter()
            .any(|name| ENTRIES.iter().any(|entry| entry.action == name.as_str() && entry.teleports()))
    }
    /// Why the row is an accepted exception ([`ACCEPTED_SOURCE_SNAPS`], [`TELEPORT_REASON`], the instance handoff of
    /// [`ARRIVAL_SOURCES`], the glides of [`GLIDE_PAIRS`], the bed entry of [`BED_ENTRY_FROM`]), if it is.
    fn accepted(&self) -> Option<&'static str> {
        let shape = self.shape()?;
        if shape == Shape::Flip && ACCEPTED_SOURCE_SNAPS.iter().any(|&(from, to)| self.from == from && self.to == to) {
            Some(SNAP_REASON)
        } else if self.teleports()
            && (self.inst_step > RELOCATION_MIN || self.tr_peak > OFF_STAGE_MIN)
            && self.ratio <= TELEPORT_MAX_VS_AUTH * self.class_auth_ratio.max(1.0)
        {
            Some(TELEPORT_REASON)
        } else if GLIDE_PAIRS.contains(&(self.from.as_str(), self.to.as_str()))
            && self.metric == ARRIVAL_METRIC
            && self.bone == GLIDE_BONE
            && self.ratio <= GLIDE_MAX_RATIO
        {
            // Before the handoff rule (which no longer names bones and would take these rows too): the row keeps its own reason.
            Some(GLIDE_REASON)
        } else if ARRIVAL_SOURCES.contains(&self.from.as_str())
            && self.metric == ARRIVAL_METRIC
            && self.inst_step > POSITION_FLOOR
            && self.inst_step < ARRIVAL_MAX_INSTANCE_STEP
            && self.ratio <= ARRIVAL_MAX_RATIO
        {
            Some(ARRIVAL_REASON)
        } else if BED_ENTRY_FROM.contains(&self.from.as_str())
            && BED_ENTRY_TO.contains(&self.to.as_str())
            && self.metric == ARRIVAL_METRIC
            && self.bone == BED_ENTRY_BONE
            && self.ratio <= BED_ENTRY_MAX_VS_AUTH * self.class_auth_ratio
        {
            Some(BED_ENTRY_REASON)
        } else {
            None
        }
    }
}

struct Group {
    name: String,
    rows: Vec<Scored>,
    missing: usize,
    designated: usize,
    gate: Gate,
}

impl Group {
    fn failing(&self) -> usize {
        self.rows.iter().filter(|r| r.failing()).count()
    }
    fn count(&self, verdict: Verdict) -> usize {
        self.rows.iter().filter(|r| r.verdict == verdict).count()
    }
    /// The rows that fail the audit under the group's gate.
    fn gated(&self) -> Vec<&Scored> {
        self.rows
            .iter()
            .filter(|row| match self.gate {
                Gate::Strict => row.failing() && row.accepted().is_none(),
                Gate::DefectsOnly => row.shape() == Some(Shape::Defect) && row.accepted().is_none(),
            })
            .collect()
    }
    /// Failing rows by `[flip, limit, defect, teleport]` (see the report text).
    fn classes(&self) -> [usize; 4] {
        let mut out = [0; 4];
        for (row, shape) in self.rows.iter().filter_map(|row| row.shape().map(|shape| (row, shape))) {
            out[match shape {
                Shape::Defect => 2,
                Shape::Flip => 0,
                Shape::Limit => 1,
            }] += 1;
            out[3] += usize::from(row.teleport);
        }
        out
    }
}

fn json_row(out: &mut String, row: &Scored) {
    let _ = write!(
        out,
        "{{\"from\":\"{}\",\"to\":\"{}\",\"class\":\"{}\",\"teleport\":{},\"verdict\":\"{}\",\"ratio\":{:.3},\"ratio_raw\":{:.3},\"auth_ratio\":{:.3},\"class_auth_ratio\":{:.3},\
        \"metric\":\"{}\",\"bone\":\"{}\",\"peak\":{:.5},\"ref\":{:.5},\"instance_step\":{:.2},\"rel_step\":{:.4},\"rel_acc\":{:.4},\
        \"trans_step\":{:.4},\"overshoot_rot\":{:.5},\"overshoot_trans\":{:.4},\"settle_ms\":{:.1},\"unsettled\":{},\"source_pop\":{},\"reset_pop\":{},\"fail_global\":{},\"cloth_peak\":{:.2},\"body_mean_peak\":{:.2},\"body_max_peak\":{:.2},\"seed\":{},\"frame\":{}}}",
        row.from,
        row.to,
        row.class.name(),
        row.teleport,
        row.verdict.name(),
        row.ratio,
        row.ratio_raw,
        row.auth_ratio,
        row.class_auth_ratio,
        row.metric,
        row.bone,
        row.peak,
        row.reference,
        row.inst_step,
        row.rel_step,
        row.rel_acc,
        row.tr_peak,
        row.overshoot_rot,
        row.overshoot_tr,
        row.settle_ms,
        row.unsettled,
        row.source_pop,
        row.reset_pop,
        row.fail_global,
        row.cloth_peak,
        row.body_mean_peak,
        row.body_max_peak,
        row.seed,
        row.frame
    );
}

fn report(cfg: &Cfg, results: &[(bool, Vec<Group>)]) -> (String, String) {
    let mut json = String::new();
    let mut md = String::new();
    let _ = write!(
        json,
        "{{\"threshold\":{},\"reduction\":{},\"floors\":{:?},\"window_frames\":{},\"play_ms\":{},\"blend_frames\":{},\"modes\":[",
        cfg.threshold, cfg.reduction, cfg.floors, cfg.window, cfg.play_ms, cfg.blend
    );
    let _ = writeln!(
        md,
        "# Transition audit\n\nratio = presented peak / max(p99.9 ordinary motion of the from/to clips, floor); floors {:?} ({}); \
        threshold {}x; window {} frames; forced play {} ms, blend {} frames.\n\n\
        Verdicts: `pass` ratio <= threshold; `reduced` the authoritative pose pops (ratio_auth > threshold) and the presentation is <= {}x of it; \
        `uncured` source pops and the presentation does not reduce it enough; `introduced` source within threshold, presentation above. \
        failing = uncured + introduced. `teleports` counts transitions whose gameplay instance translation steps > {} units/frame (judged on local rotation only; the layer passes instance translation through by design).\n",
        cfg.floors,
        METRICS[..4].join("/"),
        cfg.threshold,
        cfg.window,
        cfg.play_ms,
        cfg.blend,
        cfg.reduction,
        cfg.teleport
    );
    for (mode_index, (smooth, groups)) in results.iter().enumerate() {
        if mode_index > 0 {
            json.push(',');
        }
        let mode = if *smooth { "on" } else { "off" };
        let _ = write!(json, "{{\"smooth_transitions\":\"{mode}\",\"groups\":[");
        let _ = writeln!(
            md,
            "## smooth_transitions={mode}\n\n|group|transitions|teleports|pass|reduced|uncured|introduced|failing|failing vs global|ratio p50|p90|p99|max|auth p50|auth max|reduction x p50|unsettled|missing|source pops|reset pops|settle ms p50|p99|max|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        for (group_index, group) in groups.iter().enumerate() {
            if group_index > 0 {
                json.push(',');
            }
            let sorted = |f: fn(&Scored) -> f32| {
                let mut v: Vec<f32> = group.rows.iter().map(f).collect();
                v.sort_by(f32::total_cmp);
                v
            };
            let (ratios, auths) = (sorted(|r| r.ratio), sorted(|r| r.auth_ratio));
            let mut worst: Vec<&Scored> = group.rows.iter().collect();
            worst.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
            worst.truncate(20);
            let unsettled = group.rows.iter().filter(|r| r.unsettled).count();
            let (source_pops, reset_pops) =
                (group.rows.iter().filter(|r| r.source_pop).count(), group.rows.iter().filter(|r| r.reset_pop).count());
            let failing_global = group.rows.iter().filter(|r| r.fail_global).count();
            let settles = sorted(|r| r.settle_ms);
            let mut reductions: Vec<f32> = group
                .rows
                .iter()
                .filter(|r| r.auth_ratio > cfg.threshold && r.ratio > 0.0)
                .map(|r| r.auth_ratio / r.ratio)
                .collect();
            reductions.sort_by(f32::total_cmp);
            let teleports = group.rows.iter().filter(|r| r.teleport).count();
            let counts =
                [Verdict::Pass, Verdict::Reduced, Verdict::Uncured, Verdict::Introduced].map(|v| group.count(v));
            let _ = write!(
                json,
                "{{\"name\":\"{}\",\"transitions\":{},\"designated\":{},\"missing\":{},\"teleports\":{},\"pass\":{},\"reduced\":{},\
                \"uncured\":{},\"introduced\":{},\"failing\":{},\"failing_global\":{},\"unsettled\":{},\"source_pops\":{},\"reset_pops\":{},\"settle_p50\":{:.1},\"settle_p99\":{:.1},\"settle_max\":{:.1},\
                \"ratio_p50\":{:.3},\"ratio_p90\":{:.3},\"ratio_p99\":{:.3},\
                \"ratio_max\":{:.3},\"auth_ratio_p50\":{:.3},\"auth_ratio_max\":{:.3},\"reduction_p50\":{:.2},\"worst20\":[",
                group.name,
                group.rows.len(),
                group.designated,
                group.missing,
                teleports,
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                group.failing(),
                failing_global,
                unsettled,
                source_pops,
                reset_pops,
                quantile(&settles, 0.5),
                quantile(&settles, 0.99),
                quantile(&settles, 1.0),
                quantile(&ratios, 0.5),
                quantile(&ratios, 0.9),
                quantile(&ratios, 0.99),
                quantile(&ratios, 1.0),
                quantile(&auths, 0.5),
                quantile(&auths, 1.0),
                quantile(&reductions, 0.5)
            );
            let _ = writeln!(
                md,
                "|{}|{}|{}|{}|{}|{}|{}|{}|{}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.1}|{}|{}|{}|{}|{:.0}|{:.0}|{:.0}|",
                group.name,
                group.rows.len(),
                teleports,
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                group.failing(),
                failing_global,
                quantile(&ratios, 0.5),
                quantile(&ratios, 0.9),
                quantile(&ratios, 0.99),
                quantile(&ratios, 1.0),
                quantile(&auths, 0.5),
                quantile(&auths, 1.0),
                quantile(&reductions, 0.5),
                unsettled,
                group.missing,
                source_pops,
                reset_pops,
                quantile(&settles, 0.5),
                quantile(&settles, 0.99),
                quantile(&settles, 1.0)
            );
            for (k, row) in worst.iter().enumerate() {
                if k > 0 {
                    json.push(',');
                }
                json_row(&mut json, row);
            }
            json.push(']');
            let classes = group.classes();
            let _ = write!(
                json,
                ",\"classes\":{{\"flip\":{},\"limit\":{},\"defect\":{},\"failing_teleports\":{}}}",
                classes[0], classes[1], classes[2], classes[3]
            );
            let _ = write!(
                json,
                ",\"gate\":\"{}\",\"gated\":{},\"accepted\":{}",
                group.gate.name(),
                group.gated().len(),
                group.rows.iter().filter(|row| row.accepted().is_some()).count()
            );
            if cfg.table {
                json.push_str(",\"table\":[");
                for (k, row) in group.rows.iter().enumerate() {
                    if k > 0 {
                        json.push(',');
                    }
                    json_row(&mut json, row);
                }
                json.push(']');
            }
            json.push('}');
        }
        json.push_str("]}");
        let _ = writeln!(
            md,
            "\nFailing transitions by class: `flip` the presented peak stays within 0.9-1.25x of the authoritative pop (a source pop, mostly an instance \
            teleport flipping a limb through pi, that the layer passes through and mode off shows with the same metric); `limit` reduced, but by less than {}x \
            (the cubic's limit); `defect` the layer adds more than 1.25x of the authoritative pop, or pops where the authoritative pose does not.\n\n\
            |group|gate|failing|flip|limit|defect|of which teleport|fail the gate|accepted|\n|---|---|---|---|---|---|---|---|---|",
            1.0 / cfg.reduction
        );
        for group in groups {
            let classes = group.classes();
            let _ = writeln!(
                md,
                "|{}|{}|{}|{}|{}|{}|{}|{}|{}|",
                group.name,
                group.gate.name(),
                group.failing(),
                classes[0],
                classes[1],
                classes[2],
                classes[3],
                group.gated().len(),
                group.rows.iter().filter(|row| row.accepted().is_some()).count()
            );
        }
        let _ = writeln!(
            md,
            "\nAccepted exceptions (`ACCEPTED_SOURCE_SNAPS`, the real teleports and the walk arrival; listed, not hidden):\n\n\
            |group|from|to|bone|metric|ratio|raw ratio (no floor)|auth|inst step|seed|frame|reason|\n|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        let mut listed = std::collections::BTreeMap::<(&str, &str), usize>::new();
        for group in groups {
            for (row, reason) in group.rows.iter().filter_map(|row| row.accepted().map(|reason| (row, reason))) {
                let count = listed.entry((group.name.as_str(), reason)).or_insert(0);
                *count += 1;
                if *count > ACCEPTED_LISTED {
                    continue;
                }
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{}|{}|{:.1}|{:.1}|{:.1}|{:.1}|{}|{}|{}|",
                    group.name,
                    row.from,
                    row.to,
                    row.bone,
                    row.metric,
                    row.ratio,
                    row.ratio_raw,
                    row.auth_ratio,
                    row.inst_step,
                    row.seed,
                    row.frame,
                    reason
                );
            }
        }
        for ((group, reason), count) in listed.iter().filter(|(_, count)| **count > ACCEPTED_LISTED) {
            let _ = writeln!(
                md,
                "|{group}|... {} more rows of this reason ({count} in all; the JSON table has every row)||||||||||{reason}|",
                count - ACCEPTED_LISTED
            );
        }
        let _ = writeln!(md, "\nWorst 20 per group (by presented ratio):\n");
        for group in groups {
            let mut worst: Vec<&Scored> = group.rows.iter().collect();
            worst.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
            let _ = writeln!(
                md,
                "### {} ({mode})\n\n|from|to|class|T|verdict|ratio|raw ratio (no floor)|auth|metric|bone|peak|ref|inst step|settle ms|\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|",
                group.name
            );
            for row in worst.iter().take(20) {
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{}|{:.4}|{:.4}|{:.1}|{:.0}|",
                    row.from,
                    row.to,
                    row.class.name(),
                    if row.teleport { "T" } else { "" },
                    row.verdict.name(),
                    row.ratio,
                    row.ratio_raw,
                    row.auth_ratio,
                    row.metric,
                    row.bone,
                    row.peak,
                    row.reference,
                    row.inst_step,
                    row.settle_ms
                );
            }
            md.push('\n');
        }
        let _ = writeln!(
            md,
            "\nGarment reach and presented-body deviation (world units; ordinary play stays under {} for the garment): \
            transitions over the limit, then the worst 5 of each group.\n",
            cfg.cloth_limit
        );
        for group in groups {
            let over = group.rows.iter().filter(|row| row.cloth_peak > cfg.cloth_limit).count();
            let _ = writeln!(
                md,
                "### {} ({mode}): {over} of {} over the garment limit\n\n|from|to|T|cloth reach|body mean|body max|seed|frame|\n|---|---|---|---|---|---|---|---|",
                group.name,
                group.rows.len()
            );
            let mut worst: Vec<&Scored> = group.rows.iter().collect();
            worst.sort_by(|a, b| b.cloth_peak.total_cmp(&a.cloth_peak));
            for row in worst.iter().take(5) {
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{}|",
                    row.from,
                    row.to,
                    if row.teleport { "T" } else { "" },
                    row.cloth_peak,
                    row.body_mean_peak,
                    row.body_max_peak,
                    row.seed,
                    row.frame
                );
            }
            worst.sort_by(|a, b| b.body_max_peak.total_cmp(&a.body_max_peak));
            for row in worst.iter().take(5) {
                let _ = writeln!(
                    md,
                    "|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{} (by body)|",
                    row.from,
                    row.to,
                    if row.teleport { "T" } else { "" },
                    row.cloth_peak,
                    row.body_mean_peak,
                    row.body_max_peak,
                    row.seed,
                    row.frame
                );
            }
            md.push('\n');
        }
    }
    json.push_str("]}");
    (json, md)
}

/// Runs the audit for every mode of `cfg`: the natural seeds, the natural-sequence group and the forced matrix, scores them
/// against the ordinary-motion references, and returns the report files and the failed gates.
#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
pub(super) fn run(cfg: &Cfg<'_>) -> Result<AuditOutput, String> {
    let started = std::time::Instant::now();
    let mut collected: Vec<(bool, Vec<Output>, Vec<(String, Gate, Output)>)> = vec![];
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
                parts.push(natural(cfg, smooth, 1791895437_u32.wrapping_add(index as u32 * 7919))?);
            }
            Ok(merge(parts))
        })?;
        eprintln!("[audit] smooth={smooth} natural done at {:?}", started.elapsed());
        let mut forced_out = vec![];
        if cfg.sequence {
            let out = merge(parallel(cfg.threads, |worker| sequence(cfg, smooth, worker, cfg.threads))?);
            eprintln!(
                "[audit] smooth={smooth} natural-sequence done at {:?}: {} pairs queued, {} transitions",
                started.elapsed(),
                out.designated,
                out.raws.len()
            );
            forced_out.push(("natural-sequence".to_string(), Gate::Strict, out));
        }
        if cfg.forced {
            for class in [Class::Blend, Class::Hard] {
                let out = parallel(cfg.threads, |worker| forced(cfg, smooth, class, worker, cfg.threads))?;
                forced_out.push((format!("forced/{}", class.name()), Gate::DefectsOnly, merge(out)));
                eprintln!("[audit] smooth={smooth} forced {class:?} done at {:?}", started.elapsed());
            }
        }
        collected.push((smooth, natural_out, forced_out));
    }
    let reference_of = |smooth: bool| -> Result<RefStore, String> {
        let source = collected
            .iter()
            .find(|c| !c.0)
            .or_else(|| collected.iter().find(|c| c.0 == smooth))
            .ok_or("no mode ran")?;
        let mut refs = RefStore::default();
        for o in &source.1 {
            refs.merge(o.refs.clone());
        }
        for (_, _, o) in &source.2 {
            refs.merge(o.refs.clone());
        }
        Ok(refs)
    };
    let mut results = vec![];
    for (smooth, natural_out, forced_out) in &collected {
        let refs = reference_of(*smooth)?;
        let bones = natural_out.iter().map(|o| &o.bones).find(|b| !b.is_empty()).cloned().unwrap_or_default();
        let mut groups = vec![];
        let mut natural_rows: Vec<Scored> =
            natural_out.iter().flat_map(|o| o.raws.iter()).map(|r| score(r, &refs, cfg, &bones)).collect();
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
        for (name, gate, out) in forced_out {
            let rows = out.raws.iter().map(|r| score(r, &refs, cfg, &bones)).collect();
            groups.push(Group {
                name: name.clone(),
                rows,
                missing: out.missing,
                designated: out.designated,
                gate: *gate,
            });
        }
        results.push((*smooth, groups));
    }
    let (mut json, mut md) = report(cfg, &results);
    // The ordinary-motion distribution the ratios are measured against (global per bone, all clips pooled).
    let ordinary = reference_of(order[0])?;
    let bones = collected
        .iter()
        .flat_map(|c| c.1.iter())
        .map(|o| &o.bones)
        .find(|b| !b.is_empty())
        .cloned()
        .unwrap_or_default();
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
        "## Ordinary motion p99.9 per frame (global per bone; 12 largest pos_step of {} bones)\n\n|bone|samples|rot_step|pos_step|rot_acc|pos_acc|\n|---|---|---|---|---|---|",
        bones.len()
    );
    for (bone, v, n) in table.iter().take(12) {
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

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT); heavy audit, see module docs"]
fn transition_audit() {
    let output = super::audit::transition_audit(super::tests::content(), &TransitionAuditOptions::default()).unwrap();
    super::audit::finish("openosaka-transition-audit", &output);
}

#[test]
fn mode_lists_take_on_and_off_only() {
    assert_eq!(switch_list("modes", "off,on").unwrap(), [false, true]);
    assert_eq!(switch_list("modes", " on ").unwrap(), [true]);
    for bad in ["", "on,maybe", "none", "on,,off"] {
        let error = switch_list("modes", bad).unwrap_err();
        assert!(error.contains("`modes` must list on and/or off"), "{bad:?}: {error}");
    }
}

#[test]
fn rotation_vector_and_histogram_helpers() {
    let a = rot3(&unit_scale(&[0.0; 9]));
    let b = rot3(&unit_scale(&[0.0, 0.0, 0.0, 0.3, 0.0, 0.0, 1.0, 1.0, 1.0]));
    assert!((norm(rel_vec(&a, &b)) - 0.3).abs() < 1e-5);
    assert!(norm(rel_vec(&b, &b)) < 1e-6);
    let mut hist = Hist::new();
    for v in 1..=1000 {
        hist.add(v as f32 * 0.001);
    }
    let q = hist.quantile(0.999);
    assert!((0.999..1.2).contains(&q), "{q}");
}

#[test]
fn script_pairs_join_the_pose_bearing_commands_only() {
    let command = |name: &'static str| Command { name, params: vec![] };
    let script = Script {
        key: "test",
        commands: ["blend", "walk", "blend", "washHands00", "changeAcce", "washHands01", "wait"].map(command).to_vec(),
    };
    let named: Vec<(&str, &str)> =
        script_pairs(&script).into_iter().map(|(from, to)| (ENTRIES[from].action, ENTRIES[to].action)).collect();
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
    assert_eq!(teleport("teleporter00", "rot_acc", "udeR2", 236.0).accepted(), Some(TELEPORT_REASON), "the teleporter");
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
            [from, to].iter().all(|name| ENTRIES.iter().any(|entry| entry.action == *name)),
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
