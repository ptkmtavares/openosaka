//! Portable snapshots of enabled mod sources and their order.

use super::install::{LIMITS, ModSource};
use super::{build, order, reject, transaction};
use crate::Result;
use openosaka_content::ContentStore;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

const MAX_PROFILE_BYTES: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    format: u32,
    mods: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    version: String,
    source_blake3: String,
}

fn source_entry(id: &str, path: &Path) -> Result<Entry> {
    let mut source = ModSource::open(path, LIMITS)?;
    let (manifest, _) = source.manifest()?;
    if manifest.id != id {
        return Err(reject(format!("{id}: source manifest has ID {}", manifest.id)));
    }
    let mut hash = blake3::Hasher::new();
    for name in source.files().to_vec() {
        let len = u32::try_from(name.len()).map_err(|_| reject("source path too long"))?;
        hash.update(&len.to_le_bytes());
        hash.update(name.as_bytes());
        hash.update(blake3::hash(&source.read(&name)?).as_bytes());
    }
    Ok(Entry { id: id.to_owned(), version: manifest.version, source_blake3: hash.finalize().to_hex().to_string() })
}

fn validate_order(content: &Path, mods: &Path, ids: &[String]) -> Result<()> {
    let store = ContentStore::open_ordered(content, mods, ids).map_err(|e| reject(e.to_string()))?;
    if store.mods().len() != ids.len() || !store.warnings().is_empty() {
        return Err(reject(format!("profile order cannot be loaded: {}", store.warnings().join("; "))));
    }
    Ok(())
}

fn source_path<'a>(installed: &'a [(String, std::path::PathBuf)], id: &str) -> Option<&'a Path> {
    installed.iter().find(|(name, _)| name == id).map(|(_, path)| path.as_path())
}

/// Exports a fresh, loadable active order without overwriting an existing file.
pub fn export_profile(content: &Path, mods: &Path, file: &Path) -> Result<()> {
    let _lock = transaction::lock(mods)?;
    let ids = order::read(mods)?;
    validate_order(content, mods, &ids)?;
    let installed = build::installed(mods)?;
    let parent = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent)?;
    for (_, path) in &installed.mods {
        if path.is_dir() && parent.starts_with(fs::canonicalize(path)?) {
            return Err(reject("profile destination is inside a mod source"));
        }
    }
    for name in [openosaka_content::BUILT_DIR, ".recovery", ".transactions"] {
        let path = mods.join(name);
        if path.exists() && parent.starts_with(fs::canonicalize(path)?) {
            return Err(reject(format!("profile destination is inside {name}")));
        }
    }
    let mut entries = Vec::with_capacity(ids.len());
    for id in &ids {
        let path = source_path(&installed.mods, id).ok_or_else(|| reject(format!("{id}: source missing")))?;
        entries.push(source_entry(id, path)?);
    }
    let text = toml::to_string(&Profile { format: 1, mods: entries }).map_err(|e| reject(e.to_string()))?;
    let mut output = OpenOptions::new().write(true).create_new(true).open(file)?;
    if let Err(error) = output.write_all(text.as_bytes()) {
        drop(output);
        let _ = fs::remove_file(file);
        return Err(error.into());
    }
    Ok(())
}

/// Applies a profile only if every source and compiled layer matches. Returns whether `order.txt` changed.
pub fn apply_profile(content: &Path, mods: &Path, file: &Path) -> Result<bool> {
    let _lock = transaction::lock(mods)?;
    let mut bytes = Vec::new();
    fs::File::open(file)?.take(MAX_PROFILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_PROFILE_BYTES {
        return Err(reject(format!("profile exceeds {MAX_PROFILE_BYTES} bytes")));
    }
    let text = std::str::from_utf8(&bytes).map_err(|e| reject(e.to_string()))?;
    let profile: Profile = toml::from_str(text).map_err(|e| reject(format!("invalid profile: {e}")))?;
    if profile.format != 1 || profile.mods.len() > 1024 {
        return Err(reject("unsupported profile format or too many mods"));
    }
    let mut seen = HashSet::new();
    for entry in &profile.mods {
        if !openosaka_content::is_valid_slug(&entry.id)
            || !seen.insert(&entry.id)
            || entry.source_blake3.len() != 64
            || !entry.source_blake3.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(reject(format!("invalid profile entry {:?}", entry.id)));
        }
    }
    let installed = build::installed(mods)?;
    let mut problems = Vec::new();
    for entry in &profile.mods {
        match source_path(&installed.mods, &entry.id) {
            None => problems.push(format!("{}: not installed", entry.id)),
            Some(path) => match source_entry(&entry.id, path) {
                Err(e) => problems.push(format!("{}: {e}", entry.id)),
                Ok(actual) => {
                    if actual.version != entry.version {
                        problems.push(format!(
                            "{}: version differs (expected {:?}, found {:?})",
                            entry.id, entry.version, actual.version
                        ));
                    }
                    if actual.source_blake3 != entry.source_blake3 {
                        problems.push(format!("{}: source digest differs", entry.id));
                    }
                }
            },
        }
    }
    if !problems.is_empty() {
        return Err(reject(problems.join("; ")));
    }
    let ids: Vec<String> = profile.mods.into_iter().map(|entry| entry.id).collect();
    validate_order(content, mods, &ids)?;
    order::replace_order(mods, &ids)
}
