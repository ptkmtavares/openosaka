//! The transition and dress audits as library entry points: option structs whose `Default` is the audit's standard run, and
//! the entry functions that run an audit on an opened [`ContentStore`] and return its report files and failed gates.
//!
//! The audits themselves live in `transition_audit` and `dress_audit`; this module is their only public face
//! (`openosaka_runtime::debug`, driven by `openosaka debug audit`). Nothing here reads the environment: every
//! knob is a field.
use super::transition_audit as transitions;
use openosaka_content::ContentStore;

/// `with_world` for the audits, whose closures fail with boxed errors of their own.
pub(super) fn with_world<R>(
    spec: crate::world::WorldSpec<'_>,
    run: impl FnOnce(crate::world::WorldInput<'_>) -> Result<R, Box<dyn std::error::Error>>,
) -> Result<R, Box<dyn std::error::Error>> {
    crate::world::with_world(spec, run)
}

/// The value at quantile `q` of the ascending `sorted`, the nearest rank over `len - 1` steps; `0` when it is empty.
pub(super) fn nearest_rank(sorted: &[f32], q: f64) -> f32 {
    if sorted.is_empty() { 0.0 } else { sorted[(((sorted.len() - 1) as f64) * q).round() as usize] }
}

/// Default number of natural seeds of the transition audit.
const TRANSITION_SEEDS: u32 = 20;
/// Default updates per natural seed of either audit: 10 game minutes at 60 Hz.
const AUDIT_UPDATES: u32 = 36_000;
/// Default frames of the blend marker between two forced clips.
const BLEND_FRAMES: f32 = 30.0;
/// Default frames after a transition that are judged (0.5 s).
const WINDOW_FRAMES: usize = 30;
/// Default verdict threshold: a transition fails above this many times the p99.9 of ordinary motion.
const THRESHOLD: f32 = 1.5;
/// Default share of an authoritative pop a presentation may keep and still count as reduced.
const REDUCTION: f32 = 0.5;
/// Default instance step per frame (world units) above which a transition is a teleport.
const TELEPORT: f32 = 8.0;
/// Default garment reach (world units) above which a transition is reported as a stretched garment: ordinary play stays
/// below about 55.
const CLOTH_LIMIT: f32 = 80.0;
/// Default natural seeds of the dress audit.
const DRESS_SEEDS: u32 = 12;
/// Default sampling period of the dress audit, in updates.
const DRESS_EVERY: u32 = 4;
/// Default share of the forced pairs the dress audit keeps: one in this many.
const DRESS_FORCED_STRIDE: usize = 8;
/// Default rows of the worst-instant tables of the dress audit.
const DRESS_LIST: usize = 30;

/// Why an audit could not run: a malformed option, a world that does not build or fails while it runs, or a drive that stalls.
/// A gate that fails is not an error: it is in [`AuditOutput::failures`]. The texts are what `openosaka debug audit` prints.
#[derive(Debug)]
pub enum AuditError {
    /// An option does not hold what its syntax asks for: `` `option` must expected, found `found` ``.
    BadOption {
        /// The option, as its `--flag` is named.
        option: &'static str,
        /// What the option must be, as the rest of the sentence.
        expected: &'static str,
        /// What it was given.
        found: String,
    },
    /// One item of a list option is malformed: `` `option`: `item` is not shape ``.
    BadItem {
        /// The option, as its `--flag` is named.
        option: &'static str,
        /// The offending item.
        item: String,
        /// What an item must look like.
        shape: &'static str,
    },
    /// An option names a clip the registry does not have (only a pose-bearing one when `pose_bearing`).
    UnknownClip {
        /// The option, as its `--flag` is named.
        option: &'static str,
        /// Whether only the clips that carry the actor's pose qualify.
        pose_bearing: bool,
        /// The name that matched nothing.
        name: String,
    },
    /// `pair` names two clips that no forced cycle plays one after the other.
    PairInNoCycle {
        /// The pair, as given.
        pair: String,
    },
    /// `dump` names a directory as well as a file-name prefix.
    DumpPrefix,
    /// A world failed to build or to run.
    World {
        /// Which run it was: the kind, the seed or the worker.
        context: String,
        /// The world's own error, rendered (it crosses threads).
        cause: String,
    },
    /// A world pass failed.
    Pass {
        /// The world's own error, rendered.
        cause: String,
    },
    /// The scene could not observe the body.
    Observe {
        /// The scene's own error, rendered.
        cause: String,
    },
    /// The controller refused a command a drive queued.
    Rejected {
        /// The script the command belongs to, when it has one.
        script: Option<&'static str>,
        /// The command's name.
        command: &'static str,
    },
    /// The controller refused the blend marker of a forced drive.
    BlendRejected,
    /// A drive ended without reaching its last clip.
    Stalled {
        /// The controller's state, as a sentence.
        detail: String,
    },
    /// The world's objects are not in the order of the registry table the audit indexes by.
    RegistryOrder {
        /// The first index that differs.
        index: usize,
        /// The action the table names there.
        action: &'static str,
    },
    /// An audit worker thread panicked.
    WorkerPanicked,
    /// The audit was given no mode to run.
    NoMode,
}

impl std::fmt::Display for AuditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadOption { option, expected, found } => write!(f, "`{option}` must {expected}, found `{found}`"),
            Self::BadItem { option, item, shape } => write!(f, "`{option}`: `{item}` is not {shape}"),
            Self::UnknownClip { option, pose_bearing, name } => {
                let kind = if *pose_bearing { "pose-bearing clip" } else { "clip" };
                write!(f, "`{option}`: no {kind} named `{name}`")
            }
            Self::PairInNoCycle { pair } => {
                write!(f, "`pair`: {pair} is in no forced cycle (is `forced-stride` too large?)")
            }
            Self::DumpPrefix => f.write_str("`dump` is a file-name prefix: it must not contain a directory"),
            Self::World { context, cause } => write!(f, "{context}: {cause}"),
            Self::Pass { cause } => write!(f, "a world pass failed: {cause}"),
            Self::Observe { cause } => write!(f, "observing the body failed: {cause}"),
            Self::Rejected { script: Some(script), command } => write!(f, "{script}: {command} was rejected"),
            Self::Rejected { script: None, command } => write!(f, "{command} was rejected"),
            Self::BlendRejected => f.write_str("the blend marker was rejected"),
            Self::Stalled { detail } => f.write_str(detail),
            Self::RegistryOrder { index, action } => {
                write!(f, "object order differs from the registry table at {index} ({action})")
            }
            Self::WorkerPanicked => f.write_str("an audit worker panicked"),
            Self::NoMode => f.write_str("no mode ran"),
        }
    }
}

