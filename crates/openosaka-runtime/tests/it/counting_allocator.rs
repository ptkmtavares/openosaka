//! A global allocator that counts the allocations of the thread that asks, for the "no allocation per update" gate.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

pub(crate) struct Counting;

thread_local! {
    // `const` initial value: reading it never allocates, which an allocator's own bookkeeping must not.
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static TOTAL_ALLOCATED_BYTES: Cell<u64> = const { Cell::new(0) };
}

/// Allocations (and reallocations) made by this thread so far.
pub(crate) fn allocations() -> u64 {
    ALLOCATIONS.with(Cell::get)
}

/// Live heap bytes held by allocations made on this thread so far.
pub(crate) fn live_bytes() -> usize {
    LIVE_BYTES.with(|bytes| bytes.get().max(0) as usize)
}

/// Cumulative heap bytes allocated by this thread so far.
pub(crate) fn allocated_bytes() -> u64 {
    TOTAL_ALLOCATED_BYTES.with(Cell::get)
}

fn record_alloc(size: usize) {
    // `try_with`: the counter is gone while the thread shuts down.
    let _ = ALLOCATIONS.try_with(|counter| counter.set(counter.get() + 1));
    let _ = LIVE_BYTES.try_with(|bytes| bytes.set(bytes.get() + size as isize));
    let _ = TOTAL_ALLOCATED_BYTES.try_with(|bytes| bytes.set(bytes.get() + size as u64));
}

fn record_dealloc(size: usize) {
    let _ = LIVE_BYTES.try_with(|bytes| bytes.set(bytes.get() - size as isize));
}

fn record_realloc(old_size: usize, new_size: usize) {
    let _ = ALLOCATIONS.try_with(|counter| counter.set(counter.get() + 1));
    let _ = LIVE_BYTES.try_with(|bytes| bytes.set(bytes.get() - old_size as isize + new_size as isize));
    if new_size > old_size {
        let delta = (new_size - old_size) as u64;
        let _ = TOTAL_ALLOCATED_BYTES.try_with(|bytes| bytes.set(bytes.get() + delta));
    }
}
// SAFETY: every call is forwarded unchanged to the system allocator; the counter is the only addition.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which `System` shares.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        record_dealloc(layout.size());
        // SAFETY: `pointer` and `layout` come from a matching `alloc` of this allocator, that is of `System`.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_realloc(layout.size(), new_size);
        // SAFETY: as for `dealloc` and `alloc`.
        unsafe { System.realloc(pointer, layout, new_size) }
    }
}
