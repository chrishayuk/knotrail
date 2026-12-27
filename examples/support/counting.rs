//! Counts the bytes that a program asks its allocator for. The allocator and the
//! system add to that, so a process is larger.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
// SAFETY: every call is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(live, Relaxed);
        CALLS.fetch_add(1, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(pointer, layout);
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Bytes in use.
#[allow(dead_code)]
pub fn live() -> usize {
    LIVE.load(Relaxed)
}
/// How often something was asked for.
#[allow(dead_code)]
pub fn calls() -> usize {
    CALLS.load(Relaxed)
}
/// The most in use at once since the last call to this.
#[allow(dead_code)]
pub fn take_peak() -> usize {
    PEAK.swap(live(), Relaxed)
}
