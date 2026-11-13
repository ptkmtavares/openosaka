use std::fmt;

/// Failure while loading or reading imported game content.
#[derive(Debug)]
pub enum ContentError {
    /// Reading a file failed.
    Io(std::io::Error),
    /// Content bytes are malformed.
    Format(String),
    /// A required resource is absent.
    Missing(String),
    /// Imported content breaks the expected contract.
    Contract(String),
}

/// Result with [`ContentError`] as the default error type.
pub type Result<T, E = ContentError> = std::result::Result<T, E>;

impl fmt::Display for ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Format(m) => write!(f, "format error: {m}"),
            Self::Missing(m) => write!(f, "missing resource: {m}"),
            Self::Contract(m) => write!(f, "contract violation: {m}"),
        }
    }
}

impl std::error::Error for ContentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ContentError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
