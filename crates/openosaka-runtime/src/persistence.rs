//! Single-writer native profile store: session-long advisory lock, validated last-good backup,
//! staged publication and explicit recovery. std only; the byte format is owned by the caller's
//! validation callback (codec + domain checks); the size limit comes from the native save module.
//! Supported local filesystems only: no claim of power-loss durability (Unix requests a directory sync;
//! Windows relies on std rename + file sync) and no defence against a hostile same-user process racing
//! the directory.

mod error;
mod fault;
mod image;
mod layout;
mod manage;
mod recover;
mod stage;

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use openosaka_content::native_save::MAX_FILE_SIZE;

pub use error::{Publication, StoreError, ValidationError};
pub use layout::{BACKUP, LOCK, PRIMARY};
pub use manage::{Inspection, Lease, Slot, inspect, lease};

use error::{io_err, rejected, unsafe_path};
use image::{Loaded, load};
use layout::{INITIALIZE_PENDING, ROUTINE, check_entry, create_private_dir, private_options, resolve_dir};
use stage::Publish;

/// Extra space for the runtime header and checksum around the simulation image.
const ROUTINE_ENVELOPE_LIMIT: usize = 128;
/// Bounds memory and disk use for an optional simulation checkpoint and its envelope.
const MAX_ROUTINE_SIZE: usize = openosaka_sim::simulation::MAX_ROUTINE_IMAGE_SIZE + ROUTINE_ENVELOPE_LIMIT;

/// Reported by `ProfileStore::recovery` after an explicit `recover` open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// Unique preserved copy of the malformed primary (`None` when the primary was missing).
    pub quarantine: Option<PathBuf>,
}

/// An open profile directory: the session-long lock, the last-good image and the recovery report.
pub struct ProfileStore {
    _lock: File,
    dir: PathBuf,
    current: Option<Arc<Vec<u8>>>,
    sequence: u64,
    preserve_backup_once: bool,
    recovery: Option<Recovery>,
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
        let mut store =
            Self { _lock: file, dir, current: None, sequence: 0, recovery: None, preserve_backup_once: false };
        let marker = store.dir.join(INITIALIZE_PENDING);
        check_entry(&marker)?;
        store.preserve_backup_once = match fs::symlink_metadata(&marker) {
            Ok(metadata) if metadata.len() == 0 => true,
            Ok(_) => return Err(unsafe_path(&marker, "invalid Initialize marker")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(io_err(&marker, "inspect Initialize marker", error, Publication::NotPublished)),
        };
        let loaded = load(&primary, &validate)?;
        if recover {
            store.recover(loaded, &validate)?;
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

    /// The validated image loaded at open or last published; immutable, shared without copying.
    pub fn current_image(&self) -> Option<Arc<Vec<u8>>> {
        self.current.clone()
    }

    /// Keep an existing backup through the next successful progression publication, including after a restart.
    pub(crate) fn preserve_backup_on_next_commit(&mut self) -> Result<(), StoreError> {
        if !self.preserve_backup_once {
            let path = self.dir.join(INITIALIZE_PENDING);
            check_entry(&path)?;
            let stage = self.stage(&[])?;
            self.publish(&stage, &path, Publish::CreateNew)?;
            self.preserve_backup_once = true;
        }
        Ok(())
    }

    fn clear_initialize_marker(&mut self) -> Result<(), StoreError> {
        if !self.preserve_backup_once {
            return Ok(());
        }
        let path = self.dir.join(INITIALIZE_PENDING);
        check_entry(&path)?;
        match fs::remove_file(&path) {
            Ok(()) => stage::sync_dir(&self.dir)
                .map_err(|error| io_err(&self.dir, "sync directory", error, Publication::PublishedUncertain))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(io_err(&path, "remove Initialize marker", error, Publication::PublishedUncertain));
            }
        }
        self.preserve_backup_once = false;
        Ok(())
    }

    /// What an explicit `recover` open did; `None` after a normal open.
    pub fn recovery(&self) -> Option<&Recovery> {
        self.recovery.as_ref()
    }

    /// Read the opaque routine checkpoint under the profile lease, bounded to `MAX_ROUTINE_SIZE`.
    /// A missing checkpoint is not an error; unsupported versions are classified by the caller.
    pub fn read_routine(&self) -> Result<Option<Vec<u8>>, StoreError> {
        let Some((file, path, len)) = self.open_routine()? else { return Ok(None) };
        let too_large = || rejected(&path, ValidationError::too_large("routine", MAX_ROUTINE_SIZE));
        if len > MAX_ROUTINE_SIZE as u64 {
            return Err(too_large());
        }
        let mut bytes = Vec::with_capacity(len as usize);
        file.take((MAX_ROUTINE_SIZE + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| io_err(&path, "read routine", e, Publication::NotPublished))?;
        if bytes.len() > MAX_ROUTINE_SIZE {
            return Err(too_large());
        }
        Ok(Some(bytes))
    }

    /// Inspect a checkpoint's version prefix without loading its payload, even if the body is oversized.
    pub(crate) fn routine_prefix(&self, limit: u64) -> Result<Option<Vec<u8>>, StoreError> {
        let Some((file, path, _)) = self.open_routine()? else { return Ok(None) };
        let mut prefix = Vec::new();
        file.take(limit)
            .read_to_end(&mut prefix)
            .map_err(|error| io_err(&path, "read routine prefix", error, Publication::NotPublished))?;
        Ok(Some(prefix))
    }

    fn open_routine(&self) -> Result<Option<(File, PathBuf, u64)>, StoreError> {
        let path = self.dir.join(ROUTINE);
        check_entry(&path)?;
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_err(&path, "open routine", error, Publication::NotPublished)),
        };
        let metadata =
            file.metadata().map_err(|error| io_err(&path, "inspect routine", error, Publication::NotPublished))?;
        if !metadata.is_file() {
            return Err(unsafe_path(&path, "not a regular file"));
        }
        Ok(Some((file, path, metadata.len())))
    }

