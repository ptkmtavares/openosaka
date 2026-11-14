//! Staged publication: an owned stage file, fully written and synced, then a rename over the old file or a no-replace
//! hard link, then a directory sync.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::ProfileStore;
use super::error::{Publication, StoreError, io_err};
use super::fault::point;
use super::image::write_image;
use super::layout::{PRIMARY, private_options};

/// Syncs the directory so a published name is durable (Unix); the checkpoint `sync dir` faults it in tests.
pub(super) fn sync_dir(_dir: &Path) -> io::Result<()> {
    point("sync dir")?;
    #[cfg(unix)]
    return fs::File::open(_dir)?.sync_all();
    #[cfg(not(unix))]
    Ok(())
}

impl ProfileStore {
    pub(super) fn unique(&mut self, kind: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        self.sequence += 1;
        self.dir.join(format!(".{PRIMARY}.{}.{nanos}.{}{kind}", std::process::id(), self.sequence))
    }

    /// Owned create_new stage, fully written and synced; removed again on failure.
    pub(super) fn stage(&mut self, bytes: &[u8]) -> Result<PathBuf, StoreError> {
        let path = self.unique(".stage");
        let mut file = point("create stage")
            .and_then(|()| private_options().write(true).create_new(true).open(&path))
            .map_err(|e| io_err(&path, "create stage", e, Publication::NotPublished))?;
        let result = point("write stage")
            .and_then(|()| write_image(&mut file, bytes))
            .map_err(|e| ("write stage", e))
            .and_then(|()| point("sync stage").and_then(|()| file.sync_all()).map_err(|e| ("sync stage", e)));
        drop(file);
        if let Err((operation, e)) = result {
            let _ = fs::remove_file(&path); // our own unique stage; nothing else is touched
            return Err(io_err(&path, operation, e, Publication::NotPublished));
        }
        let _ = point("stage synced"); // checkpoint only (aborts in interruption tests)
        Ok(path)
    }

    /// `replace`: std rename over an existing entry; otherwise no-replace hard link + stage unlink.
    pub(super) fn publish(&self, stage: &Path, dest: &Path, replace: bool) -> Result<(), StoreError> {
        let mut cleanup = None;
        if replace {
            if let Err(e) = fs::rename(stage, dest) {
                if cfg!(windows) {
                    // ReplaceFile partial states are not inferred; stage left in place.
                    return Err(io_err(dest, "replace", e, Publication::StateUnverified));
                }
                let _ = fs::remove_file(stage);
                return Err(io_err(dest, "replace", e, Publication::NotPublished));
            }
        } else {
            if let Err(e) = fs::hard_link(stage, dest) {
                let _ = fs::remove_file(stage);
                return Err(io_err(dest, "publish (hard link)", e, Publication::NotPublished));
            }
            cleanup = point("remove stage")
                .and_then(|()| fs::remove_file(stage))
                .err()
                .map(|e| io_err(stage, "remove stage", e, Publication::PublishedCleanupFailed));
        }
        sync_dir(&self.dir).map_err(|e| io_err(&self.dir, "sync directory", e, Publication::PublishedUncertain))?;
        cleanup.map_or(Ok(()), Err)
    }
}
