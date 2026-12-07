//! Staged publication: an owned stage file, fully written and synced, then a rename over the old file or a no-replace
//! hard link, then a directory sync.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::ProfileStore;
use super::error::{Publication, StoreError, io_err};
use super::fault::{Checkpoint, point};
use super::layout::{STAGE_SUFFIX, STRAY_PREFIX, private_options};

/// How a staged file becomes visible under its final name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Publish {
    /// Rename over the entry that is there.
    ReplaceExisting,
    /// Rename to a name that must be free.
    CreateNew,
}

impl Publish {
    /// Replace when `exists`, else create.
    pub(super) const fn of(exists: bool) -> Self {
        if exists { Self::ReplaceExisting } else { Self::CreateNew }
    }
}

/// Syncs `dir` so a published name is durable (Unix); the checkpoint `SyncDir` faults it in tests.
pub(super) fn sync_dir(dir: &Path) -> io::Result<()> {
    point(Checkpoint::SyncDir)?;
    #[cfg(unix)]
    return fs::File::open(dir).and_then(|handle| handle.sync_all());
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

impl ProfileStore {
    pub(super) fn unique(&mut self, kind: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        self.sequence += 1;
        self.dir.join(format!("{STRAY_PREFIX}{}.{nanos}.{}{kind}", std::process::id(), self.sequence))
    }

    /// Owned create_new stage, fully written and synced; removed again on failure.
    pub(super) fn stage(&mut self, bytes: &[u8]) -> Result<PathBuf, StoreError> {
        let path = self.unique(STAGE_SUFFIX);
        let mut file = point(Checkpoint::CreateStage)
            .and_then(|()| private_options().write(true).create_new(true).open(&path))
            .map_err(|e| io_err(&path, Checkpoint::CreateStage.operation(), e, Publication::NotPublished))?;
        let result = point(Checkpoint::WriteStage)
            .and_then(|()| file.write_all(bytes))
            .map_err(|e| (Checkpoint::WriteStage, e))
            .and_then(|()| {
                point(Checkpoint::SyncStage).and_then(|()| file.sync_all()).map_err(|e| (Checkpoint::SyncStage, e))
            });
        drop(file);
        if let Err((checkpoint, e)) = result {
            let _ = fs::remove_file(&path); // our own unique stage; nothing else is touched
            return Err(io_err(&path, checkpoint.operation(), e, Publication::NotPublished));
        }
        let _ = point(Checkpoint::StageSynced); // checkpoint only (aborts in interruption tests)
        Ok(path)
    }

    /// Makes `stage` visible as `dest` the way `mode` says, then syncs the directory. `CreateNew` links the stage to
    /// the free name (a link never replaces) and then unlinks the stage.
    pub(super) fn publish(&self, stage: &Path, dest: &Path, mode: Publish) -> Result<(), StoreError> {
        let mut cleanup = None;
        match mode {
            Publish::ReplaceExisting => {
                if let Err(e) = fs::rename(stage, dest) {
                    if cfg!(windows) {
                        // Windows `rename` can fail midway (for instance when another process has the target open):
                        // the namespace state is not inferred and the stage is left in place.
                        return Err(io_err(dest, "replace", e, Publication::StateUnverified));
                    }
                    let _ = fs::remove_file(stage);
                    return Err(io_err(dest, "replace", e, Publication::NotPublished));
                }
            }
            Publish::CreateNew => {
                if let Err(e) = fs::hard_link(stage, dest) {
                    let _ = fs::remove_file(stage);
                    return Err(io_err(dest, "publish (hard link)", e, Publication::NotPublished));
                }
                cleanup = point(Checkpoint::RemoveStage).and_then(|()| fs::remove_file(stage)).err().map(|e| {
                    io_err(stage, Checkpoint::RemoveStage.operation(), e, Publication::PublishedCleanupFailed)
                });
            }
        }
        sync_dir(&self.dir).map_err(|e| io_err(&self.dir, "sync directory", e, Publication::PublishedUncertain))?;
        cleanup.map_or(Ok(()), Err)
    }
}
