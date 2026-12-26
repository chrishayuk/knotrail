//! What the indexes of owners ask for, against a table of trees: never more at
//! the peak whatever the size happens to be, and not more often either.
use knotrail::{holders::Holders, postings::Postings};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::{BTreeSet, HashMap},
};

/// Counts for each thread, as tests run side by side. Growing in place counts
/// only what is added.
struct Counting;
thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
    static CALLS: Cell<usize> = const { Cell::new(0) };
}
fn count(bytes: isize) {
    LIVE.set(LIVE.get() + bytes);
    PEAK.set(PEAK.get().max(LIVE.get()));
    CALLS.set(CALLS.get() + usize::from(bytes > 0));
}
// SAFETY: every call is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        System.dealloc(pointer, layout);
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size as isize - layout.size() as isize);
        System.realloc(pointer, layout, size)
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The highest number of bytes, and how often memory was asked for.
#[derive(Clone, Copy, Debug)]
struct Cost {
    peak: isize,
    calls: usize,
}
fn cost<T>(build: impl FnOnce() -> T) -> Cost {
    let before = LIVE.get();
    PEAK.set(before);
    CALLS.set(0);
    let built = build();
    let cost = Cost {
        peak: PEAK.get() - before,
        calls: CALLS.get(),
    };
    drop(built);
    cost
}
/// An index with an ordered table: a small table of positions and a list of
/// entries with their hash, each entry a tree of owners.
fn ordered(pairs: &[(i64, usize)]) -> impl Sized {
    let mut table: HashMap<u32, u32> = HashMap::new();
    let mut entries: Vec<(u64, i64, BTreeSet<usize>)> = vec![];
    for (value, owner) in pairs {
        let next = entries.len() as u32;
        let at = *table.entry(*value as u32).or_insert(next);
        if at == next {
            entries.push((0, *value, BTreeSet::new()));
        }
        entries[at as usize].2.insert(*owner);
    }
    (table, entries)
}
fn trees(pairs: &[(i64, usize)]) -> impl Sized {
    let mut values: HashMap<i64, BTreeSet<usize>> = HashMap::new();
    for (value, owner) in pairs {
        values.entry(*value).or_default().insert(*owner);
    }
    values
}
/// Owners come in ascending order, as new nodes do.
fn pairs(values: usize, owners: usize) -> Vec<(i64, usize)> {
    let one = |owner| (0..values).map(move |value| (value as i64, owner));
    (0..owners).flat_map(one).collect()
}

/// A list of more owners than this has become a tree, after a few allocations
/// that a tree from the start would not have needed.
const LISTED: usize = 64;
const MOVED: usize = 5;

#[test]
fn indexes_never_need_more_than_trees_at_any_size() {
    // Around sizes at which a table grows, and between them.
    let sizes = (0..13).flat_map(|power| {
        let full = (8 << power) / 8 * 7;
        [full - 1, full, full + 1, full + full / 2]
    });
    let mut cases = 0;
    for values in sizes {
        for owners in [1, 2, 6, 11, 12, 30, 70] {
            if values * owners > 300_000 {
                continue;
            }
            let pairs = pairs(values, owners);
            let postings = cost(|| {
                let mut postings = Postings::new();
                pairs.iter().for_each(|(v, o)| _ = postings.insert(*v, *o));
                postings
            });
            let holders = cost(|| {
                let mut holders = Holders::new();
                pairs
                    .iter()
                    .for_each(|(v, o)| _ = holders.insert((), *v, *o));
                holders
            });
            let (ordered, trees) = (cost(|| ordered(&pairs)), cost(|| trees(&pairs)));
            let moved = if owners > LISTED { MOVED * values } else { 0 };
            let case = format!("{values} values, {owners} owners");
            // One more list, and one more table with a single attribute.
            assert!(
                postings.peak <= ordered.peak,
                "{case}: {postings:?} {ordered:?}"
            );
            assert!(
                postings.calls <= ordered.calls + moved,
                "{case}: {postings:?} {ordered:?}"
            );
            assert!(
                holders.peak <= trees.peak + 256,
                "{case}: {holders:?} {trees:?}"
            );
            assert!(
                holders.calls <= trees.calls + moved + 1,
                "{case}: {holders:?} {trees:?}"
            );
            cases += 1;
        }
    }
    assert!(cases > 200, "{cases}");
}