impl std::error::Error for AuditError {}

/// What an audit produced.
#[derive(Debug, Default)]
pub struct AuditOutput {
    /// The report files `(file name, contents)`; the caller decides where they go.
    pub files: Vec<(String, String)>,
    /// The enforced gates that failed, one line each. Empty when the audit passed.
    pub failures: Vec<String>,
}

/// Options of the transition audit. `Default` is the standard run (20 natural seeds, the forced matrix, both modes).
///
/// Text options use the documented value syntax; a malformed one is an error of the run, not ignored.
#[derive(Clone, Debug)]
pub struct TransitionAuditOptions {
    /// Smooth-transition modes to run: a comma list of `on` and `off`. The `off` run supplies the ordinary-motion
    /// references, so run both for the standard verdicts.
    pub modes: String,
    /// Natural seeds stepped.
    pub seeds: u32,
    /// Updates stepped per natural seed.
    pub updates: u64,
    /// Run the forced matrix (every ordered pair of pose-bearing clips).
    pub forced: bool,
    /// Keep one in this many forced pairs (at least 1).
    pub forced_stride: usize,
    /// Milliseconds each forced clip plays; 0 queues the clips without a duration token, so each plays to its end.
    pub play_ms: f32,
    /// Frames of the blend marker between forced clips.
    pub blend: f32,
    /// Frames after a transition that are judged.
    pub window: usize,
    /// Run the natural-sequence group (the builders' own queues).
    pub sequence: bool,
    /// Comma list of script keys for the natural-sequence group; `None` plays every script.
    pub scripts: Option<String>,
    /// A transition fails above this many times the p99.9 of the ordinary motion of its clips.
    pub threshold: f32,
    /// A presentation that pops at most this share of the authoritative pop counts as reduced.
    pub reduction: f32,
    /// Instance step per frame (world units) above which position metrics around it are not judged and the transition is
    /// flagged as a teleport.
    pub teleport: f32,
    /// Floors of the reference of `rot_step,pos_step,rot_acc,pos_acc` (radians, world units); `None` keeps the defaults.
    pub floors: Option<String>,
    /// Garment reach (world units) above which a transition is a stretched garment.
    pub cloth_limit: f32,
    /// Worker threads; `None` uses the cores, at most 8.
    pub threads: Option<usize>,
    /// Smooth modes whose failures fail the audit: a comma list of `on` and `off`, or `none`.
    pub enforce: String,
    /// Put the full per-pair table in the JSON.
    pub table: bool,
    /// Judge every frame and use the plain series (the pre-scope verdict).
    pub plain: bool,
    /// Restore the earlier position rules, to compare numbers across the tightening.
    pub loose: bool,
    /// Print the per-frame metrics of pairs: `from,to[:bone][;from,to[:bone]...]` (`bone` is an index).
    pub dump: Option<String>,
    /// With `dump`: only the cluster that starts at this frame.
    pub dump_frame: Option<usize>,
    /// With `dump`: the bone index to dump when the pair names none (default: the largest position acceleration).
    pub dump_bone: Option<usize>,
    /// Print the reference behind the worst ratio of pairs: `from,to[;from,to...]`.
    pub explain: Option<String>,
    /// Print the index, name and parent of every bone.
    pub list_bones: bool,
    /// Forced group only: replay the owning worker's cycles up to the pair `from,to`; with three or more names, that
    /// sequence alone.
    pub pair: Option<String>,
}

