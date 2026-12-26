//! Filesystem notifications: for the settings file shared by the game and wallpaper, and for a folder of files that
//! `openosaka mod dev` rebuilds.

use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{fs, io};

use notify::event::{AccessKind, AccessMode};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// Give a save's write, attribute and rename notifications time to arrive before reading the file.
const SAVE_QUIET: Duration = Duration::from_millis(100);
/// Give a program that writes several files, such as an exporter with its buffers and images, time to finish before
/// the folder is read.
const FOLDER_QUIET: Duration = Duration::from_millis(300);

/// Keeps the directory watch and its debounce worker alive while the frontend runs.
pub struct FileWatch {
    stop: Arc<AtomicBool>,
    signal: SyncSender<()>,
    worker: Option<JoinHandle<()>>,
}

impl FileWatch {
    /// Calls `changed` once after registration and again after saves, including atomic file replacement.
    /// Reports an unavailable watch on stderr and lets the frontend keep its startup settings.
    pub fn start(path: &Path, changed: impl FnMut() + Send + 'static) -> Option<Self> {
        match Self::watch(path, changed) {
            Ok(watch) => Some(watch),
            Err(error) => {
                tracing::warn!(target: "openosaka::config", event = "config.warning", detail = %format_args!("cannot watch settings at {}: {error}", path.display()));
                None
            }
        }
    }

    /// Calls `changed` once `root` has been quiet for a moment after something in it, or in a folder below it, was
    /// created, written, renamed or removed. Reading a file is not a change. There is no call for what is there when
    /// the watch starts.
    ///
    /// # Errors
    /// The folder cannot be watched.
    pub fn folder(root: &Path, changed: impl FnMut() + Send + 'static) -> io::Result<Self> {
        Self::watch_folder(root, changed).map_err(io::Error::other)
    }

    fn watch_folder(root: &Path, changed: impl FnMut() + Send + 'static) -> notify::Result<Self> {
        let (signal, events) = mpsc::sync_channel(1);
        let notify_signal = signal.clone();
        let shown = root.to_path_buf();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| match event {
            Ok(event) if event.need_rescan() || writes(&event) => {
                let _ = notify_signal.try_send(());
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(target: "openosaka::mods", event = "mods.warning", detail = %format_args!("folder watch at {}: {error}", shown.display()))
            }
        })?;
        watcher.watch(root, RecursiveMode::Recursive)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let worker = thread::Builder::new().name("osaka-folder".into()).spawn(move || {
            // The watch lives as long as the thread that hears it.
            let _watcher = watcher;
            debounce(&events, &stopping, FOLDER_QUIET, changed);
        })?;
        Ok(Self { stop, signal, worker: Some(worker) })
    }

    fn watch(path: &Path, mut changed: impl FnMut() + Send + 'static) -> notify::Result<Self> {
        let entry = canonical_entry(path)?;
        let parent = parent(&entry)?;
        let target = Arc::new(Mutex::new(None::<PathBuf>));
        let (signal, events) = mpsc::sync_channel(1);
        let notify_signal = signal.clone();
        let notify_entry = entry.clone();
        let notify_target = Arc::clone(&target);
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| match event {
            Ok(event)
                if event.need_rescan()
                    || (writes(&event)
                        && event.paths.iter().any(|path| {
                            path == &notify_entry
                                || notify_target.lock().unwrap_or_else(PoisonError::into_inner).as_ref() == Some(path)
                        })) =>
            {
                let _ = notify_signal.try_send(());
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(target: "openosaka::config", event = "config.warning", detail = %format_args!("settings watch at {}: {error}", notify_entry.display()))
            }
        })?;
        watcher.watch(parent, RecursiveMode::NonRecursive)?;
        // The file could have changed between startup's read and registration.
        let _ = signal.try_send(());
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let worker = thread::Builder::new().name("osaka-settings".into()).spawn(move || {
            debounce(&events, &stopping, SAVE_QUIET, || {
                if let Err(error) = refresh_target(&mut watcher, &entry, &target) {
                    tracing::warn!(target: "openosaka::config", event = "config.warning", detail = %format_args!("cannot watch the target of {}: {error}", entry.display()));
                }
                changed();
            });
        })?;
        Ok(Self { stop, signal, worker: Some(worker) })
    }
}

impl Drop for FileWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.signal.try_send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Whether `event` can have changed a file: all but reads, which only count when they close a file opened to write.
fn writes(event: &Event) -> bool {
    !matches!(event.kind, notify::EventKind::Access(kind) if kind != AccessKind::Close(AccessMode::Write))
}

