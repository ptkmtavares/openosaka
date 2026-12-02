//! Disposable directories (never a user profile), plus the process-wide gate that keeps child-process tests from
//! racing in-process `save.lock` users.
//!
//! Why the gate: `flock` belongs to the open file description, and a `Command::spawn` child owns a copy of every
//! descriptor of the parent until it `exec`s (CLOEXEC only acts then). A store dropped in one test thread while
//! another thread is mid-spawn therefore stays locked, and the reopen fails with `Busy`. Scratch holders take the gate
//! shared; tests that spawn children take it exclusive.
use std::{
    fs,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Once, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

static GATE: RwLock<()> = RwLock::new(());
static SEQUENCE: AtomicU32 = AtomicU32::new(0);
static REAPED: Once = Once::new();

/// Directories of killed or timed-out test runs (their `Drop` never ran) older than this are removed by the next run.
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

#[expect(dead_code, reason = "held only for its lifetime")]
enum Gate {
    Shared(RwLockReadGuard<'static, ()>),
    Exclusive(RwLockWriteGuard<'static, ()>),
}

/// A unique empty directory, removed on drop (before the gate is released). `OPENOSAKA_TEST_SCRATCH` moves the base;
/// the default is `openosaka-test-scratch` in the temp dir. A test takes at most one: a second shared acquisition can
/// deadlock behind a queued exclusive one.
pub struct Scratch {
    dir: FixtureScratch,
    _gate: Gate,
}

/// A shared, disposable directory for immutable test fixtures, never a profile or a place to run child processes.
pub struct FixtureScratch {
    path: PathBuf,
}

impl Scratch {
    /// A scratch directory named after `name`, holding the gate shared.
    pub fn new(name: &str) -> Self {
        Self::at(name, Gate::Shared(GATE.read().unwrap_or_else(PoisonError::into_inner)))
    }

    /// For tests that spawn child processes: no other scratch holder is alive while this one is.
    pub fn exclusive(name: &str) -> Self {
        Self::at(name, Gate::Exclusive(GATE.write().unwrap_or_else(PoisonError::into_inner)))
    }

    /// Creates a shareable fixture directory without the profile-lock gate.
    ///
    /// The directory must not hold a profile or be used to spawn child processes.
    pub fn fixture(name: &str) -> FixtureScratch {
        FixtureScratch { path: directory(name) }
    }

    /// Creates the directory under the base, holding `gate` until the scratch is dropped.
    fn at(name: &str, gate: Gate) -> Self {
        Self { dir: FixtureScratch { path: directory(name) }, _gate: gate }
    }

    /// The scratch profile directory (not yet created) inside this scratch.
    pub fn dir(&self) -> PathBuf {
        self.join("profile")
    }
}

fn base() -> PathBuf {
    std::env::var_os("OPENOSAKA_TEST_SCRATCH")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("openosaka-test-scratch"))
}

/// Whether `name` is `<name>-<pid>-<sequence>`, the shape [`directory`] gives every scratch directory.
fn is_scratch_name(name: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let mut parts = name.rsplitn(3, '-');
    matches!((parts.next(), parts.next(), parts.next()), (Some(sequence), Some(pid), Some(stem)) if digits(sequence) && digits(pid) && !stem.is_empty())
}

/// Removes the scratch directories under `base` that are at least `max_age` old; anything else there is left alone.
fn reap_stale(base: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(base) else { return };
    for entry in entries.flatten() {
        let named = entry.file_name().to_str().is_some_and(is_scratch_name) && entry.path().is_dir();
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= max_age);
        if named && old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn directory(name: &str) -> PathBuf {
    let base = base();
    fs::create_dir_all(&base).unwrap();
    REAPED.call_once(|| reap_stale(&base, STALE_AFTER));
    loop {
        let unique = format!("{name}-{}-{}", std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed));
        let path = base.join(unique);
        match fs::create_dir(&path) {
            Ok(()) => return path.canonicalize().unwrap(),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("cannot create scratch {}: {error}", path.display()),
        }
    }
}

impl Deref for FixtureScratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.dir
    }
}

impl AsRef<Path> for FixtureScratch {
    fn as_ref(&self) -> &Path {
        self
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        self
    }
}

impl Drop for FixtureScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scratch_is_empty_unique_and_removed_on_drop() {
        let first = Scratch::new("unique");
        assert_eq!(fs::read_dir(&first).unwrap().count(), 0);
        let path = first.to_path_buf();
        fs::write(path.join("file"), "x").unwrap();
        drop(first);
        assert!(!path.exists());
        let second = Scratch::new("unique");
        assert_ne!(*second, path, "a later scratch never reuses a path");
        assert!(second.is_dir());
    }

    #[test]
    fn shared_fixture_remains_until_its_last_holder_drops() {
        let fixture = std::sync::Arc::new(Scratch::fixture("shared-fixture"));
        let path = fixture.to_path_buf();
        fs::write(path.join("fixture"), b"content").unwrap();
        let other = std::sync::Arc::clone(&fixture);
        drop(fixture);
        assert_eq!(fs::read(path.join("fixture")).unwrap(), b"content");
        drop(other);
        assert!(!path.exists());
    }

    #[test]
    fn only_directories_shaped_like_scratch_are_reaped() {
        let scratch = Scratch::new("reap");
        let stale = scratch.join("old-run-4242-7");
        let foreign = scratch.join("notes-4242");
        let file = scratch.join("log-1-2");
        fs::create_dir(&stale).unwrap();
        fs::create_dir(&foreign).unwrap();
        fs::write(&file, "x").unwrap();
        reap_stale(&scratch, Duration::from_secs(24 * 60 * 60));
        assert!(stale.exists(), "a fresh directory is kept");
        reap_stale(&scratch, Duration::ZERO);
        assert!(!stale.exists() && foreign.exists());
        assert!(file.exists(), "a plain file is not a scratch directory");
        assert!(is_scratch_name("a-b-1-22") && !is_scratch_name("a-1") && !is_scratch_name("-1-2"));
    }

    #[test]
    fn the_profile_directory_is_inside_the_scratch_and_not_created() {
        let scratch = Scratch::new("profile");
        assert_eq!(scratch.dir(), scratch.join("profile"));
        assert!(!scratch.dir().exists());
    }

    /// A spawner waits for every scratch holder and holders wait for a spawner, so no scratch (and no `flock` its
    /// test holds) is alive while a child is being spawned. The gate is the `RwLock` itself: its state is checked
    /// without spawning anything, so the result does not depend on the machine's load.
    #[test]
    fn a_spawner_and_the_scratch_holders_exclude_each_other() {
        let shared = Scratch::new("gate-shared");
        assert!(GATE.try_write().is_err(), "a spawner must wait while a scratch is alive");
        drop(shared);
        let exclusive = Scratch::exclusive("gate-exclusive");
        assert!(GATE.try_read().is_err(), "scratch holders must wait while a spawner is alive");
        let holder = std::thread::spawn(|| Scratch::new("gate-waiting").to_path_buf());
        drop(exclusive);
        let path = holder.join().unwrap();
        assert!(!path.exists(), "the waiting holder got its scratch once the spawner dropped it, and removed it");
    }
}
