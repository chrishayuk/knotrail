//! The outgoing index against a plain list of uses.
use knotrail::outgoing::{Outgoing, Related};
use std::{cell::Cell, panic::AssertUnwindSafe};

type Kind = u8;
/// Few enough that repeats and empty relationships are common.
const KINDS: Kind = 4;
const EDITS: usize = 80;

thread_local! {
    /// How often a relationship was read.
    static LOOKS: Cell<usize> = const { Cell::new(0) };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Use {
    kind: Kind,
    /// Repeats, so that equal uses occur.
    target: u8,
}
impl Related for Use {
    type Kind = Kind;
    fn kind(&self) -> Kind {
        LOOKS.with(|looks| looks.set(looks.get() + 1));
        self.kind
    }
}
fn looks(read: impl FnOnce()) -> usize {
    LOOKS.with(|looks| looks.set(0));
    read();
    LOOKS.with(Cell::get)
}
/// A small deterministic generator. Quality does not matter here.
struct Random(u64);
impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % bound
    }
    fn kind(&mut self) -> Kind {
        self.below(KINDS.into()) as Kind
    }
    fn each(&mut self) -> Use {
        Use {
            kind: self.kind(),
            target: self.below(3) as u8,
        }
    }
}
fn build(list: &[Use]) -> Outgoing<Use> {
    let mut row = Outgoing::EMPTY;
    list.iter().for_each(|each| row.push(*each));
    row
}
fn agree(row: &Outgoing<Use>, list: &[Use]) {
    assert_eq!(row.as_slice(), list);
    // Equality covers the index, so no edit may leave a trace in it.
    assert_eq!(*row, build(list));
    for kind in 0..=KINDS {
        let is_kind = |(_, each): &(usize, &Use)| each.kind == kind;
        let expected: Vec<_> = list.iter().enumerate().filter(is_kind).collect();
        assert_eq!(row.of(kind).len(), expected.len());
        assert!(row.slots(kind).eq(expected.iter().map(|e| e.0)));
        assert!(row.of(kind).eq(expected.iter().map(|e| e.1)));
        assert!(row.of(kind).rev().eq(expected.iter().rev().map(|e| e.1)));
    }
}

