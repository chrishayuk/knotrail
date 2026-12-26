//! Postings against a plain list of values in order of arrival.
use knotrail::postings::{Posting, Postings};
use std::collections::BTreeSet;

struct Random(u64);
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) % below
    }
}

#[test]
fn values_keep_their_place_until_it_is_released() {
    let (mut kept_empty, mut came_back) = (0, 0);
    for seed in 0..200 {
        let mut r = Random(seed);
        let mut postings = Postings::new();
        let mut plain: Vec<(u64, BTreeSet<u64>)> = vec![];
        let mut released = BTreeSet::new();
        for _ in 0..80 {
            let (value, owner) = (r.next(6), r.next(4));
            let at = plain.iter().position(|p| p.0 == value);
            match r.next(6) {
                0 | 1 => {
                    let at = at.unwrap_or_else(|| {
                        came_back += usize::from(released.contains(&value));
                        plain.push((value, BTreeSet::new()));
                        plain.len() - 1
                    });
                    let is_new = plain[at].1.insert(owner);
                    assert_eq!(postings.insert(value, owner), is_new);
                }
                2 | 3 => {
                    let was_held = at.is_some_and(|at| plain[at].1.remove(&owner));
                    assert_eq!(postings.remove(&value, owner), was_held);
                }
                4 => {
                    let was_held = at.is_some_and(|at| plain[at].1.remove(&owner));
                    assert_eq!(postings.remove_and_release(value, owner), was_held);
                    if let Some(at) = at.filter(|at| was_held && plain[*at].1.is_empty()) {
                        plain.remove(at);
                        released.insert(value);
                    }
                }
                _ => {
                    let unheld = at.filter(|at| plain[*at].1.is_empty());
                    assert_eq!(postings.release(&value), unheld.is_some());
                    if let Some(at) = unheld {
                        plain.remove(at);
                        released.insert(value);
                    }
                }
            }
            kept_empty += plain.iter().filter(|p| p.1.is_empty()).count();
            assert_eq!(postings.len(), plain.len());
            let all = postings.iter().map(|p| (*p.value, p.owners().collect()));
            assert!(all.eq(plain.iter().cloned()));
            // Places alone give the same order.
            let mut found: Vec<_> = (0..6).filter_map(|v| postings.get(&v)).collect();
            found.sort_by_key(|p| p.place);
            let order = found.iter().map(|p| *p.value);
            assert!(order.eq(plain.iter().map(|p| p.0)));
        }
    }
    // Both must be common, or this says little.
    assert!(
        kept_empty > 1_000 && came_back > 100,
        "{kept_empty} {came_back}"
    );
}

