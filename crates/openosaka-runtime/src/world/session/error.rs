//! Why a [`Command`](super::Command) is refused and why a session cannot continue.
use std::{error::Error, fmt};

use super::{OfferPhase, WorldError};

/// What a number a command takes had to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Limit {
    /// Any finite number.
    Finite,
    /// More than zero and at most the maximum.
    UpTo(f32),
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Finite => f.write_str("finite"),
            Self::UpTo(max) => write!(f, "in (0, {max}]"),
        }
    }
}

/// Why a [`Command`](super::Command) was refused; the session is unchanged.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CommandError {
    /// No shop offer is open.
    NoOffer,
    /// The open offer is outside its click window.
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
        valid: Vec<String>,
    },
    /// `name` is not a script of the rules; `valid` lists every one.
    UnknownScript {
        /// The name the command gave.
        name: String,
        /// Every script key.
        valid: Vec<String>,
    },
    /// No rule waits for a click on the scene node `name`; `valid` lists the nodes one waits for.
    UnknownNode {
        /// The name the command gave.
        name: String,
        /// Every node a `poke` names.
        valid: Vec<String>,
    },
    /// The script queued no command for the actor as she is.
    IdleScript(String),
    /// The script failed; the message names its file.
    Script(String),
    /// The item is not an accessory, which is what [`super::Command::WearItem`] puts on.
    NotWearable(String),
    /// `name` is a registry action but not an animation clip; `valid` lists the clips.
    NotAClip {
        /// The name the command gave.
        name: String,
        /// Every clip action name.
        valid: Vec<String>,
    },
    /// The rules declare no face with this number or name; `valid` lists every one.
    UnknownFace {
        /// The number or name the command gave.
        face: String,
        /// Every face as `name (slot)`.
        valid: Vec<String>,
    },
    /// `key` is not a receiver; `valid` lists every one.
    UnknownItem {
        /// The key the command gave.
        key: String,
        /// Every receiver key.
        valid: Vec<String>,
    },
    /// A number outside what the command takes.
    OutOfRange {
        /// The refused argument (`speed`, `time ratio`, `hunger`, ...).
        what: &'static str,
        /// The refused value.
        value: f32,
        /// What the argument had to be.
        allowed: Limit,
    },
    /// The scene refused the change.
    Scene(String),
    /// The parameters do not fit a queued command: more than it takes, or a token longer than it holds.
    Params(openosaka_sim::action::ParamsError),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoOffer => f.write_str("no shop offer is open"),
            Self::OfferNotWaiting(phase) => write!(f, "the shop offer is not waiting for a click ({phase})"),
            Self::Unaffordable { price, money } => write!(f, "the offer costs {price} and the balance is {money}"),
            Self::Menu(error) => write!(f, "menu: {error}"),
            Self::UnknownAction { name, valid } => {
                write!(f, "unknown action {name:?}; valid actions: {}", valid.join(", "))
            }
            Self::UnknownScript { name, valid } => {
                write!(f, "unknown script {name:?}; valid scripts: {}", valid.join(", "))
            }
            Self::UnknownNode { name, valid } if valid.is_empty() => {
                write!(f, "no rule waits for a click on the node {name:?}, or on any other")
            }
            Self::UnknownNode { name, valid } => {
                write!(f, "no rule waits for a click on the node {name:?}; clicked nodes: {}", valid.join(", "))
            }
            Self::IdleScript(name) => write!(f, "script {name:?} queued nothing for the actor as she is"),
            Self::Script(error) => f.write_str(error),
            Self::NotWearable(key) => write!(f, "{key:?} is not an accessory she can wear"),
            Self::NotAClip { name, valid } => {
                write!(f, "{name:?} is not an animation clip; clips: {}", valid.join(", "))
            }
            Self::UnknownFace { face, valid } => write!(f, "unknown face {face:?}; valid faces: {}", valid.join(", ")),
            Self::UnknownItem { key, valid } => write!(f, "unknown item {key:?}; valid items: {}", valid.join(", ")),
            Self::OutOfRange { what, value, allowed } => write!(f, "{what} {value} must be {allowed}"),
            Self::Scene(error) => write!(f, "scene: {error}"),
            Self::Params(error) => write!(f, "action parameters: {error}"),
        }
    }
}

impl Error for CommandError {}

/// The world failed to build or a pass failed, or the caller ended the session; the session cannot continue.
#[derive(Debug)]
pub enum SessionError {
    /// The world could not be built, advanced or ended.
    World(WorldError),
    /// An error of the caller's own (see [`SessionError::new`]).
    Caller(String),
}

impl SessionError {
    /// An error of the caller's own, to end a session through [`Session::with`](super::Session::with) without saving
    /// its profile.
    pub fn new(message: impl Into<String>) -> Self {
        Self::Caller(message.into())
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::World(error) => error.fmt(f),
            Self::Caller(message) => f.write_str(message),
        }
    }
}

impl Error for SessionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::World(error) => Some(error),
            Self::Caller(_) => None,
        }
    }
}

impl From<WorldError> for SessionError {
    fn from(error: WorldError) -> Self {
        Self::World(error)
    }
}

/// A world failure as the session reports it.
pub(super) fn failed(error: impl Into<WorldError>) -> SessionError {
    SessionError::World(error.into())
}

#[cfg(test)]
mod tests {
    use super::super::command::{MAX_SPEED, MAX_TIME_RATIO};
    use super::*;

    #[test]
    fn a_refused_number_names_its_argument_and_the_limit_it_broke() {
        let speed = CommandError::OutOfRange { what: "speed", value: 99.0, allowed: Limit::UpTo(MAX_SPEED) };
        assert_eq!(speed.to_string(), "speed 99 must be in (0, 64]");
        let ratio = CommandError::OutOfRange { what: "time ratio", value: 0.0, allowed: Limit::UpTo(MAX_TIME_RATIO) };
        assert_eq!(ratio.to_string(), "time ratio 0 must be in (0, 100000]");
        let hunger = CommandError::OutOfRange { what: "hunger", value: f32::NAN, allowed: Limit::Finite };
        assert_eq!(hunger.to_string(), "hunger NaN must be finite");
    }
}
