use serde::{Deserialize, Serialize};

/// `content.toml`: index of everything the importer wrote.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct ContentManifest {
    /// Layout version of the manifest.
    pub format: u32,
    /// Name and version of the importer that wrote it.
    pub importer: String,
    /// Original files that were read.
    pub source: Vec<SourceFile>,
    /// Output files that were written.
    pub resources: Vec<Resource>,
    /// Cursor hotspots keyed by logical name.
    pub cursors: Vec<CursorEntry>,
}

/// An original file that was read, with the lowercase hex BLAKE3 of its bytes.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct SourceFile {
    /// Path of the original file, relative to the game directory.
    pub path: String,
    /// Lowercase hex BLAKE3 of the file's bytes.
    pub blake3: String,
}

/// An output file; `blake3` is the lowercase hex BLAKE3 of the written bytes.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Resource {
    /// Logical resource name.
    pub logical: String,
    /// Path of the written file, relative to the content directory.
    pub file: String,
    /// Lowercase hex BLAKE3 of the written bytes.
    pub blake3: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
/// One cursor entry in the manifest.
pub struct CursorEntry {
    /// Logical cursor name.
    pub logical: String,
    /// Hotspot (x, y) in pixels.
    pub hotspot: [u32; 2],
}
