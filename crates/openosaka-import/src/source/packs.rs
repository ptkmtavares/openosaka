use super::catalog;
use openosaka_core::CoreError;
use openosaka_formats::decode_pack;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Why a pack, one of its members or an HGA curve of the original game could not be read.
#[derive(Debug)]
pub enum SourceError {
    /// The catalog has no pack of this file name.
    UnknownPack {
        /// The requested pack file, relative to the game directory.
        file: String,
    },
    /// A pack file could not be opened or read.
    Io {
        /// The pack file.
        path: PathBuf,
        /// The underlying failure.
        source: std::io::Error,
    },
    /// A pack does not have the size the catalog records.
    PackSize {
        /// The pack file (or its name when only the bytes were given).
        file: PathBuf,
        /// Bytes the catalog records.
        expected: usize,
        /// Bytes the file has.
        found: u64,
    },
    /// A pack file changed size while it was being read.
    PackChanged {
        /// The pack file.
        path: PathBuf,
    },
    /// The pack was not part of the loaded set.
    PackNotLoaded {
        /// The requested pack file.
        file: String,
    },
    /// The catalog lists no member of this name in the pack.
    MemberAbsent {
        /// The pack file.
        file: String,
        /// The member name.
        name: String,
    },
    /// The catalog span of a member overflows.
    MemberSpanOverflow {
        /// The pack file.
        file: String,
        /// The member name.
        name: String,
    },
    /// The catalog span of a member reaches past the decoded pack.
    MemberTruncated {
        /// The pack file.
        file: String,
        /// The member name.
        name: String,
        /// Byte offset of the span.
        offset: usize,
    },
    /// No model pack lists a model of this name.
    UnknownModel {
        /// The requested model name.
        name: String,
    },
    /// An HGA curve could not be precomputed.
    Curve {
        /// Byte offset of the curve in its HGA member.
        offset: usize,
        /// Why the curve was rejected.
        source: CoreError,
    },
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPack { file } => write!(f, "unknown original pack {file}"),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::PackSize { file, expected, found } => {
                write!(f, "{}: expected {expected} catalog bytes, found {found}", file.display())
            }
            Self::PackChanged { path } => {
                write!(f, "{}: source length changed during bounded read", path.display())
            }
            Self::PackNotLoaded { file } => write!(f, "required pack not loaded: {file}"),
            Self::MemberAbsent { file, name } => write!(f, "{file}: required source member {name} absent"),
            Self::MemberSpanOverflow { file, name } => write!(f, "{file}/{name}: overflowing member span"),
            Self::MemberTruncated { file, name, offset } => {
                write!(f, "{file}/{name}: truncated catalog span at +0x{offset:x}")
            }
            Self::UnknownModel { name } => write!(f, "unknown source model {name}"),
            Self::Curve { offset, source } => write!(f, "HGA curve at +0x{offset:x}: {source}"),
        }
    }
}

impl std::error::Error for SourceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Curve { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// A pack decoded in memory, with the catalog entry it came from.
pub struct DecodedPack {
    /// Catalog entry for this pack.
    pub catalog: &'static catalog::Pack,
    /// Decoded bytes of the whole pack.
    pub bytes: Vec<u8>,
}
/// Set of decoded packs loaded for one import.
pub struct SourcePacks {
    /// The loaded packs, in request order.
    pub packs: Vec<DecodedPack>,
}
impl DecodedPack {
    /// Decodes the exact bytes of pack `file` as read from disk; callers that hash the file hash `encoded` first.
    pub fn from_encoded(file: &str, mut encoded: Vec<u8>) -> Result<Self, SourceError> {
        let catalog = catalog::PACKS
            .iter()
            .find(|pack| pack.file == file)
            .ok_or_else(|| SourceError::UnknownPack { file: file.to_owned() })?;
        if encoded.len() != catalog.encoded_bytes {
            return Err(SourceError::PackSize {
                file: PathBuf::from(file),
                expected: catalog.encoded_bytes,
                found: encoded.len() as u64,
            });
        }
        decode_pack(&mut encoded, catalog.key);
        Ok(Self { catalog, bytes: encoded })
    }
}
impl SourcePacks {
    /// Reads only requested verified packs and decodes their existing storage.
    pub fn load(directory: &Path, files: &[&str]) -> Result<Self, SourceError> {
        let mut unique: Vec<&str> = Vec::with_capacity(files.len());
        for &file in files {
            if !unique.contains(&file) {
                unique.push(file);
            }
        }
        // One thread per pack (a handful); results are joined in request order so the first error reported
        // is the same one a sequential load would have hit.
        let results: Vec<Result<DecodedPack, SourceError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = unique.iter().map(|&file| scope.spawn(move || load_pack(directory, file))).collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });
        Ok(Self { packs: results.into_iter().collect::<Result<_, _>>()? })
    }
    /// Finds a loaded pack by its file name.
    pub fn pack(&self, file: &str) -> Result<&DecodedPack, SourceError> {
        self.packs
            .iter()
            .find(|pack| pack.catalog.file == file)
            .ok_or_else(|| SourceError::PackNotLoaded { file: file.to_owned() })
    }
    /// Returns the decoded bytes of one named member of a loaded pack.
    pub fn member(&self, file: &str, name: &str) -> Result<&[u8], SourceError> {
        let pack = self.pack(file)?;
        let (owned_file, owned_name) = (|| file.to_owned(), || name.to_owned());
        let entry = pack
            .catalog
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .ok_or_else(|| SourceError::MemberAbsent { file: owned_file(), name: owned_name() })?;
        let end = entry
            .offset
            .checked_add(entry.length)
            .ok_or_else(|| SourceError::MemberSpanOverflow { file: owned_file(), name: owned_name() })?;
        pack.bytes.get(entry.offset..end).ok_or_else(|| SourceError::MemberTruncated {
            file: owned_file(),
            name: owned_name(),
            offset: entry.offset,
        })
    }
    /// Finds a model member across the model packs, returning its pack, entry and bytes.
    pub fn model(&self, name: &str) -> Result<(&'static catalog::Pack, &'static catalog::Entry, &[u8]), SourceError> {
        let (pack, entry) = catalog::PACKS
            .iter()
            .filter(|pack| pack.file.starts_with("model/model"))
            .find_map(|pack| pack.entries.iter().find(|entry| entry.name == name).map(|entry| (pack, entry)))
            .ok_or_else(|| SourceError::UnknownModel { name: name.to_owned() })?;
        Ok((pack, entry, self.member(pack.file, name)?))
    }
}

fn load_pack(directory: &Path, file: &str) -> Result<DecodedPack, SourceError> {
    let catalog = catalog::PACKS
        .iter()
        .find(|pack| pack.file == file)
        .ok_or_else(|| SourceError::UnknownPack { file: file.to_owned() })?;
    let path: PathBuf = directory.join(file);
    let io = |source| SourceError::Io { path: path.clone(), source };
    let file = std::fs::File::open(&path).map_err(io)?;
    let size = file.metadata().map_err(io)?.len();
    if size != catalog.encoded_bytes as u64 {
        return Err(SourceError::PackSize { file: path, expected: catalog.encoded_bytes, found: size });
    }
    let mut bytes = Vec::with_capacity(catalog.encoded_bytes);
    file.take(catalog.encoded_bytes as u64 + 1).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() != catalog.encoded_bytes {
        return Err(SourceError::PackChanged { path });
    }
    decode_pack(&mut bytes, catalog.key);
    Ok(DecodedPack { catalog, bytes })
}