fn debounce(events: &Receiver<()>, stop: &AtomicBool, quiet: Duration, mut changed: impl FnMut()) {
    while events.recv().is_ok() {
        while !stop.load(Ordering::Acquire) {
            match events.recv_timeout(quiet) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => {
                    if !stop.load(Ordering::Acquire) {
                        changed();
                    }
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if stop.load(Ordering::Acquire) {
            return;
        }
    }
}

fn parent(path: &Path) -> notify::Result<&Path> {
    path.parent().ok_or_else(|| notify::Error::path_not_found().add_path(path.to_path_buf()))
}

/// Resolve the directory without following the last path component.
fn canonical_entry(path: &Path) -> notify::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let name = path.file_name().ok_or_else(|| notify::Error::path_not_found().add_path(path.clone()))?;
    Ok(parent(&path)?.canonicalize()?.join(name))
}

/// Keep watching the configured name itself so replacing or retargeting a symlink can move the target watch.
fn refresh_target(
    watcher: &mut RecommendedWatcher,
    entry: &Path,
    target: &Mutex<Option<PathBuf>>,
) -> notify::Result<()> {
    let parent = parent(entry)?;
    let resolved = entry.canonicalize().ok().or_else(|| {
        let link = fs::read_link(entry).ok()?;
        canonical_entry(&parent.join(link)).ok()
    });
    let Some(resolved) = resolved else { return Ok(()) };
    let next = (resolved != entry).then_some(resolved);
    let mut previous = target.lock().unwrap_or_else(PoisonError::into_inner);
    if *previous == next {
        return Ok(());
    }
    let old_parent = previous.as_deref().and_then(Path::parent).filter(|old| *old != parent).map(Path::to_path_buf);
    let new_parent = next.as_deref().and_then(Path::parent).filter(|new| *new != parent).map(Path::to_path_buf);
    *previous = next;
    drop(previous);
    if old_parent != new_parent {
        if let Some(new) = new_parent.as_deref()
            && let Err(error) = watcher.watch(new, RecursiveMode::NonRecursive)
        {
            // Try again on the next notification from the configured path.
            *target.lock().unwrap_or_else(PoisonError::into_inner) = None;
            if let Some(old) = old_parent {
                let _ = watcher.unwatch(&old);
            }
            return Err(error);
        }
        if let Some(old) = old_parent {
            let _ = watcher.unwatch(&old);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;

    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn watch_follows_the_name_across_replacement_and_in_place_edits() {
        let dir = Scratch::new("settings-watch");
        let path = dir.join("settings.toml");
        fs::write(&path, "first").unwrap();
        let (_watch, events) = observe(&path);
        wait_for(&events, "first");
        let stage = dir.join("settings.tmp");
        fs::write(&stage, "replaced").unwrap();
        fs::rename(stage, &path).unwrap();
        wait_for(&events, "replaced");
        fs::write(&path, "edited").unwrap();
        wait_for(&events, "edited");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn watch_follows_symlink_targets_across_directories_and_retargeting() {
        use std::os::unix::fs::symlink;

        let dir = Scratch::new("settings-watch-link");
        let first = dir.join("a");
        let second = dir.join("b");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let first = first.join("actual.toml");
        let second = second.join("new.toml");
        fs::write(&first, "first").unwrap();
        fs::write(&second, "second").unwrap();
        let path = dir.join("settings.toml");
        symlink(&first, &path).unwrap();
        let (_watch, events) = observe(&path);
        wait_for(&events, "first");
        fs::write(&first, "edited").unwrap();
        wait_for(&events, "edited");
        let stage = dir.join("settings.tmp");
        symlink(&second, &stage).unwrap();
        fs::rename(stage, &path).unwrap();
        wait_for(&events, "second");
        fs::write(&second, "retargeted").unwrap();
        wait_for(&events, "retargeted");
    }

    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn a_folder_watch_hears_writes_in_folders_made_after_it_started() {
        let dir = Scratch::new("folder-watch");
        let (send, events) = mpsc::channel();
        let _watch = FileWatch::folder(&dir, move || {
            let _ = send.send(());
        })
        .unwrap();
        let heard = |what: &str| events.recv_timeout(Duration::from_secs(5)).expect(what);
        let nested = dir.join("models");
        fs::create_dir(&nested).unwrap();
        heard("a new folder");
        fs::write(nested.join("a.glb"), "one").unwrap();
        heard("a file in the new folder");
        fs::write(nested.join("a.glb"), "two").unwrap();
        heard("an edit of that file");
        fs::remove_file(nested.join("a.glb")).unwrap();
        heard("its removal");
    }

    #[cfg(any(target_os = "linux", windows))]
    fn observe(path: &Path) -> (FileWatch, Receiver<Option<String>>) {
        let (send, events) = mpsc::channel();
        let watched = path.to_path_buf();
        let watch = FileWatch::start(path, move || {
            let _ = send.send(fs::read_to_string(&watched).ok());
        })
        .unwrap();
        (watch, events)
    }

    #[cfg(any(target_os = "linux", windows))]
    fn wait_for(events: &Receiver<Option<String>>, expected: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            if events.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).unwrap().as_deref()
                == Some(expected)
            {
                break;
            }
        }
    }
}
