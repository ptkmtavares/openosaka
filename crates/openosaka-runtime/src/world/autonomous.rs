use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};
use std::thread::{Scope, ScopedJoinHandle};

use openosaka_content::{native_save::encode_native_save, save::ProgressView};
use openosaka_scene::Catalog;
use openosaka_scene::animation::PoseNodeId;
use openosaka_scene::camera::CameraInput;
use openosaka_scene::overlay::ending::{EndingOverlay, SmokePuff};
use openosaka_scene::overlay::shop::{ShopOverlay, candidate_display, shop_card};
use openosaka_scene::scene::{
    AuthoritativePose, AutonomousScene, Hit, PoseWrite, PreparedScene, PropClip, Reprojection, SceneSetup, UiLayout,
};
use openosaka_sim::{
    AudioEvent, Tables,
    scheduler::INTERVAL_MS,
    shop::{Shop, ShopRoots, ShopStage, ShopView},
    simulation::{Items, Poked, SavedProgress, Simulation},
};

use super::build::blame;
use super::canvas::{projection, window_size_for};
use super::console::Console;
use super::diagnostics::{DIGEST_EVERY, pose_digest, state_line};
use super::error::WorldError;
use super::input::CameraPointer;
use super::lighting::LampTransition;
use super::passes::interaction;
use super::profile::{self, ProfileError};
use super::save_thread::{self, SaveQueue};
use super::shared::{CanvasMove, Frame, MenuCommand, MenuValues};
use super::transition::{PoseBoundary, Step, Transition};
use crate::journal::{EntryKind, Journal, MenuEntry, PointerInput, PokeTarget};
use crate::persistence::ProfileStore;
use crate::saves::OwnedItems;
use openosaka_config::{Pacing, VisualOptions};

/// Scale from a unit ratio to a percent (the menu's completion value, [`super::session::WorldState::completion_percent`]).
pub(super) const PERCENT: f32 = 100.0;

/// Update counter that selects the TV roots of the opening frame ([`ShopRoots::tv`]): the open writer's roots.
const SHOP_OPENING_UPDATES: u32 = 0;
/// Update counter that selects the TV roots of every later frame: the live roots.
const SHOP_LIVE_UPDATES: u32 = 1;

/// The autobuy windup of `windup_ms` milliseconds in shop updates, rounded up so the click never comes early.
pub(super) fn autobuy_windup_updates(windup_ms: u32) -> u32 {
    (windup_ms as f32 / INTERVAL_MS).ceil() as u32
}

/// Shop presentation for one update: `None` while the TV shop is closed.
pub(super) fn shop_overlay<'r>(
    catalog: &Catalog<'r>,
    tables: &Tables<'r>,
    shop: ShopView<'_>,
    items: &Items<'_>,
    viewport: (u32, u32),
    roots: &ShopRoots,
) -> Option<ShopOverlay<'r>> {
    if !shop.open {
        return None;
    }
    let candidate = shop.candidate?;
    let receiver = items.candidates.iter().find(|item| item.key == candidate.key);
    let clothing = receiver.is_some_and(|item| item.is_clothing);
    let accessory_node = tables.accessory_node(candidate.key);
    Some(ShopOverlay {
        viewport,
        tv_root: roots.tv(shop.updates),
        balloon_root: roots.balloon(shop.updates),
        card: shop_card(catalog, candidate.key),
        price: candidate.price,
        ending_offer: candidate.ending,
        display: candidate_display(catalog, candidate.key, clothing, accessory_node),
        dial_positions: shop.dial_positions,
        updates: shop.updates,
        spin: shop.spin,
        tv_query: shop.tv_clip_time.trunc(),
        animate_query: shop.animate_clip_time.trunc(),
    })
}

/// Current ending state for the next scene pass; `None` before the scene exists.
fn ending_overlay(sim: &Simulation<'_>, viewport: (u32, u32), mut smoke: Vec<SmokePuff>) -> Option<EndingOverlay> {
    let scene = sim.ending()?;
    let gates = scene.gates();
    smoke.extend(scene.presented_smoke().iter().map(|particle| SmokePuff {
        translation: particle.translation,
        size: particle.size,
        angle: particle.angle,
        alpha: particle.alpha,
    }));
    Some(EndingOverlay {
        viewport,
        root: gates.root,
        credits: gates.credits,
        mask: gates.mask,
        mask_alpha: scene.mask_alpha(),
        roll_cursor: scene.roll_alpha_cursor(),
        roll_pose_cursor: scene.roll_cursor(),
        smoke,
    })
}

/// What the last pass presented, kept for the frontend and the headless digests.
pub(crate) struct Presentation<'s> {
    /// The prepared scene of the pass's last callback; `None` before the first pass or when presentation is off.
    pub(crate) frame: Option<PreparedScene<'s, 's>>,
    /// Simulation updates at the moment `frame` was prepared.
    pub(super) updates: u64,
    /// The state line captured with `frame` when the pass asked for it.
    pub(super) state: Option<String>,
    /// Whether passes build a frame at all (see [`Autonomous::set_prepare_presentation`]).
    pub(super) prepare: bool,
}

/// The canvas the overlays are laid out for.
pub(super) struct Overlays {
    /// The canvas the 3D scene is projected for.
    pub(super) viewport: (u32, u32),
    /// The canvas the UI overlays (shop, ending) are laid out in; differs from `viewport` for a proportional UI.
    pub(super) ui_viewport: (u32, u32),
    /// The TV roots of `ui_viewport`.
    pub(super) shop_roots: ShopRoots,
    /// The `WindowConfig` of `viewport`.
    pub(super) window_config: i32,
    /// Whether the canvas is the square `Window&Clip` one.
    pub(super) clip: bool,
}

/// The audio side of a world: the engine that plays the simulation's events and the bookkeeping around it.
pub(super) struct Audio<'s> {
    /// The output engine, absent while deferred or in a run without sound support.
    #[cfg(feature = "audio")]
    pub(super) engine: Option<openosaka_audio::Audio>,
    /// With sound off at the start, the engine is built only when the player turns sound on.
    #[cfg(feature = "audio")]
    pub(super) deferred: Option<super::audio_setup::AudioSetup<'s>>,
    /// Pause and visibility also apply to a device opened after startup.
    #[cfg(feature = "audio")]
    pub(super) paused: std::cell::Cell<bool>,
    #[cfg(feature = "audio")]
    pub(super) hidden: std::cell::Cell<bool>,
    /// The frontend asks for silence whatever it shows (the wallpaper's `mute` action and tray pause).
    #[cfg(feature = "audio")]
    pub(super) muted: std::cell::Cell<bool>,
    /// The content the ending track is decoded from.
    #[cfg(feature = "audio")]
    pub(super) content: Option<&'s openosaka_content::ContentStore>,
    /// `audio.mute_when_hidden`: the engine is muted while nobody sees the game.
    #[cfg(feature = "audio")]
    pub(super) mute_when_hidden: bool,
    /// `audio.device`: the output device the sound plays through; `None` is the system's default.
    #[cfg(feature = "audio")]
    pub(super) device: Option<String>,
    /// The ending track was requested and not unloaded yet (a sound switched on later still needs it).
    #[cfg(feature = "audio")]
    pub(super) ending_music: bool,
    /// Every audio event the simulation raised, when a test or audit asked to see them.
    pub(super) recorded: Option<Vec<AudioEvent<'s>>>,
    #[cfg(not(feature = "audio"))]
    pub(super) lifetime: std::marker::PhantomData<&'s ()>,
}

/// The scene nodes the rules wait for a click on.
pub(super) struct ClickTargets<'s> {
    names: Vec<&'s str>,
    /// The node of each name.
    nodes: Vec<PoseNodeId>,
}

impl<'s> ClickTargets<'s> {
    /// The nodes the rules of `tables` name, as `scene` holds them.
    pub(super) fn new(tables: &Tables<'s>, scene: &AutonomousScene<'_>) -> Self {
        let named = tables.ruleset().poke_nodes().into_iter();
        let (names, nodes) = named.filter_map(|name| Some((name, scene.click_node(name)?))).unzip();
        Self { names, nodes }
    }

    /// The names the rules give them.
    pub(super) fn names(&self) -> &[&'s str] {
        &self.names
    }
}

/// Simulation, scene and the engine pass they share.
pub struct Autonomous<'s> {
    /// The rows of the session's rules as the simulation reads them.
    pub(crate) tables: &'s Tables<'s>,
    /// The rows of the session's rules as the scene reads them.
    pub(super) catalog: &'s Catalog<'s>,
    /// The game simulation: actor, brain, shop, items, ending and clock.
    pub sim: Simulation<'s>,
    /// The scene the simulation's state is presented in.
    pub(crate) scene: AutonomousScene<'s>,
    /// What of the scene a click pokes besides the actor.
    pub(super) click_targets: ClickTargets<'s>,
    /// The seed the run started with; mod animations and sound events draw their variation from it.
    pub(super) seed: u32,
    /// The colliders a mod's models lost when the collider world was last built (the `warning:` lines; see
    /// `AutonomousScene::set_secondary_physics`).
    pub(super) skipped: Vec<String>,
    /// The `(texture selector, value)` pairs the actor shows this update, rebuilt every update and handed to the scene.
    pub(super) shown_textures: Vec<(&'s str, f32)>,
    /// Camera input read at each camera update.
    pub(super) pointer: &'s CameraPointer,
    /// The mod whose rule stops the world ([`super::build::blame`]).
    pub(super) culprit: &'s OnceLock<String>,
    /// Scripted clicks `(update, x, y)` not yet fed to a step, in the order they were given (stable by update).
    pub(super) clicks: VecDeque<(u64, i32, i32)>,
    /// The canvas and UI layout the overlays are built for.
    pub(super) overlays: Overlays,
    /// What the last pass presented.
    pub(crate) presentation: Presentation<'s>,
    /// The mod sound events bound to simulation conditions; `None` without mods.
    pub(super) sound_events: Option<super::sound_events::SoundEvents>,
    /// Watches the local date for a world that follows it; `None` for one given its date.
    pub(super) calendar: Option<super::localtime::Calendar>,
    /// The audio engine and its bookkeeping.
    pub(super) audio: Audio<'s>,
    /// Session-long profile writer; `None` is stateless, or the writer is with the thread behind `save_queue`. Moved
    /// here once, on the owner thread.
    pub(super) store: Option<ProfileStore>,
    /// Where the saves of a run played in real time go (see [`Autonomous::save_on_thread`]); `None` writes them in place.
    pub(super) save_queue: Option<SaveQueue>,
    /// Publishes the routine record next to the save at the end of the run; `None` when the run is not a routine.
    pub(super) routine: Option<super::routine::Publisher>,
    /// The scene constants of the source plus the camera settings of this run.
    pub(super) setup: &'s SceneSetup,
    /// Presentation options; they never change the simulation.
    pub(crate) visual: VisualOptions,
    /// The presented pose and its blends (see [`Transition`]).
    pub(crate) transition: Transition,
    /// The bits of the `f32` room gate the actor last wrote (`None` before any); a change is a presentation cut.
    pub(crate) room_gate: Option<u32>,
    /// The lamp's flash and fade between the simulation's lighting states.
    pub(super) lamp: LampTransition,
    /// How callbacks map to engine passes (see [`Pacing`]).
    pub(super) pacing: Pacing,
    /// Autobuy windup in shop updates; `None` = off.
    pub(super) autobuy_updates: Option<u32>,
    /// A pose reset, room gate change or camera override toggle happened since the last published frame.
    pub(super) cut: bool,
    /// Whether the previous update read manual camera input (it did not while the camera override was set).
    pub(super) manual_camera_seen: bool,
    /// The session journal this world records its inputs and state checks into; `None` records nothing. Recording
    /// only reads the world.
    pub(super) journal: Option<Arc<Journal>>,
    /// Where the console lines of this world go (the `seed` and `camera` lines, the headless digests, the update rate).
    pub(super) console: Console<'s>,
}

