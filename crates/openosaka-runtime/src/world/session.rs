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
//!   session.state()            -> WorldState, a typed snapshot of everything a command can change
//!   session.command(cmd)       -> Result<(), CommandError>; takes effect at the next tick
//!   session.drain_events()     -> Vec<Event>, everything that happened since the last drain, in order
//!   actions(), items()         -> the names a command accepts
//! ```
//!
//! * **Scoped constructor.** The world borrows the loaded content, so a `Session` cannot own it without
//!   self-reference; [`Session::with`] builds the world, runs the closure and then ends the world like a frontend
//!   does (the profile is saved when the closure succeeds, never after an error).
//! * **Determinism.** The same content, [`SessionConfig`] and the same sequence of `step`/`command` calls give the
//!   same [`WorldState`] sequence and the same [`Event`] sequence within one build. Wall-clock time never enters.
//!   The presentation is prepared only when a frame is asked for ([`Session::frame`]), so a session needs no GPU,
//!   window or audio device.
//! * **Time.** One tick is one engine update of `INTERVAL_MS` (the modern fixed game clock) at speed 1;
//!   [`Command::SetSpeed`] runs several updates (or, below 1, fewer) per tick, [`Command::SetPaused`] none.
//!   [`WorldState::updates`] counts engine updates.
//! * **Player commands** are inputs the game has: [`Command::Click`] (a canvas pixel), [`Command::BuyOffer`] (a click
//!   at the centre of the open shop offer) and [`Command::Menu`] (the menu's settings rows).
//! * **Debug commands** change the world on purpose, each through a mechanism the simulation already has (the
//!   controller queue, the item setters, the shop open, the `ending` callback's flag), so the changed state evolves
//!   by the normal rules: force or queue an action or clip ([`Command::ForceAction`], [`Command::PlayClip`],
//!   [`Command::WalkTo`]), switch the actor's own decisions off ([`Command::SetAutonomy`]), set needs, sleeping,
//!   money, the clock and its ratio, grant or revoke items, force or expire a shop offer, start the ending, pause
//!   and change speed, and toggle the presentation options ([`Command::SetOption`]). Invalid ones return a
//!   [`CommandError`] (unknown names list the valid ones) and change nothing. [`Command`] is `#[non_exhaustive]`.
//!   An action forced with [`Timing::Now`] may put the actor anywhere (the game only changes place between matching
//!   poses), so the presentation cuts to it rather than blending from the interrupted pose, and the garments are
//!   re-seeded on her; [`WorldState::reach`] shows that hair and garments stayed on the body.
//! * **Events** are typed ([`EventKind`]): the source's audio events, and the shop, action, item, money and ending
//!   transitions derived by comparing the world before and after each update. Each carries the update it happened at.
//! * **Observation of the presentation.** [`Session::physics`] reads each garment's reach, the collider world's
//!   counters and how far the presented body is from the authoritative one; [`Session::frame`] chains frames through
//!   `Frame::previous`, so the interpolation a window runs can be driven headless.
//! * **Output.** A session prints nothing to stdout (`WorldSpec::quiet`): stdout may carry a protocol.
//! * **Profile.** [`Profile::Fresh`] never reads or writes a save; [`Profile::Directory`] opens the persistent
//!   profile (single writer, native save) and publishes it when the shop closes and when the session ends. Debug
//!   changes to money and items are part of the state a shop close publishes.
//!
//! The progression a session starts from is the profile's native save, or the original's fresh start (50000
//! money, six receivers owned). A test that needs a richer start installs a native image into a scratch profile
//! with `install_profile_image` and uses [`Profile::Directory`], or grants items with debug commands.
use std::{error::Error, fmt};

use openosaka_config::{Pacing, Persistence, VisualOptions};
use openosaka_content::ContentStore;
use openosaka_sim::{
    AudioEvent,
    ending::Phase,
    items::{Class, RECEIVERS},
    registry::{ENTRIES, Kind},
    shop::Shop,
};

pub use openosaka_sim::supplier::Needs;

use openosaka_scene::scene::SceneAssets;

use crate::journal::PointerInput;

#[cfg(feature = "modern-visuals")]
use super::shared::{MAX_BLEND_TICKS, PreviousFrame};
use super::{
    HEADING,
    autonomous::{Autonomous, PERCENT},
    build::{WorldSpec, with_world},
    diagnostics::pose_digest,
    input::CameraPointer,
    passes::snapshot,
    physics,
    shared::{Frame, MenuCommand},
};

pub use super::physics::{BodyDeviation, ClothPiece, HairView, Physics};
#[cfg(feature = "modern-physics")]
pub use openosaka_scene::scene::{BodyMesh, GarmentCost, Penetration, SecondaryStats};

/// Largest [`Command::SetSpeed`]: engine updates per tick. A tick runs them one pass each, so this bounds the work
/// one `step` call can be asked for per tick.
pub const MAX_SPEED: f32 = 64.0;

