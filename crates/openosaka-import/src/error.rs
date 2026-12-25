use openosaka_core::fs::ReplaceDirError;
use std::fmt;
use std::path::PathBuf;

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
    /// What was chosen as the original game is no folder, or holds no `tsu_han.exe`.
    NotTheGame(PathBuf),
    /// A file the original game always has is not there; the path is relative to its folder.
    Incomplete(String),
    /// Whoever watches the import asked it to stop ([`Progress::cancel`](crate::Progress::cancel)).
    Cancelled,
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
            Self::NotTheGame(path) => {
                write!(
                    f,
                    "{}: no `tsu_han.exe` in it. Give the folder of the game (unpack a .zip first)",
                    path.display()
                )
            }
            Self::Incomplete(rel) => {
                write!(f, "{rel}: not found in the original game. This copy is not complete; choose a complete one")
            }
            Self::Cancelled => f.write_str("the import was cancelled"),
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

impl From<ReplaceDirError> for ImportError {
    fn from(e: ReplaceDirError) -> Self {
        match e {
            ReplaceDirError::Swap(e) => Self::Io(e),
            restore @ ReplaceDirError::Restore { .. } => Self::Contract(restore.to_string()),
        }
    }
}
