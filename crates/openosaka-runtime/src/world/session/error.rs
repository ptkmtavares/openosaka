//! Why a [`Command`](super::Command) is refused and why a session cannot continue.
use std::{error::Error, fmt};

use super::{OfferPhase, WorldError};

/// Why a [`Command`](super::Command) was refused; the session is unchanged.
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
    /// The scene refused the change.
    Scene(String),
    /// The parameters do not fit a queued command: more than it takes, or a token longer than it holds.
    Params(openosaka_sim::action::ParamsError),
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
