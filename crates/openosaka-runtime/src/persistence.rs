//! Single-writer native profile store: session-long advisory lock, validated last-good backup,
//! staged publication and explicit recovery. std only; the byte format is owned by the caller's
//! validation callback (codec + domain checks). Supported local filesystems only: no claim of
//! power-loss durability (Unix requests a directory sync; Windows relies on std rename + file sync)
//! and no defence against a hostile same-user process racing the directory.
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use openosaka_formats::native_save::MAX_FILE_SIZE;

/// File name of the primary native save inside a profile directory.
pub const PRIMARY: &str = "save.openosaka";
const BACKUP: &str = "save.openosaka.bak";
/// File name of the session lock inside a profile directory; held (exclusively) while a session has the profile open.
pub const LOCK: &str = "save.lock";
/// magic8 + schema4 + length4 + crc4: enough for the validator to classify an oversized file.
const HEADER_LEN: usize = 20;

/// Outcome of a validation callback. `UnsupportedVersion` is never treated as corruption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    /// The image's schema version is not one this build reads; carries the version found.
    UnsupportedVersion(u32),
    /// The image is malformed or fails a domain check; carries the reason.
    Invalid(String),
}
impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported native save version {v}"),
            Self::Invalid(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for ValidationError {}

/// What happened to the *requested* image (primary) when an I/O error occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    /// Primary unchanged; no known-good state was lost.
    NotPublished,
    /// New data is visible but the parent directory sync failed: durability uncertain, no rollback.
    PublishedUncertain,
    /// New data is visible and durable as far as known; only the owned stage could not be removed.
    PublishedCleanupFailed,
    /// Windows rename error: the namespace state was not verified, neither published nor rolled
    /// back is claimed. The retained last-good image and backup are untouched.
    StateUnverified,
}

#[derive(Debug)]
/// Why a profile store operation failed.
pub enum StoreError {
    /// Another session owns the profile lock (never retried).
    Busy {
        /// The lock file the other session holds.
        path: PathBuf,
    },
    /// A profile path that would escape or alias the profile directory.
    UnsafePath {
        /// The offending path.
        path: PathBuf,
        /// Why it is unsafe.
        reason: &'static str,
    },
    /// Recovery requested but not applicable (valid primary, or no backup to recover from).
    InvalidRecovery {
        /// Why recovery does not apply.
        reason: &'static str,
    },
    /// Primary absent while a backup exists: explicit recovery is required, not a fresh profile.
    RecoveryRequired {
        /// The backup that exists.
        backup: PathBuf,
    },
    /// A candidate file (or the image to commit) failed validation or has an unsupported version.
    Validation {
        /// The rejected file.
        path: PathBuf,
        /// Why it was rejected.
        error: ValidationError,
    },
    /// A filesystem operation failed.
    Io {
        /// The path the operation worked on.
        path: PathBuf,
        /// What was being done (`lock`, `sync directory`, ...).
        operation: &'static str,
        /// The underlying error.
        source: io::Error,
        /// What happened to the requested image.
        publication: Publication,
    },
}
impl StoreError {
    /// True when the requested image may be (or is known to be) visible as the primary.
    pub fn published(&self) -> bool {
        matches!(
            self,
            Self::Io { publication: Publication::PublishedUncertain | Publication::PublishedCleanupFailed, .. }
        )
    }
}
impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy { path } => write!(
                f,
                "profile is in use by another session ({}); use --persistence off or a different --save-dir",
                path.display()
            ),
            Self::UnsafePath { path, reason } => write!(f, "unsafe profile path {}: {reason}", path.display()),
            Self::InvalidRecovery { reason } => write!(f, "cannot recover: {reason}"),
            Self::RecoveryRequired { backup } => {
                write!(f, "primary save is missing but backup {} exists; explicit recovery required", backup.display())
            }
            Self::Validation { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Io { path, operation, source, publication } => {
                write!(f, "{operation} {}: {source} ({publication:?})", path.display())
            }
        }
    }
}
impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Validation { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// Reported by `ProfileStore::recovery` after an explicit `recover` open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// Unique preserved copy of the malformed primary (`None` when the primary was missing).
    pub quarantine: Option<PathBuf>,
}

enum Loaded {
    Missing,
    Valid(Vec<u8>),
    Rejected(ValidationError),
}

/// Test-only fault/abort checkpoints; compiled to nothing in production.
#[cfg(not(test))]
#[inline(always)]
fn point(_: &str) -> io::Result<()> {
    Ok(())
}
#[cfg(test)]
thread_local! { static FAULT: std::cell::RefCell<Option<(String, bool, u32)>> = const { std::cell::RefCell::new(None) }; }
/// `block` faults park the process (stdout READY) so a test can inspect and kill it; others return an error.
#[cfg(test)]
fn point(name: &str) -> io::Result<()> {
    let hit = FAULT.with(|f| match f.borrow_mut().as_mut() {
        Some((n, block, skip)) if n == name => {
            if *skip > 0 {
                *skip -= 1;
                None
            } else {
                Some(*block)
            }
        }
        _ => None,
    });
    match hit {
        Some(true) => {
            println!("READY");
            let _ = io::stdout().flush();
            std::thread::sleep(std::time::Duration::from_secs(120));
            Ok(())
        }
        Some(false) => Err(io::Error::other("injected fault")),
        None => Ok(()),
    }
}

