//! Explicit recovery: restore the backup over a malformed or missing primary, preserving the malformed bytes.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::error::{Publication, StoreError, ValidationError, io_err, rejected};
use super::fault::{Checkpoint, point};
use super::image::{Loaded, load};
use super::layout::{QUARANTINE_SUFFIX, private_options};
use super::stage::{Publish, sync_dir};
use super::{ProfileStore, Recovery};

/// A step of the quarantine copy that failed.
struct CopyFailure {
    /// The file the step worked on.
    path: PathBuf,
    /// What was being done.
    operation: &'static str,
    /// The quarantine file exists and is ours to remove.
    created: bool,
    source: io::Error,
}

impl ProfileStore {
    pub(super) fn recover(
        &mut self,
        primary_state: Loaded,
        validate: &impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<(), StoreError> {
        let (primary, backup) = (self.dir.join(super::PRIMARY), self.dir.join(super::BACKUP));
        let malformed = match primary_state {
            Loaded::Valid(_) => return Err(StoreError::InvalidRecovery { reason: "primary save is valid" }),
            Loaded::Rejected(e @ ValidationError::UnsupportedVersion(_)) => return Err(rejected(&primary, e)),
            Loaded::Rejected(_) => true,
            Loaded::Missing => false,
        };
        let image = match load(&backup, validate)? {
            Loaded::Missing => return Err(StoreError::InvalidRecovery { reason: "no backup exists" }),
            Loaded::Rejected(e) => return Err(rejected(&backup, e)),
            Loaded::Valid(b) => b,
        };
        // Independent create_new copy (streamed: oversized corruption is never held in memory).
        let quarantine = if malformed {
            let path = self.unique(QUARANTINE_SUFFIX);
            let copy = || -> Result<(), CopyFailure> {
                let fail = |path: &Path, operation, created, source| CopyFailure {
                    path: path.to_owned(),
                    operation,
                    created,
                    source,
                };
                let mut src = File::open(&primary).map_err(|e| fail(&primary, "open primary", false, e))?;
                let create = Checkpoint::CreateQuarantine;
                let mut dst = point(create)
                    .and_then(|()| private_options().write(true).create_new(true).open(&path))
                    .map_err(|e| fail(&path, create.operation(), false, e))?;
                let copying = Checkpoint::CopyQuarantine;
                point(copying)
                    .and_then(|()| io::copy(&mut src, &mut dst).map(|_| ()))
                    .map_err(|e| fail(&path, copying.operation(), true, e))?;
                let syncing = Checkpoint::SyncQuarantine;
                point(syncing).and_then(|()| dst.sync_all()).map_err(|e| fail(&path, syncing.operation(), true, e))
            };
            if let Err(failure) = copy() {
                if failure.created {
                    let _ = fs::remove_file(&failure.path); // our own unique copy
                }
                return Err(io_err(&failure.path, failure.operation, failure.source, Publication::NotPublished));
            }
            sync_dir(&self.dir).map_err(|e| io_err(&self.dir, "sync directory", e, Publication::NotPublished))?;
            Some(path)
        } else {
            None
        };
        let stage = self.stage(&image)?;
        self.publish(&stage, &primary, Publish::of(malformed))?;
        self.current = Some(Arc::new(image));
        self.recovery = Some(Recovery { quarantine });
        Ok(())
    }
}
