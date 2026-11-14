//! Tier 1: the simulation on a synthetic content store, so CI runs gameplay behavior without imported content.
//!
//! The store holds one single-track clip for every animation group the action registry (and the TV shop and the
//! ending roll) loads, and the OSAKA model is a two-transform skeleton. The clips animate nothing visible, so
//! these tests pin what does not depend on the original's data: seeded determinism, the clock, the controller's
//! action choices, the debug setters and the shop's purchase. Anything that reads real poses, items' scene nodes
//! or sound stays in the tier-2 tests.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use openosaka_content::save::ProgressView;
use openosaka_content::{ContentStore, ModelAsset, SceneNode, TransformNode};
use openosaka_sim::registry::ENTRIES;
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::{Shop, ShopInput};
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;
use serde_json::json;

/// Clip groups the TV shop and the ending roll load besides the registry's own.
const EXTRA_GROUPS: [&str; 4] = ["tsu_hanTV", "tsu_hanTVEnding", "TVAnimateTexture", "endRoll"];
/// Period, in animation frames, of every synthetic clip.
const PERIOD: f32 = 60.0;
/// Starting money of the synthetic progress: enough for any offer.
const MONEY: u32 = 50_000;
/// glTF component type of 32-bit floats.
const FLOAT: u32 = 5126;
/// Viewport the shop clicks are made in.
const VIEWPORT: (u32, u32) = (640, 480);

/// A temporary content directory, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("openosaka-synthetic-{}-{id}", std::process::id()));
        std::fs::create_dir_all(path.join("base/anims")).unwrap();
        Self(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A GLB container of `json` and `bin`.
fn glb(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(json).unwrap();
    json_bytes.resize(json_bytes.len().next_multiple_of(4), b' ');
    let mut bin = bin.to_vec();
    bin.resize(bin.len().next_multiple_of(4), 0);
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

/// The clip group `group`: one track moving `osakaRoot` along X through one segment of [`PERIOD`].
fn clip_glb(group: &str) -> Vec<u8> {
    let mut segment = Vec::new();
    for value in [PERIOD, 0.0, 0.0] {
        segment.extend_from_slice(&f32::to_le_bytes(value));
    }
    let json = json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "byteLength": segment.len() }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": segment.len() }],
        "accessors": [{ "bufferView": 0, "componentType": FLOAT, "count": 1, "type": "VEC3" }],
        "extensions": { "OPENOSAKA_scalar_tracks": {
            "group": group,
            "period": PERIOD,
            "tracks": [{
                "target": { "node": "osakaRoot" }, "target_type": 4, "component": 0,
                "curve": "x", "mode": 0, "segments": 0,
            }],
        } },
    });
    glb(&json, &segment)
}

/// The OSAKA model the registry needs: the actor root and the pelvis.
fn osaka_model() -> ModelAsset {
    let transform = |name: &str| TransformNode {
        name: name.to_owned(),
        attribute: 1,
        scalars: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        bind_tail: None,
    };
    ModelAsset {
        name: "OSAKA".to_owned(),
        nodes: Vec::<SceneNode>::new(),
        transforms: vec![transform("osakaRoot"), transform("koshi")],
        materials: Vec::new(),
        geometries: Vec::new(),
        meshes: Vec::new(),
        roots: Vec::new(),
        textures: Vec::new(),
        physics: Default::default(),
    }
}

/// Writes the clip groups in `groups` as the base layer of a content directory and opens it.
fn store(dir: &Dir, groups: &BTreeSet<&str>) -> ContentStore {
    let mut manifest = String::from("format = 1\nimporter = \"synthetic\"\nsource = []\ncursors = []\n");
    for group in groups {
        std::fs::write(dir.0.join(format!("base/anims/{group}.glb")), clip_glb(group)).unwrap();
        manifest.push_str(&format!(
            "\n[[resources]]\nlogical = \"anims/{group}\"\nfile = \"anims/{group}.glb\"\nblake3 = \"{}\"\n",
            "0".repeat(64)
        ));
    }
    std::fs::write(dir.0.join("base/content.toml"), manifest).unwrap();
    ContentStore::open(&dir.0).unwrap()
}

/// Every clip group a world loads (the pose-free `wait`, `fade` and callback entries have none).
fn all_groups() -> BTreeSet<&'static str> {
    ENTRIES.iter().map(|entry| entry.group).filter(|group| !group.is_empty()).chain(EXTRA_GROUPS).collect()
}

/// A synthetic world: the content directory, its store and the model.
struct World {
    _dir: Dir,
    store: ContentStore,
    model: ModelAsset,
}

impl World {
    fn new() -> Self {
        let dir = Dir::new();
        let store = store(&dir, &all_groups());
        Self { _dir: dir, store, model: osaka_model() }
    }