fn sync_dir(_dir: &Path) -> io::Result<()> {
    point("sync dir")?;
    #[cfg(unix)]
    return File::open(_dir)?.sync_all();
    #[cfg(not(unix))]
    Ok(())
}

/// An open profile directory: the session-long lock, the last-good image and the recovery report.
pub struct ProfileStore {
    _lock: File,
    dir: PathBuf,
    current: Option<Arc<Vec<u8>>>,
    sequence: u64,
    recovery: Option<Recovery>,
}

fn io_err(path: &Path, operation: &'static str, source: io::Error, publication: Publication) -> StoreError {
    StoreError::Io { path: path.to_owned(), operation, source, publication }
}
fn unsafe_path(path: &Path, reason: &'static str) -> StoreError {
    StoreError::UnsafePath { path: path.to_owned(), reason }
}

/// Absolute, symlink-free profile directory (it need not exist yet) outside every protected path.
fn resolve_dir(dir: &Path, protected: &[PathBuf]) -> Result<PathBuf, StoreError> {
    let abs = std::path::absolute(dir).map_err(|e| io_err(dir, "resolve directory", e, Publication::NotPublished))?;
    match fs::symlink_metadata(&abs) {
        Ok(m) if m.is_symlink() => return Err(unsafe_path(&abs, "profile directory is a symlink")),
        Ok(m) if !m.is_dir() => return Err(unsafe_path(&abs, "profile directory is not a directory")),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_err(&abs, "inspect directory", e, Publication::NotPublished)),
    }
    let mut existing = abs.clone();
    let mut tail = Vec::new();
    while fs::symlink_metadata(&existing).is_err() {
        match existing.components().next_back() {
            Some(Component::Normal(name)) => tail.push(name.to_owned()),
            _ => return Err(unsafe_path(&abs, "unresolvable path component")),
        }
        existing.pop();
    }
    let mut canonical = existing
        .canonicalize()
        .map_err(|e| io_err(&existing, "canonicalize directory", e, Publication::NotPublished))?;
    canonical.extend(tail.iter().rev());
    for p in protected {
        let p = match p.canonicalize() {
            Ok(p) => p,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(io_err(p, "canonicalize protected path", e, Publication::NotPublished)),
        };
        if canonical.starts_with(&p) || [PRIMARY, BACKUP, LOCK].iter().any(|n| canonical.join(n) == p) {
            return Err(unsafe_path(&canonical, "inside or aliasing a protected path"));
        }
    }
    Ok(canonical)
}

fn create_private_dir(dir: &Path) -> Result<(), StoreError> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir).map_err(|e| io_err(dir, "create directory", e, Publication::NotPublished))
}

fn private_options() -> OpenOptions {
    #[cfg(unix)]
    {
        let mut o = OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o
    }
    #[cfg(not(unix))]
    OpenOptions::new()
}

/// Refuse symlink/special/directory entries; absent is fine.
fn check_entry(path: &Path) -> Result<(), StoreError> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => Ok(()),
        Ok(_) => Err(unsafe_path(path, "not a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err(path, "inspect", e, Publication::NotPublished)),
    }
}

/// Read a candidate under the size limit (checked before allocation) and classify it. Oversized
/// files hand only the fixed header to `validate` so a future schema stays "unsupported".
fn load(path: &Path, validate: &impl Fn(&[u8]) -> Result<(), ValidationError>) -> Result<Loaded, StoreError> {
    check_entry(path)?;
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::Missing),
        Err(e) => return Err(io_err(path, "open", e, Publication::NotPublished)),
    };
    let read_err = |e| io_err(path, "read", e, Publication::NotPublished);
    let meta = file.metadata().map_err(read_err)?;
    if !meta.is_file() {
        return Err(unsafe_path(path, "not a regular file"));
    }
    let take = if meta.len() > MAX_FILE_SIZE as u64 { HEADER_LEN } else { MAX_FILE_SIZE + 1 };
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(take));
    (&mut file).take(take as u64).read_to_end(&mut bytes).map_err(read_err)?;
    if bytes.len() > MAX_FILE_SIZE || meta.len() > MAX_FILE_SIZE as u64 {
        bytes.truncate(HEADER_LEN);
        return Ok(Loaded::Rejected(match validate(&bytes) {
            Err(e @ ValidationError::UnsupportedVersion(_)) => e,
            _ => ValidationError::Invalid(format!("file exceeds the {MAX_FILE_SIZE}-byte native limit")),
        }));
    }
    Ok(match validate(&bytes) {
        Ok(()) => Loaded::Valid(bytes),
        Err(e) => Loaded::Rejected(e),
    })
}

fn write_image(w: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}

fn rejected(path: &Path, error: ValidationError) -> StoreError {
    StoreError::Validation { path: path.to_owned(), error }
}

