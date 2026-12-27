//! The thread that writes the saves of a run played in real time.
//!
//! A save is published with file and directory syncs, and a sync waits for whatever else the disk is writing: on a busy
//! disk that is seconds, during which the engine pass thread would not run one update. The pass thread therefore only
//! encodes the image and queues it here. The images are written one by one in the order they were queued, so the files
//! are the ones a write in place leaves. The queue is written to its end before the thread stops, however the run ends.
//!
//! The first image that cannot be written stops the thread. The run reads why at its next update and ends with it.

use std::io;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{Builder, Scope, ScopedJoinHandle};

use crate::persistence::{ProfileStore, StoreError, ValidationError};

/// The pass thread's end of the queue. Dropping it lets the thread finish what is queued and stop.
pub(super) struct SaveQueue {
    pub(super) images: Sender<Vec<u8>>,
    pub(super) failure: Receiver<StoreError>,
}

impl SaveQueue {
    /// Queues `image`, without waiting for the disk.
    pub(super) fn push(&self, image: Vec<u8>) {
        // Only a thread that failed is gone, and `failure` says why.
        drop(self.images.send(image));
    }

    /// Why the thread stopped, once, if an image could not be written.
    pub(super) fn failure(&self) -> Option<StoreError> {
        self.failure.try_recv().ok()
    }
}

/// Starts the thread on `store`, whose images are checked with `validate`. Joining it gives the store back, for the save
/// at the end of the run.
pub(super) fn spawn<'scope>(
    scope: &'scope Scope<'scope, '_>,
    mut store: ProfileStore,
    validate: impl Fn(&[u8]) -> Result<(), ValidationError> + Send + 'scope,
) -> io::Result<(SaveQueue, ScopedJoinHandle<'scope, ProfileStore>)> {
    let (images, queued) = channel::<Vec<u8>>();
    let (failed, failure) = channel();
    let thread = Builder::new().name("osaka-save".to_owned()).spawn_scoped(scope, move || {
        for image in queued {
            if let Err(error) = store.commit(image, &validate) {
                // A run that is already over does not read it.
                drop(failed.send(error));
                break;
            }
        }
        store
    })?;
    Ok((SaveQueue { images, failure }, thread))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{BACKUP, PRIMARY};
    use openosaka_testkit::Scratch;
    use std::sync::Mutex;

    fn valid(bytes: &[u8]) -> Result<(), ValidationError> {
        if bytes.starts_with(b"ok") { Ok(()) } else { Err(ValidationError::Invalid("bad".into())) }
    }

    #[test]
    fn a_slow_disk_holds_no_caller_up_and_every_image_is_written_in_order() {
        let scratch = Scratch::new("save-queue-order");
        let store = ProfileStore::open(&scratch.dir(), &[], false, valid).unwrap();
        let (release, held) = channel::<()>();
        let held = Mutex::new(Some(held));
        std::thread::scope(|scope| {
            // The first check waits for the caller, as a sync waits for the disk.
            let validate = |bytes: &[u8]| {
                if let Some(held) = held.lock().unwrap().take() {
                    held.recv().unwrap();
                }
                valid(bytes)
            };
            let (queue, thread) = spawn(scope, store, validate).unwrap();
            for image in ["ok 1", "ok 2", "ok 3"] {
                queue.push(image.into());
            }
            assert!(queue.failure().is_none());
            assert!(!scratch.dir().join(PRIMARY).exists(), "nothing is written yet, and the caller is here");
            release.send(()).unwrap();
            drop(queue);
            let store = thread.join().unwrap();
            assert_eq!(store.current_image().unwrap().as_slice(), b"ok 3");
        });
        assert_eq!(std::fs::read(scratch.dir().join(PRIMARY)).unwrap(), b"ok 3");
        assert_eq!(std::fs::read(scratch.dir().join(BACKUP)).unwrap(), b"ok 2");
    }

    #[test]
    fn the_first_failure_stops_the_queue_and_is_told_once() {
        let scratch = Scratch::new("save-queue-failure");
        let store = ProfileStore::open(&scratch.dir(), &[], false, valid).unwrap();
        std::thread::scope(|scope| {
            let (queue, thread) = spawn(scope, store, valid).unwrap();
            for image in ["ok 1", "bad", "ok 2"] {
                queue.push(image.into());
            }
            let store = thread.join().unwrap();
            assert_eq!(store.current_image().unwrap().as_slice(), b"ok 1", "nothing is written after a failure");
            assert!(matches!(queue.failure(), Some(StoreError::Validation { .. })));
            assert!(queue.failure().is_none());
            queue.push(b"ok 3".to_vec());
        });
        assert_eq!(std::fs::read(scratch.dir().join(PRIMARY)).unwrap(), b"ok 1");
    }
}
