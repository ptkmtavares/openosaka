use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use openosaka_content::save::ProgressView;
use openosaka_content::{ContentStore, ModInfo, ModelAsset};
use openosaka_rules::Ruleset;
use openosaka_scene::Catalog;
use openosaka_scene::overlay::shop::ShopClips;
use openosaka_scene::scene::{AutonomousScene, SceneAssets, SceneSetup};
use openosaka_sim::{
    Date, Tables,
    layer::Layers,
    shop::ShopRoots,
    simulation::{Simulation, SimulationError, Start},
    world::WorldClock,
};

use super::autonomous::{Audio, Autonomous, Overlays, Presentation, autobuy_windup_updates};
use super::canvas::{projection, window_size_for};
use super::console::Console;
use super::error::WorldError;
use super::input::CameraPointer;
use super::lighting::LampTransition;
use super::localtime;
use super::profile;
use super::routine;
use super::session::Director;
use super::transition::Transition;
use crate::journal::{self, Journal, JournalSpec, ModEntry};
use crate::persistence::ProfileStore;
#[cfg(feature = "audio")]
use openosaka_config::DEFAULT_AUDIO;
use openosaka_config::{
    DEFAULT_CAMERA_AUTO, DEFAULT_FIX_POSITION, DEFAULT_HIRAHIRA, DEFAULT_TOPMOST, DEFAULT_WINDOW_CONFIG, Pacing,
    Persistence, VisualOptions,
};

/// Source data a world is built from. Owns the profile store, which moves once into the owner thread's
/// [`Autonomous`] (the lock handle is never cloned).
pub struct WorldInput<'s> {
    /// The imported content every asset of the world comes from.
    pub content: &'s ContentStore,
    /// One line per mod left out of the requested content, saying why.
    warnings: &'s [String],
    /// The `OSAKA` actor model the simulation animates.
    pub hgm: &'s ModelAsset,
    /// What the player chose for the options of the mods.
    mod_options: &'s BTreeMap<String, String>,
    /// Prop models whose transforms the actor's animation groups drive (`conga`, `chair`, `doorLocator`, ...).
    pub props: &'s [&'s ModelAsset],
    /// Initial progression: the decoded native primary, alive for `with_world`.
    pub progress: ProgressView<'s>,
    /// The session-long writer lock and last-good image; `None` is stateless.
    pub store: Option<ProfileStore>,
    routine: Option<routine::Launch>,
    replay_routine: Option<&'s [u8]>,
    initialize: Option<Arc<Vec<u8>>>,
    /// The rows of the session's rules as the simulation reads them.
    pub tables: &'s Tables<'s>,
    /// The rows of the session's rules as the scene reads them.
    pub catalog: &'s Catalog<'s>,
    /// Resolved models and textures of the autonomous, shop and ending scenes.
    pub assets: &'s SceneAssets,
    /// Scene constants of the source plus the camera mode and aspect of the current settings.
    pub setup: &'s SceneSetup,
    /// The TV shop's animation clips.
    pub shop: &'s ShopClips<'s>,
    /// Simulation start: seed, game clock, `HirahiraMode` and the provider flag.
    pub start: Start,
    /// Camera input (window events and the pass thread's update reads).
    pub pointer: &'s CameraPointer,
    /// Scripted clicks `(simulation update, window x, window y)`, sorted by update (`--click`).
    pub clicks: &'s [(u64, i32, i32)],
    /// Client size from `WindowConfig` (`window_size`).
    pub viewport: (u32, u32),
    /// Audio engine to open where the passes run; `None` opens no device.
    #[cfg(feature = "audio")]
    pub audio: Option<AudioSetup<'s>>,
    /// Presentation options; they never change the simulation.
    pub visual: VisualOptions,
    /// Optional CONFIGMENU assets (`WorldSpec::menu`); never part of the game's mandatory model list.
    pub menu: Option<&'s SceneAssets>,
    /// Effective `WindowConfig` (the `resolution` setting), `CameraMode` auto and `SoundMode` on:
    /// the menu's initial control states. `start.hirahira` is the fourth.
    pub window_config: i32,
    /// Initial `CameraMode`: the Automatic return timer is enabled.
    pub camera_auto: bool,
    /// Initial `SoundMode`: sound is on.
    pub sound: bool,
    /// Initial `Window&Clip` state.
    pub clip: bool,
    /// `FixMode` / `TopmostMode` defaults of the window controls (the original's defaults, both 0; the settings
    /// keys `fix_position` / `topmost` override them in the frontend).
    pub fix: bool,
    /// `TopmostMode` default; see [`Self::fix`].
    pub topmost: bool,
    /// Modern steps secondary physics once per logical callback; Original keeps the per-pass contract.
    pub pacing: Pacing,
    /// Autobuy windup in milliseconds before the scripted click; `None` = off.
    pub autobuy_ms: Option<u32>,
    /// Receives the console lines (`window`, `pacing`, `audio`, `profile`, `seed`, `camera`, the headless digests, the
    /// update rate); silent for a [`super::session::Session`], whose stdout may carry a protocol.
    pub console: Console<'s>,
    /// Why the world runs on the base content alone: the mods' layers and the error that made the world fail to
    /// build with them (already printed to stderr); `None` when nothing fell back.
    pub fallback: Option<String>,
    /// The session journal this world records into; `None` records nothing. Shared with the frontend (the window
    /// records its bug marks and its adapter into it).
    pub journal: Option<Arc<Journal>>,
    /// The mod whose rule stops the world, for [`with_world_recovering`] ([`blame`]).
    culprit: &'s OnceLock<String>,
    /// Whether the world follows the local date, having been given none.
    follows_date: bool,
    /// Commands and observes the world while the pass thread of the modern game clock plays it; `None` leaves it to
    /// itself. A [`super::session::Session`] and the coupled original pacing ignore it.
    pub director: Option<Box<dyn Director>>,
}

