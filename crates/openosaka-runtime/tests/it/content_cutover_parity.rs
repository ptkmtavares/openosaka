//! Content-only acceptance of the original-data cutover (scenarios 1–5): the content pipeline
//! (`ContentStore`: the imported `content/base` GLB/Opus), composed as `openosaka-runtime` composes it, must reproduce
//! the observations of the legacy original-pack pipeline frozen in `$OPENOSAKA_RUNTIME/content-cutover/reference.json`
//! (one section per scenario) before the packs were removed: periods, sound fires, face selector, node visibility,
//! secondary motion and simulation state. Bounds compare within 1e-5 per component; everything else exactly.
//! The reference is read only: a missing file or section fails, it is never regenerated.
use std::collections::BTreeMap;
use std::sync::LazyLock;

use openosaka_content::{ClipGroup, ContentStore, ModelAsset};
use openosaka_core::OSAKA_ROOT_SCALE;
use openosaka_formats::save::{ItemKey, SaveFile, SavedItem, parse_save};
use openosaka_scene::camera::CameraInput;
use openosaka_scene::pose::{CachedClip, PoseState};
use openosaka_scene::scene::{
    AUTONOMOUS_GARMENT_MODELS, AUTONOMOUS_MODELS, AuthoritativePose, AutonomousScene, CameraProjection, SceneAssets,
    SceneSetup, load_reference_clips,
};
use openosaka_sim::action::{ActionOrigin, Actor, Command, expand_script};
use openosaka_sim::controller::content_clip_period;
use openosaka_sim::registry::{self, ENTRIES, Kind};
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::ShopInput;
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;
use openosaka_sim::{AudioEvent, Rng};
use serde_json::{Value, json};

use crate::common::{Fnv, assert_matches_reference, base_content, distributed_save_bytes, reference};

/// Captured 640x480 client pixel of the visible "Click me to Buy" sign (`openosaka-sim` `tests/it/shopping.rs`).
const HIT: ShopInput = ShopInput { click: Some((68, 172)), viewport: (640, 480) };
/// Seed and clock of the controlled ending run (`openosaka-sim` `tests/it/ending.rs`, `audio_events.rs`).
const ENDING_SEED: u32 = 1_791_478_514;
const ENDING_CLOCK: f32 = 75_540.0;
/// Seed of the autonomous shop run (`openosaka-sim` `tests/it/shopping.rs`: the TV shop opens near update 6350).
const SHOP_SEED: u32 = 1;
/// RNG seed of the scripted expansions; the value the reference was frozen with.
const SCRIPT_SEED: u32 = 0x5eed_0007;
const MAX_STEPS: usize = 60_000;
/// Updates kept after a flow's last event (purchase, scene hand-back, idle controller).
const POST_STEPS: usize = 600;
/// Cap per clip of the per-clip sweep.
const CLIP_MAX_STEPS: usize = 20_000;
/// Scene updates of scenario 4.
const CLOTH_UPDATES: usize = 600;
/// Per-component tolerance of the scenario-4 bounding boxes; the same bound `openosaka-scene`'s cloth checks use.
const TOLERANCE: f32 = 1e-5;
/// Duration tolerance of a fired cue's member: the Opus re-encode keeps the sample count of the original WAV only to
/// within its frame padding, so scenario 2 has always compared durations to ±1 ms.
const DURATION_TOLERANCE: f64 = 1e-3;

// --- Pipeline --------------------------------------------------------------------------------------------------

static STORE: LazyLock<ContentStore> = LazyLock::new(|| ContentStore::open(base_content()).expect("open base content"));

static SAVE_BYTES: LazyLock<Vec<u8>> = LazyLock::new(distributed_save_bytes);

/// Scene props whose transforms actor groups animate, chosen as `openosaka-runtime`'s `with_world` does: the
/// autonomous models other than OSAKA and the garments.
fn prop_names() -> Vec<&'static str> {
    AUTONOMOUS_MODELS
        .iter()
        .copied()
        .filter(|name| *name != "OSAKA" && !AUTONOMOUS_GARMENT_MODELS.contains(name))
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
    Simulation::new(&STORE, &CONTENT.osaka, &props, &progress, start).expect("content simulation")
}

/// Stored action origins (`0044c840`) of the registry, for the scripted expansions.
static ORIGINS: LazyLock<Vec<ActionOrigin<'static>>> = LazyLock::new(|| {
    let props: Vec<&'static ModelAsset> = CONTENT.props.iter().collect();
    registry::build(&STORE, &CONTENT.osaka, &props).expect("content registry").origins
});

