//! Single-writer native profile store: session-long advisory lock, validated last-good backup,
//! staged publication and explicit recovery. std only; the byte format is owned by the caller's
//! validation callback (codec + domain checks). Supported local filesystems only: no claim of
//! power-loss durability (Unix requests a directory sync; Windows relies on std rename + file sync)
//! and no defence against a hostile same-user process racing the directory.

mod error;
mod fault;
mod image;
mod layout;
mod recover;
mod stage;
#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use openosaka_content::native_save::MAX_FILE_SIZE;

pub use error::{Publication, StoreError, ValidationError};
pub use layout::{LOCK, PRIMARY};

use error::{io_err, rejected, unsafe_path};
use image::{Loaded, load};
use layout::{BACKUP, check_entry, create_private_dir, private_options, resolve_dir};

/// Reported by `ProfileStore::recovery` after an explicit `recover` open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// Unique preserved copy of the malformed primary (`None` when the primary was missing).
    pub quarantine: Option<PathBuf>,
}

/// An open profile directory: the session-long lock, the last-good image and the recovery report.
pub struct ProfileStore {
    _lock: File,
    dir: PathBuf,
    current: Option<Arc<Vec<u8>>>,
    sequence: u64,
    recovery: Option<Recovery>,
}

impl ProfileStore {
    /// Lock the profile directory for the whole session and load its validated primary image.
    /// Never creates a primary. `recover` explicitly restores the backup over a malformed or
    /// missing primary (quarantining the malformed bytes); it fails on a valid primary.
    pub fn open(
        dir: &Path,
        protected_paths: &[PathBuf],
        recover: bool,
        validate: impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<Self, StoreError> {
        let dir = resolve_dir(dir, protected_paths)?;
        create_private_dir(&dir)?;
        let (primary, backup, lock) = (dir.join(PRIMARY), dir.join(BACKUP), dir.join(LOCK));
        for p in [&primary, &backup, &lock] {
            check_entry(p)?;
        }
        let file = private_options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .map_err(|e| io_err(&lock, "open lock", e, Publication::NotPublished))?;
        if !file.metadata().map_err(|e| io_err(&lock, "inspect lock", e, Publication::NotPublished))?.is_file() {
            return Err(unsafe_path(&lock, "not a regular file"));
        }
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(StoreError::Busy { path: lock }),
            Err(fs::TryLockError::Error(e)) => return Err(io_err(&lock, "lock", e, Publication::NotPublished)),
        }
        let mut store = Self { _lock: file, dir, current: None, sequence: 0, recovery: None };
        let loaded = load(&primary, &validate)?;
        if recover {
            store.recover(loaded, &primary, &backup, &validate)?;
            return Ok(store);
        }
        match loaded {
            Loaded::Valid(bytes) => store.current = Some(Arc::new(bytes)),
            Loaded::Rejected(e) => return Err(rejected(&primary, e)),
            Loaded::Missing if backup.symlink_metadata().is_ok() => {
                return Err(StoreError::RecoveryRequired { backup });
            }
            Loaded::Missing => {}
        }
        Ok(store)
    }

    /// The validated image loaded at open or last published; immutable, shared without copying.
    pub fn current_image(&self) -> Option<Arc<Vec<u8>>> {
        self.current.clone()
    }

    /// What an explicit `recover` open did; `None` after a normal open.
    pub fn recovery(&self) -> Option<&Recovery> {
        self.recovery.as_ref()
    }

    /// Validate `image`, back up the retained previous image, then publish `image` as the primary.
    /// On error see [`StoreError::published`]; the cached image changes only when published.
    pub fn commit(
        &mut self,
        image: Vec<u8>,
        validate: impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<(), StoreError> {
        let primary = self.dir.join(PRIMARY);
        if image.len() > MAX_FILE_SIZE {
            return Err(rejected(
                &primary,
                ValidationError::Invalid(format!("image exceeds the {MAX_FILE_SIZE}-byte native limit")),
            ));
        }
        validate(&image).map_err(|e| rejected(&primary, e))?;
        let replace = self.current.is_some();
        if let Some(previous) = self.current.clone() {
            let backup = self.dir.join(BACKUP);
            let backup_exists = match load(&backup, &validate)? {
                Loaded::Rejected(e @ ValidationError::UnsupportedVersion(_)) => return Err(rejected(&backup, e)),
                Loaded::Missing => false,
                _ => true,
            };
            let stage = self.stage(&previous)?;
            self.publish(&stage, &backup, backup_exists).map_err(|e| match e {
                StoreError::Io { path, operation, source, .. } => {
                    StoreError::Io { path, operation, source, publication: Publication::NotPublished }
                }
                e => e,
            })?;
        }
        let stage = self.stage(&image)?;
        match self.publish(&stage, &primary, replace) {
            Ok(()) => {}
            Err(e) => {
                if e.published() {
                    self.current = Some(Arc::new(image));
                }
                return Err(e);
            }
        }
        self.current = Some(Arc::new(image));
        Ok(())
    }
}
