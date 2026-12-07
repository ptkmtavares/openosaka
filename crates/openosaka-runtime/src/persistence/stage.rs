//! Staged publication: an owned stage file, fully written and synced, then atomically renamed and the directory synced.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::ProfileStore;
use super::error::{Publication, StoreError, io_err};
use super::fault::{Checkpoint, point};
use super::layout::{STAGE_SUFFIX, STRAY_PREFIX, private_options};

/// How a staged file becomes visible under its final name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Publish {
    /// Rename over the entry that is there.
    ReplaceExisting,
    /// Rename to a name that must be free.
    CreateNew,
}

impl Publish {
    /// Replace when `exists`, else create.
    pub(super) const fn of(exists: bool) -> Self {
        if exists { Self::ReplaceExisting } else { Self::CreateNew }
    }
}

/// Atomically move a file without replacing an existing destination. Linux and Windows use their native no-replace
/// rename; a Linux filesystem without that flag, and every other platform, publish with [`hard_link_new`].
#[cfg(target_os = "linux")]
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::{CString, c_char};
    use std::os::unix::ffi::OsStrExt;

    unsafe extern "C" {
        fn renameat2(old_dir: i32, old: *const c_char, new_dir: i32, new: *const c_char, flags: u32) -> i32;
    }
    let old = CString::new(from.as_os_str().as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let new = CString::new(to.as_os_str().as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    const AT_FDCWD: i32 = -100;
    const RENAME_NOREPLACE: u32 = 1;
    // SAFETY: Both paths are live NUL-terminated C strings; AT_FDCWD selects the current directory.
    let result = unsafe { renameat2(AT_FDCWD, old.as_ptr(), AT_FDCWD, new.as_ptr(), RENAME_NOREPLACE) };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    // `renameat2` answers ENOSYS (old kernel) or EOPNOTSUPP (filesystem) for a missing flag, and EINVAL for a flag the
    // filesystem does not support; none of the three can come from the arguments, which are valid paths.
    if matches!(error.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput) {
        hard_link_new(from, to)
    } else {
        Err(error)
    }
}

#[cfg(windows)]
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(existing: *const u16, new: *const u16) -> i32;
    }
    let from = windows_long_path(from)?;
    let to = windows_long_path(to)?;
    // SAFETY: Both pointers refer to live, NUL-terminated UTF-16 paths.
    let result = unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) };
    if result != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Match std's Windows path handling: normalize relative paths first, then use a verbatim drive or UNC path.
