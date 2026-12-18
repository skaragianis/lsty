//! A global allocator that counts, per thread, the allocation calls and
//! the peak of live bytes inside a window.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

/// What a window saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Calls to allocate or reallocate.
    pub calls: u64,
    /// The most bytes live at once, counted from the window's start.
    pub peak: u64,
}

thread_local! {
    static OPEN: Cell<bool> = const { Cell::new(false) };
    static CALLS: Cell<u64> = const { Cell::new(0) };
    static LIVE: Cell<i64> = const { Cell::new(0) };
    static PEAK: Cell<i64> = const { Cell::new(0) };
}

/// Install it with `#[global_allocator]`.
pub struct Counting;

fn grow(bytes: usize) {
    if OPEN.get() {
        CALLS.set(CALLS.get() + 1);
        let live =
            LIVE.get().saturating_add(i64::try_from(bytes).unwrap_or(0));
        LIVE.set(live);
        PEAK.set(PEAK.get().max(live));
    }
}

fn shrink(bytes: usize) {
    if OPEN.get() {
        LIVE.set(LIVE.get() - i64::try_from(bytes).unwrap_or(0));
    }
}

// SAFETY: every call goes to `System`; the counters are thread-local cells
// that never allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        // SAFETY: the caller keeps the contract of `GlobalAlloc::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        // SAFETY: the caller keeps the contract of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        shrink(layout.size());
        // SAFETY: the caller keeps the contract of `dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(
        &self,
        ptr: *mut u8,
        layout: Layout,
        new_size: usize,
    ) -> *mut u8 {
        shrink(layout.size());
        grow(new_size);
        // SAFETY: the caller keeps the contract of `realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Runs `run` and counts what this thread allocated meanwhile.
pub fn measure<T>(run: impl FnOnce() -> T) -> (T, Counts) {
    CALLS.set(0);
    LIVE.set(0);
    PEAK.set(0);
    OPEN.set(true);
    let value = run();
    OPEN.set(false);
    let peak = u64::try_from(PEAK.get()).unwrap_or(0);
    (
        value,
        Counts {
            calls: CALLS.get(),
            peak,
        },
    )
}
