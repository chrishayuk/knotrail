//! Memory, as the program asks for it.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// An allocator that counts. All memory figures are zero unless the program
/// installs it:
///
/// ```
/// #[global_allocator]
/// static METER: knotrail_qualify::Meter = knotrail_qualify::Meter;
/// ```
///
/// It counts what is asked for on all threads. What the allocator and the
/// system add on top is not in it.
pub struct Meter;
// SAFETY: every call is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(live, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(pointer, layout);
    }
}
impl Meter {
    /// Bytes in use.
    pub fn live() -> usize {
        LIVE.load(Relaxed)
    }
    /// Run something. Returns the most bytes in use at once on top of those at
    /// the start.
    pub fn peak<T>(run: impl FnOnce() -> T) -> (T, usize) {
        let before = Self::live();
        PEAK.store(before, Relaxed);
        let out = run();
        (out, PEAK.load(Relaxed).saturating_sub(before))
    }
}