impl Default for TransitionAuditOptions {
    fn default() -> Self {
        Self {
            modes: "off,on".to_string(),
            seeds: TRANSITION_SEEDS,
            updates: u64::from(AUDIT_UPDATES),
            forced: true,
            forced_stride: 1,
            play_ms: transitions::DEFAULT_PLAY_MS,
            blend: BLEND_FRAMES,
            window: WINDOW_FRAMES,
            sequence: true,
            scripts: None,
            threshold: THRESHOLD,
            reduction: REDUCTION,
            teleport: TELEPORT,
            floors: None,
            cloth_limit: CLOTH_LIMIT,
            threads: None,
            enforce: "on".to_string(),
            table: true,
            plain: false,
            loose: false,
            dump: None,
            dump_frame: None,
            dump_bone: None,
            explain: None,
            list_bones: false,
            pair: None,
        }
    }
}

/// Options of the dress audit. `Default` is the standard run (12 natural seeds in the three dress modes).
#[derive(Clone, Debug)]
pub struct DressAuditOptions {
    /// Natural seeds stepped (the transition audit's seed sequence).
    pub seeds: u32,
    /// Updates stepped per natural seed.
    pub updates: u32,
    /// Sample every this many updates (at least 1).
    pub every: u32,
    /// Run the natural-sequence group (the builders' own queues).
    pub sequence: bool,
    /// Run the forced pairs (blend class).
    pub forced: bool,
    /// Keep one in this many forced pairs (at least 1).
    pub forced_stride: usize,
    /// Worker threads; `None` uses the cores, at most 8.
    pub threads: Option<usize>,
    /// Rows of the worst-instant tables of the markdown.
    pub list: usize,
    /// Dress modes to run: a comma list of `modern`, `modern-nosmooth` and `original`.
    pub modes: String,
    /// Only write the facts of the dress and the body (`dress-facts.md`), no audit.
    pub facts: bool,
    /// Write `dress-spots.json` instead of the audit: `seed:update[,seed:update...]`, the screen box of the dress and the
    /// lower legs at each natural-seed instant.
    pub spots: Option<String>,
    /// Canvas of `spots` and `pairs`: `small`, `medium` or `big`.
    pub canvas: String,
    /// Write `dress-pairs.json` instead of the audit: `from>to[,from>to...]`, the replay of each forced pair as the MCP
    /// server plays it (the first of `modes`).
    pub pairs: Option<String>,
    /// Also write the natural-group samples as `<prefix>.<mode>.tsv` files, for comparing two audits. A file-name prefix,
    /// no directory.
    pub dump: Option<String>,
    /// The knobs the forced and sequence groups share with the transition audit (`play_ms`, `blend`, `window`, `scripts`).
    pub transition: TransitionAuditOptions,
}