fn distributed_save() -> SaveFile<'static> {
    parse_save(&SAVE_BYTES).expect("parse tsu_han.dat")
}

/// The distributed save with all 84 normal receivers owned and `ending` unowned (`openosaka-sim` `tests/it/ending.rs`).
fn ending_save() -> SaveFile<'static> {
    let save = distributed_save();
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
    /// `(step, event)` of `Simulation::take_audio_events`, drained after every step.
    sounds: Vec<(usize, AudioEvent)>,
    /// `(step, osaka_face bits)` whenever the held `osaka_face` selector changes.
    faces: Vec<(usize, Option<u32>)>,
    /// `(step, transform, render gate bits, type14 bits)` whenever a transform's visibility or type14 value changes.
    gates: Vec<(usize, String, u32, Option<u32>)>,
    /// One line of simulation state per step (rng, clock, money, shop, ending, items, queue, pose hash).
    states: Vec<String>,
    /// Named steps of the flow (`opened`, `click`, `created`, `finished`, `idle`).
    marks: BTreeMap<&'static str, usize>,
    /// Item key the shop offered when clicked.
    bought: Option<String>,
    /// `(step, balance, item hash)` of every save request taken.
    saves: Vec<(usize, u32, String)>,
    /// `(balance, items)` before the first and after the last update: the flow's progression.
    progression: Option<((u32, String), (u32, String))>,
    previous_gates: Vec<(u32, Option<u32>)>,
    previous_face: Option<Option<u32>>,
}

fn items_line(sim: &Simulation<'_>) -> String {
    sim.saved_items().iter().map(|item| format!("{:?}={}", item.key, item.status)).collect::<Vec<_>>().join(",")
}

fn state_line(sim: &Simulation<'_>, frozen: bool) -> String {
    let mut pose = Fnv::default();
    for transform in sim.actor().pose.transforms() {
        transform.scalars().iter().for_each(|value| pose.u32(value.to_bits()));
    }
    let current = sim.controller().current().map(|index| sim.objects().name(index));
    let ending = sim.ending().map(|scene| (scene.phase(), scene.counter(), scene.timer_ms().to_bits()));
    format!(
        "{} {frozen} {:08x} {:08x} {} {} {:?} {current:?} {:?} {:?} {ending:?} {} {} {}",
        sim.updates(),
        sim.rng_state(),
        sim.world_seconds().to_bits(),
        sim.balance(),
        sim.clothing(),
        sim.actor().instance.map(f32::to_bits),
        sim.controller().queue_names(),
        sim.shop(),
        sim.save_writer_calls(),
        items_line(sim),
        pose.hex(),
    )
}

impl Trace {
    fn step(&mut self, sim: &mut Simulation<'_>, input: ShopInput) {
        let step = self.steps;
        let before = (sim.balance(), items_line(sim));
        let outcome = sim.step(INTERVAL_MS, input).expect("simulation step");
        let after = (sim.balance(), items_line(sim));
        self.progression = Some((self.progression.take().map_or(before, |(first, _)| first), after));
        self.sounds.extend(sim.take_audio_events().into_iter().map(|event| (step, event)));
        let face = sim.actor().pose.held_type14("osaka_face").map(f32::to_bits);
        if self.previous_face != Some(face) {
            self.faces.push((step, face));
            self.previous_face = Some(face);
        }
        let transforms = sim.actor().pose.transforms();
        if self.previous_gates.len() != transforms.len() {
            self.previous_gates = vec![(u32::MAX, Some(u32::MAX)); transforms.len()];
        }
        for (transform, previous) in transforms.iter().zip(&mut self.previous_gates) {
            let value = (transform.render_gate().to_bits(), transform.type14().map(f32::to_bits));
            if *previous != value {
                self.gates.push((step, transform.name().to_owned(), value.0, value.1));
                *previous = value;
            }
        }
        if let Some(save) = sim.take_save_request() {
            let mut items = Fnv::default();
            items.str(&format!("{:?}", save.items));
            self.saves.push((step, save.balance, items.hex()));
        }
        self.states.push(state_line(sim, outcome.frozen));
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
        for (step, name, gate, type14) in &self.gates {
            hash.u32(*step as u32);
            hash.str(name);
            hash.u32(*gate);
            hash.u32(type14.unwrap_or(u32::MAX));
            hash.u32(u32::from(type14.is_some()));
        }
        hash.hex()
    }
    fn state_digest(&self) -> String {
        let mut hash = Fnv::default();
        self.states.iter().for_each(|line| hash.str(line));
        hash.hex()
    }
}

