//! `mod add`: a folder or `.zip` becomes `mods/<id>` / `mods/<id>.zip`, is converted by [`super::build`] and listed in
//! `order.txt`. Also the one place a mod source is read: [`ModSource`] enforces the trust boundary (names, links,
//! sizes, entry count, decompression ratio) before any byte of a mod is used.

use super::build::{self, BuildReport};
use super::{order, reject, transaction};
use crate::Result;
use openosaka_content::mods::ModManifest;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::{CompressionMethod, ZipArchive};

/// Bounds on untrusted mod sources.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// Largest file, extracted, in bytes.
    pub max_file: u64,
    /// Largest mod, extracted, in bytes.
    pub max_total: u64,
    /// Most entries (files and folders) in one mod.
    pub max_entries: usize,
    /// Largest `extracted / compressed` ratio of one zip entry.
    pub max_ratio: u64,
}

/// Largest extracted file, in bytes (256 MiB; our choice, bounding zip-bomb expansion of untrusted archives).
const MAX_FILE_BYTES: u64 = 256 << 20;
/// Largest extracted mod, in bytes (1 GiB; our choice).
const MAX_TOTAL_BYTES: u64 = 1 << 30;
/// Most files and folders in one mod (our choice).
const MAX_ENTRIES: usize = 20_000;
/// Largest extracted / compressed size ratio of one zip entry (our choice).
const MAX_RATIO: u64 = 200;

pub(super) const LIMITS: Limits =
    Limits { max_file: MAX_FILE_BYTES, max_total: MAX_TOTAL_BYTES, max_entries: MAX_ENTRIES, max_ratio: MAX_RATIO };

/// `mod.toml` is read whole; a real one is a few lines.
const MANIFEST_MAX: u64 = 64 << 10;

use openosaka_content::MANIFEST_FILE;

enum Kind {
    Folder(PathBuf),
    Zip { archive: ZipArchive<File>, index: HashMap<String, usize>, path: PathBuf },
}

/// A validated mod source: a folder or a `.zip` and the regular files in it (`/`-separated, sorted).
pub(super) struct ModSource {
    kind: Kind,
    files: Vec<String>,
    limits: Limits,
}

/// Why `rel` cannot be an entry name of a mod, if so. Rejects what can escape the mod folder or differ between
/// platforms: absolute paths, `..`, `.`, empty components, `\`, `:` (drive letters) and control characters.
fn bad_name(rel: &str) -> Option<&'static str> {
    if rel.is_empty() {
        return Some("empty name");
    }
    if rel.chars().any(char::is_control) {
        return Some("control character in name");
    }
    if rel.contains('\\') {
        return Some("`\\` in name");
    }
    if rel.starts_with('/') {
        return Some("absolute path");
    }
    if rel.contains(':') {
        return Some("`:` in name (Windows drive path)");
    }
    rel.split('/').find_map(|part| match part {
        "" => Some("empty path component"),
        "." => Some("`.` path component"),
        ".." => Some("`..` path component (zip-slip)"),
        _ => None,
    })
}

fn check_name(rel: &str, shown: &str) -> Result<()> {
    match bad_name(rel) {
        Some(why) => Err(reject(format!("{shown}: rejected name: {why}"))),
        None => Ok(()),
    }
}

const S_IFMT: u32 = 0o170_000;
const S_IFREG: u32 = 0o100_000;
const S_IFDIR: u32 = 0o040_000;
const S_IFLNK: u32 = 0o120_000;

impl ModSource {
    /// Validates a mod source without extracting anything: a folder (no links or special files) or a `.zip`.
    pub(super) fn open(path: &Path, limits: Limits) -> Result<Self> {
        let shown = path.display();
        let meta = std::fs::metadata(path).map_err(|e| reject(format!("{shown}: {e}")))?;
        let source = if meta.is_dir() {
            Self::open_folder(path, limits)?
        } else if meta.is_file() && path.extension().is_some_and(|ext| ext == "zip") {
            Self::open_zip(path, limits)?
        } else {
            return Err(reject(format!("{shown}: mod source must be a folder or a .zip file")));
        };
        if !source.files.iter().any(|f| f == MANIFEST_FILE) {
            return Err(reject(format!("{shown}: `{MANIFEST_FILE}` not found at the mod root")));
        }
        Ok(source)
    }

