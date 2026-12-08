//! Bounded file reads and atomic replacement of complete files and directories.
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Reads through EOF, or refuses a file with more than `limit` bytes with `ErrorKind::FileTooLarge`.
/// One extra byte checks for overflow without trusting the file's reported size.
pub fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let reported = file.metadata().map_or(0, |metadata| metadata.len());
    let mut bytes = Vec::with_capacity(usize::try_from(reported.min(limit)).unwrap_or(0));
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, format!("exceeds the {limit}-byte limit")));
    }
    Ok(bytes)
}

/// Stage names handed out in this process, so concurrent replacements of one destination never share a stage.
static STAGES: AtomicU64 = AtomicU64::new(0);

/// What is known about the destination after a failed step of a staged replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The destination is as it was; an unpublished stage may remain.
    Untouched,
    /// The new content is in place; only a follow-up step (removing the stage) failed.
    Published,
    /// A Windows rename failed: neither published nor rolled back is claimed, and the stage is left in place.
    Unverified,
}

/// A failed step of [`stage_file`] or [`publish_stage`].
#[derive(Debug)]
pub struct StepError {
    /// The file the step worked on.
    pub path: PathBuf,
    /// The step that failed, e.g. `"write stage"`.
    pub operation: &'static str,
    /// The I/O error of the step.
    pub error: io::Error,
    /// What is known about the destination.
    pub outcome: Outcome,
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.operation, self.path.display(), self.error)
    }
}

impl std::error::Error for StepError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// Writes `bytes` to a new stage file next to `dest`, synced, and returns its path. With `replace` the stage takes the
/// permissions of the existing `dest` and stays private (Unix) until it has them. A stage that already exists, left by
/// a crashed process whose id was reused, fails the call and is never touched; a stage this call made is removed again
/// when a step fails.
pub fn stage_file(dest: &Path, bytes: &[u8], replace: bool) -> Result<PathBuf, StepError> {
    let failed = |path: &Path, operation, error| StepError {
        path: path.to_owned(),
        operation,
        error,
        outcome: Outcome::Untouched,
    };
    let name = dest.file_name().map_or_else(|| "file".into(), |name| name.to_string_lossy());
    let stage =
        dest.with_file_name(format!(".{name}.{}.{}.stage", std::process::id(), STAGES.fetch_add(1, Ordering::Relaxed)));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if replace {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(&stage).map_err(|error| failed(&stage, "create stage", error))?;
    let result = (|| {
        if replace {
            match fs::metadata(dest) {
                Ok(existing) => {
                    file.set_permissions(existing.permissions()).map_err(|e| ("set stage permissions", e))?
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(("inspect file to replace", error)),
            }
        }
        file.write_all(bytes).map_err(|e| ("write stage", e))?;
        file.sync_all().map_err(|e| ("sync stage", e))
    })();
    drop(file);
    match result {
        Ok(()) => Ok(stage),
        Err((operation, error)) => {
            let _ = fs::remove_file(&stage);
            Err(failed(&stage, operation, error))
        }
    }
}

/// Puts the stage of [`stage_file`] at `dest`. With `replace` it is renamed over whatever is there; otherwise it is hard
/// linked, which fails with `ErrorKind::AlreadyExists` instead of replacing a file that appeared meanwhile, and the
/// stage is unlinked. The stage is removed when the step fails, except after a failed Windows rename.
pub fn publish_stage(stage: &Path, dest: &Path, replace: bool) -> Result<(), StepError> {
    let failed =
        |path: &Path, operation, error, outcome| StepError { path: path.to_owned(), operation, error, outcome };
    if replace {
        return fs::rename(stage, dest).map_err(|error| {
            if cfg!(windows) {
                return failed(dest, "replace", error, Outcome::Unverified);
            }
            let _ = fs::remove_file(stage);
            failed(dest, "replace", error, Outcome::Untouched)
        });
    }
    if let Err(error) = fs::hard_link(stage, dest) {
        let _ = fs::remove_file(stage);
        return Err(failed(dest, "publish", error, Outcome::Untouched));
    }
    fs::remove_file(stage).map_err(|error| failed(stage, "remove stage", error, Outcome::Published))
}

/// Syncs the directory entry of a published name where the platform allows it (Unix); an empty `dir` is the current
/// directory.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return File::open(if dir.as_os_str().is_empty() { Path::new(".") } else { dir })?.sync_all();
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

/// Replaces `dest` with `bytes`. The bytes are written and synced to a stage file next to `dest` (with the permissions
/// of the file it replaces), renamed over it, and the directory entry is synced where the platform allows it. A reader
/// sees the old file or the complete new one. Failed writes and failed Unix renames attempt to remove the stage;
/// after a Windows rename failure the destination state is unknown and any remaining stage is kept. A directory-sync
/// error can occur after the new file is in place. A pre-existing stage is never touched.
pub fn replace_file(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let stage = stage_file(dest, bytes, dest.exists()).map_err(|step| step.error)?;
    publish_stage(&stage, dest, true).map_err(|step| step.error)?;
    dest.parent().map_or(Ok(()), sync_dir)
}

/// Why [`replace_dir`] failed.
#[derive(Debug)]
pub enum ReplaceDirError {
    /// The directory could not be swapped; `target` holds what it held before.
    Swap(io::Error),
    /// The swap failed after the previous directory was set aside, and it could not be put back: it stays at `backup`.
    Restore {
        /// Why the new directory could not be moved into place.
        swap: io::Error,
        /// Why the previous directory could not be put back.
        restore: io::Error,
        /// Where the previous directory is now.
        backup: PathBuf,
    },
}

impl fmt::Display for ReplaceDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Swap(error) => write!(f, "cannot replace the directory: {error}"),
            Self::Restore { swap, restore, backup } => write!(
                f,
                "install failed ({swap}) and restoring the previous directory failed ({restore}); it remains at {}",
                backup.display()
            ),
        }
    }
}

