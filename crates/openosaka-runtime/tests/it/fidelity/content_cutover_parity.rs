//! What the actor shows, against the original: the `osaka_face` selector sequence, the render gate and the type-14
//! values of every pose transform, and the sound cues, per update of each flow (walk, sit, sleep, TV, shop purchase,
//! ending) and of every clip and wrapper action of the registry played alone. The content pipeline (`ContentStore`: the
//! imported `content/base` GLB/Opus), composed as `openosaka-runtime` composes it, must reproduce the observations of the
//! original-pack pipeline frozen in `$OPENOSAKA_RUNTIME/content-cutover/reference.json` (section
//! `scenario3_face_visibility`) before the packs were removed; everything compares exactly. The reference is read
//! only: a missing file or section fails, it is never regenerated.
//!
//! The other contracts (animation periods, sound fires, cloth and hair bounds, shop and ending progression) are covered by
//! `openosaka-import` `content_anim`, `openosaka-app` `sim_original`, `openosaka-scene` `content_assets` and the session
//! tests in this crate, which read the original data directly.
use openosaka_sim::layer::Layers;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_content::{ContentStore, ModelAsset};
use openosaka_import::original::save::SaveFile;
use openosaka_rules::Ruleset;
use openosaka_scene::Catalog;
use openosaka_sim::action::{ActionOrigin, Actor, Command, Params, expand_script};
use openosaka_sim::choice::Facts;
use openosaka_sim::registry::{self, Kind};
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::supplier::History;
use openosaka_sim::world::WorldClock;
use openosaka_sim::{AudioEvent, Rng, Tables};
use serde_json::json;

use super::reference::{Fnv, assert_matches_reference, base_content};

/// Captured 640x480 client pixel of the visible "Click me to Buy" sign (`openosaka-sim` `tests/it/shopping.rs`).
const HIT: ShopInput = ShopInput { click: Some((68, 172)), viewport: (640, 480) };
/// Seed and clock of the controlled ending run (`openosaka-sim` `tests/it/ending.rs`, `audio_events.rs`).
const ENDING_SEED: u32 = 1_791_478_514;
const ENDING_CLOCK: f32 = 75_540.0;
/// Seed of the autonomous shop run (`openosaka-sim` `tests/it/shopping.rs`: the TV shop opens near update 6350).
const SHOP_SEED: u32 = 1;
/// RNG seed of the scripted expansions; the value the reference was frozen with.
const SCRIPT_SEED: u32 = 0x5eed_0007;
/// RNG seed of the `sit` flow: both chair rides end at their last draw without a second `chairRide00` or a fall, the
/// commands the reference was frozen with.
const SIT_SEED: u32 = 0x5eed_0020;
const MAX_STEPS: usize = 60_000;
/// Updates kept after a flow's last event (purchase, scene hand-back, idle controller).
const POST_STEPS: usize = 600;
/// Cap per clip of the per-clip sweep.
const CLIP_MAX_STEPS: usize = 20_000;

// --- Pipeline --------------------------------------------------------------------------------------------------

static STORE: LazyLock<ContentStore> = LazyLock::new(|| ContentStore::open(base_content()).expect("open base content"));

/// The rows of the built-in rules the pipeline plays.
static TABLES: LazyLock<Tables<'static>> = LazyLock::new(|| Tables::of(Ruleset::builtin()));

/// The scene's catalogs of the built-in rules.
static CATALOG: LazyLock<Catalog<'static>> = LazyLock::new(|| Catalog::of(Ruleset::builtin()));

static SAVE_BYTES: LazyLock<Vec<u8>> = LazyLock::new(crate::support::reference_image);

/// Scene props whose transforms actor groups animate, chosen as `openosaka-runtime`'s `with_world` does: the
/// autonomous models other than OSAKA and the garments.
fn prop_names() -> Vec<&'static str> {
    CATALOG
        .autonomous_models()
        .iter()
        .copied()
        .filter(|name| *name != "OSAKA" && !CATALOG.autonomous_garment_models().contains(name))
        .collect()
}

struct Content {
    osaka: ModelAsset,
    props: Vec<ModelAsset>,
}

