//! Mod layer bookkeeping: `mods/order.txt` (load order) and `mods/.built/<id>/build.toml` (what the converted
//! layer was built from, so the game can tell a stale mod from a fresh one without converting anything).

use crate::{ContentError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

/// Version of the build record written to [`BUILD_RECORD_FILE`].
pub const BUILD_API: u32 = 2;
/// The load order of the mods, in the mods directory.
pub const ORDER_FILE: &str = "order.txt";
/// Maximum load-order text size, bounding memory when reading a user-controlled file.
pub const MAX_ORDER_BYTES: u64 = 16 * 1024 * 1024;

/// Reads the mod load order as UTF-8, refusing text larger than [`MAX_ORDER_BYTES`].
///
/// # Errors
/// Returns the I/O error for a missing, unreadable, oversized or non-UTF-8 file.
pub fn read_order_file(mods_dir: &Path) -> std::io::Result<String> {
    let bytes = openosaka_core::fs::read_bounded(&mods_dir.join(ORDER_FILE), MAX_ORDER_BYTES)?;
    String::from_utf8(bytes).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

/// The directory of the mods directory that holds the converted layers, one folder per mod id.
pub const BUILT_DIR: &str = ".built";
/// What a converted layer was built from, in its folder.
pub const BUILD_RECORD_FILE: &str = "build.toml";
/// The manifest of a mod, in its source and in its converted layer.
pub const MANIFEST_FILE: &str = "mod.toml";
/// The resource table of a layer, in its folder.
pub const CONTENT_MANIFEST_FILE: &str = "content.toml";

/// The folder of the converted layer of mod `id`.
pub fn built_dir(mods_dir: &Path, id: &str) -> PathBuf {
    mods_dir.join(BUILT_DIR).join(id)
}

/// A mod layer applied on top of the base content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInfo {
    /// Layer identifier, the `<id>` in `mods/.built/<id>`.
    pub id: String,
    /// Display name of the mod.
    pub name: String,
    /// Version string of the mod.
    pub version: String,
    /// The layer directory, `mods/.built/<id>`.
    pub root: PathBuf,
}

/// BLAKE3 digest (lowercase hex) of one source file, keyed by its `/`-separated path relative to the source folder
/// (for a `.zip` source: the archive's file name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceHash {
    /// Source file path, `/`-separated and relative to the source folder.
    pub path: String,
    /// Lowercase hex BLAKE3 digest of the file.
    pub blake3: String,
}

/// `mods/.built/<id>/build.toml`: written by `mod build`, checked by the game on every start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildRecord {
    /// Converter API version the layer was built with.
    pub api: u32,
    /// Importer identifier that produced the layer.
    pub importer: String,
    /// Source files the layer was built from, with their digests.
    pub sources: Vec<SourceHash>,
    /// What the build said about the mod without refusing it, for the menu's mod page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl BuildRecord {
    /// Reads `<built_dir>/build.toml`; a missing file is an [`ContentError::Io`] with kind `NotFound`.
    pub fn read(built_dir: &Path) -> Result<Self> {
        let path = built_dir.join(BUILD_RECORD_FILE);
        let text = std::fs::read_to_string(&path)?;
        toml::from_str(&text).map_err(|e| ContentError::Format(format!("{}: {e}", path.display())))
    }

    /// Writes `<built_dir>/build.toml`, creating the directory when needed.
    pub fn write(&self, built_dir: &Path) -> Result<()> {
        let path = built_dir.join(BUILD_RECORD_FILE);
        let text = toml::to_string(self).map_err(|e| ContentError::Format(format!("{}: {e}", path.display())))?;
        std::fs::create_dir_all(built_dir)?;
        std::fs::write(path, text)?;
        Ok(())
    }

    /// Whether `source` (a folder or a `.zip` file) still hashes to what was built. Content hashes, never mtimes, so
    /// copied zips stay fresh. A folder must hold exactly the recorded files; a zip is one [`SourceHash`] of the
    /// archive file. Anything that is neither a regular file nor a plain directory tree is an error.
    pub fn is_fresh(&self, source: &Path) -> Result<bool> {
        let meta = std::fs::metadata(source)?;
        if meta.is_file() {
            return match self.sources.as_slice() {
                [only] => Ok(only.blake3 == hash_file(source)?),
                _ => Ok(false),
            };
        }
        if !meta.is_dir() {
            return Err(ContentError::Contract(format!(
                "mod source {} is neither a file nor a folder",
                source.display()
            )));
        }
        let mut recorded = BTreeMap::new();
        for s in &self.sources {
            if recorded.insert(s.path.as_str(), s.blake3.as_str()).is_some() {
                return Ok(false);
            }
        }
        let mut files = 0usize;
        let mut pending = vec![(source.to_path_buf(), String::new())];
        while let Some((dir, prefix)) = pending.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|name| ContentError::Contract(format!("mod source file name {name:?} is not UTF-8")))?;
                let rel = format!("{prefix}{name}");
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push((entry.path(), format!("{rel}/")));
                } else if kind.is_file() {
                    let Some(&digest) = recorded.get(rel.as_str()) else {
                        return Ok(false);
                    };
                    if digest != hash_file(&entry.path())? {
                        return Ok(false);
                    }
                    files += 1;
                } else {
                    return Err(ContentError::Contract(format!(
                        "mod source entry {} is not a regular file or folder",
                        entry.path().display()
                    )));
                }
            }
        }
        Ok(files == recorded.len())
    }
}

/// BLAKE3 hex digest of a file, streamed.
pub fn hash_file(path: &Path) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(File::open(path)?)?;
    Ok(hasher.finalize().to_hex().to_string())
}

/// Longest accepted slug: one leading character plus up to 63 more.
pub const MAX_SLUG_LEN: usize = 64;

/// Whether `id` is a lowercase `[a-z0-9][a-z0-9_-]` slug of at most 64 characters, which makes it one plain
/// path component. Mod ids, decoration, clip and sound slugs, and requirement ids use it.
pub fn is_valid_slug(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=MAX_SLUG_LEN).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes[1..].iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

/// Parsed mod load order and diagnostics for ignored lines.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OrderFile {
    /// Valid mod identifiers in load order.
    pub ids: Vec<String>,
    /// Diagnostics for invalid or repeated entries.
    pub warnings: Vec<String>,
}

/// Parses `order.txt`: one id per line, `\n` or `\r\n`, blank lines and `#` comments skipped, surrounding blanks
/// trimmed. Invalid and repeated ids are dropped (the first occurrence keeps its place) with one warning each.
pub fn parse_order(text: &str) -> OrderFile {
    let mut ids: Vec<String> = Vec::new();
    let mut warnings = Vec::new();
    // Editors on Windows prepend a UTF-8 BOM, which would otherwise make the first id invalid.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (number, line) in text.lines().enumerate() {
        let id = line.trim();
        if id.is_empty() || id.starts_with('#') {
            continue;
        }
        if !is_valid_slug(id) {
            warnings.push(format!("order.txt line {}: invalid mod id {id:?}, ignored", number + 1));
        } else if ids.iter().any(|seen| seen == id) {
            warnings
                .push(format!("order.txt line {}: mod `{id}` is listed again, the first position is kept", number + 1));
        } else {
            ids.push(id.to_owned());
        }
    }
    OrderFile { ids, warnings }
}