    /// Atomically publish an opaque routine checkpoint under the profile lease.
    /// The caller must preserve checkpoints with unsupported versions.
    pub fn write_routine(&mut self, bytes: &[u8]) -> Result<(), StoreError> {
        let path = self.dir.join(ROUTINE);
        if bytes.len() > MAX_ROUTINE_SIZE {
            return Err(rejected(&path, ValidationError::too_large("routine", MAX_ROUTINE_SIZE)));
        }
        check_entry(&path)?;
        let replace = match fs::symlink_metadata(&path) {
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(io_err(&path, "inspect routine", error, Publication::NotPublished)),
        };
        let stage = self.stage(bytes)?;
        self.publish(&stage, &path, Publish::of(replace))
    }

    /// Remove a routine checkpoint without touching progression. Missing is already invalidated.
    /// The caller must preserve checkpoints with unsupported versions.
    pub fn invalidate_routine(&mut self) -> Result<(), StoreError> {
        let path = self.dir.join(ROUTINE);
        check_entry(&path)?;
        match fs::remove_file(&path) {
            Ok(()) => stage::sync_dir(&self.dir)
                .map_err(|e| io_err(&self.dir, "sync directory", e, Publication::PublishedUncertain)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_err(&path, "remove routine", error, Publication::NotPublished)),
        }
    }