/// Starts the decode of the ending track on its own thread unless a device is closed (nothing would play it) or the
/// track is loaded or already decoding. That thread also reads the track's file.
#[cfg(feature = "audio")]
fn request_music(audio: &mut openosaka_audio::Audio, content: Option<&openosaka_content::ContentStore>) {
    let Some(content) = content else { return };
    if audio.enabled() && !audio.music_requested() {
        audio.load_music(openosaka_audio::MusicSource::from_store(content));
    }
}

/// Plays the audio events of one callback on `audio`'s engine (nothing without one).
#[cfg(feature = "audio")]
fn play_audio_events(audio: &mut Audio<'_>, events: &[AudioEvent<'_>]) {
    if audio.engine.is_none() && audio.deferred.is_none() {
        return;
    }
    let engine = &mut audio.engine;
    for &event in events {
        match event {
            AudioEvent::Cue(key) => {
                if let Some(engine) = engine {
                    engine.play_cue(key);
                }
            }
            AudioEvent::LoadMusic => {
                audio.ending_music = true;
                if let Some(engine) = engine {
                    request_music(engine, audio.content);
                }
            }
            AudioEvent::PlayMusic => {
                if let Some(engine) = engine {
                    engine.play_music(engine.now());
                }
            }
            AudioEvent::UnloadMusic => {
                audio.ending_music = false;
                if let Some(engine) = engine {
                    engine.stop_all();
                    engine.unload_music();
                }
            }
        }
    }
}

/// Without the `audio` feature there is no engine to play the events.
#[cfg(not(feature = "audio"))]
fn play_audio_events(_audio: &mut Audio<'_>, _events: &[AudioEvent<'_>]) {}

/// Starts and stops the loops of the mods on `audio`'s engine, as their conditions answered.
#[cfg(feature = "audio")]
fn play_ambiences(audio: &Audio<'_>, sim: &Simulation<'_>) {
    if let Some(engine) = &audio.engine {
        for (slot, (ambience, playing)) in sim.ambiences().enumerate() {
            let fade = std::time::Duration::from_millis(ambience.fade.into());
            engine.set_loop(slot, &ambience.sound, playing, fade);
        }
    }
}

/// Without the `audio` feature nothing loops.
#[cfg(not(feature = "audio"))]
fn play_ambiences(_audio: &Audio<'_>, _sim: &Simulation<'_>) {}

impl<'s> Autonomous<'s> {
    #[cfg(feature = "audio")]
    /// Pauses or resumes the audio engine, if one is open; applied with every pause request.
    pub fn set_audio_paused(&self, paused: bool) {
        self.audio.paused.set(paused);
        if let Some(audio) = &self.audio.engine {
            audio.set_paused(paused, audio.now());
        }
    }

    /// Whether a sound this world plays can be heard: a device is open and the volume is not zero.
    #[cfg(feature = "audio")]
    pub(super) fn audible(&self) -> bool {
        self.audio.engine.as_ref().is_some_and(openosaka_audio::Audio::audible)
    }

    /// Whether a sound this world plays can be heard: without the `audio` feature nothing plays.
    #[cfg(not(feature = "audio"))]
    pub(super) fn audible(&self) -> bool {
        false
    }

    /// Tells the world whether anybody sees the game (the pass thread asks before every pass). A hidden game with
    /// `audio.mute_when_hidden` is silenced: voices stop and the cues that come due meanwhile are not played later, so
    /// the sound after a show is that of a muted-then-unmuted game. The simulation produces its audio events the same
    /// way either way; only the engine that plays them differs.
    #[cfg(feature = "audio")]
    pub fn set_hidden(&self, hidden: bool) {
        self.audio.hidden.set(hidden);
        self.apply_silence();
    }

    /// Without the `audio` feature there is nothing to mute.
    #[cfg(not(feature = "audio"))]
    pub fn set_hidden(&self, _hidden: bool) {}

    /// Silences the game, shown or not, until called with `false`; cues that come due meanwhile are not played later.
    #[cfg(feature = "audio")]
    pub fn set_muted(&self, muted: bool) {
        if self.audio.muted.replace(muted) != muted {
            self.apply_silence();
        }
    }

    /// Without the `audio` feature there is nothing to mute.
    #[cfg(not(feature = "audio"))]
    pub fn set_muted(&self, _muted: bool) {}

    /// Whether the engine is to be muted: asked for, or hidden under `audio.mute_when_hidden`.
    #[cfg(feature = "audio")]
    pub(super) fn silenced(&self) -> bool {
        self.audio.muted.get() || (self.audio.mute_when_hidden && self.audio.hidden.get())
    }

    #[cfg(feature = "audio")]
    pub(super) fn apply_silence(&self) {
        if let Some(audio) = &self.audio.engine {
            audio.set_muted(self.silenced(), audio.now());
        }
    }

    /// Lets the audio engine wind its output down once nothing has played for a while (it pauses its stream, then closes
    /// its device); called after every pass, and while the game is paused for as long as the answer says. Returns how
    /// long from now a call can change something, `None` when nothing will until a voice starts.
    #[cfg(feature = "audio")]
    pub(super) fn settle_audio(&self) -> Option<std::time::Duration> {
        let audio = self.audio.engine.as_ref()?;
        // The ending's offer waits for the click without a limit, longer than the engine keeps a silent device open.
        audio.expect_cue(self.sim.shop().open);
        audio.idle(audio.now())
    }

    /// Without the `audio` feature there is no engine to settle.
    #[cfg(not(feature = "audio"))]
    pub(super) fn settle_audio(&self) -> Option<std::time::Duration> {
        None
    }

    /// Maps a declared canvas pixel (`--click`, a session click) to the UI viewport through the pixel centre, which is
    /// the identity for `ui_scale=original` and never double-floors for a proportional UI.
    pub(super) fn canvas_to_ui(&self, x: i32, y: i32) -> (i32, i32) {
        let scale = |value: i32, ui_extent: u32, canvas_extent: u32| {
            ((f64::from(value) + 0.5) * f64::from(ui_extent) / f64::from(canvas_extent)).floor() as i32
        };
        (
            scale(x, self.overlays.ui_viewport.0, self.overlays.viewport.0),
            scale(y, self.overlays.ui_viewport.1, self.overlays.viewport.1),
        )
    }

    /// Balance, completion percent and time of day the menu prints (`0044da30` ratio scaled by 100 in f32).
    pub fn menu_values(&self) -> MenuValues {
        MenuValues {
            balance: self.sim.balance(),
            progress: self.sim.completion_ratio() * PERCENT,
            day_seconds: self.sim.clock().seconds,
        }
    }

    /// The items of the save that plays, as the OpenOsaka menu shows them.
    pub fn owned_items(&self) -> OwnedItems {
        OwnedItems::of(self.tables, self.sim.items())
    }

    /// Journals the input of the update that starts at `u`: its shop click and the camera input it read (`None`
    /// when it read none). Nothing is written for an update without either.
    fn journal_pointer(
        journal: Option<&Arc<Journal>>,
        u: u64,
        click_ui: Option<(i32, i32)>,
        camera: Option<CameraInput>,
    ) {
        let Some(journal) = journal else { return };
        let input = PointerInput::new(click_ui, camera);
        if click_ui.is_some() || input.moves_camera() {
            journal.record(u, EntryKind::Pointer(input));
        }
    }

    /// Journals the RNG word and pose digest every [`DIGEST_EVERY`] updates: what a replay compares.
    fn journal_check(&self) {
        let Some(journal) = &self.journal else { return };
        let updates = self.sim.updates();
        if updates % DIGEST_EVERY == 0 {
            journal.record(
                updates,
                EntryKind::Check {
                    rng: format!("{:08x}", self.sim.rng_state()),
                    pose: format!("{:016x}", pose_digest(&self.sim)),
                },
            );
        }
    }

    /// Journals an applied menu command (a cue changes nothing and is not kept).
    pub(super) fn journal_menu(&self, command: MenuCommand) {
        if let (Some(journal), Some(entry)) = (&self.journal, MenuEntry::of(command)) {
            journal.record(self.sim.updates(), EntryKind::Menu(entry));
        }
    }

    /// Gives the simulation the local date when a world that follows it sees a new one, and journals the change.
    fn follow_date(&mut self) {
        let Some(date) = self.calendar.as_mut().and_then(super::localtime::Calendar::date) else { return };
        if date != self.sim.date() {
            self.sim.set_date(date);
            if let Some(journal) = &self.journal {
                journal.record(self.sim.updates(), EntryKind::Date(date));
            }
        }
    }

    /// Journals an applied pause or resume.
    pub(super) fn journal_paused(&self, paused: bool) {
        if let Some(journal) = &self.journal {
            journal.record(self.sim.updates(), EntryKind::Paused(paused));
        }
    }

    /// Journals the game speed multiplier the passes now run at.
    pub(super) fn journal_speed(&self, speed: f64) {
        if let Some(journal) = &self.journal {
            journal.record(self.sim.updates(), EntryKind::Speed(speed as f32));
        }
    }

    /// Journals how the run ended (`quit` or `error`) at the current update. A frontend that ends the world itself
    /// (the coupled window) calls it; the others get it from `headless` and the pass thread.
    pub fn journal_end(&self, reason: &str, message: Option<String>) {
        if let Some(journal) = &self.journal {
            journal.record(self.sim.updates(), EntryKind::End { reason: reason.to_owned(), message });
        }
    }