#[test]
fn random_edits_match_a_plain_list_and_undo_exactly() {
    for seed in 0..200 {
        let mut random = Random(seed);
        let (mut row, mut list) = (Outgoing::EMPTY, vec![]);
        for _ in 0..EDITS {
            let (old, before) = (row.clone(), list.clone());
            let new = random.each();
            match random.below(8) {
                0..=3 => {
                    row.push(new);
                    list.push(new);
                    agree(&row, &list);
                    let mut undone = row.clone();
                    assert_eq!(undone.pop(), Some(new));
                    assert_eq!(undone, old);
                }
                4 => {
                    let slot = random.below(list.len() + 1);
                    let replaced = row.replace(slot, new);
                    assert_eq!(replaced, before.get(slot).copied().ok_or(new));
                    if let Ok(was) = replaced {
                        list[slot] = new;
                        agree(&row, &list);
                        let mut undone = row.clone();
                        assert_eq!(undone.replace(slot, was), Ok(new));
                        assert_eq!(undone, old);
                    }
                }
                5 => {
                    let kind = new.kind;
                    let mut removed = vec![];
                    row.remove(kind, |before, each| removed.push((before, each)));
                    list.retain(|each| each.kind != kind);
                    agree(&row, &list);
                    let count = before.iter().filter(|each| each.kind == kind).count();
                    assert_eq!(removed.len(), count);
                    let mut undone = row.clone();
                    undone.restore(removed.into_iter());
                    assert_eq!(undone, old);
                }
                6 => {
                    let target = |each: &mut Use| each.target ^= 1;
                    row.update(target);
                    list.iter_mut().for_each(target);
                }
                _ => {
                    let kind = |each: &mut Use| each.kind = (each.kind + each.target) % KINDS;
                    row.update(kind);
                    list.iter_mut().for_each(kind);
                }
            }
            agree(&row, &list);
        }
    }
}
#[test]
fn a_visit_looks_only_at_the_slots_it_reports() {
    let mut random = Random(7);
    let list: Vec<_> = (0..21).map(|_| random.each()).collect();
    let row = build(&list);
    for wanted in [
        [None; 3],
        [Some(0), None, Some(2)],
        [Some(1), Some(1), Some(KINDS)],
    ] {
        for from in (0..=list.len() + 1).chain([usize::MAX]) {
            let rest = list.get(from..).unwrap_or_default();
            let hit = |each: &Use| wanted.contains(&Some(each.kind)).then_some(*each);
            let mut expected: std::collections::VecDeque<_> = rest.iter().map(hit).collect();
            let mut visits = row.visits(wanted, from);
            for turn in 0.. {
                assert_eq!(visits.len(), expected.len());
                let is_front = turn % 2 == 0;
                let mut seen = None;
                let count = looks(|| {
                    seen = if is_front {
                        visits.next()
                    } else {
                        visits.next_back()
                    }
                });
                let next = match is_front {
                    true => expected.pop_front(),
                    false => expected.pop_back(),
                };
                assert_eq!(seen.map(|hit| hit.copied()), next);
                assert_eq!(count, usize::from(next.is_some()));
                if next.is_none() {
                    break;
                }
            }
        }
    }
    // A selective read never looks at uses, only at the index.
    assert_eq!(looks(|| assert!(row.of(1).count() < list.len())), 0);
}
#[test]
fn a_bad_restore_changes_nothing() {
    let each = Use { kind: 0, target: 0 };
    let row = build(&[each; 2]);
    for wrong in [vec![(3, each)], vec![(1, each), (0, each)]] {
        let mut row = row.clone();
        let restore = AssertUnwindSafe(|| row.restore(wrong.into_iter()));
        assert!(std::panic::catch_unwind(restore).is_err());
        assert_eq!(row, build(&[each; 2]));
    }
}
/// An edit that ends in a panic part of the way. What is there afterwards is
/// what the index knows.
#[test]
fn a_panic_in_a_callback_leaves_the_index_right() {
    let mut random = Random(3);
    let (mut stopped_restores, mut whole) = (0, 0);
    for _ in 0..200 {
        let list: Vec<_> = (0..12).map(|_| random.each()).collect();
        let full = build(&list);
        let turn = random.below(4);
        let fuse = || {
            let mut left = turn;
            move || {
                assert!(left > 0, "burnt");
                left -= 1;
            }
        };
        let stopped = |edit: &dyn Fn(&mut Outgoing<Use>)| {
            let mut row = full.clone();
            let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| edit(&mut row)));
            agree(&row, row.as_slice());
            (outcome.is_err(), row)
        };
        // The use at which it stops may have changed by then.
        let (is_err, row) = stopped(&|row| {
            let mut burn = fuse();
            row.update(|each| {
                each.kind = (each.kind + 1) % KINDS;
                burn();
            });
        });
        assert!(is_err);
        for (slot, (new, old)) in row.as_slice().iter().zip(&list).enumerate() {
            assert_eq!(new.kind != old.kind, slot <= turn);
        }
        // Whatever was not handed over stays.
        let count = full.of(1).len();
        let (is_err, row) = stopped(&|row| {
            let mut burn = fuse();
            row.remove(1, |_, _| burn());
        });
        assert_eq!(is_err, count > turn);
        assert_eq!(row.of(1).len(), count.saturating_sub(turn + 1));
        assert_eq!(row.as_slice().len(), list.len() - count.min(turn + 1));
        // The uses are read twice before anything moves, and then once more.
        let removed = std::cell::RefCell::new(vec![]);
        let mut rest = full.clone();
        rest.remove(1, |before, each| removed.borrow_mut().push((before, each)));
        let reads = Cell::new(0);
        let limit = 2 * count + 1 + turn;
        let restore = |row: &mut Outgoing<Use>| {
            row.restore(removed.borrow().iter().map(|entry| {
                reads.set(reads.get() + 1);
                assert!(reads.get() <= limit, "burnt");
                *entry
            }));
        };
        let mut row = rest.clone();
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| restore(&mut row)));
        agree(&row, row.as_slice());
        match outcome {
            Ok(()) => {
                assert_eq!(row, full);
                whole += 1;
            }
            Err(_) => stopped_restores += 1,
        }
    }
    assert!(
        stopped_restores > 20 && whole > 20,
        "{stopped_restores} {whole}"
    );
}