/// Records in `culprit` the mod accountable for a failed step, if a mod's rule made it fail. The world records it where
/// the step fails, as a frontend may keep only the text of the error.
pub(super) fn blame(culprit: &OnceLock<String>, error: &SimulationError) {
    let script_error = match error {
        SimulationError::Expansion(error) => Some(error.script_error()),
        SimulationError::Condition(error) => Some(error),
        SimulationError::Controller(_) => None,
    };
    if let Some(id) = script_error.and_then(openosaka_rules::ScriptError::mod_id) {
        // The first failure is the one that stops the world.
        let _ = culprit.set(id.to_owned());
    }
}

/// Source audio engine: the content's `sounds/` cues and the master volume. Opened where the passes run. A world with
/// sound off keeps the setup and decodes no cue until the menu's Sound control or a settings edit turns sound on.
#[cfg(feature = "audio")]
#[derive(Clone, Copy)]
pub struct AudioSetup<'s> {
    /// The content whose `sounds/` members hold the cues.
    pub content: &'s ContentStore,
    /// Named Opus sounds supplied by the frontend for its menu.
    pub menu_sounds: &'s [(&'static str, &'static [u8])],
    /// Master volume percent.
    pub volume: u8,
    /// `audio.mute_when_hidden`: the engine is muted while the pass thread finds the game hidden (see
    /// `Autonomous::set_hidden`).
    pub mute_when_hidden: bool,
    /// Whether a device is opened; the world builds no engine while this is `false`.
    pub enabled: bool,
    /// `audio.device`: the output device to open, as the menu lists it; `None` is the system's default.
    pub device: Option<&'s str>,
}

#[cfg(feature = "audio")]
impl AudioSetup<'_> {
    /// Loads the cue members and opens the output engine: a new voice replaces the previous one
    /// ([`openosaka_audio::VoicePolicy::ReplacePrimary`], a deliberate modern-presentation choice; the replacement
    /// itself is documentation-derived, LIKELY). Source: `PlaySegmentEx` flags 0 (primary segment).
    pub fn open(self) -> Result<openosaka_audio::Audio, openosaka_audio::AudioError> {
        self.open_on(self.device)
    }

    /// [`AudioSetup::open`] on `device` instead of the one the setup names: the player's current choice.
    pub fn open_on(self, device: Option<&str>) -> Result<openosaka_audio::Audio, openosaka_audio::AudioError> {
        let mut members = openosaka_audio::load_content_members(self.content)?;
        for &(name, bytes) in self.menu_sounds {
            let sound = openosaka_content::sound::decode_opus_sound(name, bytes)?;
            if let Some(member) = members.iter_mut().find(|member| member.name == name) {
                *member = sound;
            } else {
                members.push(sound);
            }
        }
        openosaka_audio::Audio::open_on(
            device,
            self.enabled,
            self.volume,
            openosaka_audio::VoicePolicy::ReplacePrimary,
            members,
        )
    }
}

