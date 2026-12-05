//! Explicit recovery: restore the backup over a malformed or missing primary, preserving the malformed bytes.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Arc;

use super::error::{Publication, StoreError, ValidationError, io_err, rejected};
use super::fault::point;
use super::image::{Loaded, load};
use super::layout::private_options;
use super::stage::sync_dir;
use super::{ProfileStore, Recovery};

impl ProfileStore {
    pub(super) fn recover(
        &mut self,
        primary_state: Loaded,
        primary: &Path,
        backup: &Path,
        validate: &impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<(), StoreError> {
        let malformed = match primary_state {
            Loaded::Valid(_) => return Err(StoreError::InvalidRecovery { reason: "primary save is valid" }),
            Loaded::Rejected(e @ ValidationError::UnsupportedVersion(_)) => return Err(rejected(primary, e)),
            Loaded::Rejected(_) => true,
            Loaded::Missing => false,
        };
        let image = match load(backup, validate)? {
            Loaded::Missing => return Err(StoreError::InvalidRecovery { reason: "no backup exists" }),
            Loaded::Rejected(e) => return Err(rejected(backup, e)),
            Loaded::Valid(b) => b,
        };
        // Independent create_new copy (streamed: oversized corruption is never held in memory).
        let quarantine = if malformed {
            let mut src =
                File::open(primary).map_err(|e| io_err(primary, "open primary", e, Publication::NotPublished))?;
            let path = self.unique(".corrupt");
            let mut copy = || -> Result<(), (&'static str, io::Error)> {
                let mut dst = point("create quarantine")
                    .and_then(|()| private_options().write(true).create_new(true).open(&path))
                    .map_err(|e| ("create quarantine", e))?;
                point("copy quarantine")
                    .and_then(|()| io::copy(&mut src, &mut dst).map(|_| ()))
                    .map_err(|e| ("copy quarantine", e))?;
                point("sync quarantine").and_then(|()| dst.sync_all()).map_err(|e| ("sync quarantine", e))
            };
            if let Err((operation, e)) = copy() {
                if operation != "create quarantine" {
                    let _ = fs::remove_file(&path); // our own unique copy
                }
                return Err(io_err(&path, operation, e, Publication::NotPublished));
            }
            sync_dir(&self.dir).map_err(|e| io_err(&self.dir, "sync directory", e, Publication::NotPublished))?;
            Some(path)
        } else {
            None
        };
        let stage = self.stage(&image)?;
        self.publish(&stage, primary, malformed)?;
        self.current = Some(Arc::new(image));
        self.recovery = Some(Recovery { quarantine });
        Ok(())
    }
}