    fn open_folder(root: &Path, limits: Limits) -> Result<Self> {
        let mut files = Vec::new();
        let (mut entries, mut total) = (0usize, 0u64);
        let mut pending = vec![(root.to_path_buf(), String::new())];
        while let Some((dir, prefix)) = pending.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|name| reject(format!("{}: file name {name:?} is not UTF-8", dir.display())))?;
                let rel = format!("{prefix}{name}");
                check_name(&rel, &rel)?;
                entries += 1;
                if entries > limits.max_entries {
                    return Err(reject(format!("mod contains more than {} entries", limits.max_entries)));
                }
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push((entry.path(), format!("{rel}/")));
                } else if kind.is_file() {
                    let size = entry.metadata()?.len();
                    if size > limits.max_file {
                        return Err(reject(format!(
                            "{rel}: {size} bytes exceed the per-file limit of {}",
                            limits.max_file
                        )));
                    }
                    total += size;
                    if total > limits.max_total {
                        return Err(reject(format!("mod exceeds the total limit of {} bytes", limits.max_total)));
                    }
                    files.push(rel);
                } else {
                    return Err(reject(format!("{rel}: symbolic links and special files are not supported")));
                }
            }
        }
        files.sort();
        Ok(Self { kind: Kind::Folder(root.to_path_buf()), files, limits })
    }

    fn open_zip(path: &Path, limits: Limits) -> Result<Self> {
        let shown = path.display();
        let mut archive =
            ZipArchive::new(File::open(path)?).map_err(|e| reject(format!("{shown}: invalid zip: {e}")))?;
        if archive.len() > limits.max_entries {
            return Err(reject(format!(
                "{shown}: {} entries exceed the limit of {}",
                archive.len(),
                limits.max_entries
            )));
        }
        // The zip reader folds repeated names into one entry; an archive that repeats a name is hiding something.
        if archive.has_duplicate_names() {
            return Err(reject(format!("{shown}: duplicate entries (the same name appears more than once)")));
        }
        let mut seen: HashMap<String, String> = HashMap::new();
        let mut index = HashMap::new();
        let mut files = Vec::new();
        let mut total = 0u64;
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).map_err(|e| reject(format!("{shown}: entry {i}: {e}")))?;
            let raw = std::str::from_utf8(entry.name_raw())
                .map_err(|_| reject(format!("{shown}: entry {i}: name is not UTF-8")))?;
            let (name, named_dir) = match raw.strip_suffix('/') {
                Some(name) => (name, true),
                None => (raw, false),
            };
            check_name(name, &format!("{shown}: `{raw}`"))?;
            let here = format!("{shown}: `{raw}`");
            let mode_kind = entry.unix_mode().map(|mode| mode & S_IFMT).filter(|kind| *kind != 0);
            match mode_kind {
                None | Some(S_IFREG) | Some(S_IFDIR) => {}
                Some(S_IFLNK) => return Err(reject(format!("{here}: symbolic link is not supported"))),
                Some(_) => return Err(reject(format!("{here}: special file is not supported"))),
            }
            if entry.encrypted() {
                return Err(reject(format!("{here}: encrypted entries are not supported")));
            }
            if let Some(other) = seen.insert(name.to_ascii_lowercase(), name.to_owned()) {
                return Err(reject(format!("{shown}: duplicate entries `{other}` and `{name}` (case also matters)")));
            }
            if named_dir || mode_kind == Some(S_IFDIR) {
                continue;
            }
            if !matches!(entry.compression(), CompressionMethod::Stored | CompressionMethod::Deflated) {
                return Err(reject(format!(
                    "{here}: compression method {} is not supported (use deflate)",
                    entry.compression()
                )));
            }
            let size = entry.size();
            if size > limits.max_file {
                return Err(reject(format!("{here}: {size} bytes exceed the per-file limit of {}", limits.max_file)));
            }
            total += size;
            if total > limits.max_total {
                return Err(reject(format!("{shown}: mod exceeds the total limit of {} bytes", limits.max_total)));
            }
            if size > entry.compressed_size().max(1).saturating_mul(limits.max_ratio) {
                return Err(reject(format!(
                    "{here}: decompression ratio exceeds {}:1 ({} -> {size} bytes), possible zip bomb",
                    limits.max_ratio,
                    entry.compressed_size()
                )));
            }
            index.insert(name.to_owned(), i);
            files.push(name.to_owned());
        }
        files.sort();
        Ok(Self { kind: Kind::Zip { archive, index, path: path.to_path_buf() }, files, limits })
    }

    /// Regular files of the mod, `/`-separated and sorted.
    pub(super) fn files(&self) -> &[String] {
        &self.files
    }

    pub(super) fn is_zip(&self) -> bool {
        matches!(self.kind, Kind::Zip { .. })
    }

    /// The folder or `.zip` this source was opened from.
    pub(super) fn path(&self) -> &Path {
        match &self.kind {
            Kind::Folder(path) | Kind::Zip { path, .. } => path,
        }
    }

    /// The bytes of one file; its length is checked against the entry's declared size.
    pub(super) fn read(&mut self, rel: &str) -> Result<Vec<u8>> {
        self.read_bounded(rel, self.limits.max_file)
    }

    fn read_bounded(&mut self, rel: &str, max: u64) -> Result<Vec<u8>> {
        let max = max.min(self.limits.max_file);
        match &mut self.kind {
            Kind::Folder(root) => {
                let path = root.join(rel);
                let mut bytes = Vec::new();
                File::open(&path)?.take(max + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > max {
                    return Err(reject(format!("{rel}: exceeds the per-file limit of {max} bytes")));
                }
                Ok(bytes)
            }
            Kind::Zip { archive, index, path } => {
                let &i =
                    index.get(rel).ok_or_else(|| reject(format!("{}: `{rel}` not found in zip", path.display())))?;
                let mut entry = archive.by_index(i).map_err(|e| reject(format!("{}: `{rel}`: {e}", path.display())))?;
                let declared = entry.size();
                if declared > max {
                    return Err(reject(format!("{rel}: exceeds the per-file limit of {max} bytes")));
                }
                let mut bytes = Vec::new();
                (&mut entry)
                    .take(declared + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| reject(format!("{}: `{rel}`: {e}", path.display())))?;
                if bytes.len() as u64 != declared {
                    return Err(reject(format!(
                        "{}: `{rel}`: actual size differs from declared size ({declared} bytes); file is corrupt or a zip bomb",
                        path.display()
                    )));
                }
                Ok(bytes)
            }
        }
    }

    /// `mod.toml`, parsed, together with its bytes (the built layer keeps a verbatim copy).
    pub(super) fn manifest(&mut self) -> Result<(ModManifest, Vec<u8>)> {
        let bytes = self.read_bounded(MANIFEST_FILE, MANIFEST_MAX)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| reject(format!("{MANIFEST_FILE}: not UTF-8")))?;
        Ok((ModManifest::parse(text).map_err(|e| reject(e.to_string()))?, bytes))
    }

    /// Copies a folder source file by file into `dest` (made if needed).
    fn copy_folder_to(&self, dest: &Path) -> Result<()> {
        let Kind::Folder(root) = &self.kind else {
            return Err(reject("internal: copy_folder_to called for a zip"));
        };
        for rel in &self.files {
            let target = dest.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(root.join(rel), target)?;
        }
        std::fs::create_dir_all(dest)?;
        Ok(())
    }
}