impl<'s> WorldInput<'s> {
    /// Assembles the world, writing the seed and restored-camera lines to its console.
    pub fn build(self) -> Result<Autonomous<'s>, WorldError> {
        self.assemble(true)
    }

    /// The mods the world runs, and why each other one was left out.
    pub(in crate::world) fn mods(&self) -> ModReport<'s> {
        ModReport {
            applied: self.content.mods(),
            ignored: self.warnings.iter().chain(&self.fallback).cloned().collect(),
        }
    }

    /// Assembles a throwaway world from the same data (no profile lock, no audio device, nothing written) to prove
    /// the content builds; the world is dropped.
    fn trial(&self) -> Result<(), WorldError> {
        WorldInput {
            store: None,
            #[cfg(feature = "audio")]
            audio: None,
            fallback: None,
            journal: None,
            routine: None,
            replay_routine: None,
            initialize: None,
            console: Console::silent(),
            director: None,
            ..*self
        }
        .assemble(false)
        .map(drop)
    }

    /// [`Self::build`]; `keep` says the world is the one that runs (not a trial): only then are the colliders
    /// skipped from a mod's models reported, on stderr.
    fn assemble(self, keep: bool) -> Result<Autonomous<'s>, WorldError> {
        let ui_viewport = self.visual.ui_viewport(self.viewport);
        let mut sim = match (&self.routine, self.replay_routine) {
            (Some(routine), None) => {
                routine.start(self.tables, |seconds| self.new_simulation(seconds)).inspect_err(|error| {
                    if let WorldError::Simulation(error) = error {
                        blame(self.culprit, error);
                    }
                })?
            }
            (None, Some(image)) => {
                let mut sim = self.new_simulation(None)?;
                sim.restore_routine(image)?;
                sim
            }
            _ => self.new_simulation(None)?,
        };
        let journal = if self.routine.is_some() {
            self.journal.and_then(|journal| record_start_routine(journal, &sim))
        } else {
            self.journal
        };
        if keep && sim.dropped_saved() > 0 {
            crate::warning!(
                "saves",
                "the save has no room for {} item(s) of mods that are off; the next write drops them",
                sim.dropped_saved()
            );
        }
        if keep && sim.counters().dropped() > 0 {
            crate::warning!(
                "saves",
                "the save has no room for {} counter(s) of mods that are off; the next write drops them",
                sim.counters().dropped()
            );
        }
        self.console.say(format_args!("seed {} clothing {}", self.start.seed, sim.clothing()));
        let transition = Transition::new(&sim, self.visual.smooth_transitions)?;
        let room_gate = sim.actor().room_flag.map(f32::to_bits);
        let mut scene = AutonomousScene::new_with_shop(self.catalog, self.assets, self.setup, self.shop)?;
        scene.set_smooth_camera(self.visual.smooth_camera);
        let skipped = scene.set_secondary_physics(self.visual.secondary_physics)?;
        if keep {
            report_skipped(&skipped);
        }
        if self.routine.is_some() || self.replay_routine.is_some() {
            if let Some(gate) = sim.actor().room_flag {
                scene.set_actor_gate(gate)?;
            }
            for (parent, child) in sim.take_pose_reparented() {
                scene.set_prop_parent(child, parent)?;
            }
            for (prop, _, _) in sim.actor().pose.props() {
                scene.set_prop(prop.name(), Some(*prop.scalars()), Some(prop.render_gate()))?;
            }
        }
        // The committed camera comes from the save through the verified setter math; the constructor FSM stays.
        scene.load_committed_camera(self.progress.camera_words)?;
        self.console
            .say(format_args!("camera restored {:08x?} balance {}", self.progress.camera_words, self.progress.balance));
        // Only the running world needs the audio dispatch state.
        let sound_events =
            if keep { super::sound_events::SoundEvents::new(self.tables, self.content, &mut sim) } else { None };
        let mut world = Autonomous {
            tables: self.tables,
            catalog: self.catalog,
            console: self.console,
            sim,
            seed: self.start.seed,
            scene,
            sound_events,
            skipped,
            clicks: self.clicks.iter().copied().collect(),
            overlays: Overlays {
                viewport: self.viewport,
                ui_viewport,
                shop_roots: ShopRoots::new(ui_viewport),
                window_config: self.window_config,
                clip: self.clip,
            },
            pointer: self.pointer,
            culprit: self.culprit,
            calendar: self.follows_date.then(Default::default),
            shown_textures: Vec::new(),
            presentation: Presentation { frame: None, updates: 0, state: None, prepare: true },
            audio: Audio {
                #[cfg(feature = "audio")]
                engine: self.audio.filter(|audio| audio.enabled).map(AudioSetup::open).transpose()?,
                #[cfg(feature = "audio")]
                deferred: self.audio.filter(|audio| !audio.enabled),
                #[cfg(feature = "audio")]
                paused: std::cell::Cell::new(false),
                #[cfg(feature = "audio")]
                hidden: std::cell::Cell::new(false),
                #[cfg(feature = "audio")]
                muted: std::cell::Cell::new(false),
                #[cfg(feature = "audio")]
                content: self.audio.map(|audio| audio.content),
                #[cfg(feature = "audio")]
                mute_when_hidden: self.audio.is_some_and(|audio| audio.mute_when_hidden),
                #[cfg(feature = "audio")]
                device: self.audio.and_then(|audio| audio.device).map(str::to_owned),
                #[cfg(feature = "audio")]
                ending_music: false,
                recorded: None,
                #[cfg(not(feature = "audio"))]
                lifetime: std::marker::PhantomData,
            },
            store: self.store,
            journal,
            routine: self.routine.as_ref().and_then(routine::Launch::publisher),
            setup: self.setup,
            visual: self.visual,
            transition,
            room_gate,
            pacing: self.pacing,
            cut: false,
            manual_camera_seen: true,
            autobuy_updates: self.autobuy_ms.map(autobuy_windup_updates),
            lamp: LampTransition::new(),
        };
        if let Some(image) = self.initialize
            && let Some(store) = world.store.as_mut()
        {
            // Each publication can fail independently; the pending request remains retryable in that case.
            profile::initialize(self.tables, store, image, self.setup)?;
            routine::invalidate_after_initialize(store).map_err(profile::ProfileError::from)?;
        }
        Ok(world)
    }

    fn new_simulation(&self, seconds: Option<f32>) -> Result<Simulation<'s>, WorldError> {
        let mut start = self.start;
        if let Some(seconds) = seconds {
            start.clock.seconds = seconds;
        }
        let mut sim = Simulation::new(self.tables, self.content, self.hgm, self.props, &self.progress, start)?;
        sim.set_mod_options(self.mod_options);
        Ok(sim)
    }
}

