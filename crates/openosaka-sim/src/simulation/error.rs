//! Why a step of the simulation fails.

use crate::action::ExpansionError;
use crate::controller::ControllerError;
use openosaka_rules::ScriptError;

/// Why a simulation step cannot run: the imported content or a queued script is not executable.
#[derive(Debug, Clone)]
pub enum SimulationError {
    /// A script key needs a source action object that the registry lacks.
    Expansion(ExpansionError),
    /// The controller cannot run a queued command or capture an action root.
    Controller(ControllerError),
    /// The condition of a decoration, a loop, a wind or a sound failed.
    Condition(ScriptError),
}

impl std::fmt::Display for SimulationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Expansion(error) => write!(f, "expanding a script: {error}"),
            Self::Controller(error) => write!(f, "running the controller: {error}"),
            Self::Condition(error) => write!(f, "reading a condition: {error}"),
        }
    }
}

impl std::error::Error for SimulationError {}

impl From<ExpansionError> for SimulationError {
    fn from(error: ExpansionError) -> Self {
        Self::Expansion(error)
    }
}

impl From<ControllerError> for SimulationError {
    fn from(error: ControllerError) -> Self {
        Self::Controller(error)
    }
}
