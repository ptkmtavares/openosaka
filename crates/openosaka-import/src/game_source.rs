//! Where the original game is read from: its folder, or a `.zip` of it. Only the importer reads the original game.
//! A zip is read member by member in memory and never extracted, so no member name reaches the file system.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::{ImportError, Result};

/// The file that tells the game's folder from any other: the original's executable, which the importer also reads for
/// the cursors and the startup bitmap. Source: `import_game` reads `tsu_han.exe` from the game root.
const MARKER: &str = "tsu_han.exe";
/// Largest member read from the game, in bytes (our choice: 256 MiB; the largest original file is a 22 MiB sound pack).
const MAX_MEMBER_BYTES: u64 = 256 << 20;
/// Most entries a game zip may hold (our choice: the original has a dozen files; this bounds the member index).
const MAX_ENTRIES: usize = 100_000;

/// The original game: a folder, or a `.zip` that holds one. The root is where `tsu_han.exe` is, either directly in
/// the supplied folder or zip, or in one immediate subfolder. The shallowest root wins; ties go by name. Names in a
/// zip match and sort without regard to ASCII case; in a folder, matching and sorting follow the file system and paths.
#[derive(Debug)]
pub struct GameSource {
    /// What the user gave: the folder, or the `.zip` file.
    path: PathBuf,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Folder(PathBuf),
    /// `members` maps the lower-cased `/`-separated path under the root to the entry name in the archive: the games
    /// come from Windows, where the case of a name is not meaningful.
    Zip {
        members: HashMap<String, String>,
    },
}

impl GameSource {
    /// Opens the folder or `.zip` at `path`; [`ImportError::NotTheGame`] when it holds no `tsu_han.exe`.
    pub fn open(path: &Path) -> Result<Self> {
        let meta = std::fs::metadata(path).map_err(|error| io_at(path, &error))?;
        let kind = if meta.is_dir() { Self::open_folder(path)? } else { Self::open_zip(path)? };
        Ok(Self { path: path.to_path_buf(), kind })
    }

    /// What was opened: the folder or the `.zip` file given to [`GameSource::open`], not the root inside it.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn open_folder(path: &Path) -> Result<Kind> {
        if path.join(MARKER).is_file() {
            return Ok(Kind::Folder(path.to_path_buf()));
        }
        let mut children = Vec::new();
        for entry in std::fs::read_dir(path).map_err(|error| io_at(path, &error))? {
            let entry = entry.map_err(|error| io_at(path, &error))?;
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && entry.path().join(MARKER).is_file() {
                children.push(entry.path());
            }
        }
        children.sort();
        match children.into_iter().next() {
            Some(root) => Ok(Kind::Folder(root)),
            None => Err(ImportError::NotTheGame(path.to_path_buf())),
        }
    }

    fn open_zip(path: &Path) -> Result<Kind> {
        let archive = open_archive(path)?;
        if archive.len() > MAX_ENTRIES {
            return Err(ImportError::Format(format!(
                "{}: {} entries exceed the limit of {MAX_ENTRIES}",
                path.display(),
                archive.len()
            )));
        }
        // (lower-cased path, entry name) of every file, `/`-separated.
        let files: Vec<(String, String)> = archive
            .file_names()
            .filter_map(|name| name.ok())
            .filter(|name| !name.ends_with('/'))
            .map(|name| (name.replace('\\', "/").to_ascii_lowercase(), name.into_owned()))
            .collect();
        // Search the same depths as folders; the shallowest root wins, then the first by name.
        let root = files
            .iter()
            .filter_map(|(key, _)| key.strip_suffix(MARKER).filter(|prefix| prefix.is_empty() || prefix.ends_with('/')))
            .filter(|prefix| prefix.matches('/').count() <= 1)
            .min_by(|a, b| a.matches('/').count().cmp(&b.matches('/').count()).then_with(|| a.cmp(b)))
            .ok_or_else(|| ImportError::NotTheGame(path.to_path_buf()))?
            .to_owned();
        let mut members = HashMap::new();
        for (key, name) in &files {
            if let Some(rel) = key.strip_prefix(root.as_str()) {
                members.entry(rel.to_owned()).or_insert_with(|| name.clone());
            }
        }
        Ok(Kind::Zip { members })
    }

    /// Whether the game has the member `rel` (`/`-separated, relative to the game root), without reading it. A member that
    /// exists but cannot be read counts: [`GameSource::read`] reports it.
    pub fn contains(&self, rel: &str) -> bool {
        match &self.kind {
            Kind::Folder(root) => root.join(rel).exists(),
            Kind::Zip { members } => members.contains_key(&rel.to_ascii_lowercase()),
        }
    }

    /// The whole member `rel` (`/`-separated, relative to the game root); an error when it is missing.
    pub fn read(&self, rel: &str) -> Result<Vec<u8>> {
        self.read_optional(rel, MAX_MEMBER_BYTES)?.ok_or_else(|| {
            ImportError::Io(io::Error::new(io::ErrorKind::NotFound, format!("{rel}: not found in the original game")))
        })
    }

    /// The member `rel`, or `None` when the game has none; a member over `max` bytes is refused without reading past it.
    pub fn read_optional(&self, rel: &str, max: u64) -> Result<Option<Vec<u8>>> {
        match &self.kind {
            Kind::Folder(root) => match openosaka_core::fs::read_bounded(&root.join(rel), max) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Err(oversize(rel, max)),
                Err(error) => Err(io_at(Path::new(rel), &error)),
            },
            Kind::Zip { members } => {
                let path = &self.path;
                let Some(name) = members.get(&rel.to_ascii_lowercase()) else { return Ok(None) };
                let mut archive = open_archive(path)?;
                let entry = archive
                    .by_name(name)
                    .map_err(|error| ImportError::Format(format!("{}: `{rel}`: {error}", path.display())))?;
                let declared = entry.size();
                if declared > max {
                    return Err(oversize(rel, max));
                }
                let mut bytes = Vec::new();
                entry
                    .take(declared.saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map_err(|error| ImportError::Format(format!("{}: `{rel}`: {error}", path.display())))?;
                if bytes.len() as u64 != declared {
                    return Err(ImportError::Format(format!(
                        "{}: `{rel}` is not {declared} bytes long as its entry says",
                        path.display()
                    )));
                }
                Ok(Some(bytes))
            }
        }
    }
}

fn open_archive(path: &Path) -> Result<ZipArchive<File>> {
    let file = File::open(path).map_err(|error| io_at(path, &error))?;
    ZipArchive::new(file)
        .map_err(|error| ImportError::Format(format!("{}: not a folder or a readable .zip: {error}", path.display())))
}

fn io_at(path: &Path, error: &io::Error) -> ImportError {
    ImportError::Io(io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

fn oversize(rel: &str, max: u64) -> ImportError {
    ImportError::Format(format!("{rel}: exceeds the {max}-byte limit"))
}