/// Everything `with_world` needs besides the presentation.
#[derive(Clone)]
pub struct WorldSpec<'a> {
    /// The imported content (`Settings::content_dir`, opened by the frontend).
    pub content: &'a ContentStore,
    /// Random seed of the run; `None` draws a fresh one and prints it.
    pub seed: Option<u32>,
    /// Seconds of the game day to start at; `None` is the source's start.
    pub world_seconds: Option<f32>,
    /// The calendar date the rules read; `None` is the local date, followed as it changes and journaled.
    pub date: Option<Date>,
    /// Fixed modern game clock or the original one-update-per-frame contract.
    pub pacing: Pacing,
    /// Presentation options; they never change the simulation.
    pub visual: VisualOptions,
    /// Settings for the original's `tsu_han.cfg` values: `WindowConfig` (0..=2), `CameraMode` auto,
    /// `HirahiraMode`. `None` keeps the shipped default (`openosaka_config::DEFAULT_*`).
    pub resolution: Option<u8>,
    /// `CameraMode` Automatic return timer; see [`Self::resolution`].
    pub camera_auto: Option<bool>,
    /// `HirahiraMode`; see [`Self::resolution`].
    pub hirahira: Option<bool>,
    /// `game.hidden_content`: the actor also uses content the original stores and never reaches.
    pub hidden_content: bool,
    /// `[mod_options]`: what the player chose for the options of the mods, by name.
    pub mod_options: BTreeMap<String, String>,
    /// Resolve the optional CONFIGMENU assets into [`WorldInput::menu`]. Window mode with a HUD flag only;
    /// the wallpaper never sets it and never needs those members.
    pub menu: bool,
    /// Start from the original fresh state (pending Initialize); window mode only.
    pub initialize: bool,
    /// Start in `Window&Clip` (`WindowMode` 0): the square clipped canvas (`window_size_for`); window mode only.
    pub clip: bool,
    /// Explicit modern audio override; `None` = `openosaka_config::DEFAULT_AUDIO` (on, the shipped `SoundMode` 1).
    pub audio: Option<bool>,
    /// Master volume percent.
    pub volume: u8,
    /// `audio.mute_when_hidden`: silence the game while it is hidden. The simulation is not affected.
    pub mute_when_hidden: bool,
    /// `audio.device`: the output device to play through; `None` is the system's default.
    pub audio_device: Option<String>,
    /// Headless runs never open an output device.
    pub headless: bool,
    /// Scripted left clicks `(simulation update, x, y)`; sorted here.
    pub clicks: Vec<(u64, i32, i32)>,
    /// Camera and shop input the frontend feeds and the pass thread reads.
    pub pointer: &'a CameraPointer,
    /// Resolved profile; `None` is stateless (never reads or writes a native save).
    pub persistence: Option<Persistence>,
    /// Autobuy windup in milliseconds; `None` = off.
    pub autobuy_ms: Option<u32>,
    /// Receives the console lines (`window`, `pacing`, `audio`, `profile`, `seed`, `camera`, the headless digests, the
    /// update rate); [`Console::silent`] writes none.
    pub console: Console<'a>,
    /// Where the session is journaled; `None` records nothing. The world fills the header's seed, mods, fallback and
    /// start image and creates the session directory when it is ready to run.
    pub journal: Option<JournalSpec>,
}

impl<'a> WorldSpec<'a> {
    /// A silent, headless world without a profile, audio or journal, on the modern fixed clock and [`Date::FIXED`] with
    /// the original presentation and the shipped settings: what a session, the audits and the tests start from.
    pub(crate) fn headless(content: &'a ContentStore, pointer: &'a CameraPointer, seed: u32) -> Self {
        Self {
            content,
            seed: Some(seed),
            world_seconds: None,
            date: Some(Date::FIXED),
            pacing: Pacing::Modern,
            visual: VisualOptions::original(),
            resolution: None,
            camera_auto: None,
            hirahira: None,
            hidden_content: false,
            mod_options: BTreeMap::new(),
            menu: false,
            initialize: false,
            clip: false,
            audio: Some(false),
            volume: 0,
            mute_when_hidden: true,
            audio_device: None,
            headless: true,
            clicks: Vec::new(),
            autobuy_ms: None,
            console: Console::silent(),
            journal: None,
            pointer,
            persistence: None,
        }
    }
}

/// The mods of a world.
#[derive(Debug, Clone)]
pub struct ModReport<'s> {
    /// The mods it runs, in load order.
    pub applied: &'s [ModInfo],
    /// One line per mod left out, saying why; the last says why the world runs on the base content alone, when it does.
    pub ignored: Vec<String>,
}

/// Everything a world loads from one [`ContentStore`] (the world borrows it, so it lives while `run` does).
struct Loaded<'r> {
    /// The TV shop's animation clips.
    shop: ShopClips<'r>,
    /// The models and textures of the autonomous, shop and ending scenes.
    assets: SceneAssets,
    /// The optional CONFIGMENU assets, when the spec asked for them.
    menu: Option<SceneAssets>,
}

/// Loads the shop clips, the scene assets and (when `menu`) the CONFIGMENU assets from `content`.
fn load<'r>(
    content: &ContentStore,
    tables: &Tables<'r>,
    catalog: &Catalog<'r>,
    menu: bool,
) -> Result<Loaded<'r>, WorldError> {
    let shop = ShopClips::load(content, catalog)?;
    let wardrobe_texture_files = tables.texture_files().collect::<Vec<_>>();
    let model_names: Vec<&str> = catalog
        .autonomous_models()
        .iter()
        .chain(catalog.shop_models())
        .chain(catalog.ending_models())
        .copied()
        .collect();
    let assets = SceneAssets::resolve_with_texture04_files(
        content,
        catalog,
        &model_names,
        &wardrobe_texture_files,
        content.room_decorations(),
        &catalog.bound_accessories().iter().map(|accessory| accessory.model).collect::<Vec<_>>(),
    )?;
    let menu = menu.then(|| SceneAssets::resolve(content, catalog, catalog.menu_models())).transpose()?;
    Ok(Loaded { shop, assets, menu })
}