impl ProfileStore {
    /// Lock the profile directory for the whole session and load its validated primary image.
    /// Never creates a primary. `recover` explicitly restores the backup over a malformed or
    /// missing primary (quarantining the malformed bytes); it fails on a valid primary.
    pub fn open(
        dir: &Path,
        protected_paths: &[PathBuf],
        recover: bool,
        validate: impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<Self, StoreError> {
        let dir = resolve_dir(dir, protected_paths)?;
        create_private_dir(&dir)?;
        let (primary, backup, lock) = (dir.join(PRIMARY), dir.join(BACKUP), dir.join(LOCK));
        for p in [&primary, &backup, &lock] {
            check_entry(p)?;
        }
        let file = private_options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .map_err(|e| io_err(&lock, "open lock", e, Publication::NotPublished))?;
        if !file.metadata().map_err(|e| io_err(&lock, "inspect lock", e, Publication::NotPublished))?.is_file() {
            return Err(unsafe_path(&lock, "not a regular file"));
        }
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(StoreError::Busy { path: lock }),
            Err(fs::TryLockError::Error(e)) => return Err(io_err(&lock, "lock", e, Publication::NotPublished)),
        }
        let mut store = Self { _lock: file, dir, current: None, sequence: 0, recovery: None };
        let loaded = load(&primary, &validate)?;
        if recover {
            store.recover(loaded, &primary, &backup, &validate)?;
            return Ok(store);
        }
        match loaded {
            Loaded::Valid(bytes) => store.current = Some(Arc::new(bytes)),
            Loaded::Rejected(e) => return Err(rejected(&primary, e)),
            Loaded::Missing if backup.symlink_metadata().is_ok() => {
                return Err(StoreError::RecoveryRequired { backup });
            }
            Loaded::Missing => {}
        }
        Ok(store)
    }

