//! Exclusive writer lock and owned transaction directories.

use super::reject;
use crate::Result;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub(super) fn check_file(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_file() => Err(reject(format!("{}: not a regular file", path.display()))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn directory(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_dir() => Err(reject(format!("{}: not a plain directory", path.display()))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            fs::create_dir(path)?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub(super) fn lock(mods: &Path) -> Result<File> {
    fs::create_dir_all(mods)?;
    let path = mods.join(".lock");
    check_file(&path)?;
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(&path)?;
    if !file.metadata()?.is_file() {
        return Err(reject(format!("{}: not a regular file", path.display())));
    }
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(reject(format!("{}: mod writer busy", path.display()))),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

pub(super) fn allocate(mods: &Path, parent: &str, id: &str) -> Result<PathBuf> {
    let root = mods.join(parent);
    directory(&root)?;
    for n in 1u64.. {
        let path = root.join(format!("{id}-{n}"));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(reject("transaction directory numbers exhausted"))
}

pub(super) fn validate_id(id: &str) -> Result<()> {
    if !openosaka_content::is_valid_slug(id) {
        return Err(reject(format!("invalid mod ID: {id:?}")));
    }
    Ok(())
}

pub(super) fn source(mods: &Path, id: &str) -> Result<PathBuf> {
    validate_id(id)?;
    let folder = mods.join(id);
    let zip = mods.join(format!("{id}.zip"));
    let mut found = Vec::new();
    for (path, is_dir) in [(&folder, true), (&zip, false)] {
        match fs::symlink_metadata(path) {
            Ok(meta) if if is_dir { meta.file_type().is_dir() } else { meta.file_type().is_file() } => {
                found.push(path.clone())
            }
            Ok(_) => {
                return Err(reject(format!(
                    "unsafe or ambiguous mod sources: {} and {}",
                    folder.display(),
                    zip.display()
                )));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(reject(format!("mod `{id}` is not installed ({} or {})", folder.display(), zip.display()))),
        _ => Err(reject(format!("ambiguous mod sources: {} and {}", folder.display(), zip.display()))),
    }
}
pub(super) fn check_built(mods: &Path, id: &str, create: bool) -> Result<PathBuf> {
    let root = mods.join(openosaka_content::BUILT_DIR);
    if create {
        directory(&root)?;
    } else {
        match fs::symlink_metadata(&root) {
            Ok(meta) if !meta.file_type().is_dir() => {
                return Err(reject(format!("{}: not a plain directory", root.display())));
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(root.join(id)),
            Err(e) => return Err(e.into()),
        }
    }
    let path = root.join(id);
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_dir() => Err(reject(format!("{}: not a plain directory", path.display()))),
        Ok(_) => Ok(path),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(path),
        Err(e) => Err(e.into()),
    }
}