/// The OSAKA model and the scene models whose transforms actor groups animate (e.g. `conga`, `chair`, `doorLocator`),
/// in scene order. Borrowed from the loaded assets, so each model is read from the content once.
fn osaka_and_props<'a>(
    catalog: &Catalog<'_>,
    assets: &'a SceneAssets,
) -> Result<(&'a ModelAsset, Vec<&'a ModelAsset>), WorldError> {
    let actor = catalog.actor_model();
    let osaka = assets
        .assets
        .iter()
        .find(|asset| asset.name == actor)
        .ok_or(WorldError::Contract("OSAKA model is not loaded"))?;
    let props = assets
        .assets
        .iter()
        .take(assets.source_asset_count())
        .filter(|asset| {
            let name = asset.name.as_str();
            name != actor
                && !catalog.autonomous_garment_models().contains(&name)
                && !catalog.shop_models().contains(&name)
                && !catalog.ending_models().contains(&name)
        })
        .map(|asset| &asset.model)
        .collect();
    Ok((&osaka.model, props))
}

/// Where a world failure came from: only content (the mods' layers) can be retried on the base content alone.
enum Failure<E> {
    Content(WorldError),
    Setup(WorldError),
    Run(E),
}

impl<E: From<WorldError>> Failure<E> {
    fn into_error(self) -> E {
        match self {
            Self::Content(error) | Self::Setup(error) => error.into(),
            Self::Run(error) => error,
        }
    }
}

/// A world failure that content cannot cure: it is not retried on the base content.
fn setup_failed<E>(error: impl Into<WorldError>) -> Failure<E> {
    Failure::Setup(error.into())
}

/// Loads the content data, then calls `run` with the resulting [`WorldInput`] (the world borrows the loaded
/// data, so it cannot be returned).
///
/// A mod that passed `openosaka mod build` can still make the world fail to assemble, for example if a later OSAKA
/// replacement removes a bone its garment uses. A content or trial assembly error names the layers on stderr.
/// The world retries with base content alone and [`WorldInput::fallback`] carries the message. If that fails too,
/// its error is returned. Without mods nothing is retried and no trial world is built.
pub fn with_world<R, E: From<WorldError>>(
    spec: WorldSpec<'_>,
    run: impl FnOnce(WorldInput<'_>) -> Result<R, E>,
) -> Result<R, E> {
    with_world_replay(spec, None, run)
}

/// [`with_world`] for a frontend that can run the world again. A mod whose rule function fails while the game runs is
/// left out together with the mods that require it, a `warning` of the store says why, and the world starts again on
/// the rest. A failure that no mod's rule caused is the result, like any other. Every mod left out makes the next
/// attempt smaller, so the loop ends.
pub fn with_world_recovering<R, E: From<WorldError> + fmt::Display>(
    spec: WorldSpec<'_>,
    mut run: impl FnMut(WorldInput<'_>) -> Result<R, E>,
) -> Result<R, E> {
    /// Longest part of the failure the warning quotes.
    const QUOTED: usize = 240;
    let mut reduced: Option<ContentStore> = None;
    loop {
        let content = reduced.as_ref().unwrap_or(spec.content);
        let announce = reduced.is_none();
        let attempt = WorldSpec { content, ..spec.clone() };
        let culprit = OnceLock::new();
        let error = match world_attempts(attempt, None, announce, &culprit, &mut run) {
            Err(error) => error,
            done => return done,
        };
        let Some(culprit) = culprit.into_inner() else { return Err(error) };
        let message = error.to_string();
        let first_line = message.lines().next().unwrap_or_default();
        let quoted: String = first_line.chars().take(QUOTED).collect();
        let reason = format!("its rules failed while playing: {quoted}");
        let next = match content.without_mods(&[(culprit.as_str(), reason.as_str())]) {
            Ok(next) if next.mods().len() < content.mods().len() => next,
            Ok(_) => return Err(error),
            Err(source) => return Err(WorldError::Content(source).into()),
        };
        for warning in &next.warnings()[content.warnings().len()..] {
            crate::warning!("mods", "{warning}");
        }
        tracing::debug!(
            target: "openosaka::mods", event = "mods.runtime_retry",
            removed = content.mods().len() - next.mods().len(), remaining = next.mods().len(),
            "Restarting the world without mods whose rules failed"
        );
        eprintln!("the game starts again without the mod(s) whose rules failed");
        reduced = Some(next);
    }
}

/// [`with_world`] with a routine image to restore the simulation from instead of starting it (the replay of a
/// journaled session that began from a routine).
pub(super) fn with_world_replay<R, E: From<WorldError>>(
    spec: WorldSpec<'_>,
    replay_routine: Option<&[u8]>,
    run: impl FnOnce(WorldInput<'_>) -> Result<R, E>,
) -> Result<R, E> {
    world_attempts(spec, replay_routine, true, &OnceLock::new(), run)
}

/// The attempts of [`with_world`]: the session's content and rules, then the base content alone when a layer breaks the
/// world. `announce` prints the store's warnings, which a later attempt of [`with_world_recovering`] has printed.
fn world_attempts<R, E: From<WorldError>>(
    spec: WorldSpec<'_>,
    replay_routine: Option<&[u8]>,
    announce: bool,
    culprit: &OnceLock<String>,
    run: impl FnOnce(WorldInput<'_>) -> Result<R, E>,
) -> Result<R, E> {
    let mut run = Some(run);
    let seed = spec.seed.unwrap_or_else(random_seed);
    // The rules of the applied mods; a mod whose rules do not load is left out, with a warning of the store.
    let (resolution, unresolved) = match openosaka_rules::resolve(spec.content) {
        Ok(resolution) => (Some(resolution), None),
        Err(error) => (None, Some(error)),
    };
    let content = resolution.as_ref().map_or(spec.content, |resolution| resolution.content(spec.content));
    if announce {
        for warning in content.warnings() {
            crate::warning!("mods", "{warning}");
        }
    }
    let first = match unresolved {
        Some(error) => Err(Failure::Content(WorldError::Rules(error))),
        None => {
            let ruleset = resolution.as_ref().map_or_else(|| Ruleset::builtin(), |resolution| resolution.ruleset());
            attempt(
                &spec,
                &Basis { content, ruleset, warnings: content.warnings() },
                seed,
                replay_routine,
                None,
                culprit,
                &mut run,
            )
        }
    };
    match first {
        Err(Failure::Content(error)) if !content.mods().is_empty() => {
            let layers = content.mods().iter().map(|info| format!("`{}`", info.id)).collect::<Vec<_>>().join(", ");
            let message = format!(
                "mod layer(s) {layers} make the game fail to build: {error}; starting with the base content only"
            );
            crate::warning!("mods", "{message}");
            tracing::debug!(
                target: "openosaka::mods", event = "mods.startup_retry", rejected_layers = content.mods().len(),
                reason = match &error { WorldError::Rules(_) => "rules", _ => "content" },
                "Retrying startup with base content"
            );
            // The base content that was already readable once; a store that cannot reopen it fails like any other.
            let base = spec.content.base_only().map_err(WorldError::BaseContent)?;
            let basis = Basis { content: &base, ruleset: Ruleset::builtin(), warnings: content.warnings() };
            attempt(&spec, &basis, seed, replay_routine, Some(message), culprit, &mut run).map_err(Failure::into_error)
        }
        other => other.map_err(Failure::into_error),
    }
}

/// Fresh per-launch seed: std `RandomState` (OS-seeded SipHash keys) hashed with the wall-clock nanoseconds.
fn random_seed() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_nanos()));
    let bits = hasher.finish();
    (bits ^ (bits >> 32)) as u32
}

/// What a world is built on: the content (the store of the session, or the base content alone after a fallback), the
/// rules, and the warnings the start printed about the mods.
struct Basis<'a> {
    content: &'a ContentStore,
    ruleset: &'a Ruleset,
    warnings: &'a [String],
}

