//! Decoding the scene's textures on worker threads while the caller uploads them in catalogue order.
//!
//! A texture's decode (UASTC to RGBA8, or to BC7) reads its file and is independent of every other, so it runs on a
//! small pool of scoped threads. The GPU upload stays on the calling thread, in the order of the catalogue, so the
//! result is the one a sequential load gives: the same textures at the same indices, and the first failure in
//! catalogue order is the one reported.
//!
//! Rendering owns pixel decode: scene assets can keep only a checked file reference, and headless simulation
//! needs no decoded pixels. GPU rebuilds decode again. With `graphics.texture_compression = "auto"` a hardware
//! adapter with BC support can transcode block-aligned UASTC to BC7 without expanding to RGBA. Software adapters,
//! lossless textures, images with partial base blocks, the menu overlay and the splash use RGBA8.

use std::{
    sync::{
        Condvar, Mutex, PoisonError,
        mpsc::{self, Receiver},
    },
    thread,
};

use openosaka_content::{Bc7Texture, DecodedTexture, TextureLevels};
use openosaka_scene::scene::NamedTexture;

use crate::RenderError;

/// The most worker threads a texture load uses. Our choice, from measurement (first upload of the scene's 232 textures,
/// 135 of them transcoded to BC7, median of 5 runs on a 12-thread machine): 1 worker 80 ms, 2 workers 57, 4 workers 46,
/// 6 workers 45, 8 workers 48, 12 workers 53. The upload on the calling thread and the few large textures set the floor
/// near 45 ms, so more workers only add resident memory (about 1 MiB of RSS per worker).
const MAX_TEXTURE_WORKERS: usize = 4;

/// Textures per worker that may be decoded and not yet uploaded. Bounds the transient memory of a load to a few
/// textures per worker (the sequential load held one) while keeping every worker busy when an upload waits on the GPU;
/// one per worker left them idle (53 ms against 46 at four workers), four gained nothing.
const LOOKAHEAD_PER_WORKER: usize = 2;

/// A texture decoded for upload.
pub(crate) enum Prepared {
    /// RGBA8 texels.
    Rgba(DecodedTexture),
    /// BC7 blocks transcoded from UASTC.
    Bc7(Bc7Texture),
}

/// Decodes `texture` (reading its file when the scene keeps none in memory): to BC7 blocks when `bc7` is set and the
/// image can be, else to RGBA8. `mipmaps` keeps the whole chain, else level 0.
pub(crate) fn prepare_texture(texture: &NamedTexture, bc7: bool, mipmaps: bool) -> Result<Prepared, RenderError> {
    let levels = TextureLevels::for_mipmaps(mipmaps && !texture.ui);
    let failed = |error: openosaka_content::ContentError| RenderError(format!("{}: {error}", texture.name));
    if bc7 && texture.image.can_transcode_bc7() {
        texture.image.transcode_bc7(levels).map(Prepared::Bc7).map_err(failed)
    } else {
        texture.image.decode(levels).map(Prepared::Rgba).map_err(failed)
    }
}

/// Runs `work` on every item on a pool of threads and hands the results to `accept` on the calling thread, one at a
/// time and in the order of `items`. `accept` stops the load by returning an error, which is returned; items after the
/// failing one may have been decoded already and are dropped.
pub(crate) fn for_each_ordered<T, R, E>(
    items: &[T],
    work: impl Fn(&T) -> R + Sync,
    accept: impl FnMut(usize, R) -> Result<(), E>,
) -> Result<(), E>
where
    T: Sync,
    R: Send,
{
    let workers = thread::available_parallelism().map_or(1, usize::from).min(MAX_TEXTURE_WORKERS);
    pipeline(items, workers, workers * LOOKAHEAD_PER_WORKER, work, accept)
}

/// [`for_each_ordered`] with the pool and the lookahead given: at most `workers` threads (never more than there are
/// items), and an item is started only while fewer than `lookahead` earlier ones are decoded and not yet accepted.
fn pipeline<T, R, E>(
    items: &[T],
    workers: usize,
    lookahead: usize,
    work: impl Fn(&T) -> R + Sync,
    mut accept: impl FnMut(usize, R) -> Result<(), E>,
) -> Result<(), E>
where
    T: Sync,
    R: Send,
{
    let workers = workers.min(items.len());
    if workers == 0 {
        return Ok(());
    }
    let gate = Gate::default();
    let (gate, work) = (&gate, &work);
    thread::scope(|scope| {
        let (sender, results): (_, Receiver<(usize, R)>) = mpsc::channel();
        for _ in 0..workers {
            let sender = sender.clone();
            scope.spawn(move || {
                let _stop_on_panic = StopOnPanic(gate);
                while let Some(index) = gate.claim(items.len(), lookahead) {
                    if sender.send((index, work(&items[index]))).is_err() {
                        return;
                    }
                }
            });
        }
        drop(sender);
        // However this closure ends, workers waiting for room must wake and leave so that the scope can join them.
        let _stop = StopOnDrop(gate);
        let mut waiting: Vec<Option<R>> = std::iter::repeat_with(|| None).take(items.len()).collect();
        for index in 0..items.len() {
            let result = loop {
                if let Some(result) = waiting[index].take() {
                    break result;
                }
                match results.recv() {
                    Ok((done, result)) => waiting[done] = Some(result),
                    // Every worker left before this item arrived: one panicked, and the scope raises it on joining.
                    Err(_) => return Ok(()),
                }
            };
            accept(index, result)?;
            gate.accepted(index + 1);
        }
        Ok(())
    })
}

