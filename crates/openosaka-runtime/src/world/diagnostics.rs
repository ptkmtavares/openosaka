use std::time::Instant;

use openosaka_scene::scene::PreparedScene;
use openosaka_sim::simulation::Simulation;

use super::autonomous::Autonomous;
use super::error::WorldError;

/// Failure when an engine pass left no presentation; every pass presents its last callback.
const NO_PRESENTATION: &str = "engine pass did not present its last callback";

/// Updates (passes, in a headless run) between two digest lines, and between two session-journal checks.
pub(super) const DIGEST_EVERY: u64 = 600;
/// FNV-1a 64-bit offset basis.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Source transform name of the CRT television's draws.
const CRT_TV_TRANSFORM: &str = "Tv";
/// Source transform name of the LCD television's draws.
const LCD_TV_TRANSFORM: &str = "tv2003lcdvc";
/// Receiver key of the ending item.
const ENDING_RECEIVER: &str = "ending";

/// Deterministic run: `passes` engine passes of exactly one interval, digest every 600 passes. The session journal
/// (if any) gets its `End` entry when the run is over.
pub fn headless(world: &mut Autonomous<'_>, passes: u64) -> Result<(), WorldError> {
    let result = run_headless(world, passes);
    match &result {
        Ok(()) => world.journal_end("quit", None),
        Err(error) => world.journal_end("error", Some(error.to_string())),
    }
    result
}

fn run_headless(world: &mut Autonomous<'_>, passes: u64) -> Result<(), WorldError> {
    let console = world.console;
    let (mut offered, mut created, mut handed_back) = (false, false, false);
    for pass in 1..=passes {
        let checkpoint = pass % DIGEST_EVERY == 0 || pass == passes;
        world.pass(1, checkpoint)?;
        if !offered && world.sim.shop().open {
            offered = true;
            console.say(format_args!("shop open at update {}", world.sim.updates()));
        }
        if !created && world.sim.ending().is_some() {
            created = true;
            console.say(format_args!("ending scene created at update {}", world.sim.updates()));
        }
        if created && !handed_back && world.sim.ending().is_none() {
            handed_back = true;
            console.say(format_args!("ending scene handed back at update {}", world.sim.updates()));
        }
        if checkpoint {
            let prepared = world.presentation.frame.as_ref().ok_or(WorldError::Contract(NO_PRESENTATION))?;
            let state = world.presentation.state.take().unwrap_or_else(|| state_line(&world.sim));
            let frame = frame_digest(prepared);
            console.say(format_args!("pass {pass} {state} frame {frame:016x}"));
        }
    }
    let initial = if passes == 0 && world.presentation.frame.is_none() { Some(world.initial_frame()?) } else { None };
    let prepared = initial.as_ref().map(|frame| &frame.scene).or(world.presentation.frame.as_ref());
    let prepared = prepared.ok_or(WorldError::Contract(NO_PRESENTATION))?;
    let (crt_draws, lcd_draws) =
        prepared.draws.iter().fold((0, 0), |(crt, lcd), draw| match draw.source_transform_name {
            CRT_TV_TRANSFORM => (crt + 1, lcd),
            LCD_TV_TRANSFORM => (crt, lcd + 1),
            _ => (crt, lcd),
        });
    console.say(format_args!("tv draws crt {crt_draws} lcd {lcd_draws}"));
    console.say(format_args!(
        "ending owned {} scene {}",
        world.sim.items().active(ENDING_RECEIVER),
        world.sim.ending().is_some()
    ));
    console.say(format_args!(
        "final balance {} camera {:08x?}",
        world.sim.brain().balance.get(),
        world.scene.committed_camera_words()
    ));
    world.finish()?;
    Ok(())
}

/// FNV-1a of every transform's scalars and the instance placement: the pose half of [`state_line`].
pub(super) fn pose_digest(sim: &Simulation<'_>) -> u64 {
    let mut state = Fnv::default();
    for transform in sim.actor().pose.transforms() {
        state.floats(transform.scalars());
    }
    state.floats(&sim.actor().instance);
    state.0
}

/// Exact simulation state summary, identical for headless and windowed runs at the same update.
pub(super) fn state_line(sim: &Simulation<'_>) -> String {
    let action = sim.controller().current().map_or("-", |index| sim.objects().name(index));
    format!(
        "updates {} seconds {:08x} rng {:08x} action {action} clothing {} state {:016x}",
        sim.updates(),
        sim.world_seconds().to_bits(),
        sim.rng_state(),
        sim.clothing(),
        pose_digest(sim)
    )
}

/// FNV-1a of everything a prepared scene presents: the projection and palette rows, the lights and every draw's matrix
/// rows, material colour and texture frame. What a headless run prints to show two runs drew the same frame.
pub(super) fn frame_digest(scene: &PreparedScene<'_, '_>) -> u64 {
    let mut digest = Fnv::default();
    scene.pv_rows.iter().for_each(|row| digest.floats(row));
    scene.palette_rows.iter().flatten().for_each(|row| digest.floats(row));
    digest.floats(&scene.ambient);
    for light in &scene.lights {
        digest.floats(&light.rgba);
        digest.floats(&light.world_position);
    }
    for draw in &scene.draws {
        draw.matrix_rows.iter().for_each(|row| digest.floats(row));
        digest.floats(&draw.material_rgba);
        digest.bytes(&(draw.texture_frame as u64).to_le_bytes());
    }
    digest.0
}

/// FNV-1a over exact float words.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(FNV_OFFSET_BASIS)
    }
}

impl Fnv {
    /// Folds `bytes` into the digest.
    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
        }
    }

    /// Folds the exact bits of `values` into the digest.
    fn floats(&mut self, values: &[f32]) {
        values.iter().for_each(|value| self.bytes(&value.to_bits().to_le_bytes()));
    }
}

/// Update-rate line every `DIGEST_EVERY` updates, measured from `start`, to the world's console.
pub fn report(world: &Autonomous<'_>, start: Instant, presented: u64, last_report: &mut u64) {
    let sim = &world.sim;
    let updates = sim.updates();
    if updates >= *last_report + DIGEST_EVERY {
        *last_report = updates;
        let seconds = start.elapsed().as_secs_f64();
        let rate = if seconds > 0.0 { updates as f64 / seconds } else { 0.0 };
        world.console.say(format_args!(
            "{updates} updates in {seconds:.2}s ({:.2} updates/s), {presented} presents, world {:.0}s",
            rate,
            sim.world_seconds()
        ));
    }
}