/// One attempt of [`with_world`] on `basis`. `run` is only taken once the world is ready to hand over, so a
/// [`Failure::Content`] leaves it for the retry.
fn attempt<R, E, F>(
    spec: &WorldSpec<'_>,
    basis: &Basis<'_>,
    seed: u32,
    replay_routine: Option<&[u8]>,
    fallback: Option<String>,
    culprit: &OnceLock<String>,
    run: &mut Option<F>,
) -> Result<R, Failure<E>>
where
    F: FnOnce(WorldInput<'_>) -> Result<R, E>,
{
    let Basis { content, ruleset, .. } = *basis;
    let tables = Tables::of(ruleset);
    let catalog = Catalog::of(ruleset);
    let loaded = load(content, &tables, &catalog, spec.menu).map_err(Failure::Content)?;
    // With mods the world is first assembled as a trial that can still fail on content and be retried on the base
    // content, so the console lines before the trial wait until it has passed: a retry then prints them once.
    let retryable = spec.headless && fallback.is_none() && !content.mods().is_empty();
    let deferred = Mutex::new(Vec::<String>::new());
    let sink = |line: fmt::Arguments<'_>| {
        if let Ok(mut lines) = deferred.lock() {
            lines.push(line.to_string());
        }
    };
    let console = if retryable {
        Console::to(&sink)
    } else if spec.headless {
        spec.console
    } else {
        Console::silent()
    };
    let CanvasSetup { setup, window_config, viewport, camera_auto } =
        scene_setup(spec, console).map_err(setup_failed)?;
    let (store, source_save) = open_profile(spec, &tables, &setup, console).map_err(setup_failed)?;
    let parsed = source_save.parse(&setup).map_err(setup_failed)?;
    let hirahira = spec.hirahira.unwrap_or(DEFAULT_HIRAHIRA);
    let pacing = match spec.pacing {
        Pacing::Modern => "modern: fixed game clock, independent of the frame rate",
        Pacing::Original => "original: one update per presented frame, no limiter",
    };
    console.say(format_args!("pacing {pacing}"));
    // Explicit modern setting wins; otherwise the shipped original `SoundMode`.
    #[cfg(feature = "audio")]
    let audio_enabled = spec.audio.unwrap_or(DEFAULT_AUDIO);
    // Without the `audio` feature only an explicit `audio=on` is a request worth reporting; the default stays silent.
    #[cfg(not(feature = "audio"))]
    let audio_enabled = {
        if let Some(line) = audio_unavailable(spec.audio) {
            crate::warning!("audio", "{line}");
        }
        false
    };
    console.say(format_args!("audio {} (volume {}%)", if audio_enabled { "on" } else { "off" }, spec.volume));
    // A frontend can enable sound later; the world defers opening an unused engine.
    #[cfg(feature = "audio")]
    let audio = (!spec.headless).then_some(AudioSetup {
        content,
        menu_sounds: &[],
        volume: spec.volume,
        mute_when_hidden: spec.mute_when_hidden,
        enabled: audio_enabled,
        device: spec.audio_device.as_deref(),
    });
    let routine = if !spec.headless
        && spec.pacing == Pacing::Modern
        && spec.seed.is_none()
        && spec.world_seconds.is_none()
        && replay_routine.is_none()
    {
        store.as_ref().and_then(|store| routine::Launch::open(content, store, hirahira, spec.initialize))
    } else {
        None
    };
    let (hgm, props) = osaka_and_props(&catalog, &loaded.assets).map_err(Failure::Content)?;
    let mut clicks = spec.clicks.clone();
    clicks.sort_by_key(|click| click.0);
    let mut input = WorldInput {
        journal: None,
        routine,
        replay_routine,
        initialize: spec.initialize.then(|| source_save.image()),
        viewport,
        content,
        warnings: basis.warnings,
        hgm,
        props: &props,
        progress: parsed.progress(),
        store,
        tables: &tables,
        catalog: &catalog,
        assets: &loaded.assets,
        setup: &setup,
        mod_options: &spec.mod_options,
        shop: &loaded.shop,
        pointer: spec.pointer,
        clicks: &clicks,
        #[cfg(feature = "audio")]
        audio,
        visual: spec.visual,
        menu: loaded.menu.as_ref(),
        window_config,
        camera_auto,
        sound: audio_enabled,
        fix: DEFAULT_FIX_POSITION,
        topmost: DEFAULT_TOPMOST,
        clip: spec.clip,
        pacing: spec.pacing,
        autobuy_ms: spec.autobuy_ms,
        console: if spec.headless { spec.console } else { Console::silent() },
        fallback,
        culprit,
        director: None,
        follows_date: spec.date.is_none(),
        start: Start {
            seed,
            date: spec.date.unwrap_or_else(|| localtime::now().date),
            clock: WorldClock {
                seconds: spec.world_seconds.unwrap_or(WorldClock::of(&tables).seconds),
                ..WorldClock::of(&tables)
            },
            hirahira,
            // The provider byte `+14` (`0045a0c0`) is constructed false and nothing native sets it; it is
            // never inferred from the WindowMode/CameraMode settings pair.
            context_flag: false,
            layers: Layers::with_openosaka(spec.hidden_content),
        },
    };
    // Trial assembly keeps content failures retryable before handing the world to a frontend.
    if !content.mods().is_empty() {
        input.trial().map_err(Failure::Content)?;
    }
    if retryable {
        for line in deferred.into_inner().unwrap_or_default() {
            input.console.say(format_args!("{line}"));
        }
    }
    // The session journal is created last, once the world is certain to run (not for a failed trial).
    input.journal = spec.journal.as_ref().and_then(|journal| {
        open_journal(
            journal,
            spec,
            basis,
            &input.start,
            input.fallback.as_deref(),
            source_save.start_image(),
            input.routine.is_some(),
        )
    });
    // A headless run already prints these facts on its console; the other frontends show them on stderr.
    macro_rules! start_event {
        ($($event:tt)*) => {
            if spec.headless { tracing::debug!($($event)*) } else { tracing::info!($($event)*) }
        };
    }
    start_event!(
        target: "openosaka::startup", event = "startup.world_ready",
        width = viewport.0, height = viewport.1,
        pacing = if spec.pacing == Pacing::Modern { "modern" } else { "original" }, headless = spec.headless,
        mods = content.mods().len(), base_fallback = input.fallback.is_some(), journal = input.journal.is_some(),
        "World ready"
    );
    start_event!(
        target: "openosaka::audio", event = "audio.settings",
        enabled = audio_enabled && !spec.headless, volume_percent = spec.volume,
        "Audio settings resolved"
    );
    start_event!(
        target: "openosaka::saves", event = "saves.start_source",
        source = source_save.start_kind(spec.initialize), "Profile start resolved"
    );
    let Some(run) = run.take() else { return Err(Failure::Setup(WorldError::HandedOver)) };
    run(input).map_err(Failure::Run)
}