/// Where the workers are in the item list.
#[derive(Default)]
struct Window {
    /// Items handed to a worker so far: the next one is `claimed`.
    claimed: usize,
    /// Items the caller has accepted, a prefix of the list.
    accepted: usize,
    /// The load is over: no more items are handed out.
    stopped: bool,
}

/// The hand-out of items to workers, bounded by what the caller has accepted.
#[derive(Default)]
struct Gate {
    window: Mutex<Window>,
    changed: Condvar,
}

impl Gate {
    /// The next item a worker may decode, waiting while `lookahead` items past the accepted ones are out; `None` once
    /// every item is claimed or the load is stopped. Nothing panics while the lock is held, so a poisoned lock still
    /// holds a consistent window.
    fn claim(&self, len: usize, lookahead: usize) -> Option<usize> {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if window.stopped || window.claimed >= len {
                return None;
            }
            if window.claimed < window.accepted + lookahead {
                window.claimed += 1;
                return Some(window.claimed - 1);
            }
            window = self.changed.wait(window).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Records that the first `count` items were accepted, which makes room for more.
    fn accepted(&self, count: usize) {
        self.window.lock().unwrap_or_else(PoisonError::into_inner).accepted = count;
        self.changed.notify_all();
    }

    fn stop(&self) {
        self.window.lock().unwrap_or_else(PoisonError::into_inner).stopped = true;
        self.changed.notify_all();
    }
}

/// Stops the hand-out when dropped.
struct StopOnDrop<'a>(&'a Gate);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Stops the hand-out when its thread unwinds, so that the other workers and the caller do not wait for an item that
/// will never come.
struct StopOnPanic<'a>(&'a Gate);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn results_are_accepted_in_item_order_whatever_order_they_finish_in() {
        let items: Vec<u64> = (0..64).collect();
        let mut seen = Vec::new();
        // Early items take longest, so a later one always finishes first.
        let done: Result<(), ()> = pipeline(
            &items,
            4,
            8,
            |&item| {
                thread::sleep(std::time::Duration::from_micros(64 - item));
                item * 2
            },
            |index, doubled| {
                seen.push((index, doubled));
                Ok(())
            },
        );
        assert_eq!(done, Ok(()));
        assert_eq!(seen, (0..64).map(|i| (i, i as u64 * 2)).collect::<Vec<_>>());
    }

    #[test]
    fn the_first_failure_in_item_order_is_the_one_returned_and_stops_the_load() {
        let items: Vec<usize> = (0..200).collect();
        let started = AtomicUsize::new(0);
        let mut accepted = 0;
        let result = pipeline(
            &items,
            3,
            6,
            |&item| {
                started.fetch_add(1, Ordering::Relaxed);
                item
            },
            |index, item| {
                accepted += 1;
                if item == 10 || item == 20 { Err(index) } else { Ok(()) }
            },
        );
        assert_eq!(result, Err(10));
        assert_eq!(accepted, 11, "nothing is accepted after the failure");
        assert!(started.load(Ordering::Relaxed) < 200, "the load stops handing out items");
    }

    #[test]
    fn no_more_than_the_lookahead_is_decoded_ahead_of_the_caller() {
        let items: Vec<usize> = (0..100).collect();
        let (workers, lookahead) = (4, 5);
        let accepted = AtomicUsize::new(0);
        let furthest = AtomicUsize::new(0);
        let done: Result<(), ()> = pipeline(
            &items,
            workers,
            lookahead,
            |&item| {
                let ahead = item.saturating_sub(accepted.load(Ordering::SeqCst));
                furthest.fetch_max(ahead, Ordering::SeqCst);
            },
            |index, ()| {
                // A slow caller: the workers get as far ahead as the window lets them.
                thread::sleep(std::time::Duration::from_micros(200));
                accepted.store(index + 1, Ordering::SeqCst);
                Ok(())
            },
        );
        assert_eq!(done, Ok(()));
        assert!(
            furthest.load(Ordering::SeqCst) < lookahead,
            "an item started {} past the accepted",
            furthest.load(Ordering::SeqCst)
        );
    }

    #[test]
    fn a_panicking_worker_ends_the_load_instead_of_hanging_it() {
        let items: Vec<usize> = (0..50).collect();
        let outcome = std::panic::catch_unwind(|| {
            let _: Result<(), ()> =
                pipeline(&items, 3, 3, |&item| assert_ne!(item, 7, "a worker's own failure"), |_, ()| Ok(()));
        });
        assert!(outcome.is_err(), "the panic reaches the caller");
    }

    #[test]
    fn an_empty_list_and_a_single_item_work() {
        let none: [u8; 0] = [];
        assert_eq!(pipeline::<_, _, ()>(&none, 4, 8, |&b| b, |_, _| Ok(())), Ok(()));
        let mut got = 0;
        let one: Result<(), ()> = pipeline(
            &[5u8],
            4,
            8,
            |&b| b,
            |_, value| {
                got = value;
                Ok(())
            },
        );
        assert_eq!((one, got), (Ok(()), 5));
    }
}