    fn recover(
        &mut self,
        primary_state: Loaded,
        primary: &Path,
        backup: &Path,
        validate: &impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<(), StoreError> {
        let malformed = match primary_state {
            Loaded::Valid(_) => return Err(StoreError::InvalidRecovery { reason: "primary save is valid" }),
            Loaded::Rejected(e @ ValidationError::UnsupportedVersion(_)) => return Err(rejected(primary, e)),
            Loaded::Rejected(_) => true,
            Loaded::Missing => false,
        };
        let image = match load(backup, validate)? {
            Loaded::Missing => return Err(StoreError::InvalidRecovery { reason: "no backup exists" }),
            Loaded::Rejected(e) => return Err(rejected(backup, e)),
            Loaded::Valid(b) => b,
        };
        // Independent create_new copy (streamed: oversized corruption is never held in memory).
        let quarantine = if malformed {
            let path = self.unique(".corrupt");
            let copy = || -> Result<(), (&'static str, io::Error)> {
                let mut src = File::open(primary).map_err(|e| ("open primary", e))?;
                let mut dst = point("create quarantine")
                    .and_then(|()| private_options().write(true).create_new(true).open(&path))
                    .map_err(|e| ("create quarantine", e))?;
                point("copy quarantine")
                    .and_then(|()| io::copy(&mut src, &mut dst).map(|_| ()))
                    .map_err(|e| ("copy quarantine", e))?;
                point("sync quarantine").and_then(|()| dst.sync_all()).map_err(|e| ("sync quarantine", e))
            };
            if let Err((operation, e)) = copy() {
                if operation != "create quarantine" {
                    let _ = fs::remove_file(&path); // our own unique copy
                }
                return Err(io_err(&path, operation, e, Publication::NotPublished));
            }
            sync_dir(&self.dir).map_err(|e| io_err(&self.dir, "sync directory", e, Publication::NotPublished))?;
            Some(path)
        } else {
            None
        };
        let stage = self.stage(&image)?;
        self.publish(&stage, primary, malformed)?;
        self.current = Some(Arc::new(image));
        self.recovery = Some(Recovery { quarantine });
        Ok(())
    }

    /// The validated image loaded at open or last published; immutable, shared without copying.
    pub fn current_image(&self) -> Option<Arc<Vec<u8>>> {
        self.current.clone()
    }

    /// What an explicit `recover` open did; `None` after a normal open.
    pub fn recovery(&self) -> Option<&Recovery> {
        self.recovery.as_ref()
    }

    /// Validate `image`, back up the retained previous image, then publish `image` as the primary.
    /// On error see [`StoreError::published`]; the cached image changes only when published.
    pub fn commit(
        &mut self,
        image: Vec<u8>,
        validate: impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<(), StoreError> {
        let primary = self.dir.join(PRIMARY);
        if image.len() > MAX_FILE_SIZE {
            return Err(rejected(
                &primary,
                ValidationError::Invalid(format!("image exceeds the {MAX_FILE_SIZE}-byte native limit")),
            ));
        }
        validate(&image).map_err(|e| rejected(&primary, e))?;
        let replace = self.current.is_some();
        if let Some(previous) = self.current.clone() {
            let backup = self.dir.join(BACKUP);
            let backup_exists = match load(&backup, &validate)? {
                Loaded::Rejected(e @ ValidationError::UnsupportedVersion(_)) => return Err(rejected(&backup, e)),
                Loaded::Missing => false,
                _ => true,
            };
            let stage = self.stage(&previous)?;
            self.publish(&stage, &backup, backup_exists).map_err(|e| match e {
                StoreError::Io { path, operation, source, .. } => {
                    StoreError::Io { path, operation, source, publication: Publication::NotPublished }
                }
                e => e,
            })?;
        }
        let stage = self.stage(&image)?;
        match self.publish(&stage, &primary, replace) {
            Ok(()) => {}
            Err(e) => {
                if e.published() {
                    self.current = Some(Arc::new(image));
                }
                return Err(e);
            }
        }
        self.current = Some(Arc::new(image));
        Ok(())
    }

    fn unique(&mut self, kind: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        self.sequence += 1;
        self.dir.join(format!(".{PRIMARY}.{}.{nanos}.{}{kind}", std::process::id(), self.sequence))
    }

    /// Owned create_new stage, fully written and synced; removed again on failure.
    fn stage(&mut self, bytes: &[u8]) -> Result<PathBuf, StoreError> {
        let path = self.unique(".stage");
        let mut file = point("create stage")
            .and_then(|()| private_options().write(true).create_new(true).open(&path))
            .map_err(|e| io_err(&path, "create stage", e, Publication::NotPublished))?;
        let result = point("write stage")
            .and_then(|()| write_image(&mut file, bytes))
            .map_err(|e| ("write stage", e))
            .and_then(|()| point("sync stage").and_then(|()| file.sync_all()).map_err(|e| ("sync stage", e)));
        drop(file);
        if let Err((operation, e)) = result {
            let _ = fs::remove_file(&path); // our own unique stage; nothing else is touched
            return Err(io_err(&path, operation, e, Publication::NotPublished));
        }
        let _ = point("stage synced"); // checkpoint only (aborts in interruption tests)
        Ok(path)
    }

    /// `replace`: std rename over an existing entry; otherwise no-replace hard link + stage unlink.
    fn publish(&self, stage: &Path, dest: &Path, replace: bool) -> Result<(), StoreError> {
        let mut cleanup = None;
        if replace {
            if let Err(e) = fs::rename(stage, dest) {
                if cfg!(windows) {
                    // ReplaceFile partial states are not inferred; stage left in place.
                    return Err(io_err(dest, "replace", e, Publication::StateUnverified));
                }
                let _ = fs::remove_file(stage);
                return Err(io_err(dest, "replace", e, Publication::NotPublished));
            }
        } else {
            if let Err(e) = fs::hard_link(stage, dest) {
                let _ = fs::remove_file(stage);
                return Err(io_err(dest, "publish (hard link)", e, Publication::NotPublished));
            }
            cleanup = point("remove stage")
                .and_then(|()| fs::remove_file(stage))
                .err()
                .map(|e| io_err(stage, "remove stage", e, Publication::PublishedCleanupFailed));
        }
        sync_dir(&self.dir).map_err(|e| io_err(&self.dir, "sync directory", e, Publication::PublishedUncertain))?;
        cleanup.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_config::test_scratch::Scratch;
    use std::collections::VecDeque;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    /// `v1:` valid, `v2:` future, anything else corrupt (mirrors codec/domain classification).
    fn validate(b: &[u8]) -> Result<(), ValidationError> {
        match b.get(..3) {
            Some(b"v1:") => Ok(()),
            Some(b"v2:") => Err(ValidationError::UnsupportedVersion(2)),
            _ => Err(ValidationError::Invalid("bad".into())),
        }
    }

    /// Disposable profile area (see `test_scratch`; never a user profile).
    struct Tmp(Scratch);
    impl Tmp {
        fn new(name: &str) -> Self {
            Self(Scratch::new(name))
        }
        /// For tests that spawn child processes.
        fn exclusive(name: &str) -> Self {
            Self(Scratch::exclusive(name))
        }
        fn dir(&self) -> PathBuf {
            self.0.dir()
        }
        fn file(&self, n: &str) -> PathBuf {
            self.dir().join(n)
        }
        fn open(&self, recover: bool) -> Result<ProfileStore, StoreError> {
            ProfileStore::open(&self.dir(), &[], recover, validate)
        }
        fn put(&self, n: &str, b: &[u8]) {
            fs::create_dir_all(self.dir()).unwrap();
            fs::write(self.file(n), b).unwrap();
        }
        fn get(&self, n: &str) -> Vec<u8> {
            fs::read(self.file(n)).unwrap()
        }
    }

    fn stages(t: &Tmp) -> usize {
        fs::read_dir(t.dir())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".stage"))
            .count()
    }

    #[test]
    fn first_save_then_successive_saves_keep_prior_as_backup() {
        let t = Tmp::new("saves");
        let mut s = t.open(false).unwrap();
        assert!(s.current_image().is_none());
        assert!(!t.file(PRIMARY).exists(), "open must not create a primary");
        s.commit(b"v1:a".to_vec(), validate).unwrap();
        assert_eq!(t.get(PRIMARY), b"v1:a");
        assert!(!t.file(BACKUP).exists());
        s.commit(b"v1:b".to_vec(), validate).unwrap();
        s.commit(b"v1:c".to_vec(), validate).unwrap();
        assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v1:c".to_vec(), b"v1:b".to_vec()));
        assert_eq!(*s.current_image().unwrap(), b"v1:c");
        assert_eq!(stages(&t), 0);
        drop(s);
        let s = t.open(false).unwrap();
        assert_eq!(*s.current_image().unwrap(), b"v1:c");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(t.file(PRIMARY)).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(t.dir()).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    #[test]
    fn invalid_commit_changes_nothing() {
        let t = Tmp::new("invalid-commit");
        let mut s = t.open(false).unwrap();
        s.commit(b"v1:a".to_vec(), validate).unwrap();
        for bad in [&b"junk"[..], b"v2:x"] {
            assert!(matches!(s.commit(bad.to_vec(), validate), Err(StoreError::Validation { .. })));
        }
        assert!(matches!(s.commit(vec![b'v'; MAX_FILE_SIZE + 1], |_| Ok(())), Err(StoreError::Validation { .. })));
        assert_eq!((t.get(PRIMARY), stages(&t)), (b"v1:a".to_vec(), 0));
        assert!(!t.file(BACKUP).exists());
    }

    #[test]
    fn second_session_is_busy_until_first_drops() {
        let t = Tmp::new("busy");
        let s = t.open(false).unwrap();
        assert!(matches!(t.open(false), Err(StoreError::Busy { .. })));
        drop(s);
        t.open(false).unwrap();
    }

    /// Child half: hold the lock, leave a half-written stage (as a killed writer would), wait.
    #[test]
    fn child_hold_lock() {
        let Ok(dir) = std::env::var("OPENOSAKA_PERSIST_CHILD_DIR") else { return };
        let mut s = ProfileStore::open(Path::new(&dir), &[], false, validate).unwrap();
        s.commit(b"v1:child".to_vec(), validate).unwrap();
        fs::write(Path::new(&dir).join(".save.openosaka.0.0.1.stage"), b"v1:part").unwrap();
        println!("READY");
        std::io::stdout().flush().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(120));
    }

    #[test]
    fn lock_released_and_state_valid_after_process_death() {
        let t = Tmp::exclusive("death");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "persistence::tests::child_hold_lock", "--nocapture", "--test-threads=1"])
            .env("OPENOSAKA_PERSIST_CHILD_DIR", t.dir())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        while !lines.next().expect("child exited early").unwrap().ends_with("READY") {}
        assert!(matches!(t.open(false), Err(StoreError::Busy { .. })));
        child.kill().unwrap();
        child.wait().unwrap();
        let mut s = t.open(false).unwrap();
        assert_eq!(*s.current_image().unwrap(), b"v1:child");
        s.commit(b"v1:parent".to_vec(), validate).unwrap();
        assert_eq!(t.get(BACKUP), b"v1:child");
        assert!(t.file(".save.openosaka.0.0.1.stage").exists(), "foreign orphan is never cleaned");
    }

    #[test]
    fn unsafe_paths_are_refused_without_mutation() {
        let t = Tmp::new("paths");
        // protected: dir inside, equal to, or aliasing a protected file name
        fs::create_dir_all(t.0.join("orig")).unwrap();
        let orig = t.0.join("orig");
        for d in [orig.clone(), orig.join("sub/deeper")] {
            assert!(matches!(
                ProfileStore::open(&d, std::slice::from_ref(&orig), false, validate),
                Err(StoreError::UnsafePath { .. })
            ));
        }
        assert!(!orig.join("sub").exists());
        fs::write(orig.join("import.dat"), b"x").unwrap();
        // import file living in the profile dir under a profile name
        let alias = t.0.join("a");
        fs::create_dir_all(&alias).unwrap();
        fs::write(alias.join(PRIMARY), b"v1:x").unwrap();
        assert!(matches!(
            ProfileStore::open(&alias, &[alias.join(PRIMARY)], false, validate),
            Err(StoreError::UnsafePath { .. })
        ));
        assert!(matches!(
            ProfileStore::open(&orig.join("import.dat"), &[], false, validate),
            Err(StoreError::UnsafePath { .. })
        ));
        // A `..` stays as written on Unix, where it could follow a symlink out of the directory; Windows resolves it
        // lexically in `std::path::absolute`, so `x/../y` is the plain directory `y` there.
        #[cfg(unix)]
        assert!(matches!(
            ProfileStore::open(&t.0.join("x/../y"), &[], false, validate),
            Err(StoreError::UnsafePath { .. })
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&orig, t.0.join("link")).unwrap();
            assert!(matches!(
                ProfileStore::open(&t.0.join("link"), &[], false, validate),
                Err(StoreError::UnsafePath { .. })
            ));
            // symlink resolving into a protected directory is caught through canonicalization
            symlink(&orig, t.0.join("viaparent")).unwrap();
            assert!(matches!(
                ProfileStore::open(&t.0.join("viaparent/p"), std::slice::from_ref(&orig), false, validate),
                Err(StoreError::UnsafePath { .. })
            ));
            // symlinked entries
            let target = t.0.join("outside");
            fs::write(&target, b"v1:outside").unwrap();
            t.put("other", b"");
            for name in [PRIMARY, BACKUP, LOCK] {
                let _ = fs::remove_file(t.file(name));
                symlink(&target, t.file(name)).unwrap();
                assert!(matches!(t.open(false), Err(StoreError::UnsafePath { .. })), "{name}");
                fs::remove_file(t.file(name)).unwrap();
            }
            assert_eq!(fs::read(&target).unwrap(), b"v1:outside");
        }
        // special (non-regular) entries: a directory in place of backup, lock
        for name in [PRIMARY, BACKUP, LOCK] {
            fs::create_dir_all(t.file(name)).unwrap();
            assert!(matches!(t.open(false), Err(StoreError::UnsafePath { .. })), "{name}");
            fs::remove_dir(t.file(name)).unwrap();
        }
        t.open(false).unwrap();
    }

    #[test]
    fn primary_states_without_recovery() {
        let t = Tmp::new("states");
        t.put(PRIMARY, b"garbage");
        assert!(matches!(t.open(false), Err(StoreError::Validation { error: ValidationError::Invalid(_), .. })));
        t.put(PRIMARY, b"v2:future");
        assert!(matches!(
            t.open(false),
            Err(StoreError::Validation { error: ValidationError::UnsupportedVersion(2), .. })
        ));
        fs::remove_file(t.file(PRIMARY)).unwrap();
        t.put(BACKUP, b"v1:old");
        assert!(matches!(t.open(false), Err(StoreError::RecoveryRequired { .. })));
        assert!(!t.file(PRIMARY).exists());
        t.put(PRIMARY, b"v1:ok");
        assert_eq!(*t.open(false).unwrap().current_image().unwrap(), b"v1:ok");
    }

    #[test]
    fn oversized_future_is_unsupported_and_oversized_corrupt_is_invalid() {
        let t = Tmp::new("oversize");
        let mut big = vec![0u8; MAX_FILE_SIZE + 1000];
        big[..3].copy_from_slice(b"v2:");
        t.put(PRIMARY, &big);
        assert!(matches!(
            t.open(false),
            Err(StoreError::Validation { error: ValidationError::UnsupportedVersion(2), .. })
        ));
        assert!(matches!(
            t.open(true),
            Err(StoreError::Validation { error: ValidationError::UnsupportedVersion(2), .. })
        ));
        big[..3].copy_from_slice(b"v1:");
        t.put(PRIMARY, &big);
        assert!(matches!(t.open(false), Err(StoreError::Validation { error: ValidationError::Invalid(_), .. })));
        t.put(BACKUP, b"v1:old");
        let s = t.open(true).unwrap(); // oversized corrupt primary recoverable, preserved by link
        assert_eq!(*s.current_image().unwrap(), b"v1:old");
        assert_eq!(fs::read(s.recovery().unwrap().quarantine.as_ref().unwrap()).unwrap(), big);
    }

    #[test]
    fn explicit_recovery_quarantines_and_keeps_backup() {
        let t = Tmp::new("recover");
        t.put(PRIMARY, b"corrupt!");
        t.put(BACKUP, b"v1:good");
        #[cfg(unix)]
        let primary_ino = std::os::unix::fs::MetadataExt::ino(&fs::metadata(t.file(PRIMARY)).unwrap());
        let s = t.open(true).unwrap();
        let q = s.recovery().unwrap().quarantine.clone().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let m = fs::metadata(&q).unwrap();
            assert_ne!(m.ino(), primary_ino);
            assert_eq!(m.nlink(), 1);
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(fs::read(&q).unwrap(), b"corrupt!");
        assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v1:good".to_vec(), b"v1:good".to_vec()));
        assert_eq!(*s.current_image().unwrap(), b"v1:good");
        assert_eq!(stages(&t), 0);
        drop(s);
        // missing primary: nothing to quarantine, backup restored by no-replace link
        fs::remove_file(t.file(PRIMARY)).unwrap();
        let s = t.open(true).unwrap();
        assert_eq!(s.recovery().unwrap().quarantine, None);
        assert_eq!(t.get(PRIMARY), b"v1:good");
    }

    #[test]
    fn recovery_refusals_preserve_every_file() {
        let t = Tmp::new("refuse");
        t.put(PRIMARY, b"v1:ok");
        t.put(BACKUP, b"v1:bak");
        assert!(matches!(t.open(true), Err(StoreError::InvalidRecovery { .. })));
        t.put(PRIMARY, b"corrupt!");
        for bad in [&b"corrupt"[..], b"v2:future"] {
            t.put(BACKUP, bad);
            assert!(matches!(t.open(true), Err(StoreError::Validation { .. })));
            assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"corrupt!".to_vec(), bad.to_vec()));
        }
        fs::remove_file(t.file(BACKUP)).unwrap();
        assert!(matches!(t.open(true), Err(StoreError::InvalidRecovery { .. })));
        t.put(PRIMARY, b"v2:future");
        t.put(BACKUP, b"v1:bak");
        assert!(matches!(
            t.open(true),
            Err(StoreError::Validation { error: ValidationError::UnsupportedVersion(2), .. })
        ));
        assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v2:future".to_vec(), b"v1:bak".to_vec()));
        assert!(!fs::read_dir(t.dir()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("corrupt")));
    }

    #[test]
    fn future_backup_is_never_overwritten() {
        let t = Tmp::new("future-backup");
        t.put(PRIMARY, b"v1:ok");
        t.put(BACKUP, b"v2:future");
        let mut s = t.open(false).unwrap();
        assert!(matches!(
            s.commit(b"v1:new".to_vec(), validate),
            Err(StoreError::Validation { error: ValidationError::UnsupportedVersion(2), .. })
        ));
        assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v1:ok".to_vec(), b"v2:future".to_vec()));
        assert_eq!(*s.current_image().unwrap(), b"v1:ok");
        // a corrupt (not future) backup may be replaced by the retained last-good image
        t.put(BACKUP, b"junk");
        s.commit(b"v1:new".to_vec(), validate).unwrap();
        assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v1:new".to_vec(), b"v1:ok".to_vec()));
    }

    #[test]
    fn failure_before_publication_keeps_primary_and_backup() {
        let t = Tmp::new("pre-publish");
        let mut s = t.open(false).unwrap();
        s.commit(b"v1:a".to_vec(), validate).unwrap();
        s.commit(b"v1:b".to_vec(), validate).unwrap();
        // backup entry turned special behind the session: stage never reaches the primary
        fs::remove_file(t.file(BACKUP)).unwrap();
        fs::create_dir(t.file(BACKUP)).unwrap();
        assert!(matches!(s.commit(b"v1:c".to_vec(), validate), Err(StoreError::UnsafePath { .. })));
        assert_eq!(t.get(PRIMARY), b"v1:b");
        assert_eq!(*s.current_image().unwrap(), b"v1:b");
        fs::remove_dir(t.file(BACKUP)).unwrap();
        // a foreign primary appearing makes a first-publication link fail: not published
        drop((s, t)); // one scratch per test: a nested shared gate acquisition can deadlock
        let t2 = Tmp::new("pre-publish2");
        let mut s2 = t2.open(false).unwrap();
        t2.put(PRIMARY, b"v1:foreign");
        let e = s2.commit(b"v1:mine".to_vec(), validate).unwrap_err();
        assert!(matches!(&e, StoreError::Io { publication: Publication::NotPublished, .. }) && !e.published(), "{e}");
        assert_eq!((t2.get(PRIMARY), stages(&t2), s2.current_image()), (b"v1:foreign".to_vec(), 0, None));
    }

    #[test]
    fn cleanup_failure_reports_committed_and_sync_failure_reports_uncertain() {
        let t = Tmp::new("hooks");
        let mut s = t.open(false).unwrap();
        fault(Some(("remove stage", false)));
        let e = s.commit(b"v1:a".to_vec(), validate).unwrap_err();
        assert!(matches!(e, StoreError::Io { publication: Publication::PublishedCleanupFailed, .. }));
        assert!(e.published());
        assert_eq!((t.get(PRIMARY), stages(&t)), (b"v1:a".to_vec(), 1));
        assert_eq!(*s.current_image().unwrap(), b"v1:a");
        // a backup-phase sync failure aborts before the primary changes
        fault(Some(("sync dir", false)));
        let e = s.commit(b"v1:b".to_vec(), validate).unwrap_err();
        assert!(matches!(&e, StoreError::Io { publication: Publication::NotPublished, .. }));
        assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v1:a".to_vec(), b"v1:a".to_vec()));
        assert_eq!(*s.current_image().unwrap(), b"v1:a");
        // primary sync failure: visible, not rolled back, cache follows the visible file
        fault(None);
        drop((s, t)); // one scratch per test: a nested shared gate acquisition can deadlock
        let t2 = Tmp::new("hooks-sync");
        let mut s2 = t2.open(false).unwrap();
        fault(Some(("sync dir", false)));
        let e = s2.commit(b"v1:b".to_vec(), validate).unwrap_err();
        fault(None);
        assert!(matches!(&e, StoreError::Io { publication: Publication::PublishedUncertain, .. }));
        assert!(e.published());
        assert_eq!(t2.get(PRIMARY), b"v1:b");
        assert_eq!(*s2.current_image().unwrap(), b"v1:b");
    }

    fn fault(p: Option<(&str, bool)>) {
        FAULT.with(|f| *f.borrow_mut() = p.map(|(n, a)| (n.to_owned(), a, 0)));
    }
    fn fault_nth(name: &str, block: bool, skip: u32) {
        FAULT.with(|f| *f.borrow_mut() = Some((name.to_owned(), block, skip)));
    }

    #[test]
    fn stage_failures_preserve_primary_backup_and_cache() {
        // skip 0 fails the backup stage; skip 1 fails the primary's own stage (backup already published)
        for (point, skip) in [
            ("create stage", 0),
            ("write stage", 0),
            ("sync stage", 0),
            ("create stage", 1),
            ("write stage", 1),
            ("sync stage", 1),
        ] {
            let t = Tmp::new(&format!("stage-{}-{skip}", point.replace(' ', "-")));
            let mut s = t.open(false).unwrap();
            s.commit(b"v1:a".to_vec(), validate).unwrap();
            s.commit(b"v1:b".to_vec(), validate).unwrap();
            fault_nth(point, false, skip);
            let e = s.commit(b"v1:c".to_vec(), validate).unwrap_err();
            fault(None);
            assert!(matches!(&e, StoreError::Io { publication: Publication::NotPublished, .. }), "{point}/{skip}: {e}");
            let backup: &[u8] = if skip == 0 { b"v1:a" } else { b"v1:b" };
            assert_eq!(
                (t.get(PRIMARY), t.get(BACKUP), stages(&t)),
                (b"v1:b".to_vec(), backup.to_vec(), 0),
                "{point}/{skip}"
            );
            assert_eq!(*s.current_image().unwrap(), b"v1:b");
            s.commit(b"v1:c".to_vec(), validate).unwrap();
        }
        // first save has no backup phase: the fault lands in the primary's stage directly
        for point in ["create stage", "write stage", "sync stage"] {
            let t = Tmp::new(&format!("first-{}", point.replace(' ', "-")));
            let mut s = t.open(false).unwrap();
            fault(Some((point, false)));
            let e = s.commit(b"v1:a".to_vec(), validate).unwrap_err();
            fault(None);
            assert!(matches!(&e, StoreError::Io { publication: Publication::NotPublished, .. }), "{point}: {e}");
            assert_eq!(
                (t.file(PRIMARY).exists(), t.file(BACKUP).exists(), stages(&t), s.current_image()),
                (false, false, 0, None)
            );
        }
    }

    /// Child half: block (not exit) at a checkpoint of the third commit so the parent can inspect and kill it.
    #[test]
    fn child_interrupted_commit() {
        let (Ok(dir), Ok(point)) =
            (std::env::var("OPENOSAKA_PERSIST_CHILD_DIR"), std::env::var("OPENOSAKA_PERSIST_CHILD_POINT"))
        else {
            return;
        };
        let mut s = ProfileStore::open(Path::new(&dir), &[], false, validate).unwrap();
        s.commit(b"v1:a".to_vec(), validate).unwrap();
        s.commit(b"v1:b".to_vec(), validate).unwrap();
        // skip 1: the first hit is the backup stage, the second is the primary's stage
        fault_nth(&point, true, 1);
        let _ = s.commit(b"v1:c".to_vec(), validate);
        std::process::exit(3); // reached only if the checkpoint never blocked
    }

    #[test]
    fn process_killed_inside_primary_transaction_keeps_valid_primary_and_backup() {
        for point in ["create stage", "write stage", "sync stage", "stage synced"] {
            let t = Tmp::exclusive(&format!("interrupt-{}", point.replace(' ', "-")));
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "persistence::tests::child_interrupted_commit", "--nocapture", "--test-threads=1"])
                .env("OPENOSAKA_PERSIST_CHILD_DIR", t.dir())
                .env("OPENOSAKA_PERSIST_CHILD_POINT", point)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            while !lines.next().expect("child exited early").unwrap().ends_with("READY") {}
            // child is blocked inside the primary's stage, before publication
            assert_eq!(
                (t.get(PRIMARY), t.get(BACKUP), stages(&t)),
                (b"v1:b".to_vec(), b"v1:b".to_vec(), usize::from(point != "create stage")),
                "{point}"
            );
            assert!(matches!(t.open(false), Err(StoreError::Busy { .. })), "{point}");
            child.kill().unwrap();
            let status = child.wait().unwrap();
            // Unix kills by a signal (no exit code); Windows `TerminateProcess` sets exit code 1.
            let killed = if cfg!(windows) { status.code() == Some(1) } else { status.code().is_none() };
            assert!(killed, "{point}: killed, got {status:?}");
            let mut s = t.open(false).unwrap(); // lock released, orphan stage ignored
            assert_eq!(*s.current_image().unwrap(), b"v1:b");
            s.commit(b"v1:c".to_vec(), validate).unwrap();
            assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v1:c".to_vec(), b"v1:b".to_vec()));
        }
    }

    #[test]
    fn quarantine_copy_failures_leave_primary_and_backup_untouched() {
        for point in ["create quarantine", "copy quarantine", "sync quarantine"] {
            let t = Tmp::new(&format!("quarantine-{}", point.replace(' ', "-")));
            t.put(PRIMARY, b"corrupt!");
            t.put(BACKUP, b"v1:good");
            fault(Some((point, false)));
            let e = t.open(true).err().expect("recovery must fail");
            fault(None);
            assert!(matches!(&e, StoreError::Io { publication: Publication::NotPublished, .. }), "{point}: {e}");
            assert_eq!(
                (t.get(PRIMARY), t.get(BACKUP), stages(&t)),
                (b"corrupt!".to_vec(), b"v1:good".to_vec(), 0),
                "{point}"
            );
            let names: Vec<_> =
                fs::read_dir(t.dir()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            assert!(!names.iter().any(|n| n.ends_with(".corrupt")), "{point}: {names:?}");
            assert_eq!(*t.open(true).unwrap().current_image().unwrap(), b"v1:good"); // still recoverable
        }
    }

    /// std `Write` with scripted partial writes and failures.
    enum Step {
        Accept(usize),
        Interrupt,
        ZeroLen,
        Fail,
    }
    struct Script {
        steps: VecDeque<Step>,
        out: Vec<u8>,
    }
    impl Write for Script {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            match self.steps.pop_front() {
                Some(Step::Accept(n)) => {
                    let n = n.min(buf.len());
                    self.out.extend_from_slice(&buf[..n]);
                    Ok(n)
                }
                Some(Step::Interrupt) => Err(io::ErrorKind::Interrupted.into()),
                Some(Step::ZeroLen) => Ok(0),
                Some(Step::Fail) => Err(io::Error::other("disk error")),
                None => {
                    self.out.extend_from_slice(buf);
                    Ok(buf.len())
                }
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_image_completes_partial_and_interrupted_writes_but_fails_on_zero_or_error() {
        let mut w =
            Script { steps: [Step::Accept(2), Step::Interrupt, Step::Accept(1), Step::Interrupt].into(), out: vec![] };
        write_image(&mut w, b"v1:payload").unwrap();
        assert_eq!(w.out, b"v1:payload");
        let mut w = Script { steps: [Step::Accept(3), Step::ZeroLen].into(), out: vec![] };
        assert_eq!(write_image(&mut w, b"v1:payload").unwrap_err().kind(), io::ErrorKind::WriteZero);
        let mut w = Script { steps: [Step::Accept(3), Step::Fail].into(), out: vec![] };
        assert_eq!(write_image(&mut w, b"v1:payload").unwrap_err().kind(), io::ErrorKind::Other);
    }
}