/// Largest [`Command::SetTimeRatio`]: game seconds per real second (the source's default is 120).
pub const MAX_TIME_RATIO: f32 = 100_000.0;

/// Updates after a [`Timing::Now`] command in which the next controller boundary is a presentation cut. The controller
/// retires the interrupted action at the next update and starts the forced one at the one after.
const FORCED_CUT_UPDATES: u8 = 3;

/// Where a session's progression lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    /// The original's fresh start; nothing is read or written.
    Fresh,
    /// A profile directory: its native save is the start, and later progress is published to it.
    Directory(Persistence),
}

/// The canvas (`WindowConfig`) the session simulates at; clicks are in its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canvas {
    /// 640x480.
    Small,
    /// 800x600.
    Medium,
    /// 1280x1024.
    Big,
}

impl Canvas {
    fn window_config(self) -> u8 {
        match self {
            Self::Small => 0,
            Self::Medium => 1,
            Self::Big => 2,
        }
    }

    fn of(window_config: i32) -> Self {
        match window_config {
            0 => Self::Small,
            1 => Self::Medium,
            _ => Self::Big,
        }
    }
}

/// Everything that makes a session's run reproducible.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionConfig {
    /// Seed of the simulation's random generator.
    pub seed: u32,
    /// Where progression is read from and published to.
    pub profile: Profile,
    /// Canvas size the session simulates at.
    pub canvas: Canvas,
    /// Seconds of the game day to start at; `None` is the source's start (18:00).
    pub world_seconds: Option<f32>,
    /// The presentation options ([`Command::SetOption`] changes them later). They never change the simulation.
    pub visual: VisualOptions,
    /// `HirahiraMode`; `None` keeps the shipped default (`openosaka_config::DEFAULT_HIRAHIRA`).
    pub hirahira: Option<bool>,
    /// `CameraMode` Automatic return timer; `None` keeps the shipped default (`openosaka_config::DEFAULT_CAMERA_AUTO`).
    pub camera_auto: Option<bool>,
    /// Start in `Window&Clip`, the square clipped canvas.
    pub clip: bool,
}

impl SessionConfig {
    /// A stateless session at 800x600 from the source's start time, with the original presentation.
    pub fn new(seed: u32) -> Self {
        Self {
            seed,
            profile: Profile::Fresh,
            canvas: Canvas::Medium,
            world_seconds: None,
            visual: VisualOptions::original(),
            hirahira: None,
            camera_auto: None,
            clip: false,
        }
    }
}

/// When a forced action runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    /// Abandon the running action and the queue now ([`Controller::interrupt`](openosaka_sim::controller::Controller::interrupt)):
    /// the new one starts at the next update from wherever the pose stopped.
    Now,
    /// Queue it behind the running action and whatever is queued.
    Next,
}

/// One presentation option; they never change the simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Setting {
    /// Quaternion transition layer over action boundaries (`modern-visuals`).
    SmoothTransitions(bool),
    /// Room-light transition (`modern-visuals`).
    SmoothLighting(bool),
    /// The modern hair and dress (`modern-physics`): one solver with weight, air drag and inertia over the analytic
    /// body and room volumes; switching it rebuilds the collider world and restarts the hair.
    SecondaryPhysics(bool),
}