    /// Switches the canvas to the `WindowConfig` size of `config`, clipped or not (`window_size_for`). The 3D
    /// projection aspect follows through the per-pass projection callback; the UI viewport, shop roots and the
    /// shop/ending overlays are rebuilt. The simulation itself does not depend on the canvas.
    fn resize(&mut self, config: i32, clip: bool) -> Result<(), WorldError> {
        let viewport = window_size_for(config, clip)?;
        self.overlays.window_config = config;
        self.overlays.clip = clip;
        self.overlays.viewport = viewport;
        self.overlays.ui_viewport = self.visual.ui_viewport(viewport);
        self.overlays.shop_roots = ShopRoots::new(self.overlays.ui_viewport);
        self.scene.set_speech(self.sim.speech(), self.overlays.ui_viewport)?;
        self.scene.set_room_light(self.sim.room_light());
        self.sync_screen();
        self.scene.set_shop(shop_overlay(
            self.catalog,
            self.tables,
            self.sim.shop(),
            self.sim.items(),
            self.overlays.ui_viewport,
            &self.overlays.shop_roots,
        ))?;
        self.install_ending()
    }

    /// Installs the ending state for the next scene pass. While the ending runs the overlay's smoke buffer goes to
    /// [`ending_overlay`] and comes back with the next pass, so that a pass allocates nothing once the scene has made it.
    fn install_ending(&mut self) -> Result<(), WorldError> {
        let smoke = if self.sim.ending().is_some() { self.scene.take_ending_smoke() } else { Vec::new() };
        self.scene.set_ending(ending_overlay(&self.sim, self.overlays.ui_viewport, smoke)).map_err(WorldError::from)
    }

    /// Applies one verified menu action. Camera and Hirahira go to their owners; Sound enables or disables the
    /// audio engine (disabling stops every voice, enabling opens the device and reports a failure); a cue is
    /// audible while paused; Resolution rebuilds the canvas. A world without an audio engine (headless, or a build
    /// without the `audio` feature) reports it.
    pub fn apply_menu(&mut self, command: MenuCommand) -> Result<(), WorldError> {
        match command {
            MenuCommand::Camera(on) => self.scene.set_camera_auto(on),
            MenuCommand::Hirahira(on) => self.sim.set_hirahira(on),
            #[cfg(feature = "audio")]
            MenuCommand::Sound(on) => self.set_sound(on)?,
            #[cfg(not(feature = "audio"))]
            MenuCommand::Sound(_) => return Err(WorldError::NoAudioFeature),
            MenuCommand::Resolution(value) => self.resize(i32::from(value), self.overlays.clip)?,
            MenuCommand::Clip(on) => self.resize(self.overlays.window_config, on)?,
            #[cfg(feature = "audio")]
            MenuCommand::Cue(key) => {
                if let Some(audio) = &self.audio.engine {
                    audio.play_menu_cue(key);
                }
            }
            #[cfg(feature = "audio")]
            MenuCommand::InterfaceCue(name) => {
                if let Some(audio) = &self.audio.engine {
                    audio.play_interface_cue(name);
                }
            }
            #[cfg(not(feature = "audio"))]
            MenuCommand::Cue(_) | MenuCommand::InterfaceCue(_) => {}
        }
        Ok(())
    }

    #[cfg(feature = "audio")]
    fn set_sound(&mut self, on: bool) -> Result<(), WorldError> {
        // Sound that was never opened is already off.
        if !on && self.audio.deferred.is_some() {
            return Ok(());
        }
        if on && let Some(mut setup) = self.audio.deferred {
            setup.enabled = true;
            let engine = setup.open_on(self.audio.device.as_deref())?;
            let now = engine.now();
            engine.set_paused(self.audio.paused.get(), now);
            engine.set_muted(self.silenced(), now);
            self.audio.engine = Some(engine);
            self.audio.deferred = None;
        }
        let audio = self.audio.engine.as_mut().ok_or(WorldError::NoAudioEngine)?;
        audio.set_enabled(on)?;
        // A sound switched on after the Download still needs the track: its decode starts now.
        if on && self.audio.ending_music {
            request_music(audio, self.audio.content);
        }
        Ok(())
    }

    /// Graceful end of the run (normal close, handled signal or end of a headless run): writes the final
    /// progression and committed camera, then publishes the routine. Writes nothing when the world has no profile or
    /// the simulation took no save request. Fatal errors never call this.
    pub fn finish(&mut self) -> Result<(), ProfileError> {
        if self.store.is_none() {
            return Ok(());
        }
        if let Some(progress) = self.sim.saved_progress() {
            self.write(&progress)?;
            if let Some(store) = self.store.as_mut()
                && let Some(routine) = &self.routine
            {
                routine.publish(store, &self.sim);
            }
        }
        Ok(())
    }

