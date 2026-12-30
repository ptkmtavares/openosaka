//! Callback action objects registered by the actor constructor (`0043ae80..0043b0ff`): the
//! `fadeColor` timer (ctor `004042c0`, vtable `004e36e0`) and six callback objects (ctor
//! `00444b60`, vtable `004e59e8`).
//!
//! A callback object's `set` queues its call on [`ActorState::callbacks`]. The body runs in
//! `Simulation::step` right after the controller update. This matches the original observable order
//! because `controller.update` draws no RNG except through these bodies (`command_predicate` takes
//! no RNG and the clip/walk/wait/fade updates do not draw), and no action updated later in the same
//! update reads state that a body writes.
use crate::Rng;
use crate::action::{Command, Params, Token};
use crate::actor::ActorState;
use crate::clothing::change_clothing;
use crate::controller::Action;
use crate::simulation::{Brain, Items};
use crate::tables::Tables;
use std::sync::Arc;

/// Callback identity fixed by the constructor's name literal and callback function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackKind {
    /// `changeAcce`, name `0050bb08`, callback `0044cb50`.
    ChangeAcce,
    /// `changeCloth`, name `0050bafc`, callback `0044d510`.
    ChangeCloth,
    /// `roomOut`, name `0050baf4`, callback `0044db20`.
    RoomOut,
    /// `eaten`, name `0050baec`, callback `0044dcb0`.
    Eaten,
    /// `japanet`, name `0050bae4`, callback `0044dda0`.
    Japanet,
    /// `ending`, name `0050851c`, callback `0044ddb0`.
    Ending,
}

impl CallbackKind {
    /// Registry command name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::ChangeAcce => "changeAcce",
            Self::ChangeCloth => "changeCloth",
            Self::RoomOut => "roomOut",
            Self::Eaten => "eaten",
            Self::Japanet => "japanet",
            Self::Ending => "ending",
        }
    }
}

/// One change queued during the controller update and applied after it, in the order queued.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "parameters stay inline, so a callback allocates nothing")]
pub enum CallbackEvent {
    /// A callback action's `set`.
    Call {
        /// Callback kind.
        kind: CallbackKind,
        /// `set` parameters.
        params: Params,
    },
    /// A script's `a.wear` or `a.unwear`. Not in the original.
    Wardrobe {
        /// The accessory's item key.
        key: Arc<str>,
        /// Whether it goes on.
        wear: bool,
    },
    /// A script's `a.show` or `a.hide`. Not in the original.
    Prop {
        /// The scene element of the prop.
        element: Arc<str>,
        /// Whether it shows.
        shown: bool,
    },
    /// A script's `a.play`. Not in the original.
    PropPlay {
        /// The scene element of the prop.
        element: Arc<str>,
        /// The clip's place among those of the prop.
        clip: usize,
    },
    /// A script's `a.say`. Not in the original.
    Speech {
        /// The speech's name.
        speech: Arc<str>,
        /// How long it shows, in milliseconds.
        ms: f32,
    },
    /// A script's `a.shot`. Not in the original.
    Shot {
        /// The camera shot's name.
        name: Arc<str>,
        /// How long it shows, in milliseconds.
        ms: f32,
    },
    /// A script's `a.roomlight`. Not in the original.
    RoomLight {
        /// What the red, green and blue of the room's own light are multiplied by.
        color: [f32; 3],
        /// How long, in milliseconds.
        ms: f32,
    },
    /// A script's `a.screen`. Not in the original.
    Screen {
        /// The screen effect's name.
        name: Arc<str>,
        /// How long, in milliseconds.
        ms: f32,
    },
    /// A script's `a.clock`. Not in the original.
    Clock {
        /// The second of the day it is from now on.
        seconds: f32,
    },
    /// A script's `a.give`. Not in the original.
    Gift {
        /// The item key.
        key: Arc<str>,
    },
    /// A script's `a.count` with a change. Not in the original.
    Count {
        /// The counter's name.
        key: Arc<str>,
        /// What becomes of it.
        change: CounterChange,
    },
}

/// What a counter's command does to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterChange {
    /// `a.count` adds, and takes away below zero.
    Add(i32),
    /// `a.another` leaves the way it drew.
    Set(u32),
}

impl CounterChange {
    /// The change `command`, a counter's, stands for: its number is added, or set when a second one follows it.
    pub(crate) fn of(command: &Command) -> Self {
        let number = command.params.first().map_or(0.0, Token::number);
        if command.params.get(1).is_some() { Self::Set(number as u32) } else { Self::Add(number as i32) }
    }

    /// The value a counter that goes up to `max` has after the change.
    pub(crate) fn after(self, value: u32, max: u32) -> u32 {
        match self {
            Self::Add(delta) => value.saturating_add_signed(delta).min(max),
            Self::Set(value) => value.min(max),
        }
    }
}

impl CallbackEvent {
    /// The event a script's cue stands for, which takes effect as soon as the cue is read; `None` for every other
    /// command, a sound cue included.
    pub(crate) fn of_cue(command: &Command) -> Option<Self> {
        let name = &command.name;
        let number = || command.params.first().map_or(0.0, Token::number);
        Some(if let Some((key, wear)) = name.wardrobe() {
            Self::Wardrobe { key: Arc::clone(key), wear }
        } else if let Some((element, shown)) = name.prop() {
            Self::Prop { element: Arc::clone(element), shown }
        } else if let Some(element) = name.played_prop() {
            Self::PropPlay { element: Arc::clone(element), clip: number() as usize }
        } else if let Some(speech) = name.speech() {
            Self::Speech { speech: Arc::clone(speech), ms: number() }
        } else if let Some(shot) = name.camera_shot() {
            Self::Shot { name: Arc::clone(shot), ms: number() }
        } else if name.is_room_light() {
            let at = |index| command.params.get(index).map_or(0.0, Token::number);
            Self::RoomLight { color: [at(0), at(1), at(2)], ms: at(3) }
        } else if let Some(effect) = name.screen_effect() {
            Self::Screen { name: Arc::clone(effect), ms: number() }
        } else if name.is_clock() {
            Self::Clock { seconds: number() }
        } else if let Some(key) = name.gift() {
            Self::Gift { key: Arc::clone(key) }
        } else {
            Self::Count { key: Arc::clone(name.counter()?), change: CounterChange::of(command) }
        })
    }
}

mod actions;
mod effects;

pub use actions::{CallbackAction, FadeAction};
pub use effects::{change_acce, change_cloth, eaten, ending, japanet, room_out};
pub(crate) use effects::{give, unwear, unwear_active, wear};