/// Opens the profile of the run (or the fresh one when the spec asks to initialize) and reads the save it starts from.
fn open_profile(
    spec: &WorldSpec<'_>,
    tables: &Tables<'_>,
    setup: &SceneSetup,
    console: Console<'_>,
) -> Result<(Option<ProfileStore>, profile::Source), profile::ProfileError> {
    // Content roots and mod sources must remain outside the profile's reach.
    let protected: Vec<PathBuf> =
        spec.content.roots().iter().cloned().chain([spec.content.mods_dir().to_path_buf()]).collect();
    profile::open(tables, spec.persistence.as_ref(), &protected, setup, spec.initialize, console)
}

/// What the spec's window settings decide before anything is loaded.
struct CanvasSetup {
    /// The scene constants of the source plus the camera mode and aspect.
    setup: SceneSetup,
    /// The effective `WindowConfig`.
    window_config: i32,
    /// The client size of that config (clipped or not).
    viewport: (u32, u32),
    /// The initial `CameraMode`.
    camera_auto: bool,
}

/// Resolves the window settings of `spec` and says the `window` line.
fn scene_setup(spec: &WorldSpec<'_>, console: Console<'_>) -> Result<CanvasSetup, WorldError> {
    let setup = SceneSetup::source();
    let window_config = i32::from(spec.resolution.unwrap_or(DEFAULT_WINDOW_CONFIG));
    let viewport = window_size_for(window_config, spec.clip)?;
    console.say(format_args!(
        "window {}x{} (WindowConfig {window_config}{})",
        viewport.0,
        viewport.1,
        if spec.clip { ", Window&Clip" } else { "" }
    ));
    let camera_auto = spec.camera_auto.unwrap_or(DEFAULT_CAMERA_AUTO);
    let setup = setup.with_camera_mode(camera_auto).with_camera_aspect(projection(viewport).aspect);
    Ok(CanvasSetup { setup, window_config, viewport, camera_auto })
}

