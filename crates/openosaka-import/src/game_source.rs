//! Where the original game is read from: its folder. Only the importer reads the original game.

use std::io;
use std::path::{Path, PathBuf};

use crate::{ImportError, Result};

/// The executable identifies the game root and supplies the imported cursors and startup bitmap.
const MARKER: &str = "tsu_han.exe";
/// Largest member read from the game, in bytes (our choice: 256 MiB; the largest original file is a 22 MiB sound pack).
const MAX_MEMBER_BYTES: u64 = 256 << 20;

/// The original game: a folder. The root is where `tsu_han.exe` is: the folder itself, else the first by name of its
/// immediate subfolders that holds it. The tree is not traversed.
#[derive(Debug)]
pub struct GameSource {
    /// What the user gave.
    path: PathBuf,
    /// The folder that holds `tsu_han.exe`.
    root: PathBuf,
}

impl GameSource {
    /// Opens the folder at `path`; [`ImportError::NotTheGame`] when it is no folder or holds no `tsu_han.exe`.
    pub fn open(path: &Path) -> Result<Self> {
        let meta = std::fs::metadata(path).map_err(|error| io_at(path, &error))?;
        if !meta.is_dir() {
            return Err(ImportError::NotTheGame(path.to_path_buf()));
        }
        Ok(Self { path: path.to_path_buf(), root: Self::find_root(path)? })
    }

    /// What was opened: the folder given to [`GameSource::open`], not the root inside it.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn find_root(path: &Path) -> Result<PathBuf> {
        if path.join(MARKER).is_file() {
            return Ok(path.to_path_buf());
        }
        let mut children = Vec::new();
        for entry in std::fs::read_dir(path).map_err(|error| io_at(path, &error))? {
            let entry = entry.map_err(|error| io_at(path, &error))?;
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && entry.path().join(MARKER).is_file() {
                children.push(entry.path());
            }
        }
        children.into_iter().min().ok_or_else(|| ImportError::NotTheGame(path.to_path_buf()))
    }

    /// Whether the game has the member `rel` (`/`-separated, relative to the game root), without reading it. A member that
    /// exists but cannot be read counts: [`GameSource::read`] reports it.
    pub fn contains(&self, rel: &str) -> bool {
        self.root.join(rel).exists()
    }

    /// The whole member `rel` (`/`-separated, relative to the game root); an error when it is missing.
    pub fn read(&self, rel: &str) -> Result<Vec<u8>> {
        self.read_optional(rel, MAX_MEMBER_BYTES)?.ok_or_else(|| {
            ImportError::Io(io::Error::new(io::ErrorKind::NotFound, format!("{rel}: not found in the original game")))
        })
    }

    /// The member `rel`, or `None` when the game has none; a member over `max` bytes is refused without reading past it.
    pub fn read_optional(&self, rel: &str, max: u64) -> Result<Option<Vec<u8>>> {
        let path = self.root.join(rel);
        match openosaka_core::fs::read_bounded(&path, max) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Err(oversize(rel, max)),
            Err(error) => Err(io_at(&path, &error)),
        }
    }
}

fn io_at(path: &Path, error: &io::Error) -> ImportError {
    ImportError::Io(io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

fn oversize(rel: &str, max: u64) -> ImportError {
    ImportError::Format(format!("{rel}: exceeds the {max}-byte limit"))
}
