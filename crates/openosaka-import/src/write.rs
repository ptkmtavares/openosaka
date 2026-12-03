use crate::manifest::{ContentManifest, CursorEntry, Resource, SourceFile};
use crate::{ImportError, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Version of the `content.toml` layout written here.
const CONTENT_FORMAT: u32 = 1;

/// Writes resources under one directory and emits a deterministic `content.toml`.
pub struct ContentWriter {
    dir: PathBuf,
    resources: BTreeMap<String, Resource>,
}

impl ContentWriter {
    /// Creates a writer that stores files under `dir`, creating it if needed.
    pub fn new(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        Ok(Self { dir: dir.to_owned(), resources: BTreeMap::new() })
    }

    /// Writes `<dir>/<logical>.<ext>`; `logical` keeps the source name's case.
    pub fn put(&mut self, logical: &str, ext: &str, bytes: &[u8]) -> Result<()> {
        let bad = logical.is_empty()
            || logical.chars().any(|c| c == '\\' || c == ':' || c.is_control())
            || logical.split('/').any(|c| c.is_empty() || c == "." || c == "..")
            || ext.is_empty()
            || ext == "."
            || ext == ".."
            || ext.chars().any(|c| c == '/' || c == '\\' || c == ':' || c.is_control());
        if bad {
            return Err(ImportError::Contract(format!("invalid logical name {logical:?}")));
        }
        // Output may land on a case-insensitive filesystem, so names differing only in ASCII case collide.
        let key = logical.to_ascii_lowercase();
        if self.resources.contains_key(&key) {
            return Err(ImportError::Contract(format!("duplicate logical name {logical:?}")));
        }
        let file = format!("{logical}.{ext}");
        let path = self.dir.join(&file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, bytes)?;
        let blake3 = blake3::hash(bytes).to_hex().to_string();
        self.resources.insert(key, Resource { logical: logical.to_owned(), file, blake3 });
        Ok(())
    }

    /// Writes `content.toml` (resources sorted by logical name) and returns it.
    pub fn finish(self, source: Vec<SourceFile>, cursors: Vec<CursorEntry>) -> Result<ContentManifest> {
        let mut resources: Vec<Resource> = self.resources.into_values().collect();
        resources.sort_by(|a, b| a.logical.cmp(&b.logical));
        let manifest = ContentManifest {
            format: CONTENT_FORMAT,
            importer: env!("CARGO_PKG_VERSION").to_owned(),
            source,
            resources,
            cursors,
        };
        let text = toml::to_string(&manifest).map_err(|e| ImportError::Format(format!("content.toml: {e}")))?;
        std::fs::write(self.dir.join(openosaka_content::CONTENT_MANIFEST_FILE), text)?;
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_paths_cannot_escape_the_output_directory() {
        let scratch = openosaka_testkit::Scratch::new("content-writer-paths");
        let mut writer = ContentWriter::new(scratch.as_ref()).unwrap();
        for (logical, ext) in [
            ("../outside", "glb"),
            ("models/file:stream", "glb"),
            ("models/file\n", "glb"),
            ("models/file", "../outside"),
            ("models/file", "glb:stream"),
            ("models/file", ""),
        ] {
            assert!(writer.put(logical, ext, b"data").is_err(), "{logical:?} {ext:?}");
        }
        writer.put("models/valid", "glb", b"data").unwrap();
    }
}
