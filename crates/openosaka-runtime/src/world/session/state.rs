//! What a session reports: the typed snapshot of the world between two updates ([`WorldState`]) and the events derived
//! from comparing it before and after each update.

use std::fmt;

use openosaka_sim::{AudioEvent, FactValue, action::Name, ending::Phase, shop::ShopStage};

use super::{Canvas, Needs};

/// Where the shop offer is in its life: the [`ShopStage`] of the open offer by the name a player would give it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferPhase {
    /// [`ShopStage::Offering`]: open and waiting for the click that buys it.
    Waiting,
    /// [`ShopStage::Expired`]: the TV clip ended without a purchase; the offer is closing.
    Expired,
    /// [`ShopStage::Paying`]: bought; the displayed balance is counting down.
    Paying,
    /// [`ShopStage::Paid`]: bought and paid; the shop is closing.
    Closing,
}

impl OfferPhase {
    pub(super) fn of(state: ShopStage) -> Self {
        match state {
            ShopStage::Offering => Self::Waiting,
            ShopStage::Paying => Self::Paying,
            ShopStage::Expired => Self::Expired,
            ShopStage::Paid => Self::Closing,
        }
    }
}

impl fmt::Display for OfferPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Waiting => "waiting for a click",
            Self::Expired => "expired",
            Self::Paying => "being paid",
            Self::Closing => "paid, closing",
        })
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

/// How far the secondary physics (garments and hair) is from the body that drives it. A garment far from its pins is
/// stretched across the room; hair far from the head is flung away from it (which draws as a long streak).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// The largest distance of a loose garment point from the centroid of its pinned points, in world units.
    pub cloth: f32,
    /// The largest distance of a free hair guide from the head origin, in world units;
    /// infinite when the head pose is degenerate.
    pub hair: f32,
}

/// The settings a session can change at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Quaternion transition layer over action boundaries.
    pub smooth_transitions: bool,
    /// Room-light transition.
    pub smooth_lighting: bool,
    /// Glide of the view after a drag or a zoom.
    pub smooth_camera: bool,
    /// The modern hair and dress.
    pub secondary_physics: bool,
    /// Menu `HirahiraMode`.
    pub hirahira: bool,
    /// Menu `CameraMode`.
    pub automatic_camera: bool,
    /// The simulated canvas (menu `WindowConfig`).
    pub canvas: Canvas,
    /// Menu `Window&Clip`.
    pub clip: bool,
}

/// A screen effect that runs.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenShown {
    /// The name of its `screen_effect` rule.
    pub name: String,
    /// How far it has eased in, from 0 to 1.
    pub fade: f32,
}

/// The face the actor shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Face {
    /// The value of the face selector, as a `face` command and a clip name it.
    pub slot: u32,
    /// The name the rules give the face of that slot, a mod's `<mod>:<slug>` among them.
    pub name: Option<String>,
}

/// What the rules read of the actor and the world.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleFacts {
    /// Each field of `f` by name, then `a.kotatsu_active`.
    pub values: Vec<(&'static str, FactValue)>,
    /// What `f.repetition` answers for each script selected since the actor woke.
    pub repetition: Vec<(String, f32)>,
}

/// A typed snapshot of the world between two updates. The names borrow the ruleset the session plays.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldState<'r> {
    /// Engine updates since the start.
    pub updates: u64,
    /// Time of the game day and its speed.
    pub clock: GameClock,
    /// Updates per tick ([`super::Command::SetSpeed`]).
    pub speed: f32,
    /// A paused session advances no update ([`super::Command::SetPaused`]).
    pub paused: bool,
    /// Whether the actor chooses its own actions ([`super::Command::SetAutonomy`]).
    pub autonomous: bool,
    /// Actor money (`+60`); wraps like the source's integer.
    pub money: u32,
    /// The running action's name in the object table; `None` between actions.
    pub action: Option<String>,
    /// Actions queued behind it (the blend marker included).
    pub queue: Vec<String>,
    /// Name of the actor's current clothing set.
    pub clothing: &'r str,
    /// The actor instance's translation (`x, y, z`): where the gameplay places her. A clip moves her relative to it.
    pub position: [f32; 3],
    /// The actor instance's rotation about the vertical axis, radians.
    pub heading: f32,
    /// Whether the actor is asleep ([`super::Command::SetSleeping`]).
    pub sleeping: bool,
    /// The script selected last, drawn or forced; `None` since the actor woke without one.
    pub script: Option<String>,
    /// The face she shows; `None` before anything selected one.
    pub face: Option<Face>,
    /// The three needs (sleepiness, hunger, restlessness) the supplier reads.
    pub needs: Needs,
    /// The reaction whose script she queued and has not finished queueing through; `None` otherwise.
    pub reaction: Option<String>,
    /// The reactions whose events happened and that wait for the queue to drain, in the order they run.
    pub waiting_reactions: Vec<String>,
    /// The loops of the mods that play, by `<mod>:<slug>`, in declaration order.
    pub ambiences: Vec<String>,
    /// The winds of the mods that blow, by `<mod>:<slug>`, in declaration order.
    pub winds: Vec<String>,
    /// The speech whose balloon shows over the actor, by `<mod>:<slug>`; `None` while none does.
    pub speech: Option<String>,
    /// What a script multiplies the room's own light by now, red, green and blue; `None` while none does.
    pub room_light: Option<[f32; 3]>,
    /// The screen effect that runs over the room picture, `None` while none does.
    pub screen_effect: Option<ScreenShown>,
    /// Receiver keys that are owned (active), in registry order.
    pub items: Vec<&'r str>,
    /// Owned accessories the actor currently wears.
    pub worn: Vec<&'r str>,
    /// The counters of the mods, in declaration order, with the values `f.count` reads now.
    pub counters: Vec<(&'r str, u32)>,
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
pub struct Event<'r> {
    /// The update count after the update that produced it.
    pub update: u64,
    /// What happened.
    pub kind: EventKind<'r>,
}

/// The kinds of [`Event`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EventKind<'r> {
    /// A sound event of the simulation (cue, music load/play/unload), whether or not a device plays it.
    Audio(AudioEvent<'r>),
    /// A dispatched supplementary sound binding, independently of audio-device availability.
    ModSound {
        /// Qualified binding identity.
        binding: String,
        /// Direct compiled sound member.
        member: String,
    },
    /// The controller started an action: its registry name, shared with the registry (cloning it allocates nothing).
    ActionStarted(Name),
    /// The TV shop opened an offer.
    ShopOpened {
        /// Receiver key of the offered item.
        item: &'r str,
        /// The offer's price.
        price: u32,
    },
    /// The open offer was bought (a click inside it).
    Purchased {
        /// Receiver key of the bought item.
        item: &'r str,
        /// The price paid.
        price: u32,
    },
    /// The TV shop closed.
    ShopClosed,
    /// The receiver became owned (a purchase, a callback or [`super::Command::GrantItem`]).
    ItemGained(&'r str),
    /// The receiver stopped being owned.
    ItemLost(&'r str),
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
