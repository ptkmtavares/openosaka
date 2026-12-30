//! Session driver: the simulation as a plain library object, driven one pass at a time.
//!
//! A [`Session`] runs the same [`Autonomous`] world the windowed and headless frontends run
//! ([`with_world`](super::build::with_world), `WorldInput::build`): there is no second simulation path. It is
//! synchronous and single-threaded; nothing advances except inside [`Session::step`], so the caller owns the pace
//! (a test steps thousands of passes at once, a debugger one at a time, an agent a few and then looks).
//!
//! # Interface
//!
//! ```text
//! Session::with(&content, &SessionConfig, |session| { ... })    scoped constructor
//!   session.step(n)            advance n ticks of the game clock
//!   session.step_each(n, each) the same, with a call after every engine update
//!   session.state()            -> WorldState, a typed snapshot of everything a command can change
//!   session.command(cmd)       -> Result<(), CommandError>; takes effect at the next tick
//!   session.drain_events()     -> the events since the last drain, in order, as an iterator over the log
//!   session.tables()           -> the tables of the rules the world runs on, mods included
//!   actions(&tables), items(&tables), faces(&tables) -> the names a command accepts
//! ```
//!
//! * **Scoped constructor.** The world borrows the loaded content, so a `Session` cannot own it without
//!   self-reference; [`Session::with`] builds the world, runs the closure and then ends the world like a frontend
//!   does (the profile is saved when the closure succeeds, never after an error).
//! * **Determinism.** The same content, [`SessionConfig`] and the same sequence of `step`/`command` calls give the
//!   same [`WorldState`] sequence and the same [`Event`] sequence within one build. Wall-clock time never enters.
//!   The presentation is prepared only when a frame is asked for ([`Session::frame`]), so a session needs no GPU,
//!   window or audio device.
//! * **Sound.** A session is silent until `Session::open_soundtrack` (with the `audio` feature) gives it a
//!   soundtrack the caller takes with `Session::mix`, in the time of the updates rather than of the machine.
//! * **Time.** One tick is one engine update of `INTERVAL_MS` (the modern fixed game clock) at speed 1;
//!   [`Command::SetSpeed`] runs several updates (or, below 1, fewer) per tick, [`Command::SetPaused`] none.
//!   [`WorldState::updates`] counts engine updates.
//! * **Player commands** are inputs the game has: [`Command::Click`] (a canvas pixel), [`Command::BuyOffer`] (a click
//!   at the centre of the open shop offer), [`Command::Poke`] (a click on what the rules answer for) and
//!   [`Command::Menu`] (the menu's settings rows).
//! * **Debug commands** change the world on purpose, each through a mechanism the simulation already has (the
//!   controller queue, the item setters, the shop open, the `ending` callback's flag), so the changed state evolves
//!   by the normal rules: force or queue an action or clip ([`Command::ForceAction`], [`Command::PlayClip`],
//!   [`Command::WalkTo`]) or a whole script ([`Command::ForceScript`]), switch the actor's own decisions off
//!   ([`Command::SetAutonomy`]), set needs, sleeping,
//!   money, the clock and its ratio, grant or revoke items, force or expire a shop offer, start the ending, hold a face
//!   ([`Command::SetFace`]), pause and change speed, and toggle the presentation options ([`Command::SetOption`]).
//!   Invalid ones return a
//!   [`CommandError`] (unknown names list the valid ones) and change nothing. [`Command`] is `#[non_exhaustive]`.
//!   An action forced with [`Timing::Now`] may put the actor anywhere (the game only changes place between matching
//!   poses), so the presentation cuts to it rather than blending from the interrupted pose, and the garments are
//!   re-seeded on her; [`WorldState::reach`] shows that hair and garments stayed on the body.
//! * **Events** are typed ([`EventKind`]): the source's audio events, and the shop, action, item, money and ending
//!   transitions derived by comparing the world before and after each update. Each carries the update it happened at.
//! * **Observation of the presentation.** [`Session::physics`] reads each garment's reach, the collider world's
//!   counters and how far the presented body is from the authoritative one; [`Session::frame`] chains frames through
//!   `Frame::previous`, so the interpolation a window runs can be driven headless. [`Session::close_ups`] says where
//!   the head and the feet are in the latest frame.
//! * **Output.** A session prints nothing to stdout (its `WorldSpec::console` is silent): stdout may carry a protocol.
//! * **Profile.** [`Profile::Fresh`] never reads or writes a save; [`Profile::Directory`] opens the persistent
//!   profile (single writer, native save) and publishes it when the shop closes and when the session ends. Debug
//!   changes to money and items are part of the state a shop close publishes.
//!
//! The progression a session starts from is the profile's native save, or the original's fresh start. A test that
//! needs a richer start installs a native image into a scratch profile with `install_profile_image` and uses
//! [`Profile::Directory`], or grants items with debug commands.
mod command;
mod config;
mod director;
mod drawn;
mod error;
mod sound;
mod state;