// --- Flows -----------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Flow {
    /// Root preparation off; the queue holds the expansions (`00445990`) of these `(key, sleeping)` scripts.
    Scripted(&'static [(&'static str, bool)]),
    /// Autonomous seed-1 run with the distributed save; the first TV shop offer is clicked.
    Shop,
    /// Autonomous controlled ending run; the `ending` offer is clicked and the scene runs to its hand-back.
    Ending,
}

/// Flows of scenario 2: walk, sit/sleep, TV, shop purchase and ending.
const FLOWS: [(&str, Flow); 6] = [
    ("walk", Flow::Scripted(&[("wash", false)])),
    ("sit", Flow::Scripted(&[("chair", false), ("chair", false)])),
    ("sleep", Flow::Scripted(&[("sleep", false), ("sleeping", true), ("wakeup", true)])),
    ("tv_japanet", Flow::Scripted(&[("japanet", false)])),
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
        Flow::Scripted(keys) => {
            let start = Start { seed: SHOP_SEED, clock: WorldClock::default(), hirahira: true, context_flag: false };
            let mut sim = simulation(&distributed_save(), start);
            sim.set_scripted_only(true);
            let mut rng = Rng::new(SCRIPT_SEED);
            for &(key, sleeping) in keys {
                let actor = Actor {
                    sleeping,
                    f50: 0.0,
                    byte_5d: false,
                    latest_history: None,
                    kotatsu_active: false,
                    action_origins: &ORIGINS,
                };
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
                    distributed_save(),
                    Start { seed: SHOP_SEED, clock: WorldClock::default(), hirahira: true, context_flag: false },
                    None,
                )
            } else {
                (
                    ending_save(),
                    Start {
                        seed: ENDING_SEED,
                        clock: WorldClock { seconds: ENDING_CLOCK, ..WorldClock::default() },
                        hirahira: true,
                        context_flag: false,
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
                let offer = {
                    let shop = sim.shop();
                    (shop.open && shop.state == 0)
                        .then_some(shop.candidate)
                        .flatten()
                        .filter(|candidate| wanted.is_none_or(|key| candidate.key == key))
                        .map(|candidate| candidate.key.to_owned())
                };
                let input = match offer {
                    Some(key) if !trace.marks.contains_key("click") => {
                        trace.marks.insert("click", trace.steps);
                        trace.bought = Some(key);
                        HIT
                    }
                    _ => ShopInput::default(),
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

/// The traces of every flow, run once and shared by scenarios 2, 3 and 5.
static TRACES: LazyLock<Vec<(&'static str, Trace)>> =
    LazyLock::new(|| FLOWS.iter().map(|&(name, flow)| (name, run_flow(flow))).collect());

fn trace(name: &str) -> &'static Trace {
    &TRACES.iter().find(|(flow, _)| *flow == name).expect("flow").1
}

// --- Scenario 1 ------------------------------------------------------------------------------------------------

/// Scenario 1: the period of all 185 animation groups (action, shop and ending packs) has the frozen bits, both the
/// period the simulation uses (`content_clip_period`) and the stored `OPENOSAKA_scalar_tracks.period`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn scenario1_all_185_group_periods_match_bit_for_bit() {
    let frozen = reference("scenario1_periods");
    let frozen = frozen.as_object().expect("scenario1 is an object");
    assert_eq!(frozen.len(), 185, "frozen animation groups");
    let groups = STORE.list_prefix("anims/");
    assert_eq!(groups.len(), 185, "content anims");
    let mut differences = Vec::new();
    for logical in groups {
        let group = logical.strip_prefix("anims/").expect("anims prefix");
        let clip: ClipGroup = STORE.load_anim(group).unwrap_or_else(|error| panic!("{logical}: {error}"));
        let used = content_clip_period(&STORE, group).ok().map(|period| format!("{:08x}", period.to_bits()));
        let stored = format!("{:08x}", clip.period.to_bits());
        let expected = frozen.get(group).and_then(|entry| entry["period_bits"].as_str());
        if used.as_deref() != expected || Some(stored.as_str()) != expected {
            differences.push(format!("{group}: frozen {expected:?}, used {used:?}, stored {stored}"));
        }
    }
    assert!(differences.is_empty(), "periods differ from the frozen reference:\n{}", differences.join("\n"));
}

// --- Scenario 2 ------------------------------------------------------------------------------------------------

/// Scenario 2: in every flow, the `(update, cue)` list fired equals the frozen one, and every fired cue resolves to
/// the frozen member with the same channel count and duration (±1 ms).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT), the original game (OPENOSAKA_ORIGINAL) and local fixtures (OPENOSAKA_RUNTIME)"]
fn scenario2_sound_fire_sequences_match() {
    let mut observed = serde_json::Map::new();
    let mut fired = std::collections::BTreeSet::new();
    for (name, trace) in TRACES.iter() {
        for (_, event) in &trace.sounds {
            if let AudioEvent::Cue(cue) = event {
                fired.insert(*cue);
            }
        }
        observed.insert((*name).to_owned(), json!({ "steps": trace.steps, "sounds": trace.sound_list() }));
    }
    for (name, required) in
        [("sit", "chair"), ("tv_japanet", "tvJingle"), ("shop_purchase", "tvRegi"), ("ending", "PlayMusic")]
    {
        assert!(
            trace(name).sound_list().iter().any(|line| line.contains(required)),
            "{name}: the flow fired no {required} ({:?})",
            trace(name).sound_list()
        );
    }
    // Cues come only from the 18 HGA `Sound` nodes (`openosaka_sim::sound::SOUND_CUES`: furniture, held items,
    // teleporter, bath) and the shop/ending music. The `wash` walk and the sleep/sleeping/wakeup scripts drive none
    // of them, so the legacy pipeline recorded an empty list for both; asserting it here keeps their comparison from
    // being vacuous.
    for name in ["walk", "sleep"] {
        assert_eq!(trace(name).sound_list(), Vec::<String>::new(), "{name}: fires no cue");
        assert!(trace(name).steps > POST_STEPS, "{name}: the flow ran");
    }

    let frozen_members = reference("scenario2_sounds")["fired_cue_members"].clone();
    let members = openosaka_audio::load_content_members(&STORE).expect("content sound members");
    let mut differences = Vec::new();
    let mut observed_members = serde_json::Map::new();
    for cue in fired {
        let member = openosaka_content::cue_member(cue).unwrap_or_else(|| panic!("cue {cue} has no member"));
        let found = members
            .iter()
            .find(|candidate| candidate.name == member)
            .unwrap_or_else(|| panic!("member {member} of cue {cue} missing"));
        let seconds = (found.samples.len() / usize::from(found.channels)) as f64 / f64::from(found.sample_rate);
        let expected = &frozen_members[cue];
        let expected_seconds: f64 = expected["seconds"]
            .as_str()
            .and_then(|text| text.parse().ok())
            .unwrap_or_else(|| panic!("frozen seconds of {cue}"));
        if (seconds - expected_seconds).abs() > DURATION_TOLERANCE {
            differences.push(format!("cue {cue} ({member}): {seconds} s vs frozen {expected_seconds} s"));
        }
        observed_members.insert(
            cue.to_owned(),
            json!({ "member": member, "channels": found.channels,
            "seconds": expected["seconds"].clone() }),
        );
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    observed.insert("fired_cue_members".to_owned(), Value::Object(observed_members));
    assert_matches_reference("scenario2_sounds", &Value::Object(observed));
}

// --- Scenario 3 ------------------------------------------------------------------------------------------------

/// One clip played alone from the construction state, until the controller is idle.
fn clip_trace(action: &'static str) -> Trace {
    let start = Start { seed: SHOP_SEED, clock: WorldClock::default(), hirahira: true, context_flag: false };
    let mut sim = simulation(&distributed_save(), start);
    sim.set_scripted_only(true);
    assert!(sim.push_command(&Command { name: action, params: Vec::new() }), "{action} rejected");
    let mut trace = Trace::default();
    // The constructor's `stand(1t)` runs first; the clip is done once nothing is current or queued.
    while !(trace.steps > 0 && sim.controller().current().is_none() && sim.controller().queue_is_empty()) {
        assert!(trace.steps < CLIP_MAX_STEPS, "{action}: still running after {CLIP_MAX_STEPS} updates");
        trace.step(&mut sim, ShopInput::default());
    }
    trace
}

/// Scenario 3: per flow and per clip (every clip and wrapper action of the registry played alone), the
/// `osaka_face` selector sequence and the per-update visibility (render gate) and type14 changes of every pose
/// transform equal the frozen ones. Node visibility is the pose's render gate, which the scene's draw pass reads.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT), the original game (OPENOSAKA_ORIGINAL) and local fixtures (OPENOSAKA_RUNTIME)"]
fn scenario3_face_selector_and_node_visibility_match_per_flow_and_clip() {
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
    for entry in ENTRIES.iter().filter(|entry| matches!(entry.kind, Kind::Clip { .. } | Kind::Wrapper)) {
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

// --- Scenario 4 ------------------------------------------------------------------------------------------------

const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// Axis-aligned bounds of points over a run; every point must be finite.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}

impl Bounds {
    const EMPTY: Self = Self { min: [f32::INFINITY; 3], max: [f32::NEG_INFINITY; 3] };
    fn add(&mut self, point: [f32; 3], context: &str) {
        assert!(point.iter().all(|value| value.is_finite()), "{context}: non-finite point {point:?}");
        for (axis, &value) in point.iter().enumerate() {
            self.min[axis] = self.min[axis].min(value);
            self.max[axis] = self.max[axis].max(value);
        }
    }
    fn max_difference(&self, other: &Self) -> f32 {
        (0..3)
            .map(|axis| (self.min[axis] - other.min[axis]).abs().max((self.max[axis] - other.max[axis]).abs()))
            .fold(0.0, f32::max)
    }
    /// Bounds frozen as `{"min": [hex bits; 3], "max": [hex bits; 3]}`.
    fn from_frozen(value: &Value, label: &str) -> Self {
        let axis = |key: &str| -> [f32; 3] {
            let words: Vec<f32> = value[key]
                .as_array()
                .unwrap_or_else(|| panic!("{label}.{key}"))
                .iter()
                .map(|word| {
                    word.as_str()
                        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                        .map(f32::from_bits)
                        .unwrap_or_else(|| panic!("{label}.{key}: {word}"))
                })
                .collect();
            words.try_into().unwrap_or_else(|_| panic!("{label}.{key}: three components"))
        };
        Self { min: axis("min"), max: axis("max") }
    }
}

/// Scenario 4: type 6/7 cloth and hair. 600 wardrobe-scene updates posed by the walk clip: every outfit's cloth and
/// the hair guides stay finite, every cloth is simulated, and each cloth's (and the hair's) bounding box over the run
/// is within 1e-5 per component of the frozen one.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn scenario4_cloth_and_hair_stay_finite_inside_the_same_bounds() {
    let assets = SceneAssets::resolve(&STORE, AUTONOMOUS_MODELS).expect("content scene assets");
    let outfits: Vec<String> = assets
        .assets
        .iter()
        .filter(|asset| AUTONOMOUS_GARMENT_MODELS.contains(&asset.name.as_str()))
        .flat_map(|asset| {
            asset
                .model
                .materials
                .iter()
                .enumerate()
                .filter(|(_, material)| matches!(material.source_type, 6 | 7))
                .map(move |(index, material)| format!("{}/material{index}/type{}", asset.name, material.source_type))
        })
        .collect();
    assert!(
        outfits.iter().any(|o| o.ends_with("type6")) && outfits.iter().any(|o| o.ends_with("type7")),
        "type6 and type7 outfits: {outfits:?}"
    );

    let clips = load_reference_clips(&STORE).expect("content reference clips");
    let walk_period = clips[2].period;
    let setup = SceneSetup::source();
    let osaka = assets.assets.iter().position(|asset| asset.name == "OSAKA").expect("OSAKA asset");
    let mut actor = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).expect("actor pose");
    let walk = CachedClip::new(&clips[2], &actor, osaka).expect("walk clip");
    let mut scene = AutonomousScene::new_with_wardrobe(&assets, &setup).expect("wardrobe scene");
    let projection =
        CameraProjection { fov_factor: f32::from_bits(0x3989_421d), aspect: 4.0 / 3.0, near: 100.0, far: 10000.0 };
    let cloths = scene.cloth_states().count();
    assert_eq!(cloths, outfits.len(), "one cloth solver per dynamic outfit material");
    let initial: Vec<Vec<[f32; 3]>> = scene.cloth_states().map(|(points, _)| points.to_vec()).collect();
    let mut bounds = vec![Bounds::EMPTY; cloths + 1];
    let transforms = assets.assets[osaka].model.transforms.len();
    for frame in 0..CLOTH_UPDATES {
        let query = (frame as f32 / 60.0) % walk_period;
        walk.apply_supported_group(&mut actor, "osakaWalk04", query).expect("walk pose");
        let scalars: Vec<[f32; 9]> = (0..transforms)
            .map(|index| actor.local_scalars(actor.node_for_transform(osaka, index).expect("node")).expect("scalars"))
            .collect();
        // A swaying, turning walk so every garment's cloth and the hair keep reacting.
        let t = frame as f32 / 60.0;
        let instance =
            [300.0 * (t * 1.3).sin(), 0.0, 200.0 * (t * 0.7).cos(), 0.0, 0.8 * (t * 0.9).sin(), 0.0, 1.0, 1.0, 1.0];
        scene
            .update(
                scalars.iter().map(|&scalars| openosaka_scene::scene::PoseWrite::written(scalars, 1.0)),
                &[("osaka_face", 1.0)],
                instance,
                1.0 / 60.0,
                CameraInput::default(),
                &AuthoritativePose {
                    transforms,
                    scalars: |index| scalars[index],
                    instance,
                    body: openosaka_scene::secondary::BodyEvent::Authoritative,
                },
            )
            .expect("scene update");
        scene.advance_pass(1000.0 / 60.0, projection).expect("advance pass");
        scene.finish_pass();
        scene.prepare().expect("prepare");
        for (index, (points, _)) in scene.cloth_states().enumerate() {
            let context = format!("frame {frame} {}", outfits[index]);
            points.iter().for_each(|&point| bounds[index].add(point, &context));
        }
        let hair = scene.hair_free_guides_head_local().expect("hair guides");
        hair.iter().for_each(|&point| bounds[cloths].add(point, &format!("frame {frame} hair")));
    }
    for (index, ((points, _), start)) in scene.cloth_states().zip(&initial).enumerate() {
        let moved = points
            .iter()
            .zip(start)
            .flat_map(|(p, s)| (0..3).map(move |axis| (p[axis] - s[axis]).abs()))
            .fold(0.0f32, f32::max);
        assert!(moved > 0.0, "{}: the cloth was never simulated", outfits[index]);
    }
    let frozen = reference("scenario4_cloth_hair_bounds");
    assert_eq!(frozen["updates"], json!(CLOTH_UPDATES), "frozen update count");
    let frozen_bounds = frozen["bounds"].as_object().expect("frozen bounds");
    assert_eq!(frozen_bounds.len(), cloths + 1, "frozen bound labels");
    let mut differences = Vec::new();
    for (index, observed) in bounds.iter().enumerate() {
        let label = outfits.get(index).cloned().unwrap_or_else(|| "hair_free_guides_head_local".to_owned());
        let expected =
            Bounds::from_frozen(frozen_bounds.get(&label).unwrap_or_else(|| panic!("frozen {label}")), &label);
        let difference = expected.max_difference(observed);
        if difference > TOLERANCE {
            differences
                .push(format!("{label}: bounds differ by {difference} (frozen {expected:?}, observed {observed:?})"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

// --- Scenario 5 ------------------------------------------------------------------------------------------------

/// Scenario 5: the whole shop (offer, purchase, balance and item progression, save request) and ending flows run
/// from start to end on `ContentStore` with the frozen per-update simulation state.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT), the original game (OPENOSAKA_ORIGINAL) and local fixtures (OPENOSAKA_RUNTIME)"]
fn scenario5_shop_purchase_and_ending_flows_match_simulation_digest() {
    let mut observed = serde_json::Map::new();
    for (name, trace) in TRACES.iter() {
        let progression = trace.progression.as_ref().expect("flow ran");
        observed.insert(
            (*name).to_owned(),
            json!({
                "steps": trace.steps,
                "marks": trace.marks,
                "bought": trace.bought,
                "balance": [progression.0.0, progression.1.0],
                "items": [progression.0.1, progression.1.1],
                "saves": trace.saves.iter().map(|(step, balance, items)| format!("{step}:{balance}:{items}"))
                    .collect::<Vec<_>>(),
                "final_state": trace.states.last(),
                "state_digest": trace.state_digest(),
            }),
        );
    }
    let shop = trace("shop_purchase");
    assert!(!shop.saves.is_empty(), "the shop flow closed without a save request");
    let ((balance_before, items_before), (balance_after, items_after)) = shop.progression.as_ref().expect("shop ran");
    assert_ne!(balance_before, balance_after, "the purchase did not change the balance");
    assert_ne!(items_before, items_after, "the purchase did not change the items");
    assert!(trace("ending").marks.contains_key("finished"), "the ending scene did not hand back");
    assert_matches_reference("scenario5_flows", &Value::Object(observed));
}