/// An input; see the module docs for when it takes effect.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Command {
    /// A left click at a canvas pixel. Only the shop offer reacts to it.
    Click {
        /// Canvas pixel column.
        x: i32,
        /// Canvas pixel row.
        y: i32,
    },
    /// Clicks the open shop offer to buy it: [`CommandError::NoOffer`], [`CommandError::OfferNotWaiting`] or
    /// [`CommandError::Unaffordable`] when there is nothing to buy.
    BuyOffer,
    /// The camera input and shop click one update took, as the session journal recorded them: the shop click (in UI
    /// pixels, not canvas pixels) is taken by the next update, and so is the camera input. A replay sends it at the
    /// update the journal gave.
    Pointer(PointerInput),
    /// One row of the menu (camera, hirahira, sound, cue, resolution, clip).
    Menu(MenuCommand),

    /// Runs the registry action `action` (see [`actions`]) with the source's command tokens `params` (`"300t"` for a
    /// clip that runs 300 ticks, `"x"`, `"z"` for a walk target), now or after the queue.
    ForceAction {
        /// Registry action name (see [`actions`]).
        action: String,
        /// The source's command tokens for the action.
        params: Vec<String>,
        /// Whether it runs now or after the queue.
        timing: Timing,
    },
    /// Plays the animation clip `clip` (a clip action of [`actions`]) for `duration_ms` of animation.
    PlayClip {
        /// Clip action name (see [`actions`]).
        clip: String,
        /// Animation length to play, in milliseconds.
        duration_ms: u32,
        /// Whether it plays now or after the queue.
        timing: Timing,
    },
    /// Walks to the room position `(x, z)` with the `walk` action.
    WalkTo {
        /// Room X coordinate of the target.
        x: f32,
        /// Room Z coordinate of the target.
        z: f32,
        /// Whether the walk starts now or after the queue.
        timing: Timing,
    },
    /// With `false` the actor stops choosing its own actions: only forced ones run, and it idles in between.
    SetAutonomy(bool),
    /// The three need words the supplier reads; their meaning is not named in the source.
    SetNeeds(Needs),
    /// The sleeping flag only: it plays no transition (force `sleepIn` for that).
    SetSleeping(bool),
    /// Seconds of the game day, `0..86400` (wrapped); the lighting follows at once.
    SetClock {
        /// Game seconds since midnight; wrapped into the day.
        seconds: f32,
    },
    /// Game seconds per real second, `(0, MAX_TIME_RATIO]`.
    SetTimeRatio(f32),
    /// Engine updates per tick, `(0, MAX_SPEED]`.
    SetSpeed(f32),
    /// Pauses or resumes: a paused session advances no update.
    SetPaused(bool),
    /// The actor's money.
    SetMoney(u32),
    /// Owns the receiver `key` (see [`items`]) as a purchase does.
    GrantItem(String),
    /// Removes the receiver `key` the way eating or wasting does.
    RevokeItem(String),
    /// Opens the TV shop on the receiver `key` at its catalogue price, replacing an open offer.
    ForceOffer(String),
    /// Lets a waiting offer run out.
    ExpireOffer,
    /// Requests the ending scene as the `ending` action does; it starts at the next update.
    TriggerEnding,
    /// A presentation option.
    SetOption(Setting),
}

/// Why a [`Command`] was refused; the session is unchanged.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CommandError {
    /// No shop offer is open.
    NoOffer,
    /// The offer is open but no longer waiting for a click.
    OfferNotWaiting(OfferPhase),
    /// The balance does not cover the offer.
    Unaffordable {
        /// The offer's price.
        price: u32,
        /// The current balance.
        money: u32,
    },
    /// The menu refused the row (for example `Sound` without an audio engine).
    Menu(String),
    /// `name` is not a registry action; `valid` lists every one.
    UnknownAction {
        /// The name the command gave.
        name: String,
        /// Every registry action name.
        valid: Vec<&'static str>,
    },
    /// `name` is a registry action but not an animation clip; `valid` lists the clips.
    NotAClip {
        /// The name the command gave.
        name: String,
        /// Every clip action name.
        valid: Vec<&'static str>,
    },
    /// `key` is not a receiver; `valid` lists every one.
    UnknownItem {
        /// The key the command gave.
        key: String,
        /// Every receiver key.
        valid: Vec<&'static str>,
    },
    /// A number outside what the command takes.
    OutOfRange {
        /// The refused argument (`speed`, `time ratio`, ...).
        what: &'static str,
        /// The refused value.
        value: f32,
        /// The accepted range, as text.
        allowed: &'static str,
    },
    /// The option needs a Cargo feature this build left out.
    FeatureUnavailable {
        /// The option's settings key (`smooth_transitions`, ...).
        setting: &'static str,
        /// The Cargo feature that provides it.
        feature: &'static str,
    },
    /// The scene refused the change.
    Scene(String),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoOffer => f.write_str("no shop offer is open"),
            Self::OfferNotWaiting(phase) => write!(f, "the shop offer is not waiting for a click ({phase:?})"),
            Self::Unaffordable { price, money } => write!(f, "the offer costs {price} and the balance is {money}"),
            Self::Menu(error) => write!(f, "menu: {error}"),
            Self::UnknownAction { name, valid } => {
                write!(f, "unknown action {name:?}; valid actions: {}", valid.join(", "))
            }
            Self::NotAClip { name, valid } => {
                write!(f, "{name:?} is not an animation clip; clips: {}", valid.join(", "))
            }
            Self::UnknownItem { key, valid } => write!(f, "unknown item {key:?}; valid items: {}", valid.join(", ")),
            Self::OutOfRange { what, value, allowed } => write!(f, "{what} {value} is outside {allowed}"),
            Self::FeatureUnavailable { setting, feature } => {
                write!(f, "{setting} is unavailable: this build has no `{feature}` feature")
            }
            Self::Scene(error) => write!(f, "scene: {error}"),
        }
    }
}

impl Error for CommandError {}

/// The world failed to build or a pass failed; the session cannot continue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionError(String);

impl SessionError {
    /// An error of the caller's own, to end a session through [`Session::with`] without saving its profile.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for SessionError {}

fn failed(error: impl fmt::Display) -> SessionError {
    SessionError(error.to_string())
}

/// What kind of object a registry action is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// An animation clip of the actor.
    Clip,
    /// A walk toward a target position (`x z` tokens).
    Walk,
    /// A clip with companion prop animation.
    Wrapper,
    /// Waits.
    Wait,
    /// The fade-colour timer.
    Fade,
    /// A callback whose body runs after the controller update (`changeCloth`, `eaten`, `ending`, ...).
    Callback,
}