    /// Hands the profile to a thread of `scope` that writes the saves the updates ask for, so that no update waits for
    /// the disk. [`Autonomous::end_save_thread`] takes it back before [`Autonomous::finish`]. `None` without a profile.
    pub(super) fn save_on_thread<'scope>(
        &mut self,
        scope: &'scope Scope<'scope, '_>,
    ) -> Result<Option<ScopedJoinHandle<'scope, ProfileStore>>, WorldError>
    where
        's: 'scope,
    {
        let Some(store) = self.store.take() else { return Ok(None) };
        let (tables, setup) = (self.tables, self.setup);
        let (queue, thread) =
            save_thread::spawn(scope, store, move |bytes| profile::validate_image(tables, bytes, setup))
                .map_err(WorldError::SaveThread)?;
        self.save_queue = Some(queue);
        Ok(Some(thread))
    }

    /// Waits until every queued save is written and takes the profile back from `thread`.
    ///
    /// # Errors
    ///
    /// A queued save could not be written.
    pub(super) fn end_save_thread(&mut self, thread: ScopedJoinHandle<'_, ProfileStore>) -> Result<(), WorldError> {
        let Some(SaveQueue { images, failure }) = self.save_queue.take() else { return Ok(()) };
        drop(images);
        self.store = Some(thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        failure.try_recv().map_or(Ok(()), |error| Err(ProfileError::from(error).into()))
    }

    /// Encodes one progression snapshot (consumed by the encoder's output buffer) and commits it, or queues it when a
    /// thread writes the saves. The image keeps the preserved unknown (mod) records after the receivers.
    fn write(&mut self, progress: &SavedProgress<'_>) -> Result<(), ProfileError> {
        if self.store.is_none() && self.save_queue.is_none() {
            return Ok(());
        }
        let image = self.encode(progress)?;
        if let Some(queue) = &self.save_queue {
            queue.push(image);
            return Ok(());
        }
        let Some(store) = self.store.as_mut() else { return Ok(()) };
        let setup = self.setup;
        let tables = self.tables;
        store.commit(image, |bytes| profile::validate_image(tables, bytes, setup))?;
        Ok(())
    }

    /// The progression as it stands now, encoded as [`Autonomous::finish`] would write it, without writing anything:
    /// what a copy or an export of the save that plays holds. `None` while the simulation has no progression to save
    /// (the ending) or the state does not encode.
    pub fn progress_image(&self) -> Option<Vec<u8>> {
        self.encode(&self.sim.saved_progress()?).ok()
    }

    /// The native save image of `progress` with the committed camera.
    fn encode(&self, progress: &SavedProgress<'_>) -> Result<Vec<u8>, ProfileError> {
        let items = progress.all_items();
        let counters = progress.all_counters();
        let view = ProgressView {
            camera_words: self.scene.committed_camera_words(),
            balance: progress.balance,
            items: &items,
            counters: &counters,
        };
        encode_native_save(&view).map_err(ProfileError::Encode)
    }

    /// One engine pass of `callbacks` update callbacks (`00466250`). Only the last callback presents (camera/provider
    /// matrices, cloth bytes, draw data and palettes are prepared once, for the final state); the callbacks before it
    /// run the logic and the strict secondary physics without emitting any presentation.
    pub fn pass(&mut self, callbacks: u32, capture_state: bool) -> Result<(), WorldError> {
        self.follow_date();
        self.test_tap()?;
        for callback in 0..callbacks {
            let last_callback = callback + 1 == callbacks;
            self.update_callback()?;
            if last_callback {
                self.capture_presentation(capture_state)?;
            } else if self.pacing == Pacing::Modern {
                self.scene.step_secondary(INTERVAL_MS, false)?;
            }
            if self.pacing == Pacing::Modern {
                self.scene.finish_pass();
            }
        }
        self.scene.finish_pass();
        self.settle_audio();
        Ok(())
    }

    /// Turns a click without a drag into a poke when it falls on the actor or on a node the rules name, and the open TV
    /// shop does not cover it there. Read before the pass's updates, while the camera of the frame the player clicked is
    /// still the scene's.
    fn test_tap(&mut self) -> Result<(), WorldError> {
        let Some((x, y)) = self.pointer.take_tap() else { return Ok(()) };
        let (width, height) = self.overlays.ui_viewport;
        if self.sim.shop().open && Shop::hit_test((x, y), (width, height)) {
            return Ok(());
        }
        // The centre of the clicked pixel, in fractions of the frame the canvas shows.
        let point = [(x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32];
        match self.scene.hit_at(point, &self.click_targets.nodes)? {
            Some(Hit::Actor) => self.pointer.poke(PokeTarget::Actor),
            Some(Hit::Node(index)) => {
                self.pointer.poke(PokeTarget::Node(self.click_targets.names[index].to_owned()));
            }
            None => {}
        }
        Ok(())
    }

    /// Advances one simulation callback and updates the scene in source order.
    fn update_callback(&mut self) -> Result<(), WorldError> {
        // `00459bf0` is class 0 while the camera override is set: manual camera input is read as none.
        let manual_camera = self.sim.camera_override().is_none();
        self.apply_scripted_clicks();
        let before = PoseBoundary::read(self.tables, &self.sim);
        let previous_clothing = self.sim.clothing();
        let light_flag = self.sim.clock().flag;
        let mut shop_input = self.pointer.take_shop_input(self.overlays.ui_viewport);
        if shop_input.click.is_none() {
            shop_input.click = self.autobuy_click();
        }
        // The journal keeps the shop click the step takes (after autobuy, so a replay needs no autobuy) and the
        // update it belongs to.
        let (u, click_ui) = (self.sim.updates(), shop_input.click);
        if let Some(target) = self.pointer.take_poke() {
            if let Some(journal) = &self.journal {
                journal.record(u, EntryKind::Poke(target.clone()));
            }
            self.sim.poke(match target {
                PokeTarget::Actor => Poked::Actor,
                PokeTarget::Node(name) => Poked::Node(name),
            });
        }
        let frame = self.sim.step(INTERVAL_MS, shop_input).inspect_err(|error| blame(self.culprit, error))?;
        self.journal_check();
        if frame.frozen {
            // A frozen update reads no camera input.
            Self::journal_pointer(self.journal.as_ref(), u, click_ui, None);
        }
        let after = PoseBoundary::read(self.tables, &self.sim);
        let boundary = before != after;
        // A door or teleporter action is current or pending around this update: a jump of the body now is a real teleport.
        let teleport = before.teleports || after.teleports;
        // A forced action (`Session`) is a cut: the presentation does not blend the interrupted pose into it.
        let forced_cut = self.transition.cut_at(boundary);
        let reset_pose = previous_clothing != self.sim.clothing() || forced_cut;
        self.cut |= reset_pose || manual_camera != self.manual_camera_seen;
        self.manual_camera_seen = manual_camera;
        self.save_requested_progress()?;
        self.drain_audio();
        self.scene.set_shop(shop_overlay(
            self.catalog,
            self.tables,
            self.sim.shop(),
            self.sim.items(),
            self.overlays.ui_viewport,
            &self.overlays.shop_roots,
        ))?;
        self.install_ending()?;
        // A mod's shot gives way to the ending and to the player's own camera.
        let shot = self.scene.camera_is_free().then(|| self.sim.camera_shot()).flatten();
        self.scene.set_camera_override(self.sim.camera_override());
        self.scene.set_camera_shot(shot);
        let winds = self.sim.winds().filter(|(_, blowing)| *blowing);
        self.scene.set_winds(winds.map(|(wind, _)| (wind.origin, wind.direction, wind.strength)));
        if !frame.frozen {
            self.update_appearance(light_flag)?;
            // Wrapper `AddChild` moves (pickup/release) apply to the presented tree before this update's TRS writes.
            self.transition.begin_props();
            for (parent, child) in self.sim.take_pose_reparented() {
                self.scene.set_prop_parent(child, parent)?;
                self.transition.reparented(&self.sim.actor().pose, child);
            }
            let actor = self.sim.actor();
            let room_gate = actor.room_flag.map(f32::to_bits);
            let gate_changed = room_gate != self.room_gate;
            self.room_gate = room_gate;
            self.cut |= gate_changed;
            // `roomOut` runs inside the controller update, before this update's candidate check.
            if let Some(gate) = actor.room_flag {
                self.scene.set_actor_gate(gate)?;
            }
            self.shown_textures.clear();
            self.shown_textures.extend(actor.shown_texture_selectors());
            let dt = self.sim.last_dt();
            let step =
                Step { boundary, reset_pose, gate_changed, teleport, dt, smooth: self.visual.smooth_transitions };
            let presented = self.transition.present(&self.sim, &step)?;
            self.cut |= presented.relocated;
            let pose = self.transition.pose(actor);
            let pointer = self.pointer.take();
            Self::journal_pointer(self.journal.as_ref(), u, click_ui, Some(pointer));
            let camera = if manual_camera { pointer } else { CameraInput { flag: false, ..CameraInput::default() } };
            // The camera candidate (and the committed save camera) is authoritative: never the presented pose.
            let authoritative = actor.pose.osaka();
            let source = AuthoritativePose {
                transforms: authoritative.len(),
                scalars: |index| *authoritative[index].scalars(),
                instance: actor.instance,
                body: presented.body,
            };
            self.scene.update(pose, &self.shown_textures, presented.instance, dt, camera, &source)?;
            for (slot, (prop, written, gate_written)) in actor.pose.props().enumerate() {
                let sample = self.transition.present_prop(&actor.pose, slot, (written, gate_written), &step)?;
                if sample.written || gate_written {
                    self.scene.set_prop(
                        prop.name(),
                        sample.written.then_some(sample.scalars),
                        gate_written.then(|| prop.render_gate()),
                    )?;
                }
            }
            self.scene.play_prop_clips(self.sim.prop_clips().map(|now| PropClip {
                prop: now.prop,
                clip: now.clip,
                frame: now.frame,
                shown_for: now.shown_for,
                clip_for: now.clip_for,
            }))?;
            let tick = self.sim.updates().saturating_sub(1);
            self.scene.sample_mod_animations(self.seed, tick)?;
            if let Some(events) = &mut self.sound_events {
                events.dispatch(
                    &mut self.sim,
                    tick,
                    #[cfg(feature = "audio")]
                    self.audio.engine.as_ref(),
                );
            }
            self.sim.clear_pose_written();
        }
        Ok(())
    }

    /// The shop click autobuy presses this update: the centre of the screen once an affordable offer has waited its
    /// windup. `None` when autobuy is off or no such offer is waiting.
    fn autobuy_click(&self) -> Option<(i32, i32)> {
        let windup = self.autobuy_updates?;
        let shop = self.sim.shop();
        (shop.open
            && shop.state == ShopStage::Offering
            && shop.updates >= windup
            && shop.candidate.is_some_and(|candidate| candidate.price <= self.sim.balance()))
        .then(|| Shop::centre_click(self.overlays.ui_viewport))
    }

    /// Feeds the scripted click of this update to the pointer. Clicks run in the order given; of two on one update the
    /// later replaces the earlier, and a click whose update has already passed is dropped.
    fn apply_scripted_clicks(&mut self) {
        let updates = self.sim.updates();
        while self.clicks.front().is_some_and(|&(at, _, _)| at <= updates) {
            let Some((at, x, y)) = self.clicks.pop_front() else { break };
            if at == updates {
                let (x, y) = self.canvas_to_ui(x, y);
                self.pointer.scripted_click(x, y);
            }
        }
    }

    /// Saves before the callback's camera update, preserving the committed camera at the source boundary. A save that
    /// the save thread could not write ends the run here, as one written in place does.
    fn save_requested_progress(&mut self) -> Result<(), WorldError> {
        if let Some(error) = self.save_queue.as_ref().and_then(SaveQueue::failure) {
            return Err(ProfileError::from(error).into());
        }
        if let Some(progress) = self.sim.take_save_request() {
            let written = self.write(&progress);
            self.sim.recycle_save_request(progress);
            written?;
        }
        Ok(())
    }

    /// Presents the actor's wardrobe, the owned items' scene elements, the bound accessories she wears and the screen
    /// fade.
    fn sync_appearance(&mut self) -> Result<(), WorldError> {
        // Only `fadeColor` sets it, and only a mod's script (or a debug command) queues that action.
        self.scene.set_fade(self.sim.actor().fade_color.map(|[red, green, blue, _]| [red, green, blue]));
        self.scene.set_appearance(
            self.sim.appearance().node_gates().iter().map(|gate| (gate.node, gate.gate)),
            self.sim.appearance().textures().iter().map(|texture| (texture.material, texture.texture)),
        )?;
        self.scene.set_item_gates(self.sim.items().scene_element_gates())?;
        self.scene.set_bound_accessories(|key| self.sim.items().is_worn(key))?;
        self.scene.set_decorations_shown(|id| self.sim.decor_shown(id))?;
        self.scene.set_speech(self.sim.speech(), self.overlays.ui_viewport)?;
        self.scene.set_room_light(self.sim.room_light());
        self.sync_screen();
        Ok(())
    }

    /// Presents the screen effect a script runs and the clock the mods' shaders read.
    fn sync_screen(&mut self) {
        let effect = self.sim.screen_effect().map(|effect| (effect.shader, effect.fade));
        self.scene.set_screen(effect, self.sim.shader_seconds());
    }

    /// Presents the wardrobe, the item gates and the lamp-blended time of day.
    fn update_appearance(&mut self, light_flag: bool) -> Result<(), WorldError> {
        self.sync_appearance()?;
        let lighting = self.lamp.present(self.tables, &self.sim, light_flag, self.visual.smooth_lighting);
        self.scene.set_time_of_day(lighting.vectors, lighting.fades)?;
        Ok(())
    }

    /// Drains after each callback so catch-up callbacks keep their own event order.
    fn drain_audio(&mut self) {
        let audio_events = self.sim.audio_events();
        if let Some(recorded) = self.audio.recorded.as_mut() {
            recorded.extend_from_slice(audio_events);
        }
        play_audio_events(&mut self.audio, audio_events);
        self.sim.clear_audio_events();
        play_ambiences(&self.audio, &self.sim);
    }

    /// `false` skips building the frame of later passes (the simulation is unaffected); `true` is the default.
    pub fn set_prepare_presentation(&mut self, prepare: bool) {
        self.presentation.prepare = prepare;
    }

    /// Prepares the pass's presentation from the state after its last callback: advances the cloth, prepares the scene
    /// and, when asked, captures the state line. Does nothing but advance the cloth while presentation is off.
    pub(super) fn capture_presentation(&mut self, capture_state: bool) -> Result<(), WorldError> {
        self.presentation.frame = None;
        // Cloth advances one canonical tick per pass: one callback per frame (original) or the fixed game clock (modern).
        self.scene.advance_pass(INTERVAL_MS, projection(self.overlays.viewport))?;
        if !self.presentation.prepare {
            return Ok(());
        }
        self.presentation.frame = Some(self.scene.prepare()?);
        self.presentation.updates = self.sim.updates();
        self.presentation.state = capture_state.then(|| state_line(&self.sim));
        Ok(())
    }
}

impl<'s> Autonomous<'s> {
    /// Construction frame at update zero, with no simulation or secondary integration.
    pub fn initial_frame(&mut self) -> Result<Frame<'s>, WorldError> {
        self.sim.evaluate_decorations().inspect_err(|error| blame(self.culprit, error))?;
        self.sync_appearance()?;
        let lighting = *self.sim.lighting();
        self.scene.set_time_of_day(lighting.vectors, lighting.fades)?;
        self.shown_textures.clear();
        self.shown_textures.extend(self.sim.actor().shown_texture_selectors());
        let actor = self.sim.actor();
        let pose = actor.pose.osaka().iter().map(|transform| PoseWrite {
            scalars: *transform.scalars(),
            gate: transform.render_gate(),
            texture_selector: transform.texture_selector(),
            written: true,
        });
        let scene =
            self.scene.initial_frame(pose, &self.shown_textures, actor.instance, projection(self.overlays.viewport))?;
        Ok(Frame {
            scene,
            interaction: interaction(&self.sim),
            updates: self.sim.updates(),
            state: state_line(&self.sim),
            real_us: 0,
            cut: true,
            previous: None,
            canvas: self.overlays.viewport,
        })
    }

    /// Allocates the re-projection of the shown frame for the current canvas and UI layout (after a Resolution or
    /// Clip change); apply it with `PreparedScene::reproject`. The frame keeps its own FOV, view and poses: only the
    /// aspect and the UI viewport and TV roots (both open and live; the frame picks its captured stage) come from
    /// here. No time advances and no scene state is presented.
    pub fn reprojection(&mut self) -> Result<Reprojection, WorldError> {
        let ui = UiLayout {
            viewport: self.overlays.ui_viewport,
            tv_open: self.overlays.shop_roots.tv(SHOP_OPENING_UPDATES),
            tv_live: self.overlays.shop_roots.tv(SHOP_LIVE_UPDATES),
        };
        self.scene.reprojection(projection(self.overlays.viewport).aspect, ui).map_err(WorldError::from)
    }

    /// The canvas in pixels the scene is projected for.
    pub fn canvas(&self) -> (u32, u32) {
        self.overlays.viewport
    }

    /// [`Autonomous::reprojection`] with the canvas it is for, to apply to a frame with [`CanvasMove::apply`].
    pub fn canvas_move(&mut self) -> Result<CanvasMove, WorldError> {
        Ok(CanvasMove::new(self.reprojection()?, self.overlays.viewport))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::diagnostics::frame_digest;
    use crate::world::tests::{content, ending_image, ending_spec, real_spec, seeded};
    use crate::world::{WorldSpec, with_world};
    use openosaka_sim::scheduler::EnginePass;
    use openosaka_sim::shop::Shop;
    use openosaka_testkit::Scratch;

    /// What `audio.mute_when_hidden` does to a world: its engine is silent while the game is hidden, plays again at once
    /// when it is shown, and the simulation is the one a game with sound makes.
    #[cfg(feature = "audio")]
    mod audio {
        use openosaka_audio::{Audio, VoicePolicy};

        use super::*;

        /// Updates a run covers: a walk, doors and several actions, enough for the sound graph to raise cues.
        const UPDATES: u32 = 3000;

        /// An engine over a virtual output with the content's cues: audible like a real one, no device touched.
        fn engine() -> Audio {
            let members = openosaka_audio::load_content_members(content()).expect("the content has its sound members");
            Audio::open_virtual(100, VoicePolicy::ReplacePrimary, members).expect("a virtual engine opens")
        }

        /// What a run leaves: the simulation's state line, every audio event the simulation raised, and the engine's
        /// voices playing and stream running (`None` without an engine).
        type Outcome = (String, Vec<String>, Option<(usize, bool)>);

        /// A world on the real content, `UPDATES` updates in batches, shown or hidden, with
        /// `audio` (when given) as its engine and `audio.mute_when_hidden` on.
        fn run(hidden: bool, audio: Option<Audio>, batch: u32) -> Outcome {
            let scratch = Scratch::new("audio-run");
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(real_spec(&scratch, &pointer, false), |input| {
                let mut world = input.build()?;
                world.audio.engine = audio;
                world.audio.mute_when_hidden = true;
                world.audio.recorded = Some(Vec::new());
                world.set_hidden(hidden);
                let mut remaining = UPDATES;
                while remaining != 0 {
                    let callbacks = remaining.min(batch);
                    world.pass(callbacks, false)?;
                    remaining -= callbacks;
                }
                let events =
                    world.audio.recorded.take().unwrap_or_default().iter().map(|event| format!("{event:?}")).collect();
                Ok((
                    state_line(&world.sim),
                    events,
                    world.audio.engine.as_ref().map(|audio| (audio.playing(), audio.stream_running())),
                ))
            })
            .expect("the run completes")
        }

        /// Hidden, the engine plays nothing and its stream is paused; shown, it plays the same events. In both the
        /// simulation reaches the state it reaches with no engine at all and raises the same events: the silence is in
        /// the engine only.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn a_hidden_game_is_silent_and_its_simulation_is_the_one_a_game_with_sound_makes() {
            let bare = run(false, None, 60);
            let heard = run(false, Some(engine()), 60);
            let muted = run(true, Some(engine()), 60);
            assert!(!bare.1.is_empty(), "{UPDATES} updates raised no audio event: the run proves nothing");
            assert_eq!((&heard.0, &heard.1), (&bare.0, &bare.1), "an engine changed the simulation");
            assert_eq!((&muted.0, &muted.1), (&bare.0, &bare.1), "muting the engine changed the simulation");
            assert_eq!(heard.2, Some((1, true)), "shown, the last cue plays");
            assert_eq!(muted.2, Some((0, false)), "hidden, nothing plays and the stream rests");
        }

        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn audible_batches_keep_simulation_and_sound_event_order() {
            let single = run(false, Some(engine()), 1);
            let batched = run(false, Some(engine()), 32);
            assert!(!single.1.is_empty(), "{UPDATES} updates raised no audio event");
            assert_eq!((&single.0, &single.1), (&batched.0, &batched.1));
            assert_eq!(single.2, Some((1, true)), "the last cue plays");
            assert_eq!(batched.2, single.2, "batching keeps the output playing");
        }

        /// A cue that comes due while the game is hidden is lost, and the first one after the show plays at once.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn the_sound_returns_with_the_show_and_what_came_due_hidden_is_not_played_late() {
            let scratch = Scratch::new("audio-show");
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(real_spec(&scratch, &pointer, false), |input| {
                let mut world = input.build()?;
                world.audio.engine = Some(engine());
                world.audio.mute_when_hidden = true;
                let playing = |world: &Autonomous<'_>| world.audio.engine.as_ref().map(Audio::playing);

                world.apply_menu(MenuCommand::Cue("kettei"))?;
                assert_eq!(playing(&world), Some(1), "shown: a cue plays");
                world.set_hidden(true);
                assert_eq!(playing(&world), Some(0), "the hide stops what plays");
                world.apply_menu(MenuCommand::Cue("kettei"))?;
                assert_eq!(playing(&world), Some(0), "hidden: a cue that comes due is dropped");
                world.set_hidden(false);
                assert_eq!(playing(&world), Some(0), "the show does not play it late");
                world.apply_menu(MenuCommand::Cue("kettei"))?;
                assert_eq!(playing(&world), Some(1), "after the show a cue plays at once");
                Ok(())
            })
            .expect("the run completes");
        }

        /// With the setting off a hidden game keeps its sound: the engine is never muted.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn a_game_that_does_not_mute_when_hidden_keeps_playing() {
            let scratch = Scratch::new("audio-keep");
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(real_spec(&scratch, &pointer, false), |input| {
                let mut world = input.build()?;
                world.audio.engine = Some(engine());
                world.audio.mute_when_hidden = false;
                world.set_hidden(true);
                assert!(world.audible(), "a hidden game with the setting off is still heard, so it is not batched");
                world.apply_menu(MenuCommand::Cue("kettei"))?;
                assert_eq!(world.audio.engine.as_ref().map(Audio::playing), Some(1));
                Ok(())
            })
            .expect("the run completes");
        }

        /// A paused game blocks the pass thread in the pause wait; the wait ends when the engine wants its turn, so the
        /// stream pauses after the engine's idle time (3 s) with nothing playing, and the menu's cues still play.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn a_paused_game_lets_its_audio_stream_rest_and_the_menu_still_plays_its_cues() {
            /// A little over the engine's idle time before a pause, so the stream has been seen resting.
            const PAUSED_FOR: std::time::Duration = std::time::Duration::from_millis(3600);
            let scratch = Scratch::new("audio-pause");
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(real_spec(&scratch, &pointer, false), |input| {
                let mut world = input.build()?;
                world.audio.engine = Some(engine());
                let shared = crate::world::Shared::new(true);
                let resumed = std::thread::scope(|scope| {
                    scope.spawn(|| {
                        std::thread::sleep(PAUSED_FOR);
                        shared.request_pause(false);
                    });
                    shared.apply_pause(&mut world, &|_| true)
                })?;
                assert_eq!(resumed, Some(true), "the pause ended by the request, not by a stop");
                assert_eq!(
                    world.audio.engine.as_ref().map(Audio::stream_running),
                    Some(false),
                    "the stream rested while paused"
                );
                world.apply_menu(MenuCommand::Cue("kettei"))?;
                let engine = world.audio.engine.as_ref().expect("the world has its engine");
                assert!(engine.stream_running() && engine.playing() == 1, "a menu cue plays on a stream that rested");
                Ok(())
            })
            .expect("the run completes");
        }
    }

    /// Carried items: a prop picked up by the actor is presented under its sim parent and queued by the scene
    /// traversal order.
    mod carried {
        use super::*;

        /// Reported run (seed 1791478514, no clicks, expanded fit): the first and only pickup of the first 3600 updates
        /// is bodyBlade (`bodyBladeHandle01` retire hook u978: `bodyBladeInit` -> `osakaHandlingR`, `bodyBladeRelease00`
        /// setter u3474 back to `bodyBladeInit`). Every update, the prepared palette entry of the blade's first bone must
        /// be exactly the forward composition `B * (G * V)` (`PoseState::material_palette` f32 grouping) of the source
        /// bind, the sim's current local TRS chain from that bone up to `bodyBladeHandling`, the current sim parent
        /// (`osakaHandlingR` while held, `bodyBladeInit` otherwise) and the presented camera. A prop whose presented
        /// parent is not the sim parent (the reported bug) differs in these words.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn carried_item_is_presented_under_its_sim_parent_until_release() {
            use openosaka_core::math::{bind_matrix, local_matrix, multiply};
            const UPDATES: u64 = 3600;
            let scratch = Scratch::new("carried-item");
            let pointer = CameraPointer::default();
            let spec = ending_spec(&pointer, seeded(scratch.dir(), &ending_image()));
            with_world::<_, WorldError>(spec, |input| {
                let assets = input.assets;
                let mut world = input.build()?;
                let child = world.sim.actor().pose.index_of("bodyBladeHandling").unwrap();
                let (mut first_held, mut last_held) = (None, None);
                for _ in 0..UPDATES {
                    world.pass(1, false)?;
                    let updates = world.sim.updates();
                    let pose = &world.sim.actor().pose;
                    let parent = pose.parent(child).unwrap();
                    let parent_name = pose.transforms()[parent].name();
                    if parent_name == "osakaHandlingR" {
                        first_held.get_or_insert(updates);
                        last_held = Some(updates);
                    }
                    let scene = world.presentation.frame.as_ref().unwrap();
                    let draw = scene.draws.iter().find(|d| assets.assets[d.asset_index].name == "BODYBLADE").unwrap();
                    let bone = assets.assets[draw.asset_index].material_bones[draw.material_index][0];
                    let source = &assets.assets[bone.asset].model.transforms[bone.transform];
                    assert_eq!(source.name, "bodyBlade_b0");
                    // Sim chain from the bone up to the carried node, then the independently resolved parent global.
                    let mut chain = vec![pose.index_of(&source.name).unwrap()];
                    while *chain.last().unwrap() != child {
                        chain.push(pose.parent(*chain.last().unwrap()).unwrap());
                    }
                    let mut global = world.scene.node_global(parent_name).unwrap();
                    for &node in chain.iter().rev() {
                        global = multiply(&local_matrix(pose.transforms()[node].scalars()), &global);
                    }
                    let palette =
                        multiply(&bind_matrix(&source.bind_tail.unwrap()), &multiply(&global, &scene.camera.view));
                    let rows = scene.palette_rows[draw.palette_rows.start];
                    let words: [u32; 12] = std::array::from_fn(|i| rows[i / 4][i % 4].to_bits());
                    let expected: [u32; 12] = std::array::from_fn(|i| palette[(i % 4) * 4 + i / 4].to_bits());
                    assert_eq!(
                        words, expected,
                        "u{updates}: prepared blade palette is not composed under sim parent {parent_name}"
                    );
                    // The blade's mesh transform `bodyBlade` is a sibling of the carried `bodyBladeHandling` (HGM node 17
                    // under the model root), so `AddChild` does not move its queue entry: it stays behind every OSAKA
                    // entry.
                    let blade_first = scene
                        .draws
                        .iter()
                        .filter(|d| assets.assets[d.asset_index].name == "BODYBLADE")
                        .map(|d| d.queue_sequence)
                        .min()
                        .unwrap();
                    assert!(
                        scene
                            .draws
                            .iter()
                            .filter(|d| assets.assets[d.asset_index].name == "OSAKA")
                            .all(|d| d.queue_sequence < blade_first),
                        "u{updates}: blade queue entries moved"
                    );
                }
                assert!(
                    matches!((first_held, last_held), (Some(first), Some(last)) if first < last && last < UPDATES),
                    "the blade is picked up and released within the run: {first_held:?} {last_held:?}"
                );
                Ok(())
            })
            .unwrap();
        }

        /// Static pre-order interval `(first, end)` of every scene node of a model, by name.
        fn pre_order(model: &openosaka_content::ModelAsset) -> std::collections::HashMap<&str, (usize, usize)> {
            fn visit<'m>(
                model: &'m openosaka_content::ModelAsset,
                node: usize,
                next: &mut usize,
                out: &mut std::collections::HashMap<&'m str, (usize, usize)>,
            ) {
                let first = *next;
                *next += 1;
                for &child in &model.nodes[node].children {
                    visit(model, child, next, out);
                }
                out.insert(model.nodes[node].name.as_str(), (first, *next));
            }
            let (mut out, mut next) = (std::collections::HashMap::new(), 0);
            for root in (0..model.nodes.len()).filter(|&node| model.nodes[node].parent.is_none()) {
                visit(model, root, &mut next, &mut out);
            }
            out
        }

        /// `AddChild` appends (`00462fe0`) and the mesh enqueue is the scene traversal in insertion order (`00470f50`):
        /// the lightSaber's two mesh nodes sit under the carried `lightSaberHandling` (unlike bodyBlade's), so picking
        /// it up to `osakaHandlingL` moves their queue entries to the hand's place in OSAKA's traversal (after every
        /// OSAKA mesh visited before the end of the hand's HGM subtree, before every later one) and the release to
        /// `lightSaberInit` restores the original queue order exactly.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        #[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
        fn carried_subtree_queue_entries_follow_addchild_order() {
            let scratch = Scratch::new("addchild-order");
            let pointer = CameraPointer::default();
            let spec = ending_spec(&pointer, seeded(scratch.dir(), &ending_image()));
            with_world::<_, Box<dyn std::error::Error>>(spec, |input| {
                let assets = input.assets;
                let mut world = input.build()?;
                world.pass(1, false)?;
                let model = |name: &str| &assets.assets.iter().find(|a| a.name == name).unwrap().model;
                let (osaka, saber) = (pre_order(model("OSAKA")), pre_order(model("LIGHTSABER")));
                let hand_end = osaka["osakaHandlingL"].1;
                let (handling_first, handling_end) = saber["lightSaberHandling"];
                // `(asset, transform, mesh sequence)` of the prepared draws in queue order.
                let order =
                    |world: &mut Autonomous<'_>| -> Result<Vec<(String, String, u64)>, Box<dyn std::error::Error>> {
                        world.capture_presentation(false)?;
                        let scene = world.presentation.frame.as_ref().unwrap();
                        Ok(scene
                            .draws
                            .iter()
                            .map(|d| {
                                (
                                    assets.assets[d.asset_index].name.to_owned(),
                                    d.source_transform_name.to_owned(),
                                    d.queue_sequence,
                                )
                            })
                            .collect())
                    };
                let rest = order(&mut world)?;
                let sequences = |draws: &[(String, String, u64)], asset: &str| {
                    draws.iter().filter(|d| d.0 == asset).map(|d| d.2).collect::<Vec<_>>()
                };
                let under_handling = |name: &str| {
                    let (first, _) = saber[name];
                    (handling_first..handling_end).contains(&first)
                };
                let moved: Vec<_> = rest.iter().filter(|d| d.0 == "LIGHTSABER" && under_handling(&d.1)).collect();
                assert_eq!(
                    moved.len(),
                    sequences(&rest, "LIGHTSABER").len(),
                    "both lightSaber mesh nodes sit under the carried subtree"
                );
                assert!(
                    sequences(&rest, "OSAKA").iter().max() < sequences(&rest, "LIGHTSABER").iter().min(),
                    "rest: items are queued after OSAKA"
                );

                world.scene.set_prop_parent("lightSaberHandling", "osakaHandlingL")?;
                let held = order(&mut world)?;
                let moved_seq: Vec<u64> =
                    held.iter().filter(|d| d.0 == "LIGHTSABER" && under_handling(&d.1)).map(|d| d.2).collect();
                let (first, last) = (*moved_seq.iter().min().unwrap(), *moved_seq.iter().max().unwrap());
                for d in held.iter().filter(|d| d.0 == "OSAKA") {
                    let after_hand = osaka[d.1.as_str()].0 >= hand_end;
                    assert!(
                        if after_hand { d.2 > last } else { d.2 < first },
                        "held: OSAKA {} (seq {}) vs saber {first}..{last}",
                        d.1,
                        d.2
                    );
                }
                assert!(
                    held.iter().filter(|d| d.0 == "LIGHTSABER" && !under_handling(&d.1)).all(|d| d.2 > last),
                    "held: the saber's other meshes keep their place behind the moved subtree"
                );
                // A second prop appended to the same hand follows the first one (AddChild appends behind existing
                // children).
                world.scene.set_prop_parent("otamaHandling", "osakaHandlingL")?;
                let both = order(&mut world)?;
                let saber_last = both.iter().filter(|d| d.0 == "LIGHTSABER").map(|d| d.2).max().unwrap();
                let otama: Vec<u64> = both.iter().filter(|d| d.0 == "OTAMA").map(|d| d.2).collect();
                assert!(
                    !otama.is_empty() && otama.iter().all(|&s| s > saber_last),
                    "otama is queued behind the saber already under the hand"
                );
                assert!(
                    both.iter()
                        .filter(|d| d.0 == "OSAKA" && osaka[d.1.as_str()].0 >= hand_end)
                        .all(|d| d.2 > *otama.iter().max().unwrap()),
                    "both props precede the OSAKA meshes after the hand"
                );
                // Same-parent AddChild unlinks and appends again: the saber now follows the otama.
                world.scene.set_prop_parent("lightSaberHandling", "osakaHandlingL")?;
                let again = order(&mut world)?;
                let otama_last = again.iter().filter(|d| d.0 == "OTAMA").map(|d| d.2).max().unwrap();
                assert!(
                    again.iter().filter(|d| d.0 == "LIGHTSABER").all(|d| d.2 > otama_last),
                    "re-attached saber is appended behind the otama"
                );

                // Releasing the first prop while the second is still held puts it back at its own place, not before the
                // held one.
                world.scene.set_prop_parent("lightSaberHandling", "lightSaberInit")?;
                let strip = |draws: &[(String, String, u64)]| {
                    draws.iter().filter(|d| d.0 != "OTAMA").map(|d| (d.0.clone(), d.1.clone())).collect::<Vec<_>>()
                };
                assert_eq!(strip(&order(&mut world)?), strip(&rest), "saber released while otama is held");
                world.scene.set_prop_parent("otamaHandling", "otamaInit")?;
                assert_eq!(order(&mut world)?, rest, "release restores the original queue order");
                Ok(())
            })
            .unwrap();
        }
    }

    /// Hair-tip flicker: the smoother's Boundary window must not clear the seven hair-anchor override roots. Real
    /// world through the stand->none->walk boundary near update 1047 (seed 1791895437): every update after the
    /// first consumes all seven roots with their solver override still installed.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn smooth_transitions_keep_hair_anchor_overrides_through_a_boundary() {
        let scratch = Scratch::new("hair-anchors");
        let pointer = CameraPointer::default();
        with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut boundaries = 0;
            let mut last = None;
            for update in 1..=1100_u64 {
                world.pass(1, false)?;
                let c = world.sim.controller();
                let now = (c.current(), c.pending(), c.state().as_u8(), c.blending());
                if update > 1 && last != Some(now) {
                    boundaries += 1;
                }
                last = Some(now);
                if update > 1 {
                    assert_eq!(
                        world.scene.hair_override_at_consume(),
                        [true; 7],
                        "update {update}: a hair root lost its override"
                    );
                }
            }
            assert!(boundaries > 0, "the window must contain a natural animation boundary");
            Ok(())
        })
        .unwrap();
    }

    /// A body that pops is re-seeded under, and a body that the presentation glides is carried through, the 3-unit
    /// baseline step. The snap ticks are found in the run, not named: with smoothing off, every update where the pinned
    /// body moves 3 units or more re-seeds the loose cloth (its max step is at least 3, Original); with smoothing on, at
    /// every update where the body relocates by 10 units or more the loose cloth moves no more than the presented pins
    /// glide plus 1 unit (no cloth-only pop). The simulation is the same in both runs, so the ticks are too.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn smoothed_cloth_is_carried_through_a_baseline_step_not_reseeded() {
        /// Updates run: several natural relocations of the body (doors, the chair, the bath) fall in them.
        const UPDATES: u64 = 6000;
        /// Largest step of the pinned body, in world units, the loose cloth is carried through without a re-seed.
        const BASELINE_STEP: f32 = 3.0;
        /// Step of the pinned body from which the body is relocated rather than moved.
        const RELOCATION: f32 = 10.0;
        let scratch = Scratch::new("smoothed-cloth");
        // Per update: the largest step of a loose point and of a pinned point.
        let run = |smooth: bool| {
            let pointer = CameraPointer::default();
            let mut spec = real_spec(&scratch, &pointer, smooth);
            spec.world_seconds = Some(43200.0);
            with_world::<_, WorldError>(spec, |input| {
                let mut world = input.build()?;
                let states = |world: &crate::world::Autonomous<'_>| -> Vec<([f32; 3], bool)> {
                    world
                        .scene
                        .cloth_states()
                        .flat_map(|(points, mask)| points.iter().zip(mask).map(|(p, l)| (*p, *l)).collect::<Vec<_>>())
                        .collect()
                };
                let mut before = states(&world);
                let mut steps = Vec::new();
                for _ in 1..=UPDATES {
                    world.pass(1, false)?;
                    let after = states(&world);
                    let max_step = |loose: bool| {
                        before
                            .iter()
                            .zip(&after)
                            .filter(|(a, _)| a.1 == loose)
                            .map(|(a, b)| {
                                ((a.0[0] - b.0[0]).powi(2) + (a.0[1] - b.0[1]).powi(2) + (a.0[2] - b.0[2]).powi(2))
                                    .sqrt()
                            })
                            .fold(0.0_f32, f32::max)
                    };
                    steps.push((max_step(true), max_step(false)));
                    before = after;
                }
                Ok(steps)
            })
            .unwrap()
        };
        let off = run(false);
        let on = run(true);
        // The first update places the dress; it is not a relocation.
        let (mut reseeded, mut relocations) = (0, 0);
        for (index, (&(loose, pins), &(carried, glide))) in off.iter().zip(&on).enumerate().skip(1) {
            let update = index + 1;
            if pins >= BASELINE_STEP {
                reseeded += 1;
                assert!(loose >= BASELINE_STEP, "off: loose step at {update} is {loose}");
            }
            if pins >= RELOCATION {
                relocations += 1;
                assert!(carried <= glide + 1.0, "on: loose step {carried} at {update} exceeds pin glide {glide} + 1");
            }
        }
        assert!(
            reseeded > 0 && relocations > 0,
            "the window holds {reseeded} baseline steps, {relocations} relocations"
        );
    }

    /// The frames of a run that skips presentations, batches passes or smooths transitions: none of it may change what
    /// the simulation or a later frame is.
    mod presentation {
        use super::*;

        /// Passes of one update against passes of any other size (what a hidden batch runs) leave the same world: the sim
        /// state, the committed camera, the hair and cloth state and the frame the next pass presents. A hidden pass
        /// skips the frame build of every pass but its last, so this is also what shows after a hidden stretch.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn a_batched_pass_leaves_the_world_per_update_passes_leave() {
            /// Updates between two comparisons.
            const SEGMENT: u64 = 600;
            /// Segments compared: 3000 updates, a walk, doors and several actions.
            const SEGMENTS: u64 = 5;
            /// Sizes of the batched passes of one segment (sum to [`SEGMENT`]): single updates, a second, more than a
            /// second, an odd size and a long one.
            const BATCHES: [u64; 7] = [1, 59, 60, 61, 7, 240, 172];
            assert_eq!(BATCHES.iter().sum::<u64>(), SEGMENT);

            let scratch = Scratch::new("batched-pass");
            let run = |batched: bool| {
                let pointer = CameraPointer::default();
                with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
                    let mut world = input.build()?;
                    let mut observed = Vec::new();
                    for _ in 0..SEGMENTS {
                        let sizes: Vec<u64> = if batched { BATCHES.to_vec() } else { vec![1; SEGMENT as usize] };
                        for (index, size) in sizes.iter().enumerate() {
                            // As the pass thread does while hidden: no frame, until the pass that ends the segment.
                            world.set_prepare_presentation(index + 1 == sizes.len());
                            world.pass(*size as u32, false)?;
                        }
                        observed.push((
                            world.sim.updates(),
                            state_line(&world.sim),
                            world.scene.committed_camera_words(),
                            world.scene.secondary_digest(),
                            frame_digest(world.presentation.frame.as_ref().unwrap()),
                        ));
                    }
                    Ok(observed)
                })
                .unwrap()
            };
            let per_update = run(false);
            assert_eq!(per_update.last().map(|segment| segment.0), Some(SEGMENT * SEGMENTS));
            assert_eq!(per_update, run(true), "a batched pass changed the world");
        }

        /// Skipping the frame build of some passes (wallpaper on-demand preparation) must not touch the simulation or
        /// the frames of the passes that do prepare.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn skipped_presentations_do_not_change_simulation_or_later_frames() {
            let scratch = Scratch::new("skipped-presentations");
            let run = |skip: bool| {
                let pointer = CameraPointer::default();
                with_world::<_, WorldError>(real_spec(&scratch, &pointer, true), |input| {
                    let mut world = input.build()?;
                    let mut digests = Vec::new();
                    for pass in 0..900_u64 {
                        world.set_prepare_presentation(!skip || pass % 3 == 0);
                        world.pass(1, false)?;
                        if pass % 3 == 0 {
                            digests.push((pass, frame_digest(world.presentation.frame.as_ref().unwrap())));
                        }
                    }
                    Ok((state_line(&world.sim), digests))
                })
                .unwrap()
            };
            let (state_a, frames_a) = run(false);
            let (state_b, frames_b) = run(true);
            assert_eq!(state_a, state_b);
            assert_eq!(frames_a, frames_b);
        }

        /// `smooth_transitions=off` is the Original path: every published bone is the authoritative scalar set, bit for
        /// bit, the smoother's world-frame state is never touched, and the simulation (sim state line, committed camera)
        /// is identical to the on-mode run, so the layer cannot change gameplay. A real autonomous chain (walk arrivals,
        /// door handoffs, actions) at one pass per update; an off/off control is identical too.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn smooth_transitions_off_publishes_the_authoritative_pose_bit_for_bit() {
            let scratch = Scratch::new("smooth-off");
            let run = |smooth: bool| {
                let pointer = CameraPointer::default();
                with_world::<_, WorldError>(real_spec(&scratch, &pointer, smooth), |input| {
                    let mut world = input.build()?;
                    let (mut states, mut compared, mut differing) = (Vec::new(), 0, 0);
                    for update in 1..=700_u64 {
                        world.pass(1, update % 100 == 0)?;
                        if update % 100 == 0 {
                            states.push(world.presentation.state.clone().unwrap());
                        }
                        let pose = world.sim.actor().pose.osaka();
                        assert_eq!(world.transition.samples().len(), pose.len());
                        for (sample, transform) in world.transition.samples().iter().zip(pose) {
                            compared += 1;
                            differing +=
                                usize::from(sample.scalars.map(f32::to_bits) != transform.scalars().map(f32::to_bits));
                        }
                        if !smooth {
                            assert!(
                                world.transition.frames_untouched(),
                                "off mode touched the smoother's frames at update {update}"
                            );
                        }
                    }
                    Ok((world.scene.committed_camera_words(), states, compared, differing))
                })
                .unwrap()
            };
            let off = run(false);
            assert!(off.2 > 0);
            assert_eq!(off.3, 0, "off mode published {} bones that differ from the authoritative pose", off.3);
            let control = run(false);
            assert_eq!((&off.0, &off.1), (&control.0, &control.1), "off/off control is deterministic");
            let on = run(true);
            assert!(
                on.3 > 0,
                "the control (on) must actually present something different, else the check proves nothing"
            );
            assert_eq!((&off.0, &off.1), (&on.0, &on.1), "the layer changed authoritative camera/sim state");
        }
    }

    /// Secondary physics (hair and dress) on the real assets: what it may and may not change, and its independence of
    /// how the callbacks are grouped into passes.
    mod secondary {
        use std::collections::BTreeMap;

        use super::*;

        fn secondary_spec<'a>(scratch: &Scratch, pointer: &'a CameraPointer, secondary: bool) -> WorldSpec<'a> {
            let mut spec = real_spec(scratch, pointer, true);
            spec.visual.secondary_physics = secondary;
            spec
        }

        /// Secondary physics: the collider world builds from the real scene (every bone and room mesh exists), never
        /// moves a pin (pin positions are bit-identical to the off run), never touches authoritative state, and loose
        /// cloth over the floor footprint never ends a tick below it.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn secondary_physics_keeps_pins_exact_and_authoritative_state_untouched() {
            let scratch = Scratch::new("secondary-pins");
            let run = |secondary: bool| {
                let pointer = CameraPointer::default();
                with_world::<_, WorldError>(secondary_spec(&scratch, &pointer, secondary), |input| {
                    let mut world = input.build()?;
                    let mut states = Vec::new();
                    let mut pins = Vec::new();
                    let mut lowest = f32::INFINITY;
                    for update in 1..=700_u64 {
                        world.pass(1, update % 100 == 0)?;
                        if update % 100 == 0 {
                            states.push(world.presentation.state.clone().unwrap());
                        }
                        for (points, loose) in world.scene.cloth_states() {
                            for (point, _) in points.iter().zip(loose).filter(|(_, loose)| !**loose) {
                                pins.extend(point.map(f32::to_bits));
                            }
                            for (point, _) in points.iter().zip(loose).filter(|(_, loose)| **loose) {
                                if point[0].abs() < 4.0 && point[2].abs() < 4.0 {
                                    lowest = lowest.min(point[1]);
                                }
                            }
                        }
                    }
                    Ok((states, pins, lowest, world.scene.secondary_stats()))
                })
                .unwrap()
            };
            let (off_states, off_pins, _, off_stats) = run(false);
            let (on_states, on_pins, on_lowest, on_stats) = run(true);
            assert_eq!(off_stats, None);
            assert!(on_stats.is_some(), "secondary physics on must build the world");
            assert_eq!(on_states, off_states, "secondary physics changed authoritative simulation state");
            assert!(on_pins == off_pins, "a contact moved a pin");
            assert!(on_lowest >= -1e-4, "a loose point over the floor footprint ended a tick below it: y {on_lowest}");
            assert!(on_stats.unwrap().pushed > 0, "the window must exercise a push-out");
        }

        /// Secondary physics on the real assets: `on` leaves the authoritative state and every cloth pin identical
        /// (nothing reads the hair or the dress back) and changes the hair and the dress themselves.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn secondary_physics_changes_only_the_hair_and_the_dress() {
            let scratch = Scratch::new("secondary-changes");
            let run = |secondary: bool| {
                let pointer = CameraPointer::default();
                let mut spec = real_spec(&scratch, &pointer, true);
                spec.world_seconds = Some(43200.0);
                spec.visual.secondary_physics = secondary;
                with_world::<_, WorldError>(spec, |input| {
                    let mut world = input.build()?;
                    let (mut trace, mut pins, mut states) = (Vec::new(), Vec::new(), Vec::new());
                    for update in 1..=1500_u64 {
                        world.pass(1, update % 100 == 0)?;
                        trace.push(world.scene.secondary_digest());
                        if update % 100 == 0 {
                            states.push(world.presentation.state.clone().unwrap());
                        }
                        for (points, loose) in world.scene.cloth_states() {
                            pins.extend(
                                points
                                    .iter()
                                    .zip(loose)
                                    .filter(|(_, loose)| !**loose)
                                    .flat_map(|(point, _)| point.map(f32::to_bits)),
                            );
                        }
                    }
                    Ok((trace, pins, states, world.scene.secondary_stats()))
                })
                .unwrap()
            };
            let (off, off_pins, off_states, off_stats) = run(false);
            let (on, on_pins, on_states, on_stats) = run(true);
            assert_eq!(off_stats, None, "the original solvers must never count a modern contact");
            assert!(on_stats.is_some());
            assert_eq!(on_states, off_states, "the modern physics changed authoritative state");
            assert!(on_pins == off_pins, "the modern physics moved a cloth pin");
            assert!(on.iter().zip(&off).any(|(a, b)| a[0] != b[0]), "the modern hair never differed from the original");
            assert!(
                on.iter().zip(&off).any(|(a, b)| a[1..] != b[1..]),
                "the modern dress never differed from the original"
            );
        }

        /// What a pass of several callbacks presents: its last callback. The shown cloth bytes equal those of the same
        /// number of single-callback passes, and stay the solver's own allocation (no copy-on-write).
        fn shown_after(scratch: &Scratch, secondary: bool, schedule: &[f32]) -> (u32, Vec<Vec<u8>>, bool) {
            let pointer = CameraPointer::default();
            with_world::<_, WorldError>(secondary_spec(scratch, &pointer, secondary), |input| {
                let mut world = input.build()?;
                let mut callbacks = 0;
                let mut engine = EnginePass::default();
                for &elapsed in schedule {
                    callbacks = engine.run(elapsed, INTERVAL_MS);
                    world.pass(callbacks, false)?;
                }
                let presentation = world.presentation.frame.as_ref().unwrap();
                assert!(!presentation.cloths.is_empty());
                let shown: Vec<Vec<u8>> =
                    presentation.cloths.iter().map(|cloth| cloth.output_vertices().to_vec()).collect();
                let same_allocation = presentation
                    .cloths
                    .iter()
                    .zip(world.scene.cloth_outputs())
                    .all(|(shown, solver)| shown.output_vertices().as_ptr() == solver.as_ptr());
                Ok((callbacks, shown, same_allocation))
            })
            .unwrap()
        }

        /// Callbacks before the last of a pass advance state only, with the original solvers and with the modern ones.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn catch_up_keeps_the_shown_cloth_frame_and_allocation() {
            let scratch = Scratch::new("secondary-catch-up");
            for secondary in [false, true] {
                let (_, canonical, _) = shown_after(&scratch, secondary, &[INTERVAL_MS; 43]);
                let mut grouped = vec![INTERVAL_MS; 40];
                grouped.push(55.0);
                let (callbacks, shown, same_allocation) = shown_after(&scratch, secondary, &grouped);
                assert!(callbacks > 1, "secondary physics {secondary}: the last pass is a catch-up");
                assert_eq!(
                    shown, canonical,
                    "secondary physics {secondary}: the grouped pass did not present its last callback"
                );
                assert!(
                    same_allocation,
                    "secondary physics {secondary}: catch-up callbacks reallocated the shown cloth"
                );
            }
        }

        /// Secondary digests (Hair/force, then each cloth) keyed by `sim.updates()` after every pass of `schedule`;
        /// `secondary` turns on `secondary_physics` (a natural run, world seconds 43200).
        fn secondary_trace(pacing: Pacing, ticks: u64, schedule: &[f32], secondary: bool) -> BTreeMap<u64, Vec<u64>> {
            let scratch = Scratch::new("secondary-trace");
            let pointer = CameraPointer::default();
            let mut spec = real_spec(&scratch, &pointer, true);
            spec.pacing = pacing;
            if secondary {
                spec.world_seconds = Some(43200.0);
                spec.visual.secondary_physics = true;
            }
            with_world::<_, WorldError>(spec, |input| {
                let mut world = input.build()?;
                let mut trace = BTreeMap::new();
                let mut pass = 0;
                let mut engine = EnginePass::default();
                while world.sim.updates() < ticks {
                    world.pass(engine.run(schedule[pass % schedule.len()], INTERVAL_MS), false)?;
                    pass += 1;
                    trace.insert(world.sim.updates(), world.scene.secondary_digest());
                }
                Ok(trace)
            })
            .unwrap()
        }

        const GROUPINGS: [&[f32]; 3] = [&[33.4], &[50.1], &[16.0, 17.0, 17.0]];

        /// Modern pacing: Hair, force and every cloth are bit-identical at each logical tick to the exact-interval
        /// single-callback run, whatever the grouping or millisecond rounding, with the original solvers (the first
        /// 600 updates) and with the secondary physics on (through the first walk and the hands-up window).
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn modern_secondary_state_is_independent_of_pass_grouping() {
            for (secondary, ticks) in [(false, 600), (true, 1400)] {
                let canonical = secondary_trace(Pacing::Modern, ticks + 10, &[INTERVAL_MS], secondary);
                for schedule in GROUPINGS {
                    let grouped = secondary_trace(Pacing::Modern, ticks, schedule, secondary);
                    assert!(
                        schedule[0] < 20.0 || grouped.len() < canonical.len() * 3 / 4,
                        "secondary physics {secondary}: {schedule:?} must actually group callbacks"
                    );
                    for (updates, digest) in &grouped {
                        assert_eq!(
                            digest, &canonical[updates],
                            "secondary physics {secondary}: {schedule:?} at update {updates}"
                        );
                    }
                }
            }
        }

        /// Original pacing keeps today's per-pass contract: exact-interval passes match the canonical run, while a
        /// catch-up pass (cloth once per pass with the pass's elapsed time, force shared with catch-up Hair) does not.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn original_pacing_keeps_the_per_pass_secondary_contract() {
            let canonical = secondary_trace(Pacing::Modern, 600, &[INTERVAL_MS], false);
            assert_eq!(secondary_trace(Pacing::Original, 600, &[INTERVAL_MS], false), canonical);
            let grouped = secondary_trace(Pacing::Original, 600, &[50.1], false);
            assert!(grouped.iter().any(|(updates, digest)| digest != &canonical[updates]));
        }
    }

    /// The shop overlay the world builds from the shop's state.
    mod shop {
        use openosaka_rules::Ruleset;
        use openosaka_sim::Money;
        use openosaka_sim::shop::{ShopInput, ShopTick};

        use super::*;

        /// A shop with `key` on offer at `price` and the fresh start's items, with 7940 money.
        fn open_shop<'a>(
            tables: &'a Tables<'a>,
            key: &'static str,
            price: u32,
            ending: bool,
        ) -> (Shop<'a>, Items<'a>, Money) {
            let mut shop = Shop::new(content(), tables).unwrap();
            let items = openosaka_sim::items::from_save(tables, &[]);
            let balance = Money::new(7940);
            shop.open(key, price, ending, balance.get());
            (shop, items, balance)
        }

        /// One shop update of an interval; the shop must stay active.
        fn tick(shop: &mut Shop<'_>, items: &mut Items<'_>, balance: &mut Money) {
            assert_eq!(shop.update(INTERVAL_MS, ShopInput::default(), balance, items), ShopTick::Active);
        }

        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn shop_update_conversion_uses_current_presentation() {
            let ruleset = Ruleset::builtin();
            let (tables, catalog) = (Tables::of(ruleset), Catalog::of(ruleset));
            let (mut shop, mut items, mut balance) = open_shop(&tables, "greenCap", 5600, false);
            for _ in 0..8 {
                tick(&mut shop, &mut items, &mut balance);
            }
            let view = shop.view();
            let overlay =
                shop_overlay(&catalog, &tables, view, &items, (640, 480), &ShopRoots::new((640, 480))).unwrap();
            assert_eq!(overlay.updates, 8);
            assert_eq!(overlay.tv_query, (overlay.updates - 1) as f32, "the TV clip is at the frame of this update");
            assert_eq!(overlay.spin, view.spin);
            assert_eq!(overlay.dial_positions, view.dial_positions);
        }

        /// Autobuy can only buy while the offer is still waiting for a click (`ShopStage::Offering`): the default
        /// windup must end before the TV clip does, or the offer closes unbought.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn default_autobuy_windup_ends_before_the_normal_offer_clip_does() {
            let ruleset = Ruleset::builtin();
            let tables = Tables::of(ruleset);
            let (mut shop, mut items, mut balance) = open_shop(&tables, "greenCap", 5600, false);
            while shop.view().state == ShopStage::Offering {
                tick(&mut shop, &mut items, &mut balance);
            }
            let waited = shop.view().updates;
            let windup = autobuy_windup_updates(openosaka_config::Settings::default().game.autobuy_windup_ms);
            assert!(windup < waited, "the default windup of {windup} updates outlasts the offer clip of {waited}");
        }

        /// Shop open -> live-root chronology at 800x600 (`root-x87` scan800-01, `shop-root-writer-01` brackets): the
        /// open frame draws with the open writer's root `-4300.0`; the clip setter changes the root word to
        /// `0xc5865ffe` inside the first shop call, after that call's balloon vertex stores (`00425b2d`), so the first
        /// update's balloon still reads `-4300.0` while its draw root is live; every later call reads the live root.
        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn shop_overlay_roots_follow_the_first_pass_chronology() {
            let ruleset = Ruleset::builtin();
            let (tables, catalog) = (Tables::of(ruleset), Catalog::of(ruleset));
            let (mut shop, mut items, mut balance) = open_shop(&tables, "greenCap", 5600, false);
            let viewport = (800, 600);
            let bits = |root: [f32; 2]| root.map(f32::to_bits);
            let open_words = [(-4300.0f32).to_bits(), 2350.0f32.to_bits()];
            let live_words = [0xc586_5ffe, 2350.0f32.to_bits()];
            let roots = ShopRoots::new(viewport);
            let open_frame = shop_overlay(&catalog, &tables, shop.view(), &items, viewport, &roots).unwrap();
            assert_eq!(open_frame.updates, 0);
            assert_eq!((bits(open_frame.tv_root), bits(open_frame.balloon_root)), (open_words, open_words));
            tick(&mut shop, &mut items, &mut balance);
            let first = shop_overlay(&catalog, &tables, shop.view(), &items, viewport, &roots).unwrap();
            assert_eq!(first.updates, 1);
            openosaka_testkit::assert_words_close_to_original(&bits(first.tv_root), &live_words, "first live tv root");
            assert_eq!(bits(first.balloon_root), open_words);
            tick(&mut shop, &mut items, &mut balance);
            let second = shop_overlay(&catalog, &tables, shop.view(), &items, viewport, &roots).unwrap();
            openosaka_testkit::assert_words_close_to_original(&bits(second.tv_root), &live_words, "tv root");
            openosaka_testkit::assert_words_close_to_original(&bits(second.balloon_root), &live_words, "balloon root");
        }

        #[test]
        #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
        fn ending_offer_variant_reaches_the_shop_overlay() {
            let ruleset = Ruleset::builtin();
            let (tables, catalog) = (Tables::of(ruleset), Catalog::of(ruleset));
            let (mut shop, mut items, mut balance) = open_shop(&tables, "ending", 0, true);
            tick(&mut shop, &mut items, &mut balance);
            let overlay =
                shop_overlay(&catalog, &tables, shop.view(), &items, (640, 480), &ShopRoots::new((640, 480))).unwrap();
            assert!(overlay.ending_offer);
            assert_eq!(overlay.updates, 1);
        }
    }
}
