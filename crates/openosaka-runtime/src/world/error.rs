//! Why a world could not be built, advanced or ended.
use std::fmt;

#[cfg(feature = "audio")]
use openosaka_audio::AudioError;
use openosaka_content::ContentError;
use openosaka_core::CoreError;
use openosaka_rules::ResolveError;
use openosaka_scene::SceneError;
use openosaka_sim::{
    registry::RegistryError,
    simulation::{RoutineError, SimulationError},
};

use super::canvas::CanvasError;
use super::profile::ProfileError;
use super::session::DirectorError;

/// Why a world could not be built, advanced or ended.
#[derive(Debug)]
pub enum WorldError {
    /// The content could not be read or breaks its contract.
    Content(ContentError),
    /// The base content could not be reopened after a mod layer failed (the fallback of `with_world`).
    BaseContent(ContentError),
    /// The rules of the mods could not be resolved: the content could not be reopened without a mod whose rules do not
    /// load, or no mod is to blame.
    Rules(ResolveError),
    /// The action registry could not be built from the content.
    Registry(RegistryError),
    /// The simulation could not step.
    Simulation(SimulationError),
    /// A recorded routine cannot be restored.
    Routine(RoutineError),
    /// The scene rejected its inputs.
    Scene(SceneError),
    /// A curve or a matrix operation failed.
    Core(CoreError),
    /// The audio engine could not load its sounds or open the output.
    #[cfg(feature = "audio")]
    Audio(AudioError),
    /// The window canvas or its clip mask is unavailable.
    Canvas(CanvasError),
    /// The profile could not be opened, read or validated.
    Profile(ProfileError),
    /// The thread that writes the saves could not start.
    SaveThread(std::io::Error),
    /// The final progression could not be saved when the run ended.
    FinalSave(ProfileError),
    /// An engine pass failed.
    Pass(Box<WorldError>),
    /// A fact the world relies on does not hold (a node, a model or a captured frame is missing).
    Contract(&'static str),
    /// A menu command needs the audio engine and this world has none.
    NoAudioEngine,
    /// A menu command needs sound and this build has no `audio` feature.
    NoAudioFeature,
    /// A lock of the pass thread was poisoned by a panic.
    Poisoned(&'static str),
    /// The world was handed to the frontend twice.
    HandedOver,
    /// The [`Director`](super::session::Director) of the run stopped it.
    Directed(DirectorError),
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Content(error) => error.fmt(f),
            Self::BaseContent(error) => write!(f, "base content: {error}"),
            Self::Rules(error) => error.fmt(f),
            Self::Registry(error) => error.fmt(f),
            Self::Simulation(error) => error.fmt(f),
            Self::Routine(error) => error.fmt(f),
            Self::Scene(error) => error.fmt(f),
            Self::Core(error) => error.fmt(f),
            #[cfg(feature = "audio")]
            Self::Audio(error) => error.fmt(f),
            Self::Canvas(error) => error.fmt(f),
            Self::Profile(error) => error.fmt(f),
            Self::SaveThread(error) => write!(f, "starting the save thread: {error}"),
            Self::FinalSave(error) => write!(f, "final save: {error}"),
            Self::Pass(error) => write!(f, "engine pass: {error}"),
            Self::Contract(what) => f.write_str(what),
            Self::NoAudioEngine => f.write_str("this run has no audio engine"),
            Self::NoAudioFeature => f.write_str("this build has no `audio` feature"),
            Self::Poisoned(what) => write!(f, "{what} poisoned"),
            Self::HandedOver => f.write_str("internal error: the world was handed over twice"),
            Self::Directed(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for WorldError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Content(error) | Self::BaseContent(error) => Some(error),
            Self::Rules(error) => Some(error),
            Self::Registry(error) => Some(error),
            Self::Simulation(error) => Some(error),
            Self::Routine(error) => Some(error),
            Self::Scene(error) => Some(error),
            Self::Core(error) => Some(error),
            #[cfg(feature = "audio")]
            Self::Audio(error) => Some(error),
            Self::Canvas(error) => Some(error),
            Self::SaveThread(error) => Some(error),
            Self::Profile(error) | Self::FinalSave(error) => Some(error),
            Self::Pass(error) => Some(error.as_ref()),
            Self::Directed(error) => Some(error),
            Self::Contract(_) | Self::NoAudioEngine | Self::NoAudioFeature | Self::Poisoned(_) | Self::HandedOver => {
                None
            }
        }
    }
}

macro_rules! from_source {
    ($($source:ty => $variant:ident),+ $(,)?) => {$(
        impl From<$source> for WorldError {
            fn from(error: $source) -> Self {
                Self::$variant(error)
            }
        }
    )+};
}

from_source! {
    ContentError => Content,
    RegistryError => Registry,
    SimulationError => Simulation,
    RoutineError => Routine,
    SceneError => Scene,
    CoreError => Core,
    CanvasError => Canvas,
    ProfileError => Profile,
}

#[cfg(feature = "audio")]
from_source! { AudioError => Audio }
