//! Conclusions about a small graph, some of them about what is absent.
use knotrail::watch::Watches;
use std::collections::BTreeSet;

type Node = u64;
const NODES: Node = 7;
const KINDS: u64 = 2;

struct Random(u64);
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) % below
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Topic {
    /// Uses of one kind that lead to a node, present or not.
    Into(Node, u64),
    OutOf(Node),
    /// Whether another node counts as free.
    Free(Node),
}
type Uses = BTreeSet<(Node, u64, Node)>;

/// A node is free if nothing of kind 0 uses it and nothing it uses is free.
/// Uses go to smaller nodes only, so this ends. Reports what it looked at.
fn is_free(uses: &Uses, node: Node, look: &mut dyn FnMut(Topic)) -> bool {
    look(Topic::Into(node, 0));
    if uses.iter().any(|u| (u.1, u.2) == (0, node)) {
        return false;
    }
    look(Topic::OutOf(node));
    let mut used = uses.iter().filter(|u| u.0 == node).map(|u| u.2);
    used.all(|other| {
        look(Topic::Free(other));
        !is_free(uses, other, &mut |_| ())
    })
}
struct Kept {
    uses: Uses,
    watches: Watches<Node, Topic>,
    answers: Vec<bool>,
}
impl Kept {
    fn new() -> Self {
        let mut kept = Self {
            uses: Uses::new(),
            watches: Watches::new(),
            answers: vec![false; NODES as usize],
        };
        (0..NODES).for_each(|n| kept.conclude(n));
        kept
    }
    fn conclude(&mut self, node: Node) {
        let mut topics = vec![];
        self.answers[node as usize] = is_free(&self.uses, node, &mut |t| topics.push(t));
        assert!(self.watches.set(node, topics).is_empty());
    }
}

#[test]
fn conclusions_that_still_hold_are_right_after_every_change() {
    let (mut kept_count, mut gone_count) = (0, 0);
    for seed in 0..200 {
        let mut r = Random(seed);
        let mut kept = Kept::new();
        for _ in 0..40 {
            let from = 1 + r.next(NODES - 1);
            let edge = (from, r.next(KINDS), r.next(from));
            if !kept.uses.remove(&edge) {
                kept.uses.insert(edge);
            }
            let before = kept.watches.clone();
            let first = Topic::Into(edge.2, edge.1);
            let free = |n: &Node| [Topic::Free(*n)];
            let into = kept.watches.changed_through(first, free);
            let between = kept.watches.clone();
            let out = kept.watches.changed_through(Topic::OutOf(from), free);
            if r.next(4) == 0 {
                // Take it back, the latest first.
                let (mut watches, uses) = (kept.watches.clone(), &mut kept.uses);
                watches.restore(out);
                assert_eq!(watches, between);
                watches.restore(into);
                assert_eq!(watches, before);
                if !uses.remove(&edge) {
                    uses.insert(edge);
                }
                kept.watches = watches;
            }
            for node in 0..NODES {
                let answer = is_free(&kept.uses, node, &mut |_| ());
                if kept.watches.holds(&node) {
                    assert_eq!(kept.answers[node as usize], answer);
                    kept_count += 1;
                } else {
                    kept.conclude(node);
                    gone_count += 1;
                }
            }
        }
    }
    // Both must be common, or this says little.
    assert!(
        kept_count > 10_000 && gone_count > 10_000,
        "{kept_count} {gone_count}"
    );
}

#[test]
fn both_directions_agree_and_nothing_empty_remains() {
    let mut r = Random(1);
    let mut watches: Watches<u64, u64> = Watches::new();
    let mut plain: Vec<(u64, BTreeSet<u64>)> = vec![];
    for _ in 0..5000 {
        let (conclusion, topic) = (r.next(6), r.next(6));
        let before = watches.clone();
        match r.next(5) {
            0 => {
                let gone = watches.changed(&topic);
                let is_affected = |p: &(u64, BTreeSet<u64>)| p.1.contains(&topic);
                let affected = plain.iter().filter(|p| is_affected(p)).map(|p| p.0);
                let affected: BTreeSet<u64> = affected.collect();
                assert!(gone.conclusions().eq(&affected));
                plain.retain(|p| !is_affected(p));
            }
            1 => {
                // Any call can be undone, also one that concluded something new.
                let gone = match r.next(3) {
                    0 => watches.set(conclusion, [topic, r.next(6)]),
                    1 => watches.forget(&conclusion),
                    _ => watches.changed_through(topic, |c| [*c]),
                };
                watches.restore(gone);
                assert_eq!(watches, before);
            }
            2 => {
                let was_held = watches.holds(&conclusion);
                assert_eq!(watches.forget(&conclusion).is_empty(), !was_held);
                plain.retain(|p| p.0 != conclusion);
            }
            _ => {
                let topics: BTreeSet<u64> = (0..r.next(4)).map(|_| r.next(6)).collect();
                _ = watches.set(conclusion, topics.clone());
                plain.retain(|p| p.0 != conclusion);
                plain.push((conclusion, topics));
            }
        }
        for n in 0..6 {
            let topics = plain.iter().find(|p| p.0 == n);
            assert_eq!(watches.holds(&n), topics.is_some());
            assert!(watches.topics(&n).eq(topics.iter().flat_map(|p| &p.1)));
            let resting = plain.iter().filter(|p| p.1.contains(&n)).map(|p| p.0);
            assert!(watches.resting_on(&n).eq(&resting.collect::<BTreeSet<_>>()));
        }
    }
    (0..6).for_each(|n| _ = watches.forget(&n));
    assert_eq!(watches, Watches::new());
}

#[test]
fn a_circle_is_followed_once() {
    let mut watches = Watches::new();
    for n in 0..3 {
        _ = watches.set(n, [(n + 1) % 3]);
    }
    let gone = watches.changed_through(0, |n| [*n]);
    assert!(gone.conclusions().eq(&[0, 1, 2]) && watches.is_empty());
}

#[test]
fn a_panic_in_the_callers_code_changes_nothing() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let mut watches: Watches<u64, u64> = Watches::new();
    _ = watches.set(10, [1]);
    _ = watches.set(20, [10]);
    let before = watches.clone();
    let mut fails = |body: &mut dyn FnMut(&mut Watches<u64, u64>)| {
        let outcome = catch_unwind(AssertUnwindSafe(|| body(&mut watches)));
        assert!(outcome.is_err());
        assert_eq!(watches, before);
    };
    fails(&mut |w| _ = w.changed_through(1, |_| -> [u64; 1] { panic!("no causes") }));
    fails(&mut |w| _ = w.set(10, (0..3).inspect(|t| assert!(*t < 2))));
}
