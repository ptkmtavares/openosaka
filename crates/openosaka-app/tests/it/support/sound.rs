//! What the sound-cue tests share: the scene models, the registry's objects on one pose, and a run of the simulation that
//! collects the HGA `Sound` cues.
use openosaka_sim::layer::Layers;
use std::sync::LazyLock;

use openosaka_content::ModelAsset;
use openosaka_sim::{
    AudioEvent,
    actor::ActorState,
    controller::{Controller, Objects},
    registry,
    scheduler::INTERVAL_MS,
    shop::ShopInput,
    simulation::{Simulation, Start},
    world::WorldClock,
};

use super::sim::{Progression, catalog, model, osaka, store, tables};

/// The visible "Click me to Buy" sign at 640x480.
const HIT: ShopInput = ShopInput { click: Some((68, 172)), viewport: (640, 480) };

/// The scene models whose transforms actor groups animate: the app's `props` selection.
pub(crate) fn props() -> Vec<&'static ModelAsset> {
    static PROPS: LazyLock<Vec<ModelAsset>> = LazyLock::new(|| {
        catalog()
            .autonomous_models()
            .iter()
            .filter(|name| **name != "OSAKA" && !catalog().autonomous_garment_models().contains(name))
            .map(|name| model(name))
            .collect()
    });
    PROPS.iter().collect()
}

/// Production consumer: the registry's objects driven by the real controller (`Controller::update`) on one pose.
pub(crate) struct World<'a> {
    pub(crate) objects: Objects<'a>,
    pub(crate) actor: ActorState<'a>,
    pub(crate) controller: Controller,
}

pub(crate) fn world<'a>(hgm: &'a ModelAsset, props: &[&'a ModelAsset]) -> World<'a> {
    let built = registry::build(tables(), store(), hgm, props, Layers::ORIGINAL).unwrap();
    World {
        objects: built.objects,
        actor: ActorState::cold_start(built.construction_pose),
        controller: Controller::default(),
    }
}

pub(crate) fn with_scene<R>(body: impl for<'a> FnOnce(&'a ModelAsset, &[&'a ModelAsset]) -> R) -> R {
    body(osaka(), &props())
}

pub(crate) fn with_world<R>(body: impl for<'a> FnOnce(World<'a>) -> R) -> R {
    with_scene(|hgm, props| body(world(hgm, props)))
}

fn fingerprint(sim: &Simulation<'_>) -> String {
    format!(
        "{} {:08x} {:08x} {} {:?}",
        sim.updates(),
        sim.rng_state(),
        sim.world_seconds().to_bits(),
        sim.brain().balance.get(),
        sim.shop()
    )
}

/// Runs `updates` callbacks of the controlled save. `drain_every` = 0 drains once at the end. Returns `(update, cue)` for
/// the HGA Sound cues only (`tvJingle`/`tvRegi` are direct calls) and the per-update fingerprints.
pub(crate) fn run(
    seed: u32,
    clock: Option<f32>,
    click_ending: bool,
    updates: usize,
    drain_every: usize,
) -> (Vec<(usize, String)>, Vec<String>) {
    let prop_refs = props();
    let progression = Progression::controlled(&[]);
    let start = Start {
        seed,
        clock: WorldClock { seconds: clock.unwrap_or(WorldClock::of(tables()).seconds), ..WorldClock::of(tables()) },
        date: openosaka_sim::Date::FIXED,
        hirahira: true,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };
    let mut sim = Simulation::new(tables(), store(), osaka(), &prop_refs, &progression.view(), start).unwrap();
    let mut cues = Vec::new();
    let mut prints = Vec::new();
    let collect = |sim: &mut Simulation<'_>, update: usize, cues: &mut Vec<(usize, String)>| {
        for &event in sim.audio_events() {
            if let AudioEvent::Cue(key) = event
                && key != "tvJingle"
                && key != "tvRegi"
            {
                cues.push((update, key.to_owned()));
            }
        }
        sim.clear_audio_events();
    };
    for update in 0..updates {
        let offer = click_ending && {
            let shop = sim.shop();
            shop.open
                && shop.state == openosaka_sim::shop::ShopStage::Offering
                && shop.candidate.as_ref().is_some_and(|c| c.key == "ending")
        };
        sim.step(INTERVAL_MS, if offer { HIT } else { ShopInput::default() }).unwrap();
        prints.push(fingerprint(&sim));
        if drain_every != 0 && (update + 1) % drain_every == 0 {
            // Cues are stamped with the callback that produced them only when drained every callback.
            collect(&mut sim, update, &mut cues);
        }
    }
    if let Some(last) = updates.checked_sub(1) {
        collect(&mut sim, last, &mut cues);
    }
    (cues, prints)
}
