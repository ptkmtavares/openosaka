//! The original `tsu_han.dat` into a native profile image (`OPENOSV\0` v1). The runtime never reads the legacy
//! format: `openosaka import` converts the file here and installs the image with
//! `openosaka_runtime::install_profile_image`.
use std::{fs::File, io::Read, path::Path};

use openosaka_content::{
    native_save::encode_native_save,
    save::{ItemKey, ProgressView, SavedItem},
};
use openosaka_formats::save::parse_save;
use openosaka_sim::items::{RECEIVERS, from_save};

use crate::{ImportError, Result};

/// Legacy files are read under this bound before parsing: a native import-safety policy, not a meaning
/// inferred from the original preamble (qualified originals are 1,225 bytes).
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// Reads a legacy file, refusing more than [`MAX_BYTES`] without reading past the bound.
pub fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    let fail = |error: std::io::Error| {
        ImportError::Io(std::io::Error::new(error.kind(), format!("{}: {error}", path.display())))
    };
    let mut bytes = Vec::new();
    File::open(path).map_err(fail)?.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(fail)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(oversize(&path.display().to_string()));
    }
    Ok(bytes)
}

fn oversize(what: &str) -> ImportError {
    ImportError::Format(format!("{what}: exceeds the {MAX_BYTES}-byte (16 MiB) legacy import bound"))
}

/// Converts a legacy save into the native image a first normal commit of a legacy-seeded run would write: items
/// through `from_save(..).saved_items()`, the saved balance and the committed camera words. Legacy keys must be
/// ANSI: a UTF-16 interpretation is unproven, so it is refused (the low-level parser keeps preserving the raw
/// encodings).
pub fn to_native_image(legacy: &[u8]) -> Result<Vec<u8>> {
    to_native_image_with_dropped(legacy).map(|(image, _)| image)
}

/// [`to_native_image`] plus the number of legacy records that neither match a receiver nor survive as
/// preserved unknown items (`from_save` keeps printable-ASCII keys with status <= 2; those reach the native save).
pub fn to_native_image_with_dropped(legacy: &[u8]) -> Result<(Vec<u8>, usize)> {
    if legacy.len() as u64 > MAX_BYTES {
        return Err(oversize("legacy save"));
    }
    let save = parse_save(legacy).map_err(|error| ImportError::Format(format!("legacy save: {error}")))?;
    if let Some(index) = save.items.iter().position(|item| matches!(item.key, ItemKey::Utf16Le(_))) {
        return Err(ImportError::Format(format!(
            "legacy save: item record {index} has a UTF-16 key; its interpretation is unproven and unsupported"
        )));
    }
    let progress = save.progress();
    let state = from_save(progress.items);
    let items = state.saved_items();
    let view = ProgressView { camera_words: progress.camera_words, balance: progress.balance, items: &items };
    let image = encode_native_save(&view).map_err(|error| ImportError::Encode(format!("native save: {error:?}")))?;
    Ok((image, dropped_unknown_records(progress.items)))
}

/// Highest status `from_save` keeps for an unknown mod item (its `status <= 2` rule, openosaka-sim `items.rs`); a record
/// above it is dropped even when its key is printable ASCII.
const PRESERVED_MAX_STATUS: u32 = 2;

fn dropped_unknown_records(items: &[SavedItem<'_>]) -> usize {
    let preserved = from_save(items).unknown_saved;
    items
        .iter()
        .filter(|item| !RECEIVERS.iter().any(|&(key, _, _)| item.key.matches_ansi_cstr(key.as_bytes())))
        .filter(|item| {
            item.status > PRESERVED_MAX_STATUS
                || !preserved.iter().any(|(key, _)| item.key.matches_ansi_cstr(key.as_bytes()))
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_records_that_are_not_preserved_count_as_dropped() {
        let item = |key: &'static [u8], status| SavedItem { key: ItemKey::Ansi(key), status };
        let items =
            [item(b"houchou", 1), item(b"futureModDress", 2), item(b"tooHighStatus", 3), item(b"bad\x01key", 1)];
        assert_eq!(dropped_unknown_records(&items), 2, "receiver and preserved mod item are not dropped");
        assert_eq!(dropped_unknown_records(&items[..2]), 0);
    }
}