impl std::error::Error for ReplaceDirError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Swap(error) | Self::Restore { swap: error, .. } => Some(error),
        }
    }
}

/// What a successful [`replace_dir`] left behind.
#[derive(Debug)]
pub struct Replaced {
    /// Why the previous directory could not be removed from its `backup` path, when it could not: the swap itself has
    /// succeeded then.
    pub leftover_backup: Option<io::Error>,
}

/// Puts the complete directory `staging` in place of `target`. A previous `target` is moved to `backup` first (a stale
/// `backup` is removed before) and put back when the second rename fails; once the new one is in place the backup is
/// removed.
pub fn replace_dir(staging: &Path, target: &Path, backup: &Path) -> Result<Replaced, ReplaceDirError> {
    // A symlink counts as present, even a dangling one: it is moved aside like a directory.
    let had_previous = target.symlink_metadata().is_ok();
    if had_previous {
        match fs::remove_dir_all(backup) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(ReplaceDirError::Swap(error)),
            _ => {}
        }
        fs::rename(target, backup).map_err(ReplaceDirError::Swap)?;
    }
    if let Err(swap) = fs::rename(staging, target) {
        if had_previous && let Err(restore) = fs::rename(backup, target) {
            return Err(ReplaceDirError::Restore { swap, restore, backup: backup.to_owned() });
        }
        return Err(ReplaceDirError::Swap(swap));
    }
    Ok(Replaced { leftover_backup: if had_previous { fs::remove_dir_all(backup).err() } else { None } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;

    #[test]
    fn replace_file_creates_then_replaces_without_leaving_a_stage() {
        let dir = Scratch::new("core-replace-file");
        let dest = dir.join("order.txt");
        replace_file(&dest, b"one\n").unwrap();
        replace_file(&dest, b"one\ntwo\n").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"one\ntwo\n");
        let names: Vec<_> = fs::read_dir(&*dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["order.txt"]);
    }

    #[test]
    fn replace_file_never_touches_an_occupied_stage() {
        let dir = Scratch::new("core-replace-file-occupied-stage");
        let dest = dir.join("order.txt");
        fs::write(&dest, b"old").unwrap();
        // Every stage name the next calls can take, whatever else runs in this process.
        let next = STAGES.load(Ordering::Relaxed);
        let stages: Vec<_> = (next..next + 64)
            .map(|n| {
                let stage = dir.join(format!(".order.txt.{}.{n}.stage", std::process::id()));
                fs::write(&stage, b"other writer").unwrap();
                stage
            })
            .collect();
        assert!(replace_file(&dest, b"new").is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        for stage in stages {
            assert_eq!(fs::read(stage).unwrap(), b"other writer");
        }
    }

    #[test]
    fn a_failed_replacement_of_a_directory_leaves_it_in_place() {
        let dir = Scratch::new("core-replace-directory");
        let dest = dir.join("existing-directory");
        fs::create_dir(&dest).unwrap();
        assert!(replace_file(&dest, b"new data").is_err());
        assert!(dest.is_dir());
        #[cfg(unix)]
        {
            let stages = fs::read_dir(&*dir).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path != &dest);
            assert_eq!(stages.count(), 0, "a failed Unix replacement cleans up its stage");
        }
    }

    /// A rename over a file another handle holds without sharing fails on Windows after the stage is complete: the
    /// destination is unverified, so the stage stays for recovery.
    #[cfg(windows)]
    #[test]
    fn a_failed_windows_rename_preserves_the_stage_for_recovery() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = Scratch::new("core-replace-held-file");
        let dest = dir.join("held.txt");
        fs::write(&dest, b"old").unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&dest).unwrap();
        let error = replace_file(&dest, b"new data").expect_err("a held destination cannot be replaced");
        drop(held);
        let stages: Vec<_> =
            fs::read_dir(&*dir).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path != &dest).collect();
        assert_eq!(stages.len(), 1, "the unpublished stage remains available after: {error}");
        assert_eq!(fs::read(&stages[0]).unwrap(), b"new data");
        assert_eq!(fs::read(&dest).unwrap(), b"old");
    }

    #[test]
    fn concurrent_replacements_of_one_file_all_succeed() {
        let dir = Scratch::new("core-replace-file-concurrent");
        let dest = dir.join("order.txt");
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let dest = &dest;
                scope.spawn(move || replace_file(dest, format!("writer {writer}").as_bytes()).unwrap());
            }
        });
        assert!(fs::read_to_string(&dest).unwrap().starts_with("writer "));
        assert_eq!(fs::read_dir(&*dir).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replace_file_keeps_the_permissions_of_the_file_it_replaces() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::new("core-replace-file-mode");
        let dest = dir.join("secret.txt");
        fs::write(&dest, b"old").unwrap();
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o600)).unwrap();
        replace_file(&dest, b"new").unwrap();
        assert_eq!(fs::metadata(&dest).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn read_bounded_accepts_exactly_the_limit_and_refuses_one_more() {
        let dir = Scratch::new("core-read-bounded");
        let file = dir.join("data");
        fs::write(&file, [7u8; 16]).unwrap();
        assert_eq!(read_bounded(&file, 16).unwrap().len(), 16);
        assert_eq!(read_bounded(&file, 15).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        assert_eq!(read_bounded(&file, u64::MAX).unwrap().len(), 16);
        assert_eq!(read_bounded(&file, 0).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn replace_file_fails_without_a_directory_and_keeps_nothing() {
        let dir = Scratch::new("core-replace-file-missing");
        assert!(replace_file(&dir.join("absent/file"), b"x").is_err());
        assert_eq!(fs::read_dir(&*dir).unwrap().count(), 0);
    }

    #[test]
    fn a_no_replace_publication_links_the_stage_in_or_keeps_the_file_that_appeared_meanwhile() {
        let dir = Scratch::new("core-publish-no-replace");
        let dest = dir.join("new.txt");
        let stage = stage_file(&dest, b"mine", false).unwrap();
        publish_stage(&stage, &dest, false).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"mine");
        assert_eq!(fs::read_dir(&*dir).unwrap().count(), 1, "the stage is unlinked");

        let stage = stage_file(&dest, b"later", false).unwrap();
        let error = publish_stage(&stage, &dest, false).unwrap_err();
        assert_eq!(
            (error.operation, error.error.kind(), error.outcome),
            ("publish", io::ErrorKind::AlreadyExists, Outcome::Untouched)
        );
        assert_eq!(fs::read(&dest).unwrap(), b"mine");
        assert_eq!(fs::read_dir(&*dir).unwrap().count(), 1, "the refused stage is removed");
    }

    fn directory(root: &Path, name: &str, marker: &[u8]) -> PathBuf {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("marker"), marker).unwrap();
        path
    }

    #[test]
    fn replace_dir_installs_over_a_previous_one_and_removes_the_backup() {
        let dir = Scratch::new("core-replace-dir");
        let target = directory(&dir, "base", b"old");
        let staging = directory(&dir, "tmp", b"new");
        let backup = dir.join("base.old");
        assert!(replace_dir(&staging, &target, &backup).unwrap().leftover_backup.is_none());
        assert_eq!(fs::read(target.join("marker")).unwrap(), b"new");
        assert!(!staging.exists() && !backup.exists());
    }

    #[test]
    fn replace_dir_clears_a_stale_backup_first() {
        let dir = Scratch::new("core-replace-dir-stale-backup");
        let target = directory(&dir, "base", b"old");
        let staging = directory(&dir, "tmp", b"new");
        let backup = directory(&dir, "base.old", b"stale");
        assert!(replace_dir(&staging, &target, &backup).unwrap().leftover_backup.is_none());
        assert_eq!(fs::read(target.join("marker")).unwrap(), b"new");
        assert!(!backup.exists());
    }

    #[test]
    fn replace_dir_installs_without_a_previous_one() {
        let dir = Scratch::new("core-replace-dir-fresh");
        let staging = directory(&dir, "tmp", b"new");
        let target = dir.join("base");
        assert!(replace_dir(&staging, &target, &dir.join("base.old")).unwrap().leftover_backup.is_none());
        assert_eq!(fs::read(target.join("marker")).unwrap(), b"new");
    }

    #[test]
    fn a_failed_install_puts_the_previous_directory_back() {
        let dir = Scratch::new("core-replace-dir-fails");
        let target = directory(&dir, "base", b"old");
        let backup = dir.join("base.old");
        // The staging directory is missing: the first rename (target -> backup) goes through, the second fails.
        let error = replace_dir(&dir.join("absent"), &target, &backup).unwrap_err();
        assert!(matches!(error, ReplaceDirError::Swap(_)), "{error}");
        assert_eq!(fs::read(target.join("marker")).unwrap(), b"old");
        assert!(!backup.exists());
    }
}