/// One registry action a command can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionInfo {
    /// Registry action name, as a command spells it.
    pub name: &'static str,
    /// What kind of action it is.
    pub kind: ActionKind,
    /// The animation group it plays (empty for waits, fades and callbacks).
    pub group: &'static str,
}

/// Every registry action, in registry order.
pub fn actions() -> Vec<ActionInfo> {
    ENTRIES
        .iter()
        .map(|entry| ActionInfo {
            name: entry.action,
            kind: match entry.kind {
                Kind::Clip { .. } => ActionKind::Clip,
                Kind::Walk { .. } => ActionKind::Walk,
                Kind::Wrapper => ActionKind::Wrapper,
                Kind::Wait => ActionKind::Wait,
                Kind::Fade => ActionKind::Fade,
                Kind::Callback(_) => ActionKind::Callback,
            },
            group: entry.group,
        })
        .collect()
}

/// One item receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemInfo {
    /// Receiver key (`greenCap`, `ending`, ...), as a command spells it.
    pub key: &'static str,
    /// The least money the shop needs before it offers this item, which is its price.
    pub price: u32,
    /// An accessory the actor wears.
    pub wearable: bool,
    /// The ending receiver: buying it starts the ending scene.
    pub ending: bool,
}

/// Every item receiver, sorted by key.
pub fn items() -> Vec<ItemInfo> {
    RECEIVERS
        .iter()
        .map(|&(key, class, price)| ItemInfo {
            key,
            price,
            wearable: class == Class::E5440,
            ending: class == Class::E5550,
        })
        .collect()
}

fn clip_names() -> Vec<&'static str> {
    ENTRIES
        .iter()
        .filter(|entry| matches!(entry.kind, Kind::Clip { .. } | Kind::Wrapper))
        .map(|entry| entry.action)
        .collect()
}

/// Where the shop offer is in its life (`ShopView::state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferPhase {
    /// Open and waiting for the click that buys it.
    Waiting,
    /// The TV clip ended without a purchase; the offer is closing.
    Expired,
    /// Bought; the displayed balance is counting down.
    Paying,
    /// Bought and paid; the shop is closing.
    Closing,
}

impl OfferPhase {
    fn of(state: i32) -> Self {
        match state {
            0 => Self::Waiting,
            1 => Self::Paying,
            s if s < 0 => Self::Expired,
            _ => Self::Closing,
        }
    }
}

/// The shop offer on the TV.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Receiver key (`greenCap`, `ending`, ...).
    pub item: String,
    /// Catalogue price in money.
    pub price: u32,
    /// The ending offer (`R.vt+0c`): buying it starts the ending scene.
    pub ending: bool,
    /// Where the offer is in its life.
    pub phase: OfferPhase,
}

/// Time of the game day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameClock {
    /// Seconds of the game day (`WorldClock::seconds`).
    pub seconds: f32,
    /// Game seconds per real second.
    pub ratio: f32,
}

/// Game seconds in an hour.
const SECONDS_PER_HOUR: f32 = 3600.0;
/// Game seconds in a minute.
const SECONDS_PER_MINUTE: f32 = 60.0;
/// Hours in a game day.
const HOURS_PER_DAY: u32 = 24;

impl GameClock {
    /// Hour of the game day, `0..24`.
    pub fn hour(self) -> u32 {
        (self.seconds / SECONDS_PER_HOUR) as u32 % HOURS_PER_DAY
    }

    /// Minute of the hour, `0..60`.
    pub fn minute(self) -> u32 {
        (self.seconds % SECONDS_PER_HOUR / SECONDS_PER_MINUTE) as u32
    }
}

/// How far the secondary physics (garments and hair) is from the body that drives it, in world units. Ordinary play
/// stays below about 55 (cloth) and 4 (hair); a value in the hundreds is a garment stretched across the room or hair
/// flung away from the head (which draws as a long streak).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// The largest distance of a loose garment point from the centroid of its pinned points.
    pub cloth: f32,
    /// The largest distance of a free hair guide from the head origin; infinite when the head pose is degenerate.
    pub hair: f32,
}

/// The settings a session can change at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Quaternion transition layer over action boundaries (`modern-visuals`).
    pub smooth_transitions: bool,
    /// Room-light transition (`modern-visuals`).
    pub smooth_lighting: bool,
    /// The modern hair and dress (`modern-physics`).
    pub secondary_physics: bool,
    /// Menu `HirahiraMode`.
    pub hirahira: bool,
    /// The simulated canvas (menu `WindowConfig`).
    pub canvas: Canvas,
    /// Menu `Window&Clip`.
    pub clip: bool,
}