/// Creates the session directory of `journal` for a world about to run on `content` (`spec.content` is the content
/// that was requested, which `content` replaces after a fallback) and prunes the old ones. A failure is a `warning:`
/// and the world runs without a journal.
fn open_journal(
    journal: &JournalSpec,
    spec: &WorldSpec<'_>,
    basis: &Basis<'_>,
    start: &Start,
    fallback: Option<&str>,
    start_image: Option<&[u8]>,
    start_routine: bool,
) -> Option<Arc<Journal>> {
    let content = basis.content;
    let mut header = journal.header.clone();
    header.seed = start.seed;
    header.date = start.date;
    header.world_seconds = spec.world_seconds;
    header.start_routine = start_routine;
    header.fallback = fallback.map(str::to_owned);
    header.mods = content
        .mods()
        .iter()
        .map(|info| ModEntry { id: info.id.clone(), name: info.name.clone(), version: info.version.clone() })
        .collect();
    header.rules = content.rules_fingerprint();
    header.warnings.extend(basis.warnings.iter().cloned());
    header.profile.initialize = spec.initialize;
    header.profile.dir = spec.persistence.as_ref().map(|persistence| persistence.dir().display().to_string());
    header.profile.start_image = start_image.map(|_| journal::START_IMAGE_FILE.to_owned());
    match Journal::create(&journal.dir, &header, start_image) {
        Ok(created) => {
            if let Some(root) = journal.dir.parent() {
                journal::prune(root, journal.keep);
            }
            Some(created)
        }
        Err(error) => {
            crate::warning!("startup", "the session journal is off: {}: {error}", journal.dir.display());
            None
        }
    }
}

/// Records the routine image the run starts from into `journal`. A failure is a `warning:` and the world runs without a
/// journal.
fn record_start_routine(journal: Arc<Journal>, sim: &Simulation<'_>) -> Option<Arc<Journal>> {
    let warn = |error: &dyn std::fmt::Display| {
        crate::warning!("startup", "could not record the routine at startup: {error}");
    };
    match sim.routine_image() {
        Ok(image) => match journal.write_start_routine(&image) {
            Ok(()) => Some(journal),
            Err(error) => {
                warn(&error);
                None
            }
        },
        Err(error) => {
            warn(&error);
            None
        }
    }
}

/// Reports the colliders a mod's models lost (see `AutonomousScene::set_secondary_physics`); each line already reads
/// `warning: ...`.
pub(super) fn report_skipped(lines: &[String]) {
    for line in lines {
        crate::warning!("mods", "{}", line.strip_prefix("warning: ").unwrap_or(line));
    }
}

/// The warning for an explicit `audio.enabled = true` in a build without the `audio` feature. The default (`None`) and an explicit
/// `audio.enabled = false` ask for nothing, so they stay silent.
#[cfg(not(feature = "audio"))]
fn audio_unavailable(requested: Option<bool>) -> Option<&'static str> {
    (requested == Some(true))
        .then_some("audio.enabled = true requested, but this build has no `audio` feature; sound stays off")
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_rules::ScriptError;
    use openosaka_sim::action::ExpansionError;

    /// The mod to leave out is the one that gave the failing function, whatever the message says.
    #[test]
    fn only_the_mod_of_the_failing_rule_is_blamed() {
        let blamed = |error: ScriptError| {
            let culprit = OnceLock::new();
            blame(&culprit, &SimulationError::Expansion(ExpansionError::Script(error)));
            culprit.into_inner()
        };
        let failure = "zbad/a.luau:3: see good/10.luau".to_owned();
        assert_eq!(blamed(ScriptError::Mod { file: "zbad/a.luau".into(), failure }).as_deref(), Some("zbad"));
        assert_eq!(blamed(ScriptError::invalid("scripts.luau:3: see good/10.luau")), None);
    }

    #[cfg(not(feature = "audio"))]
    #[test]
    fn only_an_explicit_audio_on_is_reported_without_the_audio_feature() {
        assert!(audio_unavailable(Some(true)).is_some_and(|line| line.contains("no `audio` feature")));
        assert_eq!(audio_unavailable(Some(false)), None);
        assert_eq!(audio_unavailable(None), None);
    }
}
