use std::fmt;

/// Failure while converting original game content into open formats.
#[derive(Debug)]
pub enum ImportError {
    /// A source file or an output container is malformed.
    Format(String),
    /// An encoder (UASTC, Opus, ...) rejected its input.
    Encode(String),
    /// Reading or writing a file failed.
    Io(std::io::Error),
    /// A documented importer invariant does not hold.
    Contract(String),
    /// A mod (folder, zip or built layer) was rejected; the message is meant for the modder and names the file.
    Mod(String),
}

/// Result type of the importer.
pub type Result<T> = std::result::Result<T, ImportError>;

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(m) => write!(f, "format error: {m}"),
            Self::Encode(m) => write!(f, "encode error: {m}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Contract(m) => write!(f, "contract violation: {m}"),
            Self::Mod(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ImportError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
