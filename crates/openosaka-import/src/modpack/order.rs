//! `mods/order.txt`: one mod id per line, the last one wins. Read the way the runtime reads it (CRLF, blank lines
//! and `#` comments skipped, invalid and repeated ids ignored) and only ever appended to.

use crate::Result;
use std::io::ErrorKind;
use std::path::Path;

/// The valid ids of `<mods_dir>/order.txt` in load order, each at its first position. A missing file is an empty list.
pub(super) fn read(mods_dir: &Path) -> Result<Vec<String>> {
    let text = match std::fs::read_to_string(mods_dir.join("order.txt")) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut ids: Vec<String> = Vec::new();
    // Same as the runtime: a leading UTF-8 BOM is not part of the first id.
    for line in text.strip_prefix('\u{feff}').unwrap_or(&text).lines() {
        let id = line.trim();
        if !id.starts_with('#') && openosaka_content::is_valid_mod_id(id) && !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_owned());
        }
    }
    Ok(ids)
}

/// Appends `id` unless it is already listed; the file is replaced in one rename. Returns whether a line was added.
pub(super) fn append(mods_dir: &Path, id: &str) -> Result<bool> {
    if read(mods_dir)?.iter().any(|listed| listed == id) {
        return Ok(false);
    }
    let path = mods_dir.join("order.txt");
    let mut text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(id);
    text.push('\n');
    let staging = mods_dir.join(".order.txt.tmp");
    std::fs::write(&staging, text)?;
    std::fs::rename(&staging, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&staging);
    })?;
    Ok(true)
}