use super::error::WorldError;
use command::{clip_names, finite, is_clip, known_action, known_face, known_item, ranged};
use error::failed;
pub use error::{CommandError, Limit, SessionError};
use openosaka_content::ContentStore;
use openosaka_sim::{
    Tables,
    action::Params,
    ending::Phase,
    shop::{Shop, ShopStage, ShopView},
};

pub use openosaka_sim::Date;
pub use openosaka_sim::supplier::Needs;

use openosaka_scene::scene::SceneAssets;

use super::shared::{MAX_BLEND_TICKS, MenuCommand, PreviousFrame};
use super::{
    HEADING,
    autonomous::{Autonomous, PERCENT},
    build::{WorldSpec, with_world_replay},
    diagnostics::pose_digest,
    input::CameraPointer,
    passes::snapshot,
    physics,
    shared::Frame,
};

pub use super::build::ModReport;
pub use super::physics::{BodyDeviation, ClothPiece, HairView, Physics};
pub use crate::journal::PokeTarget;
pub use command::{
    ActionInfo, ActionKind, Command, FaceInfo, FaceRef, ItemInfo, MAX_SPEED, MAX_TIME_RATIO, Setting, Timing, actions,
    faces, items,
};
pub use config::{Canvas, Profile, SessionConfig};
pub use director::{Director, DirectorError};
pub use drawn::CloseUps;
pub use openosaka_content::ModInfo;
pub use openosaka_rules::declared::Declaration;
pub use openosaka_scene::physics::{BodyMesh, GarmentCost, Penetration, SecondaryStats};
pub use openosaka_sim::{
    FactValue,
    choice::{PickReport, RecordReport, StageReport, StageState, Verdict},
};
pub use state::{
    Event, EventKind, Face, GameClock, Offer, OfferPhase, Options, Reach, RuleFacts, ScreenShown, WorldState,
};

/// Sample rate in Hz of a session's soundtrack (`Session::mix`): the rate of the game's decoded sounds.
pub const SOUNDTRACK_RATE: u32 = 48_000;

/// Interleaved channels of a session's soundtrack: stereo.
pub const SOUNDTRACK_CHANNELS: u16 = 2;

/// Updates after a [`Timing::Now`] command in which the next controller boundary is a presentation cut. The controller
/// retires the interrupted action at the next update and starts the forced one at the one after.
const FORCED_CUT_UPDATES: u8 = 3;

/// Events the log holds before it grows. A debugger drains it after each step or every few, which leaves a handful; a
/// session nobody drains grows it without bound (one event per action start, shop transition, money change and cue).
const EVENT_LOG_HINT: usize = 1024;

/// Audio events one update records before the recorder grows: the room `openosaka_sim` gives its own buffer of the same
/// calls (the shop's two cues, the ending's three music calls, the cues of the sound graph).
const AUDIO_HINT: usize = 16;

