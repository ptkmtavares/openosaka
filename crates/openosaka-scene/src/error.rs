//! Why a scene could not be built, advanced or prepared.
use std::fmt;

use openosaka_content::ContentError;
use openosaka_core::CoreError;

/// A [`SceneError::Contract`] for `message`: a source-data rule or a scene state the caller cannot act on.
pub(crate) fn contract(message: String) -> SceneError {
    SceneError::Contract(message)
}

/// Scene generation failure.
///
/// `Contract` carries the sentence for a source-data rule or a call order the scene relies on: those diagnostics are
/// one-off facts of the reverse-engineered data (a node that must exist, a vertex layout that is qualified), not
/// values a caller can act on; every other variant carries the data a caller can match on.
#[derive(Debug)]
pub enum SceneError {
    /// A curve or a matrix operation failed.
    Core(CoreError),
    /// A model, texture, clip or decoration could not be read from the content.
    Content {
        /// What kind of content item was read: `"model"`, `"texture"`, `"clip"` or `"decoration"`.
        what: &'static str,
        /// Its logical name.
        name: String,
        /// Why it could not be read.
        source: ContentError,
    },
    /// An index lies outside the table it indexes.
    OutOfRange {
        /// The table: `"pose node"`, `"pose asset"`, ...
        what: &'static str,
        /// The index.
        index: usize,
    },
    /// A counter that must stay unique ran out of values.
    Exhausted(&'static str),
    /// An operation was called before the one it depends on.
    Order(&'static str),
    /// The source data, or the state of the scene, breaks a rule the scene relies on.
    Contract(String),
    /// A failure with the place it happened in (a queue row, an instance, a bone).
    Within {
        /// Where it happened.
        context: String,
        /// What failed there.
        source: Box<SceneError>,
    },
}

impl SceneError {
    /// `source` as it happened in `context`.
    pub(crate) fn within(context: impl Into<String>, source: impl Into<SceneError>) -> Self {
        Self::Within { context: context.into(), source: Box::new(source.into()) }
    }

    /// `source` as the failure to read the `what` named `name` from the content.
    pub(crate) fn content(what: &'static str, name: &str, source: ContentError) -> Self {
        Self::Content { what, name: name.to_owned(), source }
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(error) => error.fmt(f),
            Self::Content { what, name, source } => write!(f, "{what} {name}: {source}"),
            Self::OutOfRange { what, index } => write!(f, "{what} index {index} is out of range"),
            Self::Exhausted(what) => write!(f, "{what} space exhausted"),
            Self::Order(message) => f.write_str(message),
            Self::Contract(message) => f.write_str(message),
            Self::Within { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for SceneError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Core(error) => Some(error),
            Self::Content { source, .. } => Some(source),
            Self::Within { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}

impl From<CoreError> for SceneError {
    fn from(error: CoreError) -> Self {
        Self::Core(error)
    }
}