/// A typed snapshot of the world between two updates.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldState {
    /// Engine updates since the start.
    pub updates: u64,
    /// Time of the game day and its speed.
    pub clock: GameClock,
    /// Updates per tick ([`Command::SetSpeed`]).
    pub speed: f32,
    /// A paused session advances no update ([`Command::SetPaused`]).
    pub paused: bool,
    /// Whether the actor chooses its own actions ([`Command::SetAutonomy`]).
    pub autonomous: bool,
    /// Actor money (`+60`); wraps like the source's integer.
    pub money: u32,
    /// The running action's name in the object table; `None` between actions.
    pub action: Option<String>,
    /// Actions queued behind it (the blend marker included).
    pub queue: Vec<String>,
    /// Name of the actor's current clothing set.
    pub clothing: &'static str,
    /// The actor instance's translation (`x, y, z`): where the gameplay places her. A clip moves her relative to it.
    pub position: [f32; 3],
    /// The actor instance's rotation about the vertical axis, radians.
    pub heading: f32,
    /// Whether the actor is asleep ([`Command::SetSleeping`]).
    pub sleeping: bool,
    /// The three need floats (`+50`, `+54`, `+58`) the supplier reads; their meaning is not named in the source.
    pub needs: Needs,
    /// Receiver keys that are owned (active), in registry order.
    pub items: Vec<&'static str>,
    /// Owned accessories the actor currently wears.
    pub worn: Vec<&'static str>,
    /// Menu completion percent (owned priced receivers over priced receivers).
    pub completion_percent: f32,
    /// The open shop offer; `None` while the shop is closed.
    pub offer: Option<Offer>,
    /// The ending scene's phase while it runs; `None` when there is none.
    pub ending: Option<Phase>,
    /// The presentation and menu settings.
    pub options: Options,
    /// How far hair and garments have strayed from the body: a stretched garment or flung hair shows as a large value.
    pub reach: Reach,
    /// The simulation's RNG state word; with [`Self::pose_digest`], two sessions agree on the simulation when both agree.
    pub rng: u32,
    /// FNV-1a digest of every actor transform's scalars and the instance placement.
    pub pose_digest: u64,
    /// The seed the simulation was started with.
    pub seed: u32,
}

/// What happened, and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// The update count after the update that produced it.
    pub update: u64,
    /// What happened.
    pub kind: EventKind,
}

/// The kinds of [`Event`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EventKind {
    /// A sound event of the simulation (cue, music load/play/unload), whether or not a device plays it.
    Audio(AudioEvent),
    /// The controller started an action.
    ActionStarted(String),
    /// The TV shop opened an offer.
    ShopOpened {
        /// Receiver key of the offered item.
        item: String,
        /// The offer's price.
        price: u32,
    },
    /// The open offer was bought (a click inside it).
    Purchased {
        /// Receiver key of the bought item.
        item: String,
        /// The price paid.
        price: u32,
    },
    /// The TV shop closed.
    ShopClosed,
    /// The receiver became owned (a purchase, a callback or [`Command::GrantItem`]).
    ItemGained(String),
    /// The receiver stopped being owned.
    ItemLost(String),
    /// The balance changed.
    MoneyChanged {
        /// Balance before the update.
        from: u32,
        /// Balance after the update.
        to: u32,
    },
    /// The ending scene came into existence.
    EndingStarted,
    /// The ending scene ended and was handed back.
    EndingFinished,
}

/// The last observed values the derived events compare against.
struct Watch {
    action: Option<usize>,
    shop_open: bool,
    shop_state: i32,
    offer: Option<(String, u32)>,
    ending: bool,
    money: u32,
    owned: Vec<bool>,
}