/// The folder of the mods directory that records, one file per mod, the path `mod add` or `mod update` read it from.
const ORIGINS_DIR: &str = ".origins";

/// Records where mod `id` was installed from. The record only feeds `mod list`, so failing to write it is a warning.
fn record_origin(mods: &Path, id: &str, source: &Path, warnings: &mut Vec<String>) {
    let write = || -> Result<()> {
        let path = std::path::absolute(source)?;
        let text = path.to_str().ok_or_else(|| reject(format!("{}: not UTF-8", path.display())))?;
        let dir = mods.join(ORIGINS_DIR);
        transaction::directory(&dir)?;
        transaction::check_file(&dir.join(id))?;
        std::fs::write(dir.join(id), text)?;
        Ok(())
    };
    if let Err(error) = write() {
        warnings.push(format!("mod `{id}`: could not record where it was installed from: {error}"));
    }
}

/// The path mod `id` was installed from, when what is there now is not what `installed` holds. `None` without a record
/// or once the path is gone.
pub(super) fn changed_origin(mods: &Path, id: &str, installed: &Path) -> Result<Option<PathBuf>> {
    let origin = match std::fs::read_to_string(mods.join(ORIGINS_DIR).join(id)) {
        Ok(text) => PathBuf::from(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !origin.try_exists()? {
        return Ok(None);
    }
    let mut theirs = ModSource::open(&origin, LIMITS)?;
    let mut ours = ModSource::open(installed, LIMITS)?;
    if theirs.files != ours.files {
        return Ok(Some(origin));
    }
    for rel in ours.files.clone() {
        if theirs.read(&rel)? != ours.read(&rel)? {
            return Ok(Some(origin));
        }
    }
    Ok(None)
}

/// What `mod add` did.
#[derive(Debug)]
pub struct AddReport {
    /// The mod's manifest as read from `mod.toml`.
    pub manifest: ModManifest,
    /// `mods/<id>` or `mods/<id>.zip`.
    pub installed: PathBuf,
    /// Whether a line was appended to `order.txt` (false: the id was already listed).
    pub order_added: bool,
    /// Result of building the mod's layer.
    pub build: BuildReport,
}

/// Result of replacing an installed source.
#[derive(Debug)]
pub struct UpdateReport {
    /// Newly installed source and build.
    pub install: AddReport,
    /// Recoverable previous source.
    pub previous_source: PathBuf,
}

/// Result of removing an installed source.
#[derive(Debug)]
pub struct RemovalReport {
    /// Removed identifier.
    pub id: String,
    /// Recoverable previous source.
    pub previous_source: PathBuf,
}

fn stage_source(original: &ModSource, source: &Path, stage: &Path) -> Result<PathBuf> {
    let path = stage.join(if original.is_zip() { "source.zip" } else { "source" });
    if original.is_zip() {
        std::fs::copy(source, &path)?;
    } else {
        original.copy_folder_to(&path)?;
    }
    Ok(path)
}

fn destination(mods: &Path, id: &str, zip: bool) -> PathBuf {
    mods.join(if zip { format!("{id}.zip") } else { id.to_owned() })
}

fn rollback(
    moves: &[(PathBuf, PathBuf)],
    error: crate::ImportError,
    recovery: &Path,
    stage: &Path,
) -> (crate::ImportError, bool) {
    let mut failures = Vec::new();
    for (from, to) in moves.iter().rev() {
        if let Err(e) = std::fs::rename(to, from) {
            failures.push(format!("{} -> {}: {e}", to.display(), from.display()));
        }
    }
    if failures.is_empty() {
        (error, true)
    } else {
        (
            reject(format!(
                "{error}; rollback failed: {}; recovery {}; staging {}",
                failures.join(", "),
                recovery.display(),
                stage.display()
            )),
            false,
        )
    }
}

fn moved(moves: &mut Vec<(PathBuf, PathBuf)>, from: &Path, to: &Path) -> Result<()> {
    std::fs::rename(from, to)?;
    moves.push((from.to_owned(), to.to_owned()));
    Ok(())
}

/// The id of the mod `source` (an archive or a folder) holds: the mod [`update`] replaces with it.
pub fn archive_id(source: &Path) -> Result<String> {
    let mut source = ModSource::open(source, LIMITS)?;
    Ok(source.manifest()?.0.id)
}

/// Installs a new source and builds it before publishing it as the last enabled mod.
pub fn add(content_dir: &Path, mods_dir: &Path, source: &Path) -> Result<AddReport> {
    let _lock = transaction::lock(mods_dir)?;
    let mut original = ModSource::open(source, LIMITS)?;
    let (manifest, _) = original.manifest()?;
    let id = &manifest.id;
    let installed = destination(mods_dir, id, original.is_zip());
    for path in [destination(mods_dir, id, false), destination(mods_dir, id, true)] {
        if path.symlink_metadata().is_ok() {
            return Err(reject(format!("mod `{id}` already exists at {}", path.display())));
        }
    }
    let built = transaction::check_built(mods_dir, id, true)?;
    if built.symlink_metadata().is_ok() {
        return Err(reject(format!("orphan built layer {}; move it aside before installing", built.display())));
    }
    order::read(mods_dir)?;
    let stage = transaction::allocate(mods_dir, ".transactions", id)?;
    let mut moves = Vec::new();
    let result = (|| {
        let staged_path = stage_source(&original, source, &stage)?;
        let mut staged = ModSource::open(&staged_path, LIMITS)?;
        if staged.manifest()?.0 != manifest {
            return Err(reject(format!("{}: mod changed during installation", source.display())));
        }
        let build = build::convert_to(content_dir, mods_dir, id, &mut staged, &stage.join("built"))
            .map_err(|error| build::in_mod(id, error))?;
        drop(staged);
        moved(&mut moves, &stage.join("built"), &built)?;
        moved(&mut moves, &staged_path, &installed)?;
        let order_added = order::append(mods_dir, id)?;
        Ok(AddReport { manifest: manifest.clone(), installed, order_added, build })
    })();
    match result {
        Ok(mut report) => {
            let _ = std::fs::remove_dir_all(&stage);
            record_origin(mods_dir, id, source, &mut report.build.warnings);
            Ok(report)
        }
        Err(e) => {
            let (error, restored) = rollback(&moves, e, &stage, &stage);
            if restored {
                let _ = std::fs::remove_dir_all(&stage);
            }
            Err(error)
        }
    }
}

/// Replaces an installed source while retaining its former source and layer for recovery.
pub fn update(content_dir: &Path, mods_dir: &Path, source: &Path) -> Result<UpdateReport> {
    let _lock = transaction::lock(mods_dir)?;
    let mut original = ModSource::open(source, LIMITS)?;
    let (manifest, _) = original.manifest()?;
    let id = &manifest.id;
    let previous = transaction::source(mods_dir, id)?;
    if std::fs::canonicalize(source)? == std::fs::canonicalize(&previous)? {
        return Err(reject(format!("source is already installed; use `openosaka mod build {id}`")));
    }
    let built = transaction::check_built(mods_dir, id, true)?;
    order::read(mods_dir)?;
    let stage = transaction::allocate(mods_dir, ".transactions", id)?;
    let staged_result = (|| {
        let path = stage_source(&original, source, &stage)?;
        let mut staged = ModSource::open(&path, LIMITS)?;
        if staged.manifest()?.0 != manifest {
            return Err(reject(format!("{}: mod changed during update", source.display())));
        }
        let build = build::convert_to(content_dir, mods_dir, id, &mut staged, &stage.join("built"))
            .map_err(|error| build::in_mod(id, error))?;
        Ok((path, build))
    })();
    let (staged_path, mut build) = match staged_result {
        Ok(result) => result,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(e);
        }
    };
    let recovery = match transaction::allocate(mods_dir, ".recovery", id) {
        Ok(path) => path,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(e);
        }
    };
    let previous_source = recovery.join(previous.file_name().ok_or_else(|| reject("installed source has no name"))?);
    let installed = destination(mods_dir, id, original.is_zip());
    let mut moves = Vec::new();
    let result = (|| {
        moved(&mut moves, &previous, &previous_source)?;
        if built.exists() {
            moved(&mut moves, &built, &recovery.join(openosaka_content::BUILT_DIR))?;
        }
        moved(&mut moves, &stage.join("built"), &built)?;
        moved(&mut moves, &staged_path, &installed)?;
        Ok(())
    })();
    if let Err(e) = result {
        let (error, restored) = rollback(&moves, e, &recovery, &stage);
        if restored {
            let _ = std::fs::remove_dir_all(&stage);
            let _ = std::fs::remove_dir_all(&recovery);
        }
        return Err(error);
    }
    let _ = std::fs::remove_dir_all(&stage);
    record_origin(mods_dir, id, source, &mut build.warnings);
    Ok(UpdateReport { install: AddReport { manifest, installed, order_added: false, build }, previous_source })
}

