//! What indexes of owners and cycle checks ask for.
//!
//! Indexes are compared with a table of trees while they are built and while they
//! lose owners again.
use knotrail::{
    acyclic::{closes_cycle, Dependencies},
    compact::keep_at_most,
    holders::Holders,
    postings::Postings,
    watch::{Rule, Ruled},
};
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

/// Bytes that a list and the tree it turns into can take together for a moment.
const TURNING: isize = 1024;

#[test]
fn owners_that_leave_give_their_memory_back() {
    const VALUES: i64 = 300;
    const LEFT: usize = 2;
    for owners in [1, 2, 11, 12, 23, 45, 64, 65, 70, 200] {
        // One value after another gets all its owners and loses most of them.
        let steps = || {
            (0..VALUES).flat_map(move |value| {
                let come = (0..owners).map(move |owner| (value, owner, true));
                come.chain((LEFT..owners).map(move |owner| (value, owner, false)))
            })
        };
        let postings = cost(|| {
            let mut postings = Postings::new();
            for (value, owner, comes) in steps() {
                match comes {
                    true => assert!(postings.insert(value, owner)),
                    false => assert!(postings.remove(&value, owner)),
                }
            }
            postings
        });
        let trees = cost(|| {
            let mut values: HashMap<i64, BTreeSet<usize>> = HashMap::new();
            for (value, owner, comes) in steps() {
                let owners = values.entry(value).or_default();
                match comes {
                    true => assert!(owners.insert(owner)),
                    false => assert!(owners.remove(&owner)),
                }
            }
            values
        });
        assert!(
            postings.peak <= trees.peak + trees.peak / 10 + TURNING,
            "{owners} owners: {postings:?} {trees:?}"
        );
    }
}
#[test]
fn a_second_owner_who_comes_and_goes_needs_no_allocation() {
    let mut postings = Postings::new();
    postings.insert(7, 1);
    let cost = cost(|| {
        for _ in 0..1000 {
            assert!(postings.insert(7, 2));
            assert!(postings.remove(&7, 2));
        }
    });
    assert_eq!(cost.calls, 0);
}

/// Names a node that exists or one that is only planned, so it takes twice the
/// room of an index.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Name {
    Old(usize),
    New(usize),
}
/// A line in which each node depends on the one before it, and a key for what
/// was read.
struct Line<K>(usize, fn(usize) -> K);
impl<K: Copy + Ord> Dependencies for Line<K> {
    type Node = Name;
    type Resident = K;
    fn resident(&self, node: Name) -> Option<K> {
        match node {
            Name::Old(index) => Some((self.1)(index)),
            Name::New(_) => None,
        }
    }
    fn dependents(&self, node: Name) -> impl ExactSizeIterator<Item = Option<Name>> {
        let next = match node {
            Name::Old(index) => Some(index + 1).filter(|next| *next < self.0),
            Name::New(_) => None,
        };
        next.into_iter().map(|next| Some(Name::Old(next)))
    }
}
#[test]
fn a_cycle_check_remembers_only_compact_keys() {
    const NODES: usize = 4096;
    /// What storing full names cost at that size, in bytes.
    const SAVED: isize = 59_928;
    // The first would depend on the last, through all others.
    let plan = [
        (Name::New(0), Name::Old(0)),
        (Name::Old(0), Name::Old(NODES - 1)),
    ];
    let free = |_, _| Ok::<_, ()>(());
    let compact = cost(|| {
        let line = Line(NODES, |index| index);
        assert_eq!(closes_cycle(&line, plan, &mut { free }), Ok(true));
    });
    let full = cost(|| {
        let line = Line(NODES, Name::Old);
        assert_eq!(closes_cycle(&line, plan, &mut { free }), Ok(true));
    });
    assert!(full.peak - compact.peak >= SAVED, "{full:?} {compact:?}");
    assert!(compact.calls <= full.calls);
}

#[test]
fn a_third_owner_can_come_and_go_without_repeated_spills() {
    let mut index = Postings::new();
    index.insert(7, 3usize);
    index.insert(7, 1);
    let measured = cost(|| {
        for _ in 0..1000 {
            assert!(index.insert(7, 2));
            assert!(index.bucket(&7).unwrap().owners().eq([1, 2, 3]));
            assert!(index.remove(&7, 2));
        }
    });
    assert_eq!(measured.calls, 1);
}

#[test]
fn shrinking_parallel_rows_does_not_allocate_at_nine_owners() {
    let mut index = Postings::new();
    for owner in (0..83usize).rev() {
        for key in 0..257 {
            index.insert(key, owner);
        }
    }
    for owner in 0..74 {
        for key in 0..257 {
            assert!(index.remove(&key, owner));
        }
    }
    let measured = cost(|| {
        for key in 0..257 {
            assert!(index.remove(&key, 74));
        }
    });
    assert_eq!(measured.calls, 0);
    assert!(index.iter().all(|p| p.owners().eq(75..83)));
}

/// Removing a whole owner across the index should release excess capacity
/// before the next removal. The largest peak can occur between edits.
#[test]
fn parallel_pruning_releases_spare_list_capacity_before_half_the_owners_leave() {
    const KEYS: usize = 512;
    let mut postings = Postings::new();
    for owner in (0..45usize).rev() {
        for key in 0..KEYS {
            assert!(postings.insert(key, owner));
        }
    }
    let full = LIVE.get();
    for owner in 0..22 {
        for key in 0..KEYS {
            assert!(postings.remove(&key, owner));
        }
    }
    // At least one word per removed owner and key is returned by this point.
    let returned = full - LIVE.get();
    assert!(
        returned >= (KEYS * 22 * size_of::<usize>()) as isize,
        "{returned}"
    );
    assert!(postings.iter().all(|p| p.owners().eq(22..45)));
    for owner in 22..45 {
        for key in 0..KEYS {
            assert!(postings.remove(&key, owner));
        }
    }
    assert_eq!(postings.len(), KEYS);
    assert!(postings.iter().all(|p| p.owners().len() == 0));
}
#[test]
fn a_refusal_to_keep_more_builds_no_table() {
    const RANGE: usize = 1 << 16;
    let refused = cost(|| keep_at_most(0, 0..RANGE, &[7], |_, _| ()).unwrap_err());
    // A bit for each node, and the list of nodes to follow.
    assert!(refused.peak < RANGE as isize / 8 + 128, "{refused:?}");
}
/// Concludes something about a node from whatever touches it.
struct Touched;
impl Rule for Touched {
    type Conclusion = usize;
    type Value = ();
    type Topic = usize;
    fn candidates(&self, node: &usize) -> impl IntoIterator<Item = usize> {
        [*node]
    }
}
#[test]
fn conclusions_under_a_rule_take_no_more_than_a_set_of_them() {
    const NODES: usize = 10_000;
    let set = cost(|| {
        (0..NODES)
            .map(|n| (n * 7919) % NODES)
            .collect::<BTreeSet<_>>()
    });
    let one_by_one = cost(|| {
        let mut set = BTreeSet::new();
        (0..NODES).for_each(|n| _ = set.insert((n * 7919) % NODES));
        set
    });
    let ruled = cost(|| {
        let mut ruled = Ruled::new(Touched);
        (0..NODES).for_each(|n| _ = ruled.set((n * 7919) % NODES, ()));
        ruled
    });
    // One conclusion's worth of room to return what was there before.
    assert!(
        ruled.peak <= one_by_one.peak + 256,
        "{ruled:?} {one_by_one:?} {set:?}"
    );
}