static CONTENT: LazyLock<Content> = LazyLock::new(|| {
    let load = |name: &str| STORE.load_model(name).unwrap_or_else(|error| panic!("content model {name}: {error}"));
    Content { osaka: load("OSAKA"), props: prop_names().into_iter().map(load).collect() }
});

fn simulation(save: &SaveFile<'_>, start: Start) -> Simulation<'static> {
    let progress = save.progress();
    let props: Vec<&'static ModelAsset> = CONTENT.props.iter().collect();
    Simulation::new(&TABLES, &STORE, &CONTENT.osaka, &props, &progress, start).expect("content simulation")
}

/// Stored action origins (`0044c840`) of the registry, for the scripted expansions.
static ORIGINS: LazyLock<Vec<ActionOrigin<'static>>> = LazyLock::new(|| {
    let props: Vec<&'static ModelAsset> = CONTENT.props.iter().collect();
    registry::build(&TABLES, &STORE, &CONTENT.osaka, &props, Layers::ORIGINAL).expect("content registry").origins
});

fn reference_save() -> SaveFile<'static> {
    let save = openosaka_content::native_save::parse_native_save(&SAVE_BYTES).expect("parse synthetic native profile");
    SaveFile {
        preamble: 0x10000,
        outer_state_words: save.camera_words,
        actor_scalar_word: save.balance,
        items: save.items,
    }
}

/// The reference save with all 84 normal receivers owned and `ending` unowned (`openosaka-sim` `tests/it/ending.rs`).
fn ending_save() -> SaveFile<'static> {
    let save = reference_save();
    let items = save
        .items
        .iter()
        .map(|item| SavedItem {
            key: item.key,
            status: u32::from(!matches!(item.key, ItemKey::Ansi(name) if name == "ending".as_bytes())),
        })
        .collect();
    SaveFile {
        preamble: save.preamble,
        outer_state_words: save.outer_state_words,
        actor_scalar_word: save.actor_scalar_word,
        items,
    }
}

// --- Traces ----------------------------------------------------------------------------------------------------

/// Everything the pipeline observed in one flow. Gates and the face selector are kept as change lists (the first
/// step records every value).
#[derive(Debug, Default)]
struct Trace {
    steps: usize,
    /// `(step, event)` of `Simulation::audio_events`, cleared after every step.
    sounds: Vec<(usize, AudioEvent<'static>)>,
    /// `(step, osaka_face bits)` whenever the held `osaka_face` selector changes.
    faces: Vec<(usize, Option<u32>)>,
    /// `(step, transform, render gate bits, texture_selector bits)` whenever a transform's visibility or texture_selector value changes.
    gates: Vec<(usize, String, u32, Option<u32>)>,
    /// Named steps of the flow (`opened`, `click`, `created`, `finished`, `idle`).
    marks: BTreeMap<&'static str, usize>,
    previous_gates: Vec<(u32, Option<u32>)>,
    previous_face: Option<Option<u32>>,
}

impl Trace {
    fn step(&mut self, sim: &mut Simulation<'static>, input: ShopInput) {
        let step = self.steps;
        sim.step(INTERVAL_MS, input).expect("simulation step");
        self.sounds.extend(sim.audio_events().iter().map(|&event| (step, event)));
        sim.clear_audio_events();
        let face = sim.actor().pose.held_texture_selector("osaka_face").map(f32::to_bits);
        if self.previous_face != Some(face) {
            self.faces.push((step, face));
            self.previous_face = Some(face);
        }
        // The window or the session would take the save request after every update; the frozen flows did.
        drop(sim.take_save_request());
        let transforms = sim.actor().pose.transforms();
        if self.previous_gates.len() != transforms.len() {
            self.previous_gates = vec![(u32::MAX, Some(u32::MAX)); transforms.len()];
        }
        for (transform, previous) in transforms.iter().zip(&mut self.previous_gates) {
            let value = (transform.render_gate().to_bits(), transform.texture_selector().map(f32::to_bits));
            if *previous != value {
                self.gates.push((step, transform.name().to_owned(), value.0, value.1));
                *previous = value;
            }
        }
        self.steps += 1;
    }

