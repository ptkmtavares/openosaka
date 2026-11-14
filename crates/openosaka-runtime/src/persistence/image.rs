//! Reading a candidate image under the size limit and classifying it, and writing an image out.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use openosaka_content::native_save::MAX_FILE_SIZE;

use super::error::{Publication, StoreError, ValidationError, io_err, unsafe_path};
use super::layout::{HEADER_LEN, check_entry};

/// What reading a candidate file found: nothing, a valid image, or a file the validator rejected.
pub(super) enum Loaded {
    Missing,
    Valid(Vec<u8>),
    Rejected(ValidationError),
}

/// Read a candidate under the size limit (checked before allocation) and classify it. Oversized
/// files hand only the fixed header to `validate` so a future schema stays "unsupported".
pub(super) fn load(
    path: &Path,
    validate: &impl Fn(&[u8]) -> Result<(), ValidationError>,
) -> Result<Loaded, StoreError> {
    check_entry(path)?;
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::Missing),
        Err(e) => return Err(io_err(path, "open", e, Publication::NotPublished)),
    };
    let read_err = |e| io_err(path, "read", e, Publication::NotPublished);
    let meta = file.metadata().map_err(read_err)?;
    if !meta.is_file() {
        return Err(unsafe_path(path, "not a regular file"));
    }
    let take = if meta.len() > MAX_FILE_SIZE as u64 { HEADER_LEN } else { MAX_FILE_SIZE + 1 };
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(take));
    (&mut file).take(take as u64).read_to_end(&mut bytes).map_err(read_err)?;
    if bytes.len() > MAX_FILE_SIZE || meta.len() > MAX_FILE_SIZE as u64 {
        bytes.truncate(HEADER_LEN);
        return Ok(Loaded::Rejected(match validate(&bytes) {
            Err(e @ ValidationError::UnsupportedVersion(_)) => e,
            _ => ValidationError::Invalid(format!("file exceeds the {MAX_FILE_SIZE}-byte native limit")),
        }));
    }
    Ok(match validate(&bytes) {
        Ok(()) => Loaded::Valid(bytes),
        Err(e) => Loaded::Rejected(e),
    })
}

pub(super) fn write_image(w: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}
