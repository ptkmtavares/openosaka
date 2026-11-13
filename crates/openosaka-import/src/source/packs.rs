use super::catalog;
use openosaka_core::CoreError;
use openosaka_formats::decode_pack;
use std::io::Read;
use std::path::{Path, PathBuf};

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
    pub fn from_encoded(file: &str, mut encoded: Vec<u8>) -> Result<Self, CoreError> {
        let catalog = catalog::PACKS
            .iter()
            .find(|pack| pack.file == file)
            .ok_or_else(|| CoreError(format!("unknown original pack {file}")))?;
        if encoded.len() != catalog.encoded_bytes {
            return Err(CoreError(format!(
                "{file}: expected {} catalog bytes, found {}",
                catalog.encoded_bytes,
                encoded.len()
            )));
        }
        decode_pack(&mut encoded, catalog.key);
        Ok(Self { catalog, bytes: encoded })
    }
}
impl SourcePacks {
    /// Reads only requested verified packs and decodes their existing storage.
    pub fn load(directory: &Path, files: &[&str]) -> Result<Self, CoreError> {
        let mut unique: Vec<&str> = Vec::with_capacity(files.len());
        for &file in files {
            if !unique.contains(&file) {
                unique.push(file);
            }
        }
        // One thread per pack (a handful); results are joined in request order so the first error reported
        // is the same one a sequential load would have hit.
        let results: Vec<Result<DecodedPack, CoreError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = unique.iter().map(|&file| scope.spawn(move || load_pack(directory, file))).collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });
        Ok(Self { packs: results.into_iter().collect::<Result<_, _>>()? })
    }
    /// Finds a loaded pack by its file name.
    pub fn pack(&self, file: &str) -> Result<&DecodedPack, CoreError> {
        self.packs
            .iter()
            .find(|pack| pack.catalog.file == file)
            .ok_or_else(|| CoreError(format!("required pack not loaded: {file}")))
    }
    /// Returns the decoded bytes of one named member of a loaded pack.
    pub fn member(&self, file: &str, name: &str) -> Result<&[u8], CoreError> {
        let pack = self.pack(file)?;
        let entry = pack
            .catalog
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .ok_or_else(|| CoreError(format!("{file}: required source member {name} absent")))?;
        let end = entry
            .offset
            .checked_add(entry.length)
            .ok_or_else(|| CoreError(format!("{file}/{name}: overflowing member span")))?;
        pack.bytes
            .get(entry.offset..end)
            .ok_or_else(|| CoreError(format!("{file}/{name}: truncated catalog span at +0x{:x}", entry.offset)))
    }
    /// Finds a model member across the model packs, returning its pack, entry and bytes.
    pub fn model(&self, name: &str) -> Result<(&'static catalog::Pack, &'static catalog::Entry, &[u8]), CoreError> {
        let (pack, entry) = catalog::PACKS
            .iter()
            .filter(|pack| pack.file.starts_with("model/model"))
            .find_map(|pack| pack.entries.iter().find(|entry| entry.name == name).map(|entry| (pack, entry)))
            .ok_or_else(|| CoreError(format!("unknown source model {name}")))?;
        Ok((pack, entry, self.member(pack.file, name)?))
    }
}

fn load_pack(directory: &Path, file: &str) -> Result<DecodedPack, CoreError> {
    let catalog = catalog::PACKS
        .iter()
        .find(|pack| pack.file == file)
        .ok_or_else(|| CoreError(format!("unknown original pack {file}")))?;
    let path: PathBuf = directory.join(file);
    let file = std::fs::File::open(&path).map_err(|error| CoreError(format!("{}: {error}", path.display())))?;
    let size = file.metadata().map_err(|error| CoreError(format!("{}: {error}", path.display())))?.len();
    if size != catalog.encoded_bytes as u64 {
        return Err(CoreError(format!(
            "{}: expected {} catalog bytes, found {size}",
            path.display(),
            catalog.encoded_bytes
        )));
    }
    let mut bytes = Vec::with_capacity(catalog.encoded_bytes);
    file.take(catalog.encoded_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| CoreError(format!("{}: {error}", path.display())))?;
    if bytes.len() != catalog.encoded_bytes {
        return Err(CoreError(format!("{}: source length changed during bounded read", path.display())));
    }
    decode_pack(&mut bytes, catalog.key);
    Ok(DecodedPack { catalog, bytes })
}