#[test]
fn borrowed_hits_keep_input_order_on_ties_and_need_no_second_lookup() {
    use knotrail::postings::Bucket;
    use std::mem::size_of;
    type Pair = (&'static str, u32);
    assert_eq!(size_of::<(&Bucket<u32>, &Pair)>(), 2 * size_of::<usize>());
    let mut index = Postings::<String, u32>::new();
    index.insert("z".into(), 3);
    index.insert("z".into(), 1);
    index.insert("a".into(), 2);
    let inputs = [("a", 7), ("z", 5), ("missing", 4), ("z", 8)];
    let mut hits: Vec<_> = inputs
        .iter()
        .filter_map(|p| Some((index.bucket(p.0)?, p)))
        .collect();
    hits.sort_by_key(|(bucket, _)| bucket.place());
    let owners = hits
        .iter()
        .flat_map(|(bucket, p)| bucket.owners().map(move |o| (p.1, o)));
    assert!(owners.eq([(5, 1), (5, 3), (8, 1), (8, 3), (7, 2)]));
    let original = index.bucket("a").unwrap().place();
    assert!(index.remove("a", 2));
    assert_eq!(index.bucket("a").unwrap().owners().len(), 0);
    assert_eq!(index.bucket("a").unwrap().place(), original);
    assert!(index.release("a"));
    assert!(index.bucket("a").is_none());
    index.insert("a".into(), 2);
    assert!(index.bucket("a").unwrap().place() > original);
}

#[test]
fn only_removing_the_last_owner_releases_a_place() {
    let mut index = Postings::new();
    assert!(!index.remove_and_release("a", 1));
    index.insert("a", 1);
    index.insert("a", 2);
    index.insert("b", 3);
    let first = index.bucket("a").unwrap().place();
    assert!(index.remove_and_release("a", 1));
    assert!(!index.remove_and_release("a", 1));
    let held = index.bucket("a").unwrap();
    assert_eq!(held.place(), first);
    assert!(held.owners().eq([2]));
    assert!(index.remove("a", 2));
    assert!(!index.remove_and_release("a", 2));
    assert_eq!(index.bucket("a").unwrap().place(), first);
    index.insert("a", 2);
    assert!(index.remove_and_release("a", 2));
    assert!(index.bucket("a").is_none());
    assert_eq!(index.len(), 1);
    index.insert("a", 1);
    assert!(index.iter().map(|p| *p.value).eq(["b", "a"]));
}

#[test]
fn occupied_removal_hashes_the_key_once() {
    use std::{
        cell::Cell,
        hash::{Hash, Hasher},
    };
    thread_local! {static HASHES: Cell<usize> = const {Cell::new(0)};}
    #[derive(PartialEq, Eq)]
    struct Key(u32);
    impl Hash for Key {
        fn hash<H: Hasher>(&self, state: &mut H) {
            HASHES.set(HASHES.get() + 1);
            self.0.hash(state);
        }
    }
    let mut index = Postings::new();
    index.insert(Key(7), 1);
    index.insert(Key(7), 2);
    for (owner, expected) in [(0, false), (1, true), (2, true)] {
        HASHES.set(0);
        assert_eq!(index.remove_and_release(Key(7), owner), expected);
        assert_eq!(HASHES.get(), 1);
    }
}

#[test]
fn reservation_preserves_arrival_and_empty_buckets() {
    let mut index = Postings::new();
    index.try_reserve(4096).unwrap();
    assert!(index.is_empty());
    for i in (0..4096).rev() {
        assert!(index.insert(i, 42));
    }
    assert!(index.remove(&4095, 42));
    let before = index.bucket(&4095).unwrap().place();
    index.reserve(4096);
    assert!(index.try_reserve(usize::MAX).is_err());
    assert_eq!(index.bucket(&4095).unwrap().owners().len(), 0);
    assert_eq!(index.bucket(&4095).unwrap().place(), before);
    assert!(index.insert(4095, 7));
    assert!(index.insert(4096, 9));
    assert!(index
        .iter()
        .map(|p| *p.value)
        .eq((0..4096).rev().chain([4096])));
}

#[test]
fn many_values_at_once_equal_one_after_another() {
    let (mut at_once, mut each) = (Postings::new(), Postings::new());
    for owner in 0..40u64 {
        // Some are new, some known and one comes twice.
        let values: Vec<u64> = (owner..owner * 2 + 3).chain([owner]).collect();
        for value in &values {
            each.insert(*value, owner);
        }
        at_once.insert_all(values, owner);
        at_once.remove_and_release(owner, owner);
        each.remove_and_release(owner, owner);
        let list = |postings: &Postings<u64, u64>| -> Vec<(u64, u64, Vec<u64>)> {
            let one = |p: Posting<'_, u64, u64>| (*p.value, p.place, p.owners().collect());
            postings.iter().map(one).collect()
        };
        assert_eq!(list(&at_once), list(&each));
    }
}
/// Hashing again is how a table that grows shows.
#[test]
fn a_miss_does_not_grow_the_table() {
    use std::{
        cell::Cell,
        hash::{Hash, Hasher},
    };
    thread_local! {static HASHES: Cell<usize> = const {Cell::new(0)};}
    #[derive(PartialEq, Eq)]
    struct Key(u32);
    impl Hash for Key {
        fn hash<H: Hasher>(&self, state: &mut H) {
            HASHES.set(HASHES.get() + 1);
            self.0.hash(state);
        }
    }
    let mut index = Postings::new();
    for n in 0..500 {
        index.insert(Key(n), 1);
        HASHES.set(0);
        assert!(!index.remove_and_release(Key(1000), 1));
        assert!(!index.remove_and_release(Key(n), 2));
        assert!(HASHES.get() <= 4, "{} after {n}", HASHES.get());
    }
}