    fn sound_list(&self) -> Vec<String> {
        self.sounds.iter().map(|(step, event)| format!("{step}:{event:?}")).collect()
    }
    fn face_list(&self) -> Vec<String> {
        self.faces
            .iter()
            .map(|(step, face)| format!("{step}:{}", face.map_or("none".to_owned(), |b| format!("{b:08x}"))))
            .collect()
    }
    fn gate_digest(&self) -> String {
        let mut hash = Fnv::default();
        for (step, name, gate, texture_selector) in &self.gates {
            hash.u32(*step as u32);
            hash.str(name);
            hash.u32(*gate);
            hash.u32(texture_selector.unwrap_or(u32::MAX));
            hash.u32(u32::from(texture_selector.is_some()));
        }
        hash.hex()
    }
}

// --- Flows -----------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Flow {
    /// Root preparation off; the queue holds the expansions (`00445990`) of these `(key, sleeping)` scripts, drawn from
    /// the RNG seed.
    Scripted(u32, &'static [(&'static str, bool)]),
    /// Autonomous seed-1 run with the reference save; the first TV shop offer is clicked.
    Shop,
    /// Autonomous controlled ending run; the `ending` offer is clicked and the scene runs to its hand-back.
    Ending,
}

/// Flows: walk, sit/sleep, TV, shop purchase and ending.
const FLOWS: [(&str, Flow); 6] = [
    ("walk", Flow::Scripted(SCRIPT_SEED, &[("wash", false)])),
    ("sit", Flow::Scripted(SIT_SEED, &[("chair", false), ("chair", false)])),
    ("sleep", Flow::Scripted(SCRIPT_SEED, &[("sleep", false), ("sleeping", true), ("wakeup", true)])),
    ("tv_japanet", Flow::Scripted(SCRIPT_SEED, &[("japanet", false)])),
    ("shop_purchase", Flow::Shop),
    ("ending", Flow::Ending),
];

fn idle(sim: &Simulation<'_>) -> bool {
    sim.controller().current().is_none()
        && sim.controller().queue_is_empty()
        && !sim.shop().open
        && sim.ending().is_none()
}

fn run_flow(flow: Flow) -> Trace {
    let mut trace = Trace::default();
    match flow {
        Flow::Scripted(seed, keys) => {
            let start = Start {
                seed: SHOP_SEED,
                clock: WorldClock::of(&TABLES),
                date: openosaka_sim::Date::FIXED,
                hirahira: true,
                context_flag: false,
                layers: Layers::ORIGINAL,
            };
            let mut sim = simulation(&reference_save(), start);
            sim.set_scripted_only(true);
            let mut rng = Rng::new(seed);
            let rules = TABLES.ruleset().rules().expect("the built-in rules load");
            for &(key, sleeping) in keys {
                let history = History::default();
                let mut facts = Facts::at_rest(&history);
                facts.sleeping = sleeping;
                let actor = Actor { facts, rules: &rules, action_origins: &ORIGINS };
                for command in expand_script(key, &actor, &mut rng).expect("expand script") {
                    assert!(sim.push_command(&command), "{key}: {} rejected", command.name);
                }
            }
            let mut idle_at = None;
            while idle_at.is_none_or(|at| trace.steps < at + POST_STEPS) {
                assert!(trace.steps < MAX_STEPS, "{keys:?} did not finish within {MAX_STEPS} updates");
                trace.step(&mut sim, ShopInput::default());
                if !trace.marks.contains_key("opened") && sim.shop().open {
                    trace.marks.insert("opened", trace.steps - 1);
                }
                if idle_at.is_none() && idle(&sim) {
                    idle_at = Some(trace.steps);
                    trace.marks.insert("idle", trace.steps - 1);
                }
            }
        }
        Flow::Shop | Flow::Ending => {
            let (save, start, wanted) = if matches!(flow, Flow::Shop) {
                (
                    reference_save(),
                    Start {
                        seed: SHOP_SEED,
                        clock: WorldClock::of(&TABLES),
                        date: openosaka_sim::Date::FIXED,
                        hirahira: true,
                        context_flag: false,
                        layers: Layers::ORIGINAL,
                    },
                    None,
                )
            } else {
                (
                    ending_save(),
                    Start {
                        seed: ENDING_SEED,
                        clock: WorldClock { seconds: ENDING_CLOCK, ..WorldClock::of(&TABLES) },
                        date: openosaka_sim::Date::FIXED,
                        hirahira: true,
                        context_flag: false,
                        layers: Layers::ORIGINAL,
                    },
                    Some("ending"),
                )
            };
            let mut sim = simulation(&save, start);
            loop {
                let done = match flow {
                    Flow::Shop => trace.marks.get("click").map(|&click| click + POST_STEPS),
                    _ => trace.marks.get("finished").map(|&finished| finished + POST_STEPS),
                };
                if done.is_some_and(|done| trace.steps > done) {
                    break;
                }
                assert!(trace.steps < MAX_STEPS, "{flow:?} did not complete within {MAX_STEPS} updates");
                let offered = {
                    let shop = sim.shop();
                    (shop.open && shop.state == openosaka_sim::shop::ShopStage::Offering)
                        .then_some(shop.candidate)
                        .flatten()
                        .is_some_and(|candidate| wanted.is_none_or(|key| candidate.key == key))
                };
                let input = if offered && !trace.marks.contains_key("click") {
                    trace.marks.insert("click", trace.steps);
                    HIT
                } else {
                    ShopInput::default()
                };
                trace.step(&mut sim, input);
                let step = trace.steps - 1;
                if !trace.marks.contains_key("opened") && sim.shop().open {
                    trace.marks.insert("opened", step);
                }
                if !trace.marks.contains_key("created") && sim.ending().is_some() {
                    trace.marks.insert("created", step);
                }
                if trace.marks.contains_key("created")
                    && sim.ending().is_none()
                    && !trace.marks.contains_key("finished")
                {
                    trace.marks.insert("finished", step);
                }
            }
            assert!(trace.marks.contains_key("click"), "{flow:?}: no offer was clicked");
        }
    }
    trace
}