/// The last observed values the derived events compare against.
struct Watch<'r> {
    action: Option<usize>,
    shop_open: bool,
    /// The stage of the open offer; `None` while the shop is closed.
    shop_stage: Option<ShopStage>,
    offer: Option<(&'r str, u32)>,
    ending: bool,
    money: u32,
    owned: Vec<bool>,
}

/// The ruleset's own spelling of the receiver `key`: events carry it without copying.
fn receiver_key<'r>(tables: &Tables<'r>, key: &str) -> Option<&'r str> {
    tables.receivers().iter().map(|&(name, ..)| name).find(|&name| name == key)
}

/// The item and price of the open shop offer, in the spelling events carry; `None` while the shop is closed.
fn offered_item<'r>(tables: &Tables<'r>, shop: ShopView<'_>) -> Option<(&'r str, u32)> {
    let candidate = shop.candidate.filter(|_| shop.open)?;
    Some((receiver_key(tables, candidate.key)?, candidate.price))
}

/// One running world; see the module docs.
pub struct Session<'s> {
    world: Autonomous<'s>,
    assets: &'s SceneAssets,
    mods: ModReport<'s>,
    watch: Watch<'s>,
    /// A canvas-changing menu row was applied; frames must use the current canvas.
    canvas_changed: bool,
    events: Vec<Event<'s>>,
    speed: f32,
    /// Fraction of an update carried between ticks at a speed that is not a whole number.
    carry: f32,
    paused: bool,
    /// The frame [`Self::frame`] handed out last: the next one blends from it (`Frame::previous`).
    shown: Option<PreviousFrame<'s>>,
}