    /// Validate `image`, back up the retained previous image, then publish `image` as the primary.
    /// On error see [`StoreError::published`]; the cached image changes only when published.
    pub fn commit(
        &mut self,
        image: Vec<u8>,
        validate: impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<(), StoreError> {
        self.commit_shared(Arc::new(image), validate)
    }

    pub(crate) fn commit_shared(
        &mut self,
        image: Arc<Vec<u8>>,
        validate: impl Fn(&[u8]) -> Result<(), ValidationError>,
    ) -> Result<(), StoreError> {
        let primary = self.dir.join(PRIMARY);
        if image.len() > MAX_FILE_SIZE {
            return Err(rejected(&primary, ValidationError::too_large("image", MAX_FILE_SIZE)));
        }
        validate(&image).map_err(|e| rejected(&primary, e))?;
        let replace = self.current.is_some();
        if let Some(previous) = self.current.clone() {
            let backup = self.dir.join(BACKUP);
            let (backup_exists, backup_valid) = match load(&backup, &validate)? {
                Loaded::Rejected(e @ ValidationError::UnsupportedVersion(_)) => return Err(rejected(&backup, e)),
                Loaded::Rejected(_) => (true, false),
                Loaded::Missing => (false, false),
                Loaded::Valid(_) => (true, true),
            };
            if !self.preserve_backup_once || !backup_valid {
                let stage = self.stage(&previous)?;
                self.publish(&stage, &backup, Publish::of(backup_exists)).map_err(|e| match e {
                    StoreError::Io { path, operation, source, .. } => {
                        StoreError::Io { path, operation, source, publication: Publication::NotPublished }
                    }
                    e => e,
                })?;
            }
        }
        let stage = self.stage(&image)?;
        if let Err(e) = self.publish(&stage, &primary, Publish::of(replace)) {
            // A Windows rename error leaves the primary unverified: the cache follows the file when it already is the
            // new image, so the next commit backs up the image that is really there.
            let landed = e.published()
                || matches!(&e, StoreError::Io { publication: Publication::StateUnverified, .. })
                    && fs::read(&primary).is_ok_and(|bytes| bytes == *image);
            if landed {
                self.current = Some(image);
            }
            return Err(e);
        }
        self.current = Some(image);
        self.clear_initialize_marker()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! The profile store's behavior: saves, backups, recovery, refusals and every interruption of the publish protocol.

    use super::fault::{Checkpoint, FAULT, Fault};
    use super::*;
    use openosaka_testkit::Scratch;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, ExitStatus, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    /// `v1:` valid, `v2:` future, anything else corrupt (mirrors codec/domain classification).
    fn validate(b: &[u8]) -> Result<(), ValidationError> {
        match b.get(..3) {
            Some(b"v1:") => Ok(()),
            Some(b"v2:") => Err(ValidationError::UnsupportedVersion(2)),
            _ => Err(ValidationError::Invalid("bad".into())),
        }
    }

    /// Disposable profile area (`openosaka_testkit::Scratch`; never a user profile).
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

    /// Arms the fault at `at`: it lets `skip` hits pass, then fails (or parks the process when `block`).
    fn arm(at: Checkpoint, block: bool, skip: u32) {
        FAULT.with(|f| *f.borrow_mut() = Some(Fault { at, block, skip }));
    }

    fn disarm() {
        FAULT.with(|f| *f.borrow_mut() = None);
    }

    /// A child test process, killed when dropped so a failed assertion never leaves it holding the profile lock.
    struct Child(std::process::Child);

    impl Child {
        /// Runs `test` of this binary with `env` and returns once it prints READY; fails after a minute.
        fn spawn(test: &str, env: &[(&str, &std::ffi::OsStr)]) -> Self {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            for (key, value) in env {
                command.env(key, value);
            }
            let mut child = Self(command.spawn().unwrap());
            let stdout = child.0.stdout.take().unwrap();
            let (ready, wait) = mpsc::channel();
            std::thread::spawn(move || {
                if BufReader::new(stdout).lines().map_while(Result::ok).any(|line| line.ends_with("READY")) {
                    let _ = ready.send(());
                }
            });
            wait.recv_timeout(Duration::from_secs(60)).expect("the child never printed READY");
            child
        }

        fn kill(&mut self) -> ExitStatus {
            self.0.kill().unwrap();
            self.0.wait().unwrap()
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn routine_is_bounded_atomic_and_independent_of_progression() {
        let t = Tmp::new("routine");
        let mut s = t.open(false).unwrap();
        s.commit(b"v1:progress".to_vec(), validate).unwrap();
        assert!(s.read_routine().unwrap().is_none());
        s.write_routine(b"old routine").unwrap();
        assert_eq!(s.read_routine().unwrap().unwrap(), b"old routine");
        for checkpoint in [Checkpoint::CreateStage, Checkpoint::WriteStage, Checkpoint::SyncStage] {
            let point = checkpoint.operation();
            arm(checkpoint, false, 0);
            assert!(s.write_routine(b"new routine").is_err(), "{point}");
            disarm();
            assert_eq!(s.read_routine().unwrap().unwrap(), b"old routine", "{point}");
            assert_eq!(t.get(PRIMARY), b"v1:progress", "{point}");
        }
        assert!(s.write_routine(&vec![0; MAX_ROUTINE_SIZE + 1]).is_err());
        assert_eq!(s.read_routine().unwrap().unwrap(), b"old routine");
        let max_image_with_envelope = vec![0; openosaka_sim::simulation::MAX_ROUTINE_IMAGE_SIZE + 120];
        s.write_routine(&max_image_with_envelope).unwrap();
        assert_eq!(s.read_routine().unwrap().unwrap(), max_image_with_envelope);
        s.write_routine(b"new routine").unwrap();
        drop(s);
        let mut s = t.open(false).unwrap();
        assert_eq!(s.read_routine().unwrap().unwrap(), b"new routine");
        s.invalidate_routine().unwrap();
        s.invalidate_routine().unwrap();
        assert!(s.read_routine().unwrap().is_none());
        assert_eq!(t.get(PRIMARY), b"v1:progress");
        t.put(ROUTINE, &vec![0; MAX_ROUTINE_SIZE + 1]);
        assert!(matches!(s.read_routine(), Err(StoreError::Validation { .. })));
        assert_eq!(t.get(PRIMARY), b"v1:progress");
    }

    #[cfg(unix)]
    #[test]
    fn routine_rejects_symlinks_without_touching_target() {
        use std::os::unix::fs::symlink;

        let t = Tmp::new("routine-symlink");
        let mut s = t.open(false).unwrap();
        t.put(PRIMARY, b"v1:progress");
        symlink(t.file(PRIMARY), t.file(ROUTINE)).unwrap();
        assert!(matches!(s.read_routine(), Err(StoreError::UnsafePath { .. })));
        assert!(matches!(s.write_routine(b"routine"), Err(StoreError::UnsafePath { .. })));
        assert!(matches!(s.invalidate_routine(), Err(StoreError::UnsafePath { .. })));
        assert_eq!(t.get(PRIMARY), b"v1:progress");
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
        std::thread::sleep(Duration::from_secs(120));
    }

    #[test]
    fn lock_released_and_state_valid_after_process_death() {
        let t = Tmp::exclusive("death");
        let mut child = Child::spawn(
            "persistence::tests::child_hold_lock",
            &[("OPENOSAKA_PERSIST_CHILD_DIR", t.dir().as_os_str())],
        );
        assert!(matches!(t.open(false), Err(StoreError::Busy { .. })));
        child.kill();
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
        // A foreign primary appearing makes a first publication fail: not published.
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
        arm(Checkpoint::RemoveStage, false, 0);
        let e = s.commit(b"v1:a".to_vec(), validate).unwrap_err();
        assert!(matches!(e, StoreError::Io { publication: Publication::PublishedCleanupFailed, .. }));
        assert!(e.published());
        assert_eq!((t.get(PRIMARY), stages(&t)), (b"v1:a".to_vec(), 1));
        assert_eq!(*s.current_image().unwrap(), b"v1:a");
        // a backup-phase sync failure aborts before the primary changes
        arm(Checkpoint::SyncDir, false, 0);
        let e = s.commit(b"v1:b".to_vec(), validate).unwrap_err();
        assert!(matches!(&e, StoreError::Io { publication: Publication::NotPublished, .. }));
        assert_eq!((t.get(PRIMARY), t.get(BACKUP)), (b"v1:a".to_vec(), b"v1:a".to_vec()));
        assert_eq!(*s.current_image().unwrap(), b"v1:a");
        // primary sync failure: visible, not rolled back, cache follows the visible file
        disarm();
        drop((s, t)); // one scratch per test: a nested shared gate acquisition can deadlock
        let t2 = Tmp::new("hooks-sync");
        let mut s2 = t2.open(false).unwrap();
        arm(Checkpoint::SyncDir, false, 0);
        let e = s2.commit(b"v1:b".to_vec(), validate).unwrap_err();
        disarm();
        assert!(matches!(&e, StoreError::Io { publication: Publication::PublishedUncertain, .. }));
        assert!(e.published());
        assert_eq!(t2.get(PRIMARY), b"v1:b");
        assert_eq!(*s2.current_image().unwrap(), b"v1:b");
    }

    #[test]
    fn stage_failures_preserve_primary_backup_and_cache() {
        // skip 0 fails the backup stage; skip 1 fails the primary's own stage (backup already published)
        for (checkpoint, skip) in [
            (Checkpoint::CreateStage, 0),
            (Checkpoint::WriteStage, 0),
            (Checkpoint::SyncStage, 0),
            (Checkpoint::CreateStage, 1),
            (Checkpoint::WriteStage, 1),
            (Checkpoint::SyncStage, 1),
        ] {
            let point = checkpoint.operation();
            let t = Tmp::new(&format!("stage-{}-{skip}", point.replace(' ', "-")));
            let mut s = t.open(false).unwrap();
            s.commit(b"v1:a".to_vec(), validate).unwrap();
            s.commit(b"v1:b".to_vec(), validate).unwrap();
            arm(checkpoint, false, skip);
            let e = s.commit(b"v1:c".to_vec(), validate).unwrap_err();
            disarm();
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
        for checkpoint in [Checkpoint::CreateStage, Checkpoint::WriteStage, Checkpoint::SyncStage] {
            let point = checkpoint.operation();
            let t = Tmp::new(&format!("first-{}", point.replace(' ', "-")));
            let mut s = t.open(false).unwrap();
            arm(checkpoint, false, 0);
            let e = s.commit(b"v1:a".to_vec(), validate).unwrap_err();
            disarm();
            assert!(matches!(&e, StoreError::Io { publication: Publication::NotPublished, .. }), "{point}: {e}");
            assert_eq!(
                (t.file(PRIMARY).exists(), t.file(BACKUP).exists(), stages(&t), s.current_image()),
                (false, false, 0, None)
            );
        }
    }

    /// The checkpoints the interruption test parks a child at.
    const INTERRUPTED_AT: [Checkpoint; 4] =
        [Checkpoint::CreateStage, Checkpoint::WriteStage, Checkpoint::SyncStage, Checkpoint::StageSynced];

    /// Child half: block (not exit) at a checkpoint of the third commit so the parent can inspect and kill it.
    #[test]
    fn child_interrupted_commit() {
        let (Ok(dir), Ok(point)) =
            (std::env::var("OPENOSAKA_PERSIST_CHILD_DIR"), std::env::var("OPENOSAKA_PERSIST_CHILD_POINT"))
        else {
            return;
        };
        let checkpoint = INTERRUPTED_AT.into_iter().find(|c| c.operation() == point).unwrap();
        let mut s = ProfileStore::open(Path::new(&dir), &[], false, validate).unwrap();
        s.commit(b"v1:a".to_vec(), validate).unwrap();
        s.commit(b"v1:b".to_vec(), validate).unwrap();
        // skip 1: the first hit is the backup stage, the second is the primary's stage
        arm(checkpoint, true, 1);
        let _ = s.commit(b"v1:c".to_vec(), validate);
        std::process::exit(3); // reached only if the checkpoint never blocked
    }

    #[test]
    fn process_killed_inside_primary_transaction_keeps_valid_primary_and_backup() {
        for checkpoint in INTERRUPTED_AT {
            let point = checkpoint.operation();
            let t = Tmp::exclusive(&format!("interrupt-{}", point.replace(' ', "-")));
            let mut child = Child::spawn(
                "persistence::tests::child_interrupted_commit",
                &[
                    ("OPENOSAKA_PERSIST_CHILD_DIR", t.dir().as_os_str()),
                    ("OPENOSAKA_PERSIST_CHILD_POINT", std::ffi::OsStr::new(point)),
                ],
            );
            // child is blocked inside the primary's stage, before publication
            assert_eq!(
                (t.get(PRIMARY), t.get(BACKUP), stages(&t)),
                (b"v1:b".to_vec(), b"v1:b".to_vec(), usize::from(checkpoint != Checkpoint::CreateStage)),
                "{point}"
            );
            assert!(matches!(t.open(false), Err(StoreError::Busy { .. })), "{point}");
            let status = child.kill();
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
        for checkpoint in [Checkpoint::CreateQuarantine, Checkpoint::CopyQuarantine, Checkpoint::SyncQuarantine] {
            let point = checkpoint.operation();
            let t = Tmp::new(&format!("quarantine-{}", point.replace(' ', "-")));
            t.put(PRIMARY, b"corrupt!");
            t.put(BACKUP, b"v1:good");
            arm(checkpoint, false, 0);
            let e = t.open(true).err().expect("recovery must fail");
            disarm();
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

    #[test]
    fn the_stray_prefix_is_the_primary_name_between_dots() {
        assert_eq!(layout::STRAY_PREFIX, format!(".{PRIMARY}."));
        let t = Tmp::new("stray");
        let mut s = t.open(false).unwrap();
        let stray = s.unique(".stage");
        assert!(layout::is_stray(stray.file_name().unwrap()));
    }

    #[test]
    fn a_rename_never_replaces_an_existing_entry() {
        let t = Tmp::new("rename-occupied");
        let from = t.file("from");
        let to = t.file("to");
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        let error = lease(&from).unwrap().rename(&to).unwrap_err();
        assert!(matches!(error, StoreError::Occupied { .. }), "{error}");
        assert!(from.is_dir());
        lease(&from).unwrap().rename(&t.file("free")).unwrap();
        assert!(t.file("free").is_dir() && !from.exists());
    }
}
