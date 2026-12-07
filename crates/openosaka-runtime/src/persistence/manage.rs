//! Looking at and moving a profile directory without opening it as a session: what it holds, whether a session has it,
//! and holding it exclusively while it is renamed or erased.

use std::fs::{self, DirEntry, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::error::{Publication, StoreError, ValidationError, io_err, unsafe_path};
use super::image::{Loaded, load};
use super::layout::{
    BACKUP, LOCK, PRIMARY, QUARANTINE_SUFFIX, SAVE_FILES, check_entry, create_private_dir, is_save_file, is_stray,
};

/// What the primary save of a profile holds.
#[derive(Debug)]
pub enum Slot {
    /// There is no such file.
    Missing,
    /// A file that passed the validator.
    Valid {
        /// The validated image.
        image: Vec<u8>,
        /// When the file was last written, where the platform says.
        modified: Option<SystemTime>,
    },
    /// A file the validator rejected.
    Rejected {
        /// Why it was rejected.
        error: ValidationError,
        /// When the file was last written, where the platform says.
        modified: Option<SystemTime>,
    },
}

/// A profile directory as it is on disk: the primary read under the size limit and checked, whether a backup file is
/// there, and whether a session has the profile.
#[derive(Debug)]
pub struct Inspection {
    /// The primary save.
    pub primary: Slot,
    /// The backup of the previous primary is there (it is not read).
    pub backup: bool,
    /// A session holds the profile's lock.
    pub in_use: bool,
}

/// Reads and classifies the primary of the profile `dir` and looks for its backup without creating anything. `in_use`
/// is found by taking the lock for an instant: a session that starts in that instant is told the profile is busy and
/// can simply be started again.
pub fn inspect(dir: &Path, validate: impl Fn(&[u8]) -> Result<(), ValidationError>) -> Result<Inspection, StoreError> {
    let in_use = match lease(dir) {
        Ok(_) => false,
        Err(StoreError::Busy { .. }) => true,
        Err(error) => return Err(error),
    };
    let path = dir.join(PRIMARY);
    let modified = || fs::metadata(&path).and_then(|meta| meta.modified()).ok();
    let primary = match load(&path, &validate)? {
        Loaded::Missing => Slot::Missing,
        Loaded::Valid(image) => Slot::Valid { image, modified: modified() },
        Loaded::Rejected(error) => Slot::Rejected { error, modified: modified() },
    };
    let backup = dir.join(BACKUP);
    check_entry(&backup)?;
    Ok(Inspection { primary, backup: fs::symlink_metadata(&backup).is_ok(), in_use })
}

/// The exclusive hold on a profile directory that no session has: the proof that it can be renamed or erased.
#[derive(Debug)]
pub struct Lease {
    /// The open lock file; `None` when the directory has none, which no session can then be holding.
    lock: Option<File>,
    dir: PathBuf,
}

/// Takes the profile lock of `dir` without creating it. [`StoreError::Busy`] when a session holds it.
pub fn lease(dir: &Path) -> Result<Lease, StoreError> {
    let path = dir.join(LOCK);
    check_entry(&path)?;
    let lock = match OpenOptions::new().write(true).open(&path) {
        Ok(file) => Some(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_err(&path, "open lock", error, Publication::NotPublished)),
    };
    if let Some(file) = &lock {
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(StoreError::Busy { path }),
            Err(fs::TryLockError::Error(error)) => {
                return Err(io_err(&path, "lock", error, Publication::NotPublished));
            }
        }
    }
    Ok(Lease { lock, dir: dir.to_owned() })
}

/// The entries of `dir`.
fn list(dir: &Path) -> Result<Vec<DirEntry>, StoreError> {
    let error = |source| io_err(dir, "list directory", source, Publication::NotPublished);
    fs::read_dir(dir).map_err(error)?.map(|entry| entry.map_err(error)).collect()
}

