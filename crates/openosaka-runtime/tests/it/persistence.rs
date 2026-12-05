//! Profile recovery reports the original file when it disappears between validation and quarantine.
use std::{fs, io};

use openosaka_runtime::persistence::{BACKUP, PRIMARY, ProfileStore, Publication, StoreError, ValidationError};
use openosaka_testkit::Scratch;

#[test]
fn recovery_reports_a_primary_removed_after_validation() {
    let scratch = Scratch::new("recovery-removed-primary");
    let primary = scratch.join(PRIMARY);
    let backup = scratch.join(BACKUP);
    fs::write(&primary, b"bad").unwrap();
    fs::write(&backup, b"good").unwrap();
    let error = ProfileStore::open(&scratch, &[], true, |bytes| {
        if bytes == b"bad" {
            fs::remove_file(&primary).unwrap();
            Err(ValidationError::Invalid("bad image".into()))
        } else {
            Ok(())
        }
    })
    .err()
    .unwrap();
    match error {
        StoreError::Io { path, operation, source, publication } => {
            assert_eq!(path, primary);
            assert_eq!(operation, "open primary");
            assert_eq!(source.kind(), io::ErrorKind::NotFound);
            assert_eq!(publication, Publication::NotPublished);
        }
        other => panic!("expected the failed primary open, got {other}"),
    }
    assert_eq!(fs::read(&backup).unwrap(), b"good");
}
