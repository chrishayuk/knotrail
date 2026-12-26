//! Structural helpers against plain models that are easy to check by eye.
use knotrail::{
    acyclic::{closes_cycle, Dependencies},
    chain::{follow, Broken, Links},
    compact::{keep, keep_at_most, NotKept, Outside},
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
    type Resident = u64;
    fn resident(&self, node: u64) -> Option<u64> {
        (node < self.existing).then_some(node)
    }
    fn dependents(&self, node: u64) -> impl ExactSizeIterator<Item = Option<u64>> {
        assert!(
            self.resident(node).is_some(),
            "planned nodes have no uses to read"
        );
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

#[test]
fn compact_keys_preserve_planned_identity_and_charge_order() {
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Node {
        Existing(u8),
        Planned(u8),
    }
    use Node::*;
    struct Chain;
    impl Dependencies for Chain {
        type Node = Node;
        type Resident = u8;
        fn resident(&self, node: Node) -> Option<u8> {
            match node {
                Existing(i) => Some(255 - i),
                Planned(_) => None,
            }
        }
        fn dependents(&self, node: Node) -> impl ExactSizeIterator<Item = Option<Node>> {
            let Existing(i) = node else {
                panic!("read of planned row")
            };
            (i == 0).then_some(Some(Existing(1))).into_iter()
        }
    }
    // Existing 1 already depends on existing 0. The new node is distinct
    // from existing 0, even though their local identifiers coincide.
    for end in [0, 1, 2] {
        let plain = Plain::new(3, vec![(1, 0, true)]);
        let mut expected = Vec::new();
        let result = closes_cycle(&plain, [(0, 3), (3, end)], &mut |v, h| {
            expected.push((v, h));
            Ok::<_, Infallible>(())
        });
        let mut actual = Vec::new();
        let plan = [(Existing(0), Planned(0)), (Planned(0), Existing(end as u8))];
        let got = closes_cycle(&Chain, plan, &mut |v, h| {
            actual.push((v, h));
            Ok::<_, Infallible>(())
        });
        assert_eq!(got, Ok(end != 2));
        assert_eq!(got, result);
        assert_eq!(actual, expected);
    }
}

/// Links between nodes below eight, some of which are inside.
struct Line {
    links: Vec<(u64, u64)>,
    inside: u64,
}
impl Links for Line {
    type Node = u64;
    type Error = Broken;
    fn before(&self, node: u64) -> impl Iterator<Item = u64> {
        self.links.iter().filter(move |l| l.1 == node).map(|l| l.0)
    }
    fn after(&self, node: u64) -> impl Iterator<Item = u64> {
        self.links.iter().filter(move |l| l.0 == node).map(|l| l.1)
    }
    fn is_inside(&self, node: u64) -> Result<bool, Broken> {
        Ok(self.inside >> node & 1 == 1)
    }
}
/// Every order that the links allow, found by trying them all.
fn lines(line: &Line, nodes: &[u64]) -> Vec<Vec<u64>> {
    let links = |from: Option<&u64>, to: Option<&u64>| {
        let is_from = |l: &&(u64, u64)| match from {
            Some(from) => l.0 == *from,
            None => line.inside >> l.0 & 1 == 0,
        };
        let is_to = |l: &&(u64, u64)| match to {
            Some(to) => l.1 == *to,
            None => line.inside >> l.1 & 1 == 0,
        };
        line.links.iter().filter(is_from).filter(is_to).count()
    };
    let ends = |n: &u64| {
        let out = line.links.iter().filter(|l| l.0 == *n).count();
        let back = line.links.iter().filter(|l| l.1 == *n).count();
        out <= 1 && back <= 1
    };
    let is_line = |order: &Vec<u64>| {
        let (first, last) = (order.first().unwrap(), order.last().unwrap());
        order.iter().all(ends)
            && order
                .windows(2)
                .all(|w| links(Some(&w[0]), Some(&w[1])) == 1)
            && line.links.iter().filter(|l| l.1 == *first).count() == links(None, Some(first))
            && line.links.iter().filter(|l| l.0 == *last).count() == links(Some(last), None)
    };
    orders(nodes).into_iter().filter(is_line).collect()
}
fn orders(nodes: &[u64]) -> Vec<Vec<u64>> {
    if nodes.is_empty() {
        return vec![vec![]];
    }
    let mut all = vec![];
    for (i, first) in nodes.iter().enumerate() {
        let mut rest = nodes.to_vec();
        rest.remove(i);
        all.extend(
            orders(&rest)
                .into_iter()
                .map(|o| [vec![*first], o].concat()),
        );
    }
    all
}

#[test]
fn a_line_is_found_exactly_when_trying_every_order_finds_one() {
    let (mut found, mut refused) = (0, BTreeSet::new());
    for seed in 0..4_000 {
        let mut r = Random(seed);
        // Five nodes inside and three outside. Start from a line and damage it.
        let mut nodes: Vec<u64> = (0..5).collect();
        (1..5).for_each(|i| nodes.swap(i, r.next(i as u64 + 1) as usize));
        let mut links: Vec<_> = nodes.windows(2).map(|w| (w[0], w[1])).collect();
        links.extend((r.next(2) == 0).then(|| (5, nodes[0])));
        links.extend((r.next(2) == 0).then(|| (nodes[4], 6)));
        for _ in 0..r.next(3) {
            match r.next(2) {
                0 => _ = links.remove(r.next(links.len() as u64) as usize),
                _ => links.push((r.next(8), r.next(8))),
            }
        }
        let inside = 0b11111;
        let line = Line { links, inside };
        nodes.sort_by_key(|_| r.next(100));
        let mut order = vec![];
        let outcome = follow(&line, &nodes, |n| order.push(n));
        match outcome {
            Ok(()) => {
                assert_eq!(lines(&line, &nodes), [order], "{:?}", line.links);
                found += 1;
            }
            Err(e) => {
                assert!(lines(&line, &nodes).is_empty(), "{:?}", line.links);
                refused.insert(e.to_string());
            }
        }
    }
    assert!(found > 200 && refused.len() == 3, "{found} {refused:?}");
    let line = Line {
        links: vec![(0, 1)],
        inside: 1,
    };
    assert_eq!(follow(&line, &[0], |_| ()), Ok(()));
    assert_eq!(follow(&line, &[], |_| ()), Ok(()));
    assert_eq!(follow(&line, &[0, 1], |_| ()), Err(Broken::Outside));
    // Out to 5 and back, a loop beside a line, and nodes given twice.
    let away = [(0, 5), (5, 1)];
    let beside = [(0, 1), (2, 3), (3, 2)];
    let plain = [(0, 1), (1, 2)];
    for (links, nodes, expected) in [
        (&away[..], &[0, 1][..], Broken::Starts),
        (&beside, &[0, 1, 2, 3], Broken::Incomplete),
        (&plain, &[0, 0, 1, 2], Broken::Starts),
        (&plain, &[0, 1, 2, 2], Broken::Incomplete),
    ] {
        let line = Line {
            links: links.to_vec(),
            inside: 0b1111,
        };
        assert_eq!(follow(&line, nodes, |_| ()), Err(expected), "{links:?}");
    }
}

#[test]
fn kept_nodes_take_all_they_reach_and_nothing_else() {
    for seed in 0..2000 {
        let mut r = Random(seed);
        let (start, end) = (r.next(4) as usize, 12);
        let uses: Vec<(usize, usize)> = (0..r.next(16))
            .map(|_| (r.next(end) as usize, r.next(end) as usize))
            .collect();
        let end = end as usize;
        let mut nodes: Vec<usize> = (start..end).filter(|_| r.next(4) == 0).collect();
        let mut wanted: BTreeSet<usize> = nodes.iter().copied().collect();
        // Grow until nothing changes.
        for _ in 0..end {
            let more = uses
                .iter()
                .filter(|u| wanted.contains(&u.0) && u.1 >= start);
            wanted.extend(more.map(|u| u.1).collect::<Vec<_>>());
        }
        nodes.extend(nodes.first().copied());
        let mut asked = vec![];
        let new = keep(start..end, &nodes, |node, reach| {
            asked.push(node);
            uses.iter().filter(|u| u.0 == node).for_each(|u| reach(u.1));
        });
        let new = new.unwrap();
        for most in 0..=wanted.len() + 1 {
            let mut calls = 0;
            let bounded = keep_at_most(most, start..end, &nodes, |node, reach| {
                calls += 1;
                uses.iter().filter(|u| u.0 == node).for_each(|u| reach(u.1));
            });
            let expected = match wanted.len() > most {
                true => Err(NotKept::TooMany),
                false => Ok(new.clone()),
            };
            assert_eq!(bounded, expected);
            assert!(calls <= most);
        }
        asked.sort();
        assert!(asked.iter().eq(&wanted));
        let expected = wanted.iter().copied().zip(start..);
        assert!(new.moves().eq(expected.clone()));
        assert!(expected.clone().all(|(old, n)| new.get(old) == Some(n)));
        assert!((0..start).all(|n| new.get(n) == Some(n)));
        assert!((start..end + 2).all(|n| new.get(n).is_some() == wanted.contains(&n)));
        assert_eq!(new.kept(), wanted.len());
        assert_eq!(new.released(), end - start - wanted.len());
    }
    assert_eq!(keep(2..4, &[2, 4], |_, _| ()), Err(Outside(4)));
    assert_eq!(keep(2..4, &[1], |_, _| ()), Err(Outside(1)));
    let outside = keep_at_most(0, 2..4, &[1], |_, _| ());
    assert_eq!(outside, Err(NotKept::Outside(1)));
}