impl<'s> Session<'s> {
    /// Builds the world of `content` for `config`, runs `run` on it and ends the world. See the module docs for why
    /// the session is scoped.
    pub fn with<R>(
        content: &ContentStore,
        config: &SessionConfig,
        run: impl FnOnce(&mut Session<'_>) -> Result<R, SessionError>,
    ) -> Result<R, SessionError> {
        let pointer = CameraPointer::default();
        let spec = WorldSpec {
            world_seconds: config.world_seconds,
            date: Some(config.date),
            visual: config.visual,
            resolution: Some(config.canvas.window_config()),
            camera_auto: config.camera_auto,
            hirahira: config.hirahira,
            hidden_content: config.hidden_content,
            mod_options: config.mod_options.clone(),
            clip: config.clip,
            persistence: match &config.profile {
                Profile::Fresh => None,
                Profile::Directory(persistence) => Some(persistence.clone()),
            },
            ..WorldSpec::headless(content, &pointer, config.seed)
        };
        with_world_replay(spec, config.start_routine.as_deref(), |input| {
            let assets = input.assets;
            let mods = input.mods();
            #[cfg(feature = "audio")]
            let content = input.content;
            let mut world = input.build()?;
            world.set_prepare_presentation(false);
            // What [`Session::open_soundtrack`] loads its sounds from.
            #[cfg(feature = "audio")]
            {
                world.audio.content = Some(content);
            }
            let mut session = Session::adopt(world, assets, mods);
            let value = run(&mut session)?;
            session.world.finish().map_err(WorldError::FinalSave)?;
            Ok(value)
        })
    }

    /// Advances `ticks` ticks of the game clock: one engine update each at speed 1, none while paused.
    pub fn step(&mut self, ticks: u32) -> Result<(), SessionError> {
        self.step_each(ticks, |_| Ok(()))
    }

    /// [`Self::step`] that calls `each` after every engine update, however many a tick holds, with the world as that
    /// update left it. An error of `each` stops the step there.
    ///
    /// # Errors
    /// An update failed, or `each` did.
    pub fn step_each<E: From<SessionError>>(
        &mut self,
        ticks: u32,
        mut each: impl FnMut(&mut Self) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.paused {
            return Ok(());
        }
        for _ in 0..ticks {
            self.carry += self.speed;
            let updates = self.carry.floor();
            self.carry -= updates;
            for _ in 0..updates as u32 {
                self.world.pass(1, false).map_err(failed)?;
                self.observe();
                each(self)?;
            }
        }
        Ok(())
    }

    /// Applies `command` now (it shows in [`Self::state`] at once; inputs reach the simulation at the next update).
    pub fn command(&mut self, command: Command) -> Result<(), CommandError> {
        match command {
            Command::Click { x, y } => {
                let (x, y) = self.world.canvas_to_ui(x, y);
                self.world.pointer.scripted_click(x, y);
                self.world.pointer.tap(x, y);
                Ok(())
            }
            Command::BuyOffer => self.buy_offer(),
            Command::Poke(target) => {
                let names = self.world.click_targets.names();
                if let PokeTarget::Node(name) = &target
                    && !names.contains(&name.as_str())
                {
                    let valid = names.iter().map(|&name| name.to_owned()).collect();
                    return Err(CommandError::UnknownNode { name: name.clone(), valid });
                }
                self.world.pointer.poke(target);
                Ok(())
            }
            Command::Menu(row) => {
                self.world.apply_menu(row).map_err(|error| CommandError::Menu(error.to_string()))?;
                self.canvas_changed |= matches!(row, MenuCommand::Resolution(_) | MenuCommand::Clip(_));
                Ok(())
            }
            Command::Pointer(input) => {
                if let Some((x, y)) = input.click_ui {
                    self.world.pointer.scripted_click(x, y);
                }
                if let Some(camera) = input.camera() {
                    self.world.pointer.scripted_camera(camera);
                }
                Ok(())
            }
            Command::ForceAction { action, params, timing } => {
                let name = known_action(self.world.tables, &action, self.world.sim.layers())?;
                let params = Params::copy_of(&params).map_err(CommandError::Params)?;
                self.force(name, params, timing);
                Ok(())
            }
            Command::ForceScript { script, timing } => self.force_script(script, timing),
            Command::LogPicks(on) => {
                self.world.sim.log_picks(on);
                Ok(())
            }
            Command::PlayClip { clip, duration_ms, timing } => self.play_clip(clip, duration_ms, timing),
            Command::WalkTo { x, z, timing } => {
                finite("walk x", x)?;
                finite("walk z", z)?;
                self.force("walk", Params::floats(&[x, z]), timing);
                Ok(())
            }
            Command::PlaceActor { position, heading } => {
                for value in position.into_iter().flatten() {
                    finite("position", value)?;
                }
                if let Some(heading) = heading {
                    finite("heading", heading)?;
                }
                self.world.sim.place_actor(position, heading);
                self.world.transition.request_placement_cut();
                Ok(())
            }
            Command::SetAutonomy(on) => {
                self.world.sim.set_scripted_only(!on);
                Ok(())
            }
            Command::SetNeeds(needs) => self.set_needs(needs),
            Command::SetSleeping(on) => {
                self.world.sim.set_sleeping(on);
                Ok(())
            }
            Command::SetClock { seconds } => {
                finite("clock seconds", seconds)?;
                self.world.sim.set_world_seconds(seconds);
                Ok(())
            }
            Command::SetTimeRatio(ratio) => {
                ranged("time ratio", ratio, MAX_TIME_RATIO)?;
                self.world.sim.set_time_ratio(ratio);
                Ok(())
            }
            Command::SetDate(date) => {
                self.world.sim.set_date(date);
                Ok(())
            }
            Command::SetFace(face) => {
                let slot = face.map(|face| known_face(self.world.tables, &face)).transpose()?;
                self.world.sim.hold_face(slot);
                Ok(())
            }
            Command::SetSpeed(speed) => {
                ranged("speed", speed, MAX_SPEED)?;
                self.speed = speed;
                Ok(())
            }
            Command::SetPaused(paused) => {
                self.paused = paused;
                Ok(())
            }
            Command::SetMoney(money) => {
                self.world.sim.set_balance(money);
                Ok(())
            }
            Command::GrantItem(key) => {
                let key = known_item(self.world.tables, &key)?;
                self.world.sim.grant_item(key);
                Ok(())
            }
            Command::WearItem(key) => {
                let key = known_item(self.world.tables, &key)?;
                if !command::items(self.world.tables).iter().any(|item| item.key == key && item.wearable) {
                    return Err(CommandError::NotWearable(key.to_owned()));
                }
                self.world.sim.wear_accessory(key);
                Ok(())
            }
            Command::RevokeItem(key) => {
                let key = known_item(self.world.tables, &key)?;
                self.world.sim.revoke_item(key);
                Ok(())
            }
            Command::ForceOffer(key) => {
                let key = known_item(self.world.tables, &key)?;
                self.world.sim.force_offer(key);
                Ok(())
            }
            Command::ExpireOffer => self.expire_offer(),
            Command::TriggerEnding => {
                self.world.sim.start_ending();
                Ok(())
            }
            Command::SetOption(setting) => self.set_option(setting),
        }
    }

    fn force_script(&mut self, script: String, timing: Timing) -> Result<(), CommandError> {
        if !self.world.sim.script_names().any(|name| name == script) {
            let valid = self.world.sim.script_names().map(str::to_owned).collect();
            return Err(CommandError::UnknownScript { name: script, valid });
        }
        let now = timing == Timing::Now;
        match self.world.sim.run_script(&script, now) {
            Ok(true) => {
                if now {
                    self.world.transition.request_cut(FORCED_CUT_UPDATES);
                }
                Ok(())
            }
            Ok(false) => Err(CommandError::IdleScript(script)),
            Err(error) => Err(CommandError::Script(error.to_string())),
        }
    }

    fn play_clip(&mut self, clip: String, duration_ms: u32, timing: Timing) -> Result<(), CommandError> {
        let layers = self.world.sim.layers();
        let name = known_action(self.world.tables, &clip, layers)?;
        if !is_clip(self.world.tables, name, layers) {
            return Err(CommandError::NotAClip { name: clip, valid: clip_names(self.world.tables, layers) });
        }
        let params = Params::copy_of(&[format!("{duration_ms}t")]).map_err(CommandError::Params)?;
        self.force(name, params, timing);
        Ok(())
    }

    fn set_needs(&mut self, needs: Needs) -> Result<(), CommandError> {
        for (what, value) in
            [("sleepiness", needs.sleepiness), ("hunger", needs.hunger), ("restlessness", needs.restlessness)]
        {
            finite(what, value)?;
        }
        self.world.sim.set_needs(needs);
        Ok(())
    }

    fn buy_offer(&mut self) -> Result<(), CommandError> {
        let shop = self.world.sim.shop();
        let Some(candidate) = shop.candidate.filter(|_| shop.open) else { return Err(CommandError::NoOffer) };
        if shop.state != ShopStage::Offering {
            return Err(CommandError::OfferNotWaiting(OfferPhase::of(shop.state)));
        }
        let money = self.world.sim.balance();
        if candidate.price > money {
            return Err(CommandError::Unaffordable { price: candidate.price, money });
        }
        let (x, y) = Shop::centre_click(self.world.overlays.ui_viewport);
        self.world.pointer.scripted_click(x, y);
        Ok(())
    }

    fn expire_offer(&mut self) -> Result<(), CommandError> {
        if self.world.sim.expire_offer() {
            Ok(())
        } else {
            let shop = self.world.sim.shop();
            Err(if shop.open {
                CommandError::OfferNotWaiting(OfferPhase::of(shop.state))
            } else {
                CommandError::NoOffer
            })
        }
    }

    /// Queues or runs a registry action the way root preparation does (queue insertion), after an interrupt for
    /// [`Timing::Now`].
    fn force(&mut self, name: &str, params: Params, timing: Timing) {
        if timing == Timing::Now {
            self.world.sim.interrupt_action();
            // The interruption puts the actor wherever the new action starts, which need not be anywhere near where
            // she stood. The game only changes place between matching poses, so the presentation cuts to it instead
            // of sliding the body across the room (and dragging the garments behind it).
            self.world.transition.request_cut(FORCED_CUT_UPDATES);
        }
        // The registry's own name: cloning it costs a reference count, not an allocation.
        let Some(shared) = self.world.sim.objects().shared_name(name) else {
            debug_assert!(false, "{name} was validated against the registry");
            return;
        };
        let queued = self.world.sim.push_command(&openosaka_sim::action::Command { name: shared, params });
        debug_assert!(queued, "{name} was validated against the registry");
    }

    fn set_option(&mut self, setting: Setting) -> Result<(), CommandError> {
        super::reload::set_visual(&mut self.world, setting)
            .map(drop)
            .map_err(|error| CommandError::Scene(error.to_string()))
    }

    /// The scene assets frames draw from; the same address for the whole session (a renderer keys its resources on it).
    pub fn assets(&self) -> &'s SceneAssets {
        self.assets
    }