#[cfg(windows)]
fn windows_long_path(path: &Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let original: Vec<u16> = path.as_os_str().encode_wide().collect();
    if original.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
    let nt: Vec<u16> = r"\??\".encode_utf16().collect();
    let mut path = if original.starts_with(&verbatim) || original.starts_with(&nt) {
        original
    } else {
        let absolute = std::path::absolute(path)?;
        let absolute: Vec<u16> = absolute.as_os_str().encode_wide().collect();
        let slash = u16::from(b'\\');
        let colon = u16::from(b':');
        let dot = u16::from(b'.');
        let (prefix, rest) = match absolute.as_slice() {
            [_, c, s, ..] if *c == colon && *s == slash => (r"\\?\", absolute.as_slice()),
            [a, b, d, s, rest @ ..] if *a == slash && *b == slash && *d == dot && *s == slash => (r"\\?\", rest),
            [a, b, rest @ ..] if *a == slash && *b == slash => (r"\\?\UNC\", rest),
            _ => ("", absolute.as_slice()),
        };
        prefix.encode_utf16().chain(rest.iter().copied()).collect()
    };
    path.push(0);
    Ok(path)
}

/// Publishes `from` as the free name `to` with a hard link, which never replaces, then unlinks `from`. A failed unlink
/// leaves the stage behind, which is harmless: it is never read.
#[cfg(not(windows))]
fn hard_link_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    let _ = fs::remove_file(from);
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    hard_link_new(from, to)
}

/// Syncs `dir` so a published name is durable (Unix); the checkpoint `SyncDir` faults it in tests.
pub(super) fn sync_dir(dir: &Path) -> io::Result<()> {
    point(Checkpoint::SyncDir)?;
    #[cfg(unix)]
    return fs::File::open(dir).and_then(|handle| handle.sync_all());
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

impl ProfileStore {
    pub(super) fn unique(&mut self, kind: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        self.sequence += 1;
        self.dir.join(format!("{STRAY_PREFIX}{}.{nanos}.{}{kind}", std::process::id(), self.sequence))
    }

    /// Owned create_new stage, fully written and synced; removed again on failure.
    pub(super) fn stage(&mut self, bytes: &[u8]) -> Result<PathBuf, StoreError> {
        let path = self.unique(STAGE_SUFFIX);
        let mut file = point(Checkpoint::CreateStage)
            .and_then(|()| private_options().write(true).create_new(true).open(&path))
            .map_err(|e| io_err(&path, Checkpoint::CreateStage.operation(), e, Publication::NotPublished))?;
        let result = point(Checkpoint::WriteStage)
            .and_then(|()| file.write_all(bytes))
            .map_err(|e| (Checkpoint::WriteStage, e))
            .and_then(|()| {
                point(Checkpoint::SyncStage).and_then(|()| file.sync_all()).map_err(|e| (Checkpoint::SyncStage, e))
            });
        drop(file);
        if let Err((checkpoint, e)) = result {
            let _ = fs::remove_file(&path); // our own unique stage; nothing else is touched
            return Err(io_err(&path, checkpoint.operation(), e, Publication::NotPublished));
        }
        let _ = point(Checkpoint::StageSynced); // checkpoint only (aborts in interruption tests)
        Ok(path)
    }

    /// Makes `stage` visible as `dest` the way `mode` says, then syncs the directory.
    pub(super) fn publish(&self, stage: &Path, dest: &Path, mode: Publish) -> Result<(), StoreError> {
        match mode {
            Publish::ReplaceExisting => {
                if let Err(e) = fs::rename(stage, dest) {
                    if cfg!(windows) {
                        // Windows `rename` can fail midway (for instance when another process has the target open):
                        // the namespace state is not inferred and the stage is left in place.
                        return Err(io_err(dest, "replace", e, Publication::StateUnverified));
                    }
                    let _ = fs::remove_file(stage);
                    return Err(io_err(dest, "replace", e, Publication::NotPublished));
                }
            }
            Publish::CreateNew => {
                if let Err(e) = rename_new(stage, dest) {
                    let _ = fs::remove_file(stage);
                    return Err(io_err(dest, "publish", e, Publication::NotPublished));
                }
            }
        }
        sync_dir(&self.dir).map_err(|e| io_err(&self.dir, "sync directory", e, Publication::PublishedUncertain))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;
    #[cfg(windows)]
    use std::ffi::OsString;
    #[cfg(windows)]
    use std::os::windows::ffi::OsStringExt;

    #[cfg(windows)]
    fn rendered(path: &str) -> OsString {
        let wide = windows_long_path(Path::new(path)).unwrap();
        OsString::from_wide(&wide[..wide.len() - 1])
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_preserve_verbatim_and_normalize_drive_unc_and_relative_paths() {
        for (input, expected) in [
            (r"C:\one\..\two", r"\\?\C:\two"),
            (r"\\server\share\one\..\two", r"\\?\UNC\server\share\two"),
            (r"\\?\C:\one\..\two", r"\\?\C:\one\..\two"),
            (r"\\?\UNC\server\share\file", r"\\?\UNC\server\share\file"),
        ] {
            assert_eq!(rendered(input), OsString::from(expected), "{input}");
        }
        let relative = Path::new("folder").join("..").join("file");
        let absolute = std::path::absolute(&relative).unwrap();
        assert_eq!(windows_long_path(&relative).unwrap(), windows_long_path(&absolute).unwrap());
        assert!(windows_long_path(Path::new("bad\0path")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn long_paths_publish_without_replacing_existing_files() {
        let scratch = Scratch::new("long-path-publication");
        let mut dir = scratch.dir();
        for _ in 0..4 {
            dir.push("a".repeat(80));
        }
        fs::create_dir_all(&dir).unwrap();
        let stage = dir.join("stage");
        let target = dir.join("target");
        fs::write(&stage, b"first").unwrap();
        rename_new(&stage, &target).unwrap();
        fs::write(&stage, b"second").unwrap();
        assert_eq!(rename_new(&stage, &target).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(target).unwrap(), b"first");
        assert_eq!(fs::read(stage).unwrap(), b"second");
    }

    #[cfg(unix)]
    #[test]
    fn the_hard_link_publication_never_replaces_and_consumes_the_stage() {
        let scratch = Scratch::new("hard-link-publication");
        let (stage, target) = (scratch.join("stage"), scratch.join("target"));
        fs::write(&stage, b"first").unwrap();
        hard_link_new(&stage, &target).unwrap();
        assert!(!stage.exists(), "the published stage is unlinked");
        fs::write(&stage, b"second").unwrap();
        assert_eq!(hard_link_new(&stage, &target).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!((fs::read(&target).unwrap(), fs::read(&stage).unwrap()), (b"first".to_vec(), b"second".to_vec()));
    }
}
