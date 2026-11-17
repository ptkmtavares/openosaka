//! The heap allocations `debug bench` counts per update and per presented frame, and the heap it holds.
//!
//! The binary's global allocator is [`Counting`]: the system allocator behind one relaxed load of a flag. Until a bench
//! run calls [`enable`] that load is all it costs (a normal run, a window, the wallpaper plugin all pay only that). While
//! a run holds the returned [`Enabled`], every allocation also adds to two process-wide counters that [`snapshot`]
//! reads; the bench takes a snapshot before and after each update and each frame, so only the simulation's own work is
//! attributed to it. A count is a call that asks the allocator for memory (`alloc`, `alloc_zeroed`, `realloc`) and its
//! bytes are the size requested, not the memory kept: freeing is not counted and a growing `Vec` counts each growth.
//!
//! A third counter, [`live_bytes`], is what is kept: the bytes requested minus the bytes freed since [`enable`]. A block
//! allocated before counting began and freed after it makes the figure dip below what the heap holds, so it is a net
//! change since counting began, which is what `debug bench --memory` reads per phase of loading.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

/// Whether the counters below move; set by [`enable`], cleared when its guard drops.
static COUNTING: AtomicBool = AtomicBool::new(false);
/// Allocations made while counting.
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
/// Bytes requested by those allocations.
static BYTES: AtomicU64 = AtomicU64::new(0);
/// Bytes allocated minus bytes freed while counting.
static LIVE: AtomicI64 = AtomicI64::new(0);

/// The system allocator that counts while a bench run asks it to.
struct Counting;

/// The size of a block as the signed figure [`LIVE`] adds (a block cannot exceed `isize::MAX`).
fn signed(size: usize) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

/// Adds one allocation of `size` bytes to the counters.
fn note(size: usize) {
    ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    BYTES.fetch_add(u64::try_from(size).unwrap_or(u64::MAX), Ordering::Relaxed);
    LIVE.fetch_add(signed(size), Ordering::Relaxed);
}

// SAFETY: every method forwards to `System` with the layout and pointer it was given, so the `GlobalAlloc` contract is
// `System`'s; the counters are atomics that never allocate, so counting cannot re-enter this allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract for `layout`, which `System` shares.
        let pointer = unsafe { System.alloc(layout) };
        if COUNTING.load(Ordering::Relaxed) && !pointer.is_null() {
            note(layout.size());
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract for `layout`, which `System` shares.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if COUNTING.load(Ordering::Relaxed) && !pointer.is_null() {
            note(layout.size());
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller passes a pointer this allocator returned for `layout`, and every one came from `System`.
        unsafe { System.dealloc(pointer, layout) };
        if COUNTING.load(Ordering::Relaxed) {
            LIVE.fetch_sub(signed(layout.size()), Ordering::Relaxed);
        }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller passes a pointer this allocator returned for `layout` and a valid `new_size`.
        let moved = unsafe { System.realloc(pointer, layout, new_size) };
        if COUNTING.load(Ordering::Relaxed) && !moved.is_null() {
            note(new_size);
            LIVE.fetch_sub(signed(layout.size()), Ordering::Relaxed);
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The allocations counted so far, or the difference of two such readings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Allocated {
    /// Allocation calls.
    pub(crate) count: u64,
    /// Bytes those calls requested.
    pub(crate) bytes: u64,
}

impl Allocated {
    /// What was counted after `earlier` was read.
    pub(crate) fn since(self, earlier: Self) -> Self {
        Self { count: self.count.saturating_sub(earlier.count), bytes: self.bytes.saturating_sub(earlier.bytes) }
    }
}

/// The counters now.
pub(crate) fn snapshot() -> Allocated {
    Allocated { count: ALLOCATIONS.load(Ordering::Relaxed), bytes: BYTES.load(Ordering::Relaxed) }
}

/// The bytes allocated and not freed since [`enable`]: the heap the run has added (see the module note).
pub(crate) fn live_bytes() -> i64 {
    LIVE.load(Ordering::Relaxed)
}

/// Counting stops when this drops.
pub(crate) struct Enabled;

impl Drop for Enabled {
    fn drop(&mut self) {
        COUNTING.store(false, Ordering::Relaxed);
    }
}

/// Starts counting, from zero, until the returned guard drops.
pub(crate) fn enable() -> Enabled {
    ALLOCATIONS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    LIVE.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::Relaxed);
    Enabled
}