impl Lease {
    /// Moves the profile directory to `to`, which must not exist ([`StoreError::Occupied`] otherwise: a rename would
    /// replace an empty directory on Unix and fail on Windows). The lock is released first because a directory with a
    /// locked file cannot be moved on Windows.
    pub fn rename(self, to: &Path) -> Result<(), StoreError> {
        let Self { lock, dir } = self;
        if fs::symlink_metadata(to).is_ok() {
            return Err(StoreError::Occupied { path: to.to_owned() });
        }
        drop(lock);
        fs::rename(&dir, to).map_err(|error| io_err(&dir, "rename directory", error, Publication::NotPublished))
    }

    /// Removes an unsaved profile only when it contains no file other than its lock.
    pub(crate) fn erase_unsaved(self) -> Result<(), StoreError> {
        let Self { lock, dir } = self;
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(unsafe_path(&dir, "profile directory is not a directory")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(io_err(&dir, "inspect directory", error, Publication::NotPublished)),
        }
        let listing =
            fs::read_dir(&dir).map_err(|error| io_err(&dir, "list directory", error, Publication::NotPublished))?;
        for entry in listing {
            let entry = entry.map_err(|error| io_err(&dir, "list directory", error, Publication::NotPublished))?;
            if entry.file_name() != LOCK {
                return Err(StoreError::Occupied { path: entry.path() });
            }
        }
        drop(lock);
        remove_lock(&dir)?;
        fs::remove_dir(&dir).map_err(|error| io_err(&dir, "remove directory", error, Publication::NotPublished))
    }

    /// Deletes the save files, the files a session left beside them, the lock and the directory. A file of anything
    /// else in the directory is reported before anything is deleted: nothing but a profile's own files is ever removed.
    pub fn erase(self) -> Result<(), StoreError> {
        let Self { lock, dir } = self;
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(unsafe_path(&dir, "profile directory is not a directory")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(io_err(&dir, "inspect directory", error, Publication::NotPublished)),
        }
        let mut own = Vec::new();
        for entry in list(&dir)? {
            let name = entry.file_name();
            if is_save_file(&name) {
                let is_dir = entry
                    .file_type()
                    .map_err(|error| io_err(&entry.path(), "inspect", error, Publication::NotPublished))?
                    .is_dir();
                if is_dir {
                    return Err(unsafe_path(&entry.path(), "not a file of a save"));
                }
                own.push(entry.path());
            } else if name != LOCK {
                return Err(unsafe_path(&entry.path(), "not a file of a save"));
            }
        }
        for path in own {
            fs::remove_file(&path).map_err(|error| io_err(&path, "delete", error, Publication::NotPublished))?;
        }
        drop(lock);
        remove_lock(&dir)?;
        fs::remove_dir(&dir).map_err(|error| io_err(&dir, "remove directory", error, Publication::NotPublished))
    }

    /// Moves the profile's files (the backup, the primary and the malformed copies a recovery kept) into the directory
    /// `to`, created if needed, and drops its lock file. A file that would replace one already in `to` stops the move
    /// before anything is moved ([`StoreError::Occupied`]). The primary goes last, so an interrupted move leaves it where
    /// the next attempt finds it.
    pub fn move_into(self, to: &Path) -> Result<(), StoreError> {
        let Self { lock, dir } = self;
        let mut files = Vec::new();
        for entry in list(&dir)? {
            let name = entry.file_name();
            let kept_copy = is_stray(&name) && name.to_string_lossy().ends_with(QUARANTINE_SUFFIX);
            if SAVE_FILES.iter().any(|file| name == *file) || kept_copy {
                files.push(name);
            }
        }
        files.sort_by_key(|name| name == PRIMARY);
        if let Some(taken) = files.iter().map(|name| to.join(name)).find(|path| fs::symlink_metadata(path).is_ok()) {
            return Err(StoreError::Occupied { path: taken });
        }
        create_private_dir(to)?;
        for name in &files {
            let (from, destination) = (dir.join(name), to.join(name));
            fs::rename(&from, &destination).map_err(|error| io_err(&from, "move", error, Publication::NotPublished))?;
        }
        drop(lock);
        remove_lock(&dir)
    }
}

/// Deletes the lock file of `dir`, which may already be gone.
fn remove_lock(dir: &Path) -> Result<(), StoreError> {
    let lock = dir.join(LOCK);
    match fs::remove_file(&lock) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(io_err(&lock, "delete", error, Publication::NotPublished))
        }
        _ => Ok(()),
    }
}