    fn simulation(&self, seed: u32) -> Simulation<'_> {
        let progress = ProgressView { camera_words: [0; 4], balance: MONEY, items: &[] };
        let start = Start { seed, clock: WorldClock::default(), hirahira: false, context_flag: false };
        Simulation::new(&self.store, &self.model, &[], &progress, start).expect("synthetic world builds")
    }
}

/// What the world did on one update: the running action and the numbers a determinism check compares.
#[derive(Debug, Clone, PartialEq)]
struct Observation {
    action: Option<&'static str>,
    queued: usize,
    rng: u32,
    seconds_bits: u32,
    balance: u32,
    shop_open: bool,
}

fn observe(sim: &Simulation<'_>) -> Observation {
    Observation {
        action: sim.controller().current().map(|index| sim.objects().name(index)),
        queued: sim.controller().queue_len(),
        rng: sim.rng_state(),
        seconds_bits: sim.world_seconds().to_bits(),
        balance: sim.balance(),
        shop_open: sim.shop().open,
    }
}

fn run(world: &World, seed: u32, updates: usize) -> Vec<Observation> {
    let mut sim = world.simulation(seed);
    (0..updates)
        .map(|_| {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
            observe(&sim)
        })
        .collect()
}

#[test]
fn stepping_advances_the_update_count_and_the_game_clock() {
    let world = World::new();
    let mut sim = world.simulation(1);
    let start = sim.world_seconds();
    for _ in 0..600 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    assert_eq!(sim.updates(), 600);
    assert!(sim.world_seconds() > start, "the world clock runs");
}

#[test]
fn the_same_seed_gives_the_same_run_and_another_seed_a_different_one() {
    let world = World::new();
    let first = run(&world, 7, 3000);
    assert_eq!(first, run(&world, 7, 3000), "same seed, same observations");

    let actions = |run: &[Observation]| run.iter().filter_map(|o| o.action).collect::<Vec<_>>();
    let other = run(&world, 8, 3000);
    assert_ne!(first, other, "another seed leaves the same run");
    assert_ne!(actions(&first), actions(&other), "another seed chooses other actions");
    assert!(actions(&first).len() > 1, "the actor acts on its own");
}

#[test]
fn debug_setters_show_in_the_state() {
    let world = World::new();
    let mut sim = world.simulation(1);
    assert_eq!(sim.balance(), MONEY);

    sim.set_balance(1234);
    assert_eq!(sim.balance(), 1234);

    let key = sim.items().candidates[0].key.to_owned();
    assert!(!sim.items().active(&key), "the item starts unowned");
    assert!(sim.grant_item(&key));
    assert!(sim.items().active(&key));
    assert!(sim.revoke_item(&key));
    assert!(!sim.items().active(&key));

    sim.set_world_seconds(3600.0);
    assert_eq!(sim.world_seconds(), 3600.0);
    assert!(!sim.grant_item("no-such-item"), "an unknown item is refused");
}

#[test]
fn a_forced_offer_is_bought_for_its_price_and_the_item_becomes_owned() {
    let world = World::new();
    let mut sim = world.simulation(1);
    let key = sim.items().candidates[0].key.to_owned();
    assert!(sim.force_offer(&key));

    let mut updates = 0;
    while sim.shop().state != 0 || !sim.shop().open {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        updates += 1;
        assert!(updates < 2000, "the offer never waits for a click");
    }
    let price = sim.shop().candidate.expect("an offer is open").price;
    let (x, y) = Shop::centre_click(VIEWPORT);
    sim.step(INTERVAL_MS, ShopInput { click: Some((x, y)), viewport: VIEWPORT }).unwrap();

    assert_eq!(sim.balance(), MONEY - price);
    assert!(sim.items().active(&key), "the bought item is owned");
}

#[test]
fn an_unclicked_offer_expires_without_spending_or_owning() {
    let world = World::new();
    let mut sim = world.simulation(1);
    let key = sim.items().candidates[0].key.to_owned();
    assert!(sim.force_offer(&key));
    for _ in 0..2000 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    assert!(!sim.shop().open, "the offer closed");
    assert_eq!(sim.balance(), MONEY);
    assert!(!sim.items().active(&key));
}

#[test]
fn the_ending_starts_on_request() {
    let world = World::new();
    let mut sim = world.simulation(1);
    assert!(sim.ending().is_none());
    sim.start_ending();
    sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    assert!(sim.ending().is_some());
}

#[test]
fn a_store_missing_a_clip_group_fails_the_build_with_its_name() {
    let dir = Dir::new();
    let mut groups = all_groups();
    let missing = *groups.iter().next().unwrap();
    groups.remove(missing);
    let store = store(&dir, &groups);
    let model = osaka_model();
    let progress = ProgressView { camera_words: [0; 4], balance: MONEY, items: &[] };
    let start = Start { seed: 1, clock: WorldClock::default(), hirahira: false, context_flag: false };

    let error = Simulation::new(&store, &model, &[], &progress, start).err().expect("the build is refused");
    assert!(error.to_string().contains(missing), "{error}");
}
