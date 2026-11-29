//! Where a profile keeps its files and how its directory is made safe: the file names, the path resolution, the private
//! creation and the check of an existing entry.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

use super::error::{Publication, StoreError, io_err, unsafe_path};

/// File name of the primary native save inside a profile directory.
pub const PRIMARY: &str = "save.openosaka";
/// File name of the backup of the previous primary inside a profile directory.
pub const BACKUP: &str = "save.openosaka.bak";
/// File name of the session lock inside a profile directory; held (exclusively) while a session has the profile open.
pub const LOCK: &str = "save.lock";
/// File name of the optional modern routine checkpoint inside a profile directory.
pub(super) const ROUTINE: &str = "routine.openosaka";
/// A pending first post-Initialize save must retain the previous backup across sessions.
pub(super) const INITIALIZE_PENDING: &str = "initialize.pending";
/// magic8 + schema4 + length4 + crc4: enough for the validator to classify an oversized file.
pub(super) const HEADER_LEN: usize = 20;

/// Absolute, symlink-free profile directory (it need not exist yet) outside every protected path.
pub(super) fn resolve_dir(dir: &Path, protected: &[PathBuf]) -> Result<PathBuf, StoreError> {
    let abs = std::path::absolute(dir).map_err(|e| io_err(dir, "resolve directory", e, Publication::NotPublished))?;
    match fs::symlink_metadata(&abs) {
        Ok(m) if m.is_symlink() => return Err(unsafe_path(&abs, "profile directory is a symlink")),
        Ok(m) if !m.is_dir() => return Err(unsafe_path(&abs, "profile directory is not a directory")),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_err(&abs, "inspect directory", e, Publication::NotPublished)),
    }
    let mut existing = abs.clone();
    let mut tail = Vec::new();
    while fs::symlink_metadata(&existing).is_err() {
        match existing.components().next_back() {
            Some(Component::Normal(name)) => tail.push(name.to_owned()),
            _ => return Err(unsafe_path(&abs, "unresolvable path component")),
        }
        existing.pop();
    }
    let mut canonical = existing
        .canonicalize()
        .map_err(|e| io_err(&existing, "canonicalize directory", e, Publication::NotPublished))?;
    canonical.extend(tail.iter().rev());
    for p in protected {
        let p = match p.canonicalize() {
            Ok(p) => p,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(io_err(p, "canonicalize protected path", e, Publication::NotPublished)),
        };
        if canonical.starts_with(&p)
            || [PRIMARY, BACKUP, LOCK, ROUTINE, INITIALIZE_PENDING].iter().any(|n| canonical.join(n) == p)
        {
            return Err(unsafe_path(&canonical, "inside or aliasing a protected path"));
        }
    }
    Ok(canonical)
}

pub(super) fn create_private_dir(dir: &Path) -> Result<(), StoreError> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir).map_err(|e| io_err(dir, "create directory", e, Publication::NotPublished))
}

pub(super) fn private_options() -> OpenOptions {
    #[cfg(unix)]
    {
        let mut o = OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o
    }
    #[cfg(not(unix))]
    OpenOptions::new()
}

/// Refuse symlink/special/directory entries; absent is fine.
pub(super) fn check_entry(path: &Path) -> Result<(), StoreError> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => Ok(()),
        Ok(_) => Err(unsafe_path(path, "not a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err(path, "inspect", e, Publication::NotPublished)),
    }
}