impl Default for DressAuditOptions {
    fn default() -> Self {
        Self {
            seeds: DRESS_SEEDS,
            updates: AUDIT_UPDATES,
            every: DRESS_EVERY,
            sequence: true,
            forced: false,
            forced_stride: DRESS_FORCED_STRIDE,
            threads: None,
            list: DRESS_LIST,
            modes: "modern,modern-nosmooth,original".to_string(),
            facts: false,
            spots: None,
            canvas: "big".to_string(),
            pairs: None,
            dump: None,
            transition: TransitionAuditOptions::default(),
        }
    }
}

/// Runs the transition audit: discontinuities of the presented pose at every animation boundary, for smooth transitions on
/// and off. `Err` only when the audit cannot run (bad option, a world that does not build, a drive that stalls); gates that
/// fail are in [`AuditOutput::failures`].
pub fn transition_audit(content: &ContentStore, options: &TransitionAuditOptions) -> Result<AuditOutput, AuditError> {
    transitions::run(&transitions::Cfg::new(content, options)?)
}

/// Runs the dress audit (what the eye sees of the modern dress on the presented pose). `Err` only when the audit cannot
/// run; the dress audit enforces no gate, so [`AuditOutput::failures`] stays empty.
pub fn dress_audit(content: &ContentStore, options: &DressAuditOptions) -> Result<AuditOutput, AuditError> {
    super::dress_audit::run(content, options)
}

/// What the `#[ignore]`d audit tests do with an audit's output: write its files under the temp directory `name` and
/// assert that no gate failed.
#[cfg(test)]
pub(super) fn finish(name: &str, output: &AuditOutput) {
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in &output.files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    eprintln!("[audit] wrote {} files to {}", output.files.len(), dir.display());
    assert!(output.failures.is_empty(), "the audit gates failed:\n{}", output.failures.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The defaults are the standard runs the audits had as environment knobs; the gate is the default transition run.
    #[test]
    fn the_default_options_are_the_standard_runs() {
        let t = TransitionAuditOptions::default();
        assert_eq!((t.modes.as_str(), t.enforce.as_str(), t.seeds, t.updates), ("off,on", "on", 20, 36_000));
        assert_eq!((t.forced, t.forced_stride, t.sequence, t.table), (true, 1, true, true));
        assert_eq!((t.play_ms, t.blend, t.window), (600.0, 30.0, 30));
        assert_eq!((t.threshold, t.reduction, t.teleport, t.cloth_limit), (1.5, 0.5, 8.0, 80.0));
        assert!(t.threads.is_none() && t.scripts.is_none() && t.floors.is_none() && t.pair.is_none());
        assert!(!t.plain && !t.loose && !t.list_bones);
    }

    #[test]
    fn the_default_dress_options_are_the_standard_run() {
        let d = DressAuditOptions::default();
        assert_eq!((d.seeds, d.updates, d.every, d.list), (12, 36_000, 4, 30));
        assert_eq!((d.sequence, d.forced, d.forced_stride, d.facts), (true, false, 8, false));
        assert_eq!((d.modes.as_str(), d.canvas.as_str()), ("modern,modern-nosmooth,original", "big"));
        assert!(d.spots.is_none() && d.pairs.is_none() && d.dump.is_none() && d.threads.is_none());
        assert_eq!(d.transition.play_ms, 600.0);
    }
}
