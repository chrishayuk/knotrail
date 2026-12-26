//! Conclusions about a small graph, some of them about what is absent.
use knotrail::watch::{Rule, Ruled, Watches};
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

/// A conclusion about a number rests on that number and, with a value, on
/// `number + value` too.
#[derive(Clone, Debug)]
struct Sums;
const TOPICS: u64 = 9;
const NUMBERS: u64 = 6;
impl Rule for Sums {
    type Conclusion = u64;
    type Value = Option<u64>;
    type Topic = u64;
    fn candidates(&self, topic: &u64) -> impl IntoIterator<Item = u64> {
        // Too many, and the topic's own number twice.
        (0..=*topic).chain([*topic])
    }
    fn rests_on(&self, number: &u64, value: &Option<u64>, topic: &u64) -> bool {
        number == topic || value.is_some_and(|v| number + v == *topic)
    }
}
/// The same conclusions, with their topics spelled out.
fn topics(number: u64, value: Option<u64>) -> impl Iterator<Item = u64> {
    [number].into_iter().chain(value.map(|v| number + v))
}
#[test]
fn a_rule_finds_what_spelled_out_topics_would() {
    let (mut lost, mut kept) = (0, 0);
    for seed in 0..100 {
        let mut r = Random(seed);
        let (mut ruled, mut plain) = (Ruled::new(Sums), Watches::new());
        let mut undo = vec![];
        for _ in 0..200 {
            let (number, topic) = (r.next(NUMBERS), r.next(TOPICS));
            let states = (ruled.iter().map(|(c, v)| (*c, *v)).collect(), plain.clone());
            let (a, b) = match r.next(6) {
                0 => (ruled.changed(&topic), plain.changed(&topic)),
                1 => {
                    let causes = |c: &u64| [(c * 2 + 1) % TOPICS];
                    let a = ruled.changed_through(topic, causes);
                    (a, plain.changed_through(topic, causes))
                }
                2 => (ruled.forget(&number), plain.forget(&number)),
                3 => {
                    // Back by a few steps, the latest first.
                    for _ in 0..r.next(4) {
                        let Some((a, b, before)) = undo.pop() else {
                            break;
                        };
                        ruled.restore(a);
                        plain.restore(b);
                        let now: Vec<_> = ruled.iter().map(|(c, v)| (*c, *v)).collect();
                        assert_eq!((now, plain.clone()), before);
                    }
                    continue;
                }
                _ => {
                    let value = (r.next(2) == 0).then(|| r.next(TOPICS - NUMBERS));
                    let topics = topics(number, value);
                    (ruled.set(number, value), plain.set(number, topics))
                }
            };
            assert!(a.conclusions().eq(b.conclusions()));
            assert_eq!(a.is_empty(), b.is_empty());
            lost += a.conclusions().count();
            undo.push((a, b, states));
            for n in 0..NUMBERS {
                assert_eq!(ruled.holds(&n), plain.holds(&n));
                assert_eq!(ruled.get(&n).is_some(), plain.holds(&n));
            }
            for topic in 0..TOPICS {
                let resting: BTreeSet<_> = ruled.resting_on(&topic).collect();
                assert!(plain.resting_on(&topic).eq(&resting));
                assert_eq!(ruled.affects(&topic), !resting.is_empty());
            }
            assert_eq!(ruled.is_empty(), plain.is_empty());
            kept += ruled.len();
        }
    }
    assert!(lost > 5_000 && kept > 20_000, "{lost} {kept}");
}
#[test]
fn a_panic_in_a_rule_or_its_causes_changes_nothing() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    struct Fails;
    impl Rule for Fails {
        type Conclusion = u64;
        type Value = ();
        type Topic = u64;
        fn candidates(&self, _: &u64) -> impl IntoIterator<Item = u64> {
            (0..5).inspect(|n| assert!(*n < 4))
        }
    }
    let mut ruled = Ruled::new(Fails);
    (0..3).for_each(|n| _ = ruled.set(n, ()));
    for through in [false, true] {
        let outcome = catch_unwind(AssertUnwindSafe(|| match through {
            false => ruled.changed(&1),
            true => ruled.changed_through(1, |c| [*c]),
        }));
        assert!(outcome.is_err() && ruled.len() == 3);
    }
}