/// Removes an installed source while retaining it and its layer for recovery.
pub fn remove(mods_dir: &Path, id: &str) -> Result<RemovalReport> {
    let _lock = transaction::lock(mods_dir)?;
    let previous = transaction::source(mods_dir, id)?;
    let built = transaction::check_built(mods_dir, id, false)?;
    order::read(mods_dir)?;
    let recovery = transaction::allocate(mods_dir, ".recovery", id)?;
    let previous_source = recovery.join(previous.file_name().ok_or_else(|| reject("installed source has no name"))?);
    let mut moves = Vec::new();
    let result = (|| {
        moved(&mut moves, &previous, &previous_source)?;
        if built.exists() {
            moved(&mut moves, &built, &recovery.join(openosaka_content::BUILT_DIR))?;
        }
        order::prune(mods_dir, id)?;
        Ok(())
    })();
    if let Err(e) = result {
        let (error, restored) = rollback(&moves, e, &recovery, &recovery);
        if restored {
            let _ = std::fs::remove_dir_all(&recovery);
        }
        return Err(error);
    }
    // A record left behind would compare the next mod of this id with the wrong folder; nothing else reads it.
    let _ = std::fs::remove_file(mods_dir.join(ORIGINS_DIR).join(id));
    Ok(RemovalReport { id: id.to_owned(), previous_source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    const SMALL: Limits = Limits { max_file: 100, max_total: 150, max_entries: 5, max_ratio: 200 };

    fn folder(dir: &Path, files: &[(&str, usize)]) {
        std::fs::write(dir.join("mod.toml"), "x").expect("mod.toml");
        for (name, size) in files {
            std::fs::write(dir.join(name), vec![1u8; *size]).expect("file");
        }
    }

    fn open_error(path: &Path, limits: Limits) -> String {
        match ModSource::open(path, limits) {
            Ok(_) => panic!("expected a rejection"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn the_archive_id_is_the_mod_an_update_would_replace() {
        let scratch = Scratch::new("install-archive-id");
        let dir = scratch.join("hat");
        crate::modpack::init("hat", &dir).expect("a mod skeleton");
        assert_eq!(archive_id(&dir).expect("the manifest reads"), "hat");
        assert!(archive_id(&scratch.join("missing")).is_err());
    }

    #[test]
    fn folder_limits_are_per_file_per_mod_and_per_entry_count() {
        let dir = Scratch::new("install-folder");
        folder(&dir, &[("a.bin", 100), ("b.bin", 40)]);
        ModSource::open(&dir, SMALL).expect("100 bytes is the limit, 141 in total fits");
        folder(&dir, &[("a.bin", 101)]);
        assert!(open_error(&dir, SMALL).contains("per-file limit of 100"));
        folder(&dir, &[("a.bin", 100), ("b.bin", 100)]);
        assert!(open_error(&dir, SMALL).contains("total limit of 150 bytes"));
        folder(&dir, &[("a.bin", 1), ("b.bin", 1), ("c.bin", 1), ("d.bin", 1), ("e.bin", 1)]);
        assert!(open_error(&dir, SMALL).contains("more than 5 entries"));
    }

    #[test]
    fn zip_limits_are_per_file_per_mod_and_per_entry_count() {
        let dir = Scratch::new("install-zip");
        let write = |entries: &[(&str, usize)]| {
            let path = dir.join("m.zip");
            let mut zip = zip::ZipWriter::new(File::create(&path).expect("create"));
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zip.start_file("mod.toml", options).expect("entry");
            zip.write_all(b"x").expect("data");
            for (name, size) in entries {
                zip.start_file(*name, options).expect("entry");
                zip.write_all(&vec![1u8; *size]).expect("data");
            }
            zip.finish().expect("finish");
            path
        };
        ModSource::open(&write(&[("a.bin", 100), ("b.bin", 40)]), SMALL).expect("fits");
        assert!(open_error(&write(&[("a.bin", 101)]), SMALL).contains("per-file limit of 100"));
        assert!(open_error(&write(&[("a.bin", 100), ("b.bin", 100)]), SMALL).contains("total limit of 150 bytes"));
        assert!(
            open_error(&write(&[("a", 1), ("b", 1), ("c", 1), ("d", 1), ("e", 1)]), SMALL)
                .contains("entries exceed the limit of 5")
        );
    }

    #[test]
    fn zip_reads_return_the_entry_bytes_and_unknown_names_fail() {
        let dir = Scratch::new("install-reads");
        let path = dir.join("m.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).expect("create"));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("mod.toml", options).expect("entry");
        zip.write_all(b"x").expect("data");
        zip.finish().expect("finish");
        let mut source = ModSource::open(&path, LIMITS).expect("open");
        assert_eq!(source.read("mod.toml").expect("read"), b"x");
        assert!(source.read("missing.bin").is_err());
    }

    #[test]
    fn manifest_limit_applies_to_folder_and_zip_before_reading() {
        let dir = Scratch::new("manifest-limit");
        let data = vec![b'x'; MANIFEST_MAX as usize + 1];
        std::fs::write(dir.join("mod.toml"), &data).unwrap();
        let path = dir.join("m.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("mod.toml", SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
        zip.write_all(&data).unwrap();
        zip.finish().unwrap();
        for source in [&*dir, path.as_path()] {
            let mut source = ModSource::open(source, LIMITS).unwrap();
            assert!(source.manifest().unwrap_err().to_string().contains("65536"));
        }
    }

    #[test]
    fn direct_converters_refuse_oversized_files() {
        let dir = Scratch::new("converter-limit");
        for (name, convert) in [
            ("huge.wav", super::super::sound_in::convert_sound as fn(&str, &Path) -> Result<Vec<u8>>),
            ("huge.png", super::super::texture_in::convert_texture),
        ] {
            let path = dir.join(name);
            File::create(&path).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
            let error = convert("test", &path).unwrap_err().to_string();
            assert!(error.contains("268435456-byte limit"), "{name}: {error}");
        }
    }
}
