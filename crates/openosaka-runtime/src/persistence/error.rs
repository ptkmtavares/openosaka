//! The errors of the profile store: what a validator says of an image, what happened to the requested image, and why an
//! operation failed.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Outcome of a validation callback. `UnsupportedVersion` is never treated as corruption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    /// The image's schema version is not one this build reads; carries the version found.
    UnsupportedVersion(u32),
    /// The image is malformed or fails a domain check; carries the reason.
    Invalid(String),
}

impl ValidationError {
    /// A file or image of `what` that is longer than the `limit` bytes the store accepts.
    pub(crate) fn too_large(what: &str, limit: usize) -> Self {
        Self::Invalid(format!("{what} exceeds the {limit}-byte limit"))
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported native save version {v}"),
            Self::Invalid(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for ValidationError {}

/// What happened to the *requested* image (primary) when an I/O error occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    /// Primary unchanged; no known-good state was lost.
    NotPublished,
    /// New data is visible but the parent directory sync failed: durability uncertain, no rollback.
    PublishedUncertain,
    /// New data is visible and durable as far as known; only the owned stage could not be removed.
    PublishedCleanupFailed,
    /// The namespace state after a Windows rename error was not verified: the new image may or may not be the primary.
    /// The retained last-good image and backup are untouched.
    StateUnverified,
}

/// Why a profile store operation failed.
#[derive(Debug)]
pub enum StoreError {
    /// Another session owns the profile lock (never retried).
    Busy {
        /// The lock file the other session holds.
        path: PathBuf,
    },
    /// A file that a move would have replaced already exists at its destination.
    Occupied {
        /// The file in the way.
        path: PathBuf,
    },
    /// A profile path that would escape or alias the profile directory.
    UnsafePath {
        /// The offending path.
        path: PathBuf,
        /// Why it is unsafe.
        reason: &'static str,
    },
    /// Recovery requested but not applicable (valid primary, or no backup to recover from).
    InvalidRecovery {
        /// Why recovery does not apply.
        reason: &'static str,
    },
    /// Primary absent while a backup exists: explicit recovery is required, not a fresh profile.
    RecoveryRequired {
        /// The backup that exists.
        backup: PathBuf,
    },
    /// A candidate file (or the image to commit) failed validation or has an unsupported version.
    Validation {
        /// The rejected file.
        path: PathBuf,
        /// Why it was rejected.
        error: ValidationError,
    },
    /// A filesystem operation failed.
    Io {
        /// The path the operation worked on.
        path: PathBuf,
        /// What was being done (`lock`, `sync directory`, ...).
        operation: &'static str,
        /// The underlying error.
        source: io::Error,
        /// What happened to the requested image.
        publication: Publication,
    },
}

impl StoreError {
    /// True when the requested image may be (or is known to be) visible as the primary.
    pub fn published(&self) -> bool {
        matches!(
            self,
            Self::Io { publication: Publication::PublishedUncertain | Publication::PublishedCleanupFailed, .. }
        )
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy { path } => write!(
                f,
                "profile is in use by another session ({}); close it, or use another save or --persistence off",
                path.display()
            ),
            Self::Occupied { path } => write!(f, "{} already exists", path.display()),
            Self::UnsafePath { path, reason } => write!(f, "unsafe profile path {}: {reason}", path.display()),
            Self::InvalidRecovery { reason } => write!(f, "cannot recover: {reason}"),
            Self::RecoveryRequired { backup } => {
                write!(f, "primary save is missing but backup {} exists; explicit recovery required", backup.display())
            }
            Self::Validation { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Io { path, operation, source, publication } => {
                write!(f, "{operation} {}: {source}", path.display())?;
                match publication {
                    Publication::NotPublished => Ok(()),
                    Publication::PublishedUncertain => write!(f, "; the new save is in place but may not be durable"),
                    Publication::PublishedCleanupFailed => write!(f, "; the new save is in place"),
                    Publication::StateUnverified => write!(f, "; the new save may already be in place"),
                }
            }
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Validation { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// An I/O failure of `operation` on `path`.
pub(super) fn io_err(path: &Path, operation: &'static str, source: io::Error, publication: Publication) -> StoreError {
    StoreError::Io { path: path.to_owned(), operation, source, publication }
}

/// A path that would escape or alias the profile directory.
pub(super) fn unsafe_path(path: &Path, reason: &'static str) -> StoreError {
    StoreError::UnsafePath { path: path.to_owned(), reason }
}

/// A candidate file that failed validation.
pub(super) fn rejected(path: &Path, error: ValidationError) -> StoreError {
    StoreError::Validation { path: path.to_owned(), error }
}