    /// The canvas in pixels (the `WindowConfig` size, the clipped square under `Window&Clip`): what a frame is
    /// projected for and what click coordinates are in.
    pub fn canvas_size(&self) -> (u32, u32) {
        self.world.overlays.viewport
    }

    /// How far the secondary physics has strayed from the body; see [`Reach`].
    fn reach(&self) -> Reach {
        let cloth = physics::cloth_reach(&self.world);
        // A head matrix that cannot be inverted is a broken pose: report it as unbounded rather than as a calm 0.
        let hair = self.world.scene.hair_free_reach_world().unwrap_or(f32::INFINITY);
        Reach { cloth, hair }
    }

    /// The presented scene of the current state, without advancing anything: what the window would draw now. The
    /// presentation is built here, never during [`Self::step`]. Drawing it needs a renderer (`openosaka-render`).
    ///
    /// The frame carries the one handed out before it as `previous` while that was 1 to
    /// [`MAX_BLEND_TICKS`] updates earlier, as the window's mailbox does: a presenter's interpolation can be driven
    /// headless by calling this once per tick.
    pub fn frame(&mut self) -> Result<Frame<'s>, SessionError> {
        let mut frame = if self.world.sim.updates() == 0 {
            self.world.initial_frame().map_err(failed)?
        } else {
            self.world.presentation.frame = Some(self.world.scene.prepare().map_err(failed)?);
            self.world.presentation.updates = self.world.sim.updates();
            snapshot(&mut self.world).map_err(failed)?
        };
        if self.canvas_changed {
            // A prepared scene can still carry the prior canvas; reproject every frame after a canvas change.
            let to = self.world.reprojection().map_err(failed)?;
            frame.scene.reproject(&to);
        }
        let (updates, canvas) = (frame.updates, frame.canvas);
        frame.previous = self.shown.take().filter(|shown| {
            shown.updates < updates && updates - shown.updates <= MAX_BLEND_TICKS && shown.canvas == canvas
        });
        self.shown = Some(PreviousFrame { scene: frame.scene.clone(), real_us: frame.real_us, updates, canvas });
        Ok(frame)
    }

    /// The rectangle `[left, top, right, bottom]` of the latest [`Self::frame`], in fractions of its width and height,
    /// that holds the actor's joints; `None` before a frame and while she is hidden. Her body reaches past them.
    ///
    /// # Errors
    /// The scene's actor has a transform without a pose node.
    pub fn actor_rect(&self) -> Result<Option<[f32; 4]>, SessionError> {
        self.world.scene.actor_rect().map_err(failed)
    }

    /// The physics and transition summary of the world as it is now; see [`Physics`]. `&mut` because measuring the
    /// hair skins it; the simulation is not touched.
    pub fn physics(&mut self) -> Physics {
        physics::read(&mut self.world)
    }

    /// The skinned vertices of the actor's body as `(position, normal)` as of the last update: the surface a garment must not
    /// be inside of. A witness for tests and the debug server; the simulation is not touched.
    pub fn body_skin(&mut self) -> BodyMesh {
        self.world.scene.body_skin().unwrap_or_default()
    }

    /// The tables of the rules the world runs on: the built-in rules and those of the mods it applied.
    pub fn tables(&self) -> &'s Tables<'s> {
        self.world.tables
    }

    /// The world as it is now.
    pub fn state(&self) -> WorldState<'s> {
        let sim = &self.world.sim;
        let shop = sim.shop();
        let items = sim.items();
        let clock = sim.clock();
        let [x, y, z, ..] = sim.actor().instance;
        let (reaction, waiting) = sim.reaction_state();
        WorldState {
            updates: sim.updates(),
            script: sim.latest_script().map(str::to_owned),
            reaction: reaction.map(str::to_owned),
            waiting_reactions: waiting.map(str::to_owned).collect(),
            ambiences: sim.ambiences().filter(|(_, on)| *on).map(|(ambience, _)| ambience.name.clone()).collect(),
            winds: sim.winds().filter(|(_, on)| *on).map(|(wind, _)| wind.name.clone()).collect(),
            speech: sim.speech().map(str::to_owned),
            room_light: sim.room_light(),
            screen_effect: sim
                .screen_effect()
                .map(|effect| ScreenShown { name: effect.name.to_owned(), fade: effect.fade }),
            face: sim.face().map(|(slot, name)| Face { slot, name: name.map(str::to_owned) }),
            clock: GameClock { seconds: clock.seconds, ratio: clock.ratio },
            speed: self.speed,
            paused: self.paused,
            autonomous: !sim.scripted_only(),
            money: sim.balance(),
            action: sim.controller().current().map(|index| sim.objects().name(index).to_owned()),
            queue: sim.controller().queue_names().map(str::to_owned).collect(),
            clothing: sim.clothing(),
            position: [x, y, z],
            heading: sim.actor().instance[HEADING],
            sleeping: sim.brain().sleeping,
            needs: sim.brain().needs,
            items: self.world.tables.receivers().iter().map(|&(key, ..)| key).filter(|key| items.active(key)).collect(),
            worn: self
                .world
                .tables
                .receivers()
                .iter()
                .map(|&(key, ..)| key)
                .filter(|key| items.active(key) && items.is_worn(key))
                .collect(),
            counters: self
                .world
                .tables
                .ruleset()
                .tables()
                .counters
                .iter()
                .map(|def| (def.name.as_str(), sim.counters().value(&def.name, sim.date()).unwrap_or(0)))
                .collect(),
            completion_percent: sim.completion_ratio() * PERCENT,
            offer: shop.candidate.filter(|_| shop.open).map(|candidate| Offer {
                item: candidate.key.to_owned(),
                price: candidate.price,
                ending: candidate.ending,
                phase: OfferPhase::of(shop.state),
            }),
            ending: sim.ending().map(|scene| scene.phase().unwrap_or(Phase::Entrypoint)),
            reach: self.reach(),
            options: Options {
                smooth_transitions: self.world.visual.smooth_transitions,
                smooth_lighting: self.world.visual.smooth_lighting,
                smooth_camera: self.world.visual.smooth_camera,
                secondary_physics: self.world.visual.secondary_physics,
                hirahira: sim.hirahira(),
                automatic_camera: self.world.scene.camera_auto(),
                canvas: Canvas::of(self.world.overlays.window_config),
                clip: self.world.overlays.clip,
            },
            rng: sim.rng_state(),
            pose_digest: pose_digest(sim),
            seed: self.world.seed,
        }
    }

    /// The mods the world runs, and why each other one was left out.
    pub fn mods(&self) -> &ModReport<'s> {
        &self.mods
    }

    /// What the rules read of the actor and the world now.
    pub fn rule_facts(&self) -> RuleFacts {
        let sim = &self.world.sim;
        RuleFacts {
            values: sim.rule_facts(),
            repetition: sim.repetitions().map(|(key, value)| (key.to_owned(), value)).collect(),
        }
    }

    /// The reports of the picks of the rules made since the last call ([`Command::LogPicks`]), in order.
    pub fn drain_picks(&mut self) -> Vec<PickReport> {
        self.world.sim.take_picks()
    }

    /// What each choice would answer if the actor drew from it now and whether each replacement's condition holds, with
    /// every record's condition and weight. The facts are as they are now, and the draws the functions make come from
    /// copies of the generator, so the game is not touched.
    ///
    /// # Errors
    /// [`CommandError::Script`] when a function of the rules fails.
    pub fn explain_choices(&self) -> Result<Vec<PickReport>, CommandError> {
        self.world.sim.explain_choices().map_err(|error| CommandError::Script(error.to_string()))
    }

    /// Takes the events recorded since the last call, in order. The log keeps its storage: the events are dropped from it
    /// as they are read, or when the iterator is dropped unread.
    pub fn drain_events(&mut self) -> std::vec::Drain<'_, Event<'s>> {
        self.events.drain(..)
    }

    /// Records the audio events of the update and the transitions since the previous one.
    fn observe(&mut self) {
        let Self { world, watch, events, .. } = self;
        let tables = world.tables;
        let sim = &world.sim;
        let update = sim.updates();
        let mut push = |kind| events.push(Event { update, kind });
        for audio in world.audio.recorded.iter_mut().flat_map(|recorded| recorded.drain(..)) {
            push(EventKind::Audio(audio));
        }
        if let Some(recorded) = world.sound_events.as_mut().and_then(|sound| sound.recorded.as_mut()) {
            for (binding, member) in recorded.drain(..) {
                push(EventKind::ModSound { binding, member });
            }
        }
        let action = sim.controller().current();
        if action != watch.action {
            watch.action = action;
            if let Some(index) = action {
                push(EventKind::ActionStarted(sim.objects().command_name(index)));
            }
        }
        let shop = sim.shop();
        if shop.open && !watch.shop_open {
            let candidate = offered_item(tables, shop);
            if let Some((item, price)) = candidate {
                push(EventKind::ShopOpened { item, price });
            }
            watch.offer = candidate;
        }
        if shop.open
            && shop.state == ShopStage::Paying
            && matches!(watch.shop_stage, None | Some(ShopStage::Offering))
            && let Some((item, price)) = watch.offer
        {
            push(EventKind::Purchased { item, price });
        }
        if !shop.open && watch.shop_open {
            push(EventKind::ShopClosed);
        }
        watch.shop_open = shop.open;
        watch.shop_stage = shop.open.then_some(shop.state);
        let money = sim.balance();
        if money != watch.money {
            push(EventKind::MoneyChanged { from: watch.money, to: money });
            watch.money = money;
        }
        for ((owned, candidate), &(key, ..)) in
            watch.owned.iter_mut().zip(&sim.items().candidates).zip(tables.receivers())
        {
            if *owned != candidate.owned {
                *owned = candidate.owned;
                push(if *owned { EventKind::ItemGained(key) } else { EventKind::ItemLost(key) });
            }
        }
        let ending = sim.ending().is_some();
        if ending != watch.ending {
            watch.ending = ending;
            push(if ending { EventKind::EndingStarted } else { EventKind::EndingFinished });
        }
    }
}

impl<'r> Watch<'r> {
    fn new(world: &Autonomous<'r>) -> Self {
        let shop = world.sim.shop();
        Self {
            action: world.sim.controller().current(),
            shop_open: shop.open,
            shop_stage: shop.open.then_some(shop.state),
            offer: offered_item(world.tables, shop),
            ending: world.sim.ending().is_some(),
            money: world.sim.balance(),
            owned: world.sim.items().candidates.iter().map(|candidate| candidate.owned).collect(),
        }
    }
}
