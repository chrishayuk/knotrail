//! What a pack of a few hundred bytes can make a reader ask for.
#![cfg(feature = "dense")]
use knotrail::ordered2::dense_lab;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

/// Counts for the thread that reads.
struct Counting;
thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}
// SAFETY: every call is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.set(LIVE.get() + layout.size() as isize);
        PEAK.set(PEAK.get().max(LIVE.get()));
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.set(LIVE.get() - layout.size() as isize);
        System.dealloc(pointer, layout);
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Two chunks with eight records, where each says that it has 4,737,024 of a property that
/// is described once. A reader that made them took 1.6 GB.
const PACK: &str = "\
    4b54534547303034014e000280c0840900040001000200080100010101020103010401050106010701000200\
    000100010004028090a102000000000000000100010004028090a102000000000000000100010004028090a1\
    02000000000000000100010004028090a102000000000000000100010004028090a102000000000000000100\
    010004028090a102000000000000000100010004028090a102000000000000000100010004028090a1020000\
    0000000001010101010101010101010101010101010101010101010101010101010101010202020202020202\
    0202020202020202020202020202020202020202020202020000000001000000000000000000000008000000\
    0000000002000000000000000100000000000000b40000000000000034010000000000004b54534547303034\
";
const ID: &str = "\
    79a3980cd83b26d20ae98884ea7bb233421b43697d211033d3473b1536b8914a\
";

fn bytes(hex: &str) -> Vec<u8> {
    let byte = |at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
    (0..hex.len()).step_by(2).map(byte).collect()
}
#[test]
fn a_small_pack_cannot_ask_for_much_memory() {
    const ENOUGH: isize = 1 << 20;
    let (pack, id) = (bytes(PACK), bytes(ID).try_into().unwrap());
    let before = LIVE.get();
    PEAK.set(before);
    assert!(dense_lab::read(&pack, id, &[[1; 32]]).is_err());
    let peak = PEAK.get() - before;
    assert!(peak < ENOUGH, "{peak} bytes");
}
