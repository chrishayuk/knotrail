//! Every order against a plain version of it, stopped at every charge.
use knotrail::walk::{walk, Held, Order, Step};
use std::{cell::RefCell, collections::BTreeSet};

type Graph = Vec<Vec<usize>>;
#[derive(Clone, Debug, PartialEq)]
enum Event {
    Charge(Held),
    Visit(usize),
}
/// What the caller does at a node.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Open,
    Closed,
    Goal,
}
struct Random(u64);
impl Random {
    fn next(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % most
    }
}
fn held(seen: &BTreeSet<usize>, waiting: &[usize]) -> Event {
    let mut held = Held::default();
    held.seen = seen.len();
    held.waiting = waiting.len();
    Event::Charge(held)
}
/// The three orders written out one by one, with lists instead of queues.
fn plain(
    graph: &Graph,
    kinds: &[Kind],
    roots: &[usize],
    order: Order,
) -> (Vec<Event>, Option<usize>) {
    let (mut log, mut seen, mut waiting) = (vec![], BTreeSet::new(), vec![]);
    let found = |nodes: &[usize],
                 log: &mut Vec<Event>,
                 seen: &mut BTreeSet<usize>,
                 waiting: &mut Vec<usize>| {
        for node in nodes {
            if order == Order::Depth {
                waiting.push(*node);
                continue;
            }
            log.push(held(seen, waiting));
            if seen.insert(*node) {
                waiting.push(*node);
            }
        }
    };
    found(roots, &mut log, &mut seen, &mut waiting);
    while !waiting.is_empty() {
        let at = if order == Order::Breadth {
            0
        } else {
            waiting.len() - 1
        };
        let node = waiting.remove(at);
        if order == Order::Depth {
            log.push(held(&seen, &waiting));
            if !seen.insert(node) {
                continue;
            }
        }
        log.push(Event::Visit(node));
        match kinds[node] {
            Kind::Open => found(&graph[node], &mut log, &mut seen, &mut waiting),
            Kind::Closed => {}
            Kind::Goal => return (log, Some(node)),
        }
    }
    (log, None)
}
#[test]
fn every_order_matches_a_plain_one_and_stops_at_every_call() {
    let (mut stopped, mut finished) = (0, 0);
    for seed in 1..=400u64 {
        let random = &mut Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let nodes = 1 + random.next(9);
        // Loops, repeats and nodes that point to themselves are all allowed.
        let graph: Graph = (0..nodes)
            .map(|_| (0..random.next(4)).map(|_| random.next(nodes)).collect())
            .collect();
        let kinds: Vec<_> = (0..nodes)
            .map(|_| match random.next(12) {
                0 => Kind::Goal,
                1 | 2 => Kind::Closed,
                _ => Kind::Open,
            })
            .collect();
        let roots: Vec<_> = (0..random.next(4)).map(|_| random.next(nodes)).collect();
        for order in [Order::Breadth, Order::Newest, Order::Depth] {
            let (expected, found) = plain(&graph, &kinds, &roots, order);
            finished += usize::from(found.is_some());
            for most in 0..=expected.len() {
                let log = RefCell::new(vec![]);
                let note = |event| {
                    if log.borrow().len() == most {
                        // Nothing may be called after this.
                        log.borrow_mut().push(event);
                        return Err("enough");
                    }
                    assert!(log.borrow().len() < most);
                    log.borrow_mut().push(event);
                    Ok(())
                };
                let outcome = walk(
                    order,
                    roots.iter().copied(),
                    |held| note(Event::Charge(held)),
                    |node| {
                        note(Event::Visit(node))?;
                        Ok(match kinds[node] {
                            Kind::Open => Step::Into(graph[node].iter().copied()),
                            Kind::Closed => Step::Past,
                            Kind::Goal => Step::Done(node),
                        })
                    },
                );
                if most == expected.len() {
                    assert_eq!((outcome, &*log.borrow()), (Ok(found), &expected));
                } else {
                    assert_eq!(outcome, Err("enough"));
                    assert_eq!(log.borrow()[..], expected[..=most]);
                    stopped += 1;
                }
            }
        }
    }
    assert!(stopped > 5_000 && finished > 100, "{stopped} {finished}");
}
#[test]
fn a_long_line_needs_no_stack() {
    const LENGTH: usize = 1_000_000;
    for order in [Order::Breadth, Order::Newest, Order::Depth] {
        let mut visited = 0;
        let end = walk(
            order,
            [0],
            |_| Ok::<_, ()>(()),
            |node| {
                visited += 1;
                Ok(match node + 1 {
                    LENGTH => Step::Done(node),
                    next => Step::Into([next]),
                })
            },
        );
        assert_eq!((end, visited), (Ok(Some(LENGTH - 1)), LENGTH));
    }
}
