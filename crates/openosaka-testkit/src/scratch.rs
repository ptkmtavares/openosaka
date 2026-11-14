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
        PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        atomic::{AtomicU32, Ordering},
    },
};

static GATE: RwLock<()> = RwLock::new(());
static SEQUENCE: AtomicU32 = AtomicU32::new(0);

#[expect(dead_code, reason = "held only for its lifetime")]
enum Gate {
    Shared(RwLockReadGuard<'static, ()>),
    Exclusive(RwLockWriteGuard<'static, ()>),
}

/// A unique empty directory, removed on drop (before the gate is released). `OPENOSAKA_TEST_SCRATCH` moves the base;
/// the default is `openosaka-test-scratch` in the temp dir. A test takes at most one: a second shared acquisition can
/// deadlock behind a queued exclusive one.
pub struct Scratch {
    path: PathBuf,
    _gate: Gate,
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

    /// Creates the directory under the base, holding `gate` until the scratch is dropped.
    fn at(name: &str, gate: Gate) -> Self {
        let base = std::env::var_os("OPENOSAKA_TEST_SCRATCH")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("openosaka-test-scratch"));
        let unique = format!("{name}-{}-{}", std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed));
        fs::create_dir_all(base.join(&unique)).unwrap();
        Self { path: base.join(unique).canonicalize().unwrap(), _gate: gate }
    }

    /// The scratch profile directory (not yet created) inside this scratch.
    pub fn dir(&self) -> PathBuf {
        self.path.join("profile")
    }
}

impl Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}
impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scratch_is_empty_unique_and_removed_on_drop() {
        let (first, second) = (Scratch::new("unique"), Scratch::new("unique"));
        assert_ne!(*first, *second);
        assert_eq!(fs::read_dir(&first).unwrap().count(), 0);
        let path = first.to_path_buf();
        fs::write(path.join("file"), "x").unwrap();
        drop(first);
        assert!(!path.exists());
        assert!(second.is_dir());
    }

    #[test]
    fn the_profile_directory_is_inside_the_scratch_and_not_created() {
        let scratch = Scratch::new("profile");
        assert_eq!(scratch.dir(), scratch.join("profile"));
        assert!(!scratch.dir().exists());
    }

    /// Reopening a flock'd file right after dropping it must never see `WouldBlock` from a concurrent
    /// spawn's pre-exec descriptor copy: spawners hold the gate exclusively, so no scratch holder is alive.
    #[test]
    fn child_spawns_cannot_hold_a_dropped_lock() {
        use std::{
            fs::OpenOptions,
            process::{Command, Stdio},
            thread,
        };
        let spawners: Vec<_> = (0..4)
            .map(|_| {
                thread::spawn(|| {
                    for _ in 0..400 {
                        let _gate = Scratch::exclusive("spawn");
                        Command::new(std::env::current_exe().unwrap())
                            .args(["--list", "--format=terse"])
                            .stdout(Stdio::null())
                            .status()
                            .unwrap();
                    }
                })
            })
            .collect();
        while !spawners.iter().all(|s| s.is_finished()) {
            let s = Scratch::new("relock");
            let open =
                || OpenOptions::new().write(true).create(true).truncate(false).open(s.join("save.lock")).unwrap();
            for _ in 0..200 {
                let first = open();
                first.try_lock().unwrap();
                drop(first);
                open().try_lock().expect("lock was released with its handle");
            }
        }
        spawners.into_iter().for_each(|s| s.join().unwrap());
    }
}