/// The traces of every flow, run once.
static TRACES: LazyLock<Vec<(&'static str, Trace)>> =
    LazyLock::new(|| FLOWS.iter().map(|&(name, flow)| (name, run_flow(flow))).collect());

/// One clip played alone from the construction state, until the controller is idle.
fn clip_trace(action: &'static str) -> Trace {
    let start = Start {
        seed: SHOP_SEED,
        clock: WorldClock::of(&TABLES),
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };
    let mut sim = simulation(&reference_save(), start);
    sim.set_scripted_only(true);
    assert!(sim.push_command(&Command { name: action.into(), params: Params::NONE }), "{action} rejected");
    let mut trace = Trace::default();
    // The constructor's `stand(1t)` runs first; the clip is done once nothing is current or queued.
    while !(trace.steps > 0 && sim.controller().current().is_none() && sim.controller().queue_is_empty()) {
        assert!(trace.steps < CLIP_MAX_STEPS, "{action}: still running after {CLIP_MAX_STEPS} updates");
        trace.step(&mut sim, ShopInput::default());
    }
    trace
}

/// Per flow and per clip (every clip and wrapper action of the registry played alone), the `osaka_face` selector
/// sequence and the per-update visibility (render gate) and texture_selector changes of every pose transform equal the frozen
/// ones. Node visibility is the pose's render gate, which the scene's draw pass reads.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn the_face_selector_and_node_visibility_match_the_original_per_flow_and_clip() {
    let mut flows = serde_json::Map::new();
    for (name, trace) in TRACES.iter() {
        flows.insert(
            (*name).to_owned(),
            json!({
                "faces": trace.face_list(),
                "gate_changes": trace.gates.len(),
                "gate_digest": trace.gate_digest(),
            }),
        );
    }
    let mut clips = serde_json::Map::new();
    for entry in
        TABLES.base_entries().iter().filter(|entry| matches!(entry.kind, Kind::Clip { .. } | Kind::Wrapper { .. }))
    {
        let trace = clip_trace(entry.action);
        clips.insert(
            entry.action.to_owned(),
            json!({
                "group": entry.group,
                "steps": trace.steps,
                "faces": trace.face_list(),
                "gate_changes": trace.gates.len(),
                "gate_digest": trace.gate_digest(),
                "sounds": trace.sound_list(),
            }),
        );
    }
    assert_matches_reference("scenario3_face_visibility", &json!({ "flows": flows, "clips": clips }));
}
