//! Structural helpers against plain models that are easy to check by eye.
use knotrail::{
    acyclic::{closes_cycle, Dependencies},
    holders::Holders,
};
use std::{cell::Cell, collections::BTreeSet, convert::Infallible};

struct Random(u64);
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) % below
    }
}

#[test]
fn holders_match_a_plain_list_and_every_change_can_be_undone() {
    for seed in 0..100 {
        let mut r = Random(seed);
        let mut index = Holders::new();
        let mut held: BTreeSet<(u64, u64, u64)> = BTreeSet::new();
        for _ in 0..60 {
            let before = index.clone();
            let (attribute, value, owner) = (r.next(3), r.next(4), r.next(6));
            if r.next(2) == 0 {
                let is_new = held.insert((attribute, value, owner));
                assert_eq!(index.insert(attribute, value, owner), is_new);
                if is_new && r.next(2) == 0 {
                    assert!(index.remove(&attribute, &value, owner));
                    held.remove(&(attribute, value, owner));
                    assert_eq!(index, before);
                }
            } else {
                let was_held = held.remove(&(attribute, value, owner));
                assert_eq!(index.remove(&attribute, &value, owner), was_held);
                if was_held && r.next(2) == 0 {
                    assert!(index.insert(attribute, value, owner));
                    held.insert((attribute, value, owner));
                    assert_eq!(index, before);
                }
            }
            for attribute in 0..3 {
                for value in 0..4 {
                    let all = held.iter().filter(|h| (h.0, h.1) == (attribute, value));
                    let all: Vec<_> = all.map(|h| h.2).collect();
                    assert_eq!(index.of(&attribute, &value).collect::<Vec<_>>(), all);
                }
            }
            assert_eq!(index.is_empty(), held.is_empty());
        }
    }
}

/// Existing nodes come first. A use of another kind is no dependency.
struct Plain {
    existing: u64,
    /// From, to, and whether it is a dependency.
    uses: Vec<(u64, u64, bool)>,
    looked: Cell<u64>,
    is_shortcut_on: bool,
}
impl Dependencies for Plain {
    type Node = u64;
    fn is_planned(&self, node: u64) -> bool {
        node >= self.existing
    }
    fn dependents(&self, node: u64) -> impl ExactSizeIterator<Item = Option<u64>> {
        assert!(!self.is_planned(node), "planned nodes have no uses to read");
        let uses = self.uses.iter().filter(|u| u.1 == node);
        let uses: Vec<_> = uses.map(|u| u.2.then_some(u.0)).collect();
        uses.into_iter()
            .inspect(|_| self.looked.set(self.looked.get() + 1))
    }
    fn is_leaf<S>(&self, node: u64, visit: &mut impl FnMut() -> Result<(), S>) -> Result<bool, S> {
        if !self.is_shortcut_on {
            return Ok(false);
        }
        visit()?;
        Ok(!self.uses.iter().any(|u| u.0 == node && u.2))
    }
}
impl Plain {
    fn new(existing: u64, uses: Vec<(u64, u64, bool)>) -> Self {
        Self {
            existing,
            uses,
            looked: Cell::new(0),
            is_shortcut_on: false,
        }
    }
}
/// Follow every dependency forwards from the end of each planned one.
fn has_cycle(plan: &[(u64, u64)], uses: &[(u64, u64, bool)]) -> bool {
    plan.iter().any(|&(from, to)| {
        let (mut seen, mut todo) = (BTreeSet::new(), vec![to]);
        while let Some(node) = todo.pop() {
            if node == from {
                return true;
            }
            if seen.insert(node) {
                todo.extend(plan.iter().filter(|p| p.0 == node).map(|p| p.1));
                todo.extend(uses.iter().filter(|u| u.0 == node && u.2).map(|u| u.1));
            }
        }
        false
    })
}

#[test]
fn a_backward_check_agrees_with_walking_forwards_and_stops_at_every_step() {
    let mut r = Random(72);
    let mut cycles = 0;
    for round in 0..3000 {
        let mut uses = vec![];
        let mut plan = vec![];
        let density = 4 + r.next(12);
        for from in 0..7 {
            for to in 0..7 {
                if from < 5 && to < 5 && r.next(density) == 0 {
                    uses.push((from, to, r.next(4) > 0));
                }
                if r.next(density) == 0 && (round % 3 > 0 || plan.is_empty()) {
                    plan.push((from, to));
                }
            }
        }
        // The same dependency can be planned twice.
        plan.extend(plan.first().copied());
        let expected = has_cycle(&plan, &uses);
        let mut graph = Plain::new(5, uses);
        let mut charges = vec![];
        let answer = closes_cycle(&graph, plan.iter().copied(), &mut |visits, held| {
            charges.push((visits, held));
            Ok::<_, Infallible>(())
        });
        assert_eq!(answer, Ok(expected));
        cycles += usize::from(expected);
        // Reading is paid for in advance, one visit at a time.
        let visits: u64 = charges.iter().map(|c| c.0).sum();
        assert!(graph.looked.get() <= visits);
        assert!(charges.iter().all(|c| c.0 <= 1));

        for stop in 0..charges.len() {
            let mut told = 0;
            graph.looked.set(0);
            let answer = closes_cycle(&graph, plan.iter().copied(), &mut |visits, held| {
                assert_eq!((visits, held), charges[told]);
                told += 1;
                if told > stop {
                    Err(stop)
                } else {
                    Ok(())
                }
            });
            assert_eq!(answer, Err(stop));
            let paid: u64 = charges[..stop].iter().map(|c| c.0).sum();
            assert!(graph.looked.get() <= paid);
        }
        graph.is_shortcut_on = true;
        let answer = closes_cycle(&graph, plan, &mut |_, _| Ok::<_, Infallible>(()));
        assert_eq!(answer, Ok(expected));
    }
    assert!(
        (300..2700).contains(&cycles),
        "{cycles} of 3000 were cycles"
    );
}

#[test]
fn many_sources_of_one_node_share_what_they_read() {
    const N: u64 = 64;
    let last = 2 * N;
    // Every source has the same chain of dependents behind it.
    let mut uses: Vec<_> = (0..N).map(|source| (N, source, true)).collect();
    uses.extend((N + 1..last).map(|n| (n, n - 1, true)));
    let mut graph = Plain::new(last + 1, uses);
    let plan: Vec<_> = (0..N).map(|source| (source, last)).collect();
    let (mut visits, mut steps) = (0, 0);
    let answer = closes_cycle(&graph, plan.iter().copied(), &mut |n, _| {
        (visits, steps) = (visits + n, steps + 1);
        Ok::<_, Infallible>(())
    });
    assert_eq!((answer, visits), (Ok(false), 2 * N));
    assert!(steps <= 8 * N, "{steps} steps");

    graph.uses.push((last, last - 1, true));
    let answer = closes_cycle(&graph, plan, &mut |_, _| Ok::<_, Infallible>(()));
    assert_eq!(answer, Ok(true));
}