/// One running world; see the module docs.
pub struct Session<'s> {
    world: Autonomous<'s>,
    assets: &'s SceneAssets,
    watch: Watch,
    seed: u32,
    events: Vec<Event>,
    speed: f32,
    /// Fraction of an update carried between ticks at a speed that is not a whole number.
    carry: f32,
    paused: bool,
    /// The frame [`Self::frame`] handed out last: the next one blends from it (`Frame::previous`).
    #[cfg(feature = "modern-visuals")]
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
            content,
            seed: Some(config.seed),
            world_seconds: config.world_seconds,
            pacing: Pacing::Modern,
            visual: config.visual,
            resolution: Some(config.canvas.window_config()),
            camera_auto: config.camera_auto,
            hirahira: config.hirahira,
            menu: false,
            initialize: false,
            clip: config.clip,
            audio: Some(false),
            volume: 0,
            headless: true,
            clicks: Vec::new(),
            autobuy_ms: None,
            quiet: true,
            pointer: &pointer,
            journal: None,
            persistence: match &config.profile {
                Profile::Fresh => None,
                Profile::Directory(persistence) => Some(persistence.clone()),
            },
        };
        with_world(spec, |input| {
            let assets = input.assets;
            let mut world = input.build()?;
            world.set_prepare_presentation(false);
            world.recorded_audio = Some(Vec::new());
            let watch = Watch::new(&world);
            let mut session = Session {
                world,
                assets,
                watch,
                seed: config.seed,
                events: Vec::new(),
                speed: 1.0,
                carry: 0.0,
                paused: false,
                #[cfg(feature = "modern-visuals")]
                shown: None,
            };
            let value = run(&mut session)?;
            session.world.finish()?;
            Ok(value)
        })
        .map_err(failed)
    }

    /// Advances `ticks` ticks of the game clock: one engine update each at speed 1, none while paused.
    pub fn step(&mut self, ticks: u32) -> Result<(), SessionError> {
        for _ in 0..ticks {
            if self.paused {
                continue;
            }
            self.carry += self.speed;
            let updates = self.carry.floor();
            self.carry -= updates;
            for _ in 0..updates as u32 {
                self.world.pass(1, false).map_err(failed)?;
                self.observe();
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
                Ok(())
            }
            Command::BuyOffer => {
                let shop = self.world.sim.shop();
                let Some(candidate) = shop.candidate.filter(|_| shop.open) else { return Err(CommandError::NoOffer) };
                if shop.state != 0 {
                    return Err(CommandError::OfferNotWaiting(OfferPhase::of(shop.state)));
                }
                let money = self.world.sim.balance();
                if candidate.price > money {
                    return Err(CommandError::Unaffordable { price: candidate.price, money });
                }
                let (x, y) = Shop::centre_click(self.world.ui_viewport);
                self.world.pointer.scripted_click(x, y);
                Ok(())
            }
            Command::Menu(row) => self.world.apply_menu(row).map_err(CommandError::Menu),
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
                let name = known_action(&action)?;
                self.force(name, params, timing);
                Ok(())
            }
            Command::PlayClip { clip, duration_ms, timing } => {
                let name = known_action(&clip)?;
                if !clip_names().contains(&name) {
                    return Err(CommandError::NotAClip { name: clip, valid: clip_names() });
                }
                self.force(name, vec![format!("{duration_ms}t")], timing);
                Ok(())
            }
            Command::WalkTo { x, z, timing } => {
                finite("walk x", x)?;
                finite("walk z", z)?;
                self.force("walk", vec![format!("{x:.6}"), format!("{z:.6}")], timing);
                Ok(())
            }
            Command::SetAutonomy(on) => {
                self.world.sim.set_scripted_only(!on);
                Ok(())
            }
            Command::SetNeeds(needs) => {
                for (what, value) in [("need +50", needs.f50), ("need +54", needs.f54), ("need +58", needs.f58)] {
                    finite(what, value)?;
                }
                self.world.sim.set_needs(needs);
                Ok(())
            }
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
                ranged("time ratio", ratio, MAX_TIME_RATIO, "(0, 100000]")?;
                self.world.sim.set_time_ratio(ratio);
                Ok(())
            }
            Command::SetSpeed(speed) => {
                ranged("speed", speed, MAX_SPEED, "(0, 64]")?;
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
                let key = known_item(&key)?;
                self.world.sim.grant_item(key);
                Ok(())
            }
            Command::RevokeItem(key) => {
                let key = known_item(&key)?;
                self.world.sim.revoke_item(key);
                Ok(())
            }
            Command::ForceOffer(key) => {
                let key = known_item(&key)?;
                self.world.sim.force_offer(key);
                Ok(())
            }
            Command::ExpireOffer => {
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
            Command::TriggerEnding => {
                self.world.sim.start_ending();
                Ok(())
            }
            Command::SetOption(setting) => self.set_option(setting),
        }
    }

    /// Queues or runs a registry action the way root preparation does (queue insertion), after an interrupt for
    /// [`Timing::Now`].
    fn force(&mut self, name: &'static str, params: Vec<String>, timing: Timing) {
        if timing == Timing::Now {
            self.world.sim.interrupt_action();
            // The interruption puts the actor wherever the new action starts, which need not be anywhere near where
            // she stood. The game only changes place between matching poses, so the presentation cuts to it instead
            // of sliding the body across the room (and dragging the garments behind it).
            self.world.transition.request_cut(FORCED_CUT_UPDATES);
        }
        let queued = self.world.sim.push_command(&openosaka_sim::action::Command { name, params });
        debug_assert!(queued, "{name} was validated against the registry");
    }

    fn set_option(&mut self, setting: Setting) -> Result<(), CommandError> {
        match setting {
            Setting::SmoothTransitions(on) => {
                require(cfg!(feature = "modern-visuals"), "smooth_transitions", "modern-visuals")?;
                self.world.visual.smooth_transitions = on;
            }
            Setting::SmoothLighting(on) => {
                require(cfg!(feature = "modern-visuals"), "smooth_lighting", "modern-visuals")?;
                self.world.visual.smooth_lighting = on;
            }
            Setting::SecondaryPhysics(on) => {
                require(cfg!(feature = "modern-physics"), "secondary_physics", "modern-physics")?;
                self.world.visual.secondary_physics = on;
                self.rebuild_secondary()?;
            }
        }
        Ok(())
    }

    #[cfg(feature = "modern-physics")]
    fn rebuild_secondary(&mut self) -> Result<(), CommandError> {
        let on = self.world.visual.secondary_physics;
        let lines =
            self.world.scene.set_secondary_physics(on).map_err(|error| CommandError::Scene(error.to_string()))?;
        super::build::report_skipped(&lines, true, &mut std::io::stderr());
        self.world.skipped = lines;
        Ok(())
    }

    #[cfg(not(feature = "modern-physics"))]
    fn rebuild_secondary(&mut self) -> Result<(), CommandError> {
        Ok(())
    }

    /// The scene assets frames draw from; the same address for the whole session (a renderer keys its resources on it).
    pub fn assets(&self) -> &'s SceneAssets {
        self.assets
    }

    /// The canvas in pixels (the `WindowConfig` size, the clipped square under `Window&Clip`): what a frame is
    /// projected for and what click coordinates are in.
    pub fn canvas_size(&self) -> (u32, u32) {
        self.world.viewport
    }

    /// How far the secondary physics has strayed from the body; see [`Reach`].
    fn reach(&self) -> Reach {
        let scene = &self.world.scene;
        let cloth = physics::cloth_pieces(&self.world).iter().map(|piece| piece.reach).fold(0.0, f32::max);
        // A head matrix that cannot be inverted is a broken pose: report it as unbounded rather than as a calm 0.
        let hair = scene.hair_free_guides_head_local().map_or(f32::INFINITY, |guides| {
            guides
                .iter()
                .map(|guide| (guide[0].powi(2) + guide[1].powi(2) + guide[2].powi(2)).sqrt())
                .fold(0.0, f32::max)
        });
        Reach { cloth, hair }
    }

    /// The presented scene of the current state, without advancing anything: what the window would draw now. The
    /// presentation is built here, never during [`Self::step`]. Drawing it needs a renderer (`openosaka-render`).
    ///
    /// With `modern-visuals` the frame carries the one handed out before it as `previous` while that was 1 to
    /// [`MAX_BLEND_TICKS`] updates earlier, as the window's mailbox does: a presenter's interpolation can be driven
    /// headless by calling this once per tick.
    pub fn frame(&mut self) -> Result<Frame<'s>, SessionError> {
        #[cfg_attr(not(feature = "modern-visuals"), expect(unused_mut, reason = "only `previous` is assigned"))]
        let mut frame = if self.world.sim.updates() == 0 {
            self.world.initial_frame().map_err(failed)?
        } else {
            self.world.presentation = Some(self.world.scene.prepare().map_err(failed)?);
            self.world.presentation_updates = self.world.sim.updates();
            snapshot(&mut self.world).map_err(failed)?
        };
        #[cfg(feature = "modern-visuals")]
        {
            let updates = frame.updates;
            frame.previous = self
                .shown
                .take()
                .filter(|shown| shown.updates < updates && updates - shown.updates <= MAX_BLEND_TICKS)
                .map(Box::new);
            self.shown = Some(PreviousFrame { scene: frame.scene.clone(), real_us: frame.real_us, updates });
        }
        Ok(frame)
    }

    /// The physics and transition summary of the world as it is now; see [`Physics`]. `&mut` because measuring the
    /// hair skins it; the simulation is not touched.
    pub fn physics(&mut self) -> Physics {
        physics::read(&mut self.world)
    }

    /// The skinned vertices of the actor's body as `(position, normal)` as of the last update: the surface a garment must not
    /// be inside of. A witness for tests and the debug server; the simulation is not touched.
    #[cfg(feature = "modern-physics")]
    pub fn body_skin(&mut self) -> BodyMesh {
        self.world.scene.body_skin().unwrap_or_default()
    }

    /// The world as it is now.
    pub fn state(&self) -> WorldState {
        let sim = &self.world.sim;
        let shop = sim.shop();
        let items = sim.items();
        let clock = sim.clock();
        WorldState {
            updates: sim.updates(),
            clock: GameClock { seconds: clock.seconds, ratio: clock.ratio },
            speed: self.speed,
            paused: self.paused,
            autonomous: !sim.scripted_only(),
            money: sim.balance(),
            action: sim.controller().current().map(|index| sim.objects().name(index).to_owned()),
            queue: sim.controller().queue_names().into_iter().map(str::to_owned).collect(),
            clothing: sim.clothing(),
            position: [sim.actor().instance[0], sim.actor().instance[1], sim.actor().instance[2]],
            heading: sim.actor().instance[HEADING],
            sleeping: sim.brain().sleeping,
            needs: sim.brain().needs,
            items: RECEIVERS.iter().map(|&(key, ..)| key).filter(|key| items.active(key)).collect(),
            worn: RECEIVERS
                .iter()
                .map(|&(key, ..)| key)
                .filter(|key| items.active(key) && items.is_worn(key))
                .collect(),
            completion_percent: sim.completion_ratio() * PERCENT,
            offer: shop.candidate.filter(|_| shop.open).map(|candidate| Offer {
                item: candidate.key.to_owned(),
                price: candidate.price,
                ending: candidate.v0c,
                phase: OfferPhase::of(shop.state),
            }),
            ending: sim.ending().map(|scene| scene.phase().unwrap_or(Phase::Entrypoint)),
            reach: self.reach(),
            options: Options {
                smooth_transitions: self.world.visual.smooth_transitions,
                smooth_lighting: self.world.visual.smooth_lighting,
                secondary_physics: self.world.visual.secondary_physics,
                hirahira: sim.hirahira(),
                canvas: Canvas::of(self.world.window_config),
                clip: self.world.clip,
            },
            rng: sim.rng_state(),
            pose_digest: pose_digest(sim),
            seed: self.seed,
        }
    }

    /// Takes the events recorded since the last call.
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Records the audio events of the update and the transitions since the previous one.
    fn observe(&mut self) {
        let Self { world, watch, events, .. } = self;
        let sim = &world.sim;
        let update = sim.updates();
        let mut push = |kind| events.push(Event { update, kind });
        for audio in world.recorded_audio.iter_mut().flat_map(|recorded| recorded.drain(..)) {
            push(EventKind::Audio(audio));
        }
        let action = sim.controller().current();
        if action != watch.action {
            watch.action = action;
            if let Some(index) = action {
                push(EventKind::ActionStarted(sim.objects().name(index).to_owned()));
            }
        }
        let shop = sim.shop();
        if shop.open && !watch.shop_open {
            let candidate = shop.candidate.map(|candidate| (candidate.key.to_owned(), candidate.price));
            if let Some((item, price)) = candidate.clone() {
                push(EventKind::ShopOpened { item, price });
            }
            watch.offer = candidate;
        }
        if shop.open
            && shop.state == 1
            && (!watch.shop_open || watch.shop_state == 0)
            && let Some((item, price)) = watch.offer.clone()
        {
            push(EventKind::Purchased { item, price });
        }
        if !shop.open && watch.shop_open {
            push(EventKind::ShopClosed);
        }
        watch.shop_open = shop.open;
        watch.shop_state = if shop.open { shop.state } else { 0 };
        let money = sim.balance();
        if money != watch.money {
            push(EventKind::MoneyChanged { from: watch.money, to: money });
            watch.money = money;
        }
        for (owned, candidate) in watch.owned.iter_mut().zip(&sim.items().candidates) {
            if *owned != candidate.v18 {
                *owned = candidate.v18;
                let key = candidate.key.to_owned();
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

impl Watch {
    fn new(world: &Autonomous<'_>) -> Self {
        let shop = world.sim.shop();
        Self {
            action: world.sim.controller().current(),
            shop_open: shop.open,
            shop_state: if shop.open { shop.state } else { 0 },
            offer: shop.candidate.filter(|_| shop.open).map(|candidate| (candidate.key.to_owned(), candidate.price)),
            ending: world.sim.ending().is_some(),
            money: world.sim.balance(),
            owned: world.sim.items().candidates.iter().map(|candidate| candidate.v18).collect(),
        }
    }
}

fn known_action(name: &str) -> Result<&'static str, CommandError> {
    ENTRIES.iter().find(|entry| entry.action == name).map(|entry| entry.action).ok_or_else(|| {
        CommandError::UnknownAction { name: name.to_owned(), valid: ENTRIES.iter().map(|entry| entry.action).collect() }
    })
}

fn known_item(key: &str) -> Result<&'static str, CommandError> {
    RECEIVERS.iter().find(|&&(candidate, ..)| candidate == key).map(|&(candidate, ..)| candidate).ok_or_else(|| {
        CommandError::UnknownItem {
            key: key.to_owned(),
            valid: RECEIVERS.iter().map(|&(candidate, ..)| candidate).collect(),
        }
    })
}

fn finite(what: &'static str, value: f32) -> Result<(), CommandError> {
    if value.is_finite() { Ok(()) } else { Err(CommandError::OutOfRange { what, value, allowed: "a finite number" }) }
}

fn ranged(what: &'static str, value: f32, max: f32, allowed: &'static str) -> Result<(), CommandError> {
    if value > 0.0 && value <= max { Ok(()) } else { Err(CommandError::OutOfRange { what, value, allowed }) }
}

fn require(compiled: bool, setting: &'static str, feature: &'static str) -> Result<(), CommandError> {
    if compiled { Ok(()) } else { Err(CommandError::FeatureUnavailable { setting, feature }) }
}
