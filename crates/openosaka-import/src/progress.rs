//! How far an import is, and the way to stop it.

use crate::{ImportError, Result};
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// The parts the whole import is counted in.
const WHOLE: u32 = 1_000_000;

/// Shared between the threads that import and the one that shows how far they are.
#[derive(Debug, Default)]
pub struct Progress {
    /// Parts of [`WHOLE`] behind us. It never goes back.
    done: AtomicU32,
    cancelled: AtomicBool,
}

impl Progress {
    /// The share of the work that is done, from 0 to 1.
    pub fn fraction(&self) -> f32 {
        self.done.load(Ordering::Relaxed) as f32 / WHOLE as f32
    }

    /// Asks the import to stop: it ends with [`ImportError::Cancelled`] once the resources being converted are done,
    /// unless it already has them all.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Fails once the import was asked to stop.
    pub(crate) fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) { Err(ImportError::Cancelled) } else { Ok(()) }
    }

    /// Runs `f` over `items` on one thread per core, each taking the next item as soon as it is free (a texture can
    /// cost a hundred times another); results come back in input order, so the output does not depend on the schedule.
    /// `weight` is what an item costs next to the others, and the stage ends with `until` percent of the import done.
    pub(crate) fn par_map<T: Sync, R: Send>(
        &self,
        until: u32,
        items: &[T],
        weight: impl Fn(&T) -> u64 + Sync,
        f: impl Fn(&T) -> Result<R> + Sync,
    ) -> Result<Vec<R>> {
        let from = u64::from(self.done.load(Ordering::Relaxed));
        let share = u64::from(until * (WHOLE / 100)).saturating_sub(from);
        let total = items.iter().map(&weight).sum::<u64>().max(1);
        let finished = AtomicU64::new(0);
        let workers = std::thread::available_parallelism().map_or(1, NonZero::get).min(items.len());
        let next = AtomicUsize::new(0);
        let mut results = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(|| {
                        let mut done = Vec::new();
                        while self.check().is_ok() {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items.get(index) else { break };
                            done.push((index, f(item)));
                            let weight = weight(item);
                            let finished = finished.fetch_add(weight, Ordering::Relaxed) + weight;
                            self.done.fetch_max((from + share * finished / total) as u32, Ordering::Relaxed);
                        }
                        done
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
                .collect::<Vec<_>>()
        });
        // A worker that was told to stop left items undone.
        self.check()?;
        results.sort_unstable_by_key(|&(index, _)| index);
        results.into_iter().map(|(_, result)| result).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_ends_at_its_share_and_keeps_the_order() {
        let progress = Progress::default();
        let items: Vec<u64> = (0..500).collect();
        let doubled = progress.par_map(80, &items, |&item| item, |&item| Ok(item * 2)).unwrap();
        assert!(doubled.iter().zip(&items).all(|(double, item)| *double == item * 2));
        assert_eq!(progress.fraction(), 0.8);
        progress.par_map(100, &items, |_| 1, |_| Ok(())).unwrap();
        assert_eq!(progress.fraction(), 1.0);
    }

    #[test]
    fn cancelling_stops_before_the_next_item() {
        let progress = Progress::default();
        let started = AtomicUsize::new(0);
        let items = [(); 10_000];
        let result = progress.par_map(
            100,
            &items,
            |()| 1,
            |()| {
                started.fetch_add(1, Ordering::Relaxed);
                progress.cancel();
                Ok(())
            },
        );
        assert!(matches!(result, Err(ImportError::Cancelled)));
        let workers = std::thread::available_parallelism().map_or(1, NonZero::get);
        assert!(started.into_inner() <= workers, "each worker ends the item it has and takes no other");
        assert!(progress.fraction() < 1.0);
    }
}
