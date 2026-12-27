#![cfg(feature = "ordered2")]
//! Compare every answer with a plain second way to find it.
#[path = "random/congruential.rs"]
mod random;

use knotrail::{
    ordered2::{
        analysis::{order, path, reach, Direction, Unordered},
        commit, Body, EdgeDecl, Edit, Graph, Outgoing, Store,
    },
    Error, Id,
};
use random::Random;
use std::{collections::BTreeSet, time::Instant};

const NOW: &str = "NOW";
const LATER: &str = "LATER";
const ENOUGH: u64 = u64::MAX;

fn is_now(edge: &Outgoing<'_>) -> bool {
    edge.record.label == NOW
}
/// One use of the plain model.
#[derive(Clone, Copy, Debug)]
struct Use {
    owner: Id,
    slot: usize,
    target: Id,
    is_now: bool,
}
/// Occurrences in ascending order and uses by owner and slot.
#[derive(Debug, Default)]
struct Model {
    nodes: Vec<Id>,
    uses: Vec<Use>,
}
impl Model {
    fn new(rows: impl IntoIterator<Item = (Id, Vec<(Id, bool)>)>) -> Self {
        let mut model = Self::default();
        for (owner, row) in rows {
            model.nodes.push(owner);
            for (slot, (target, is_now)) in row.into_iter().enumerate() {
                model.uses.push(Use {
                    owner,
                    slot,
                    target,
                    is_now,
                });
            }
        }
        model
    }
    /// Up to eight occurrences with scattered IDs. Rows can be empty, repeat a
    /// target and lead to their owner.
    fn random(random: &mut Random) -> Self {
        let count = 1 + random.draw() % 8;
        let most = 1 + random.draw() % 3;
        let mut nodes = BTreeSet::new();
        while (nodes.len() as u64) < count {
            nodes.insert(1 + random.draw() % 50);
        }
        let nodes: Vec<Id> = nodes.into_iter().collect();
        let rows = nodes.iter().map(|owner| {
            let is_empty = random.draw().is_multiple_of(3);
            let row = (0..=random.draw() % most).map(|_| {
                let target = nodes[(random.draw() % count) as usize];
                (target, !random.draw().is_multiple_of(4))
            });
            (*owner, row.filter(|_| !is_empty).collect())
        });
        Self::new(rows.collect::<Vec<_>>())
    }
    fn store(&self) -> (Store<'static>, [u8; 32]) {
        let mut edits = vec![];
        let body = |label| Body::new(label, 1, &[]).unwrap();
        let mut uses = self.uses.iter().enumerate().peekable();
        for node in &self.nodes {
            edits.push(Edit::PutNode(*node, body("Op")));
            let mut row = vec![];
            while let Some((i, each)) = uses.next_if(|(_, each)| each.owner == *node) {
                row.push(EdgeDecl {
                    // Edge IDs run against the order of the uses.
                    id: (self.uses.len() - i) as Id,
                    target: each.target,
                    port: 0,
                    weight: 1.0,
                    body: body(if each.is_now { NOW } else { LATER }),
                });
            }
            edits.push(Edit::SetRow(*node, row));
        }
        let mut store = Store::new();
        let tip = commit(&store, &[], &edits).unwrap();
        let tip = tip.admit(&mut store).unwrap();
        (store, tip)
    }
    fn row(&self, owner: Id) -> impl Iterator<Item = Use> + '_ {
        self.uses.iter().copied().filter(move |u| u.owner == owner)
    }
    /// One step along the uses that count, in the documented order.
    fn next(&self, id: Id, direction: Direction) -> Vec<Id> {
        let counted = self.uses.iter().filter(|u| u.is_now);
        match direction {
            Direction::Inputs => counted
                .filter(|u| u.owner == id)
                .map(|u| u.target)
                .collect(),
            Direction::Readers => counted
                .filter(|u| u.target == id)
                .map(|u| u.owner)
                .collect(),
        }
    }
    /// Level by level.
    fn reach(&self, from: &[Id], direction: Direction) -> Vec<Id> {
        let mut found: Vec<Id> = vec![];
        let mut level = from.to_vec();
        while !level.is_empty() {
            let mut next = vec![];
            for id in level {
                if !found.contains(&id) {
                    found.push(id);
                    next.extend(self.next(id, direction));
                }
            }
            level = next;
        }
        found
    }
    /// Pairs of reader and read, however far apart. Nothing about order.
    fn closure(&self) -> BTreeSet<(Id, Id)> {
        let counted = self.uses.iter().filter(|u| u.is_now);
        let mut pairs: BTreeSet<_> = counted.map(|u| (u.owner, u.target)).collect();
        for middle in &self.nodes {
            for from in &self.nodes {
                for to in &self.nodes {
                    if pairs.contains(&(*from, *middle)) && pairs.contains(&(*middle, *to)) {
                        pairs.insert((*from, *to));
                    }
                }
            }
        }
        pairs
    }
    /// Try every way of a given length, lower slots first.
    fn way(&self, from: Id, to: Id, length: usize) -> Option<Vec<(Id, usize)>> {
        if length == 0 {
            return (from == to).then(Vec::new);
        }
        self.row(from).filter(|u| u.is_now).find_map(|u| {
            let rest = self.way(u.target, to, length - 1)?;
            Some([vec![(u.owner, u.slot)], rest].concat())
        })
    }
    /// The lowest ID that has all it reads, again and again.
    fn order(&self) -> Option<Vec<Id>> {
        let mut placed: Vec<Id> = vec![];
        while placed.len() < self.nodes.len() {
            let is_next = |id: &&Id| {
                let mut inputs = self.next(**id, Direction::Inputs).into_iter();
                !placed.contains(id) && inputs.all(|input| placed.contains(&input))
            };
            placed.push(*self.nodes.iter().find(is_next)?);
        }
        Some(placed)
    }
}
/// The answer with exactly this many uses to read, and a refusal with fewer.
fn within<T: PartialEq + std::fmt::Debug, E: PartialEq + std::fmt::Debug + From<Error>>(
    needed: usize,
    ask: impl Fn(u64) -> Result<T, E>,
) -> Result<T, E> {
    for limit in 0..needed as u64 {
        assert_eq!(ask(limit), Err(Error::Limit.into()), "{limit} of {needed}");
    }
    let answer = ask(needed as u64);
    assert_eq!(answer, ask(ENOUGH));
    answer
}
fn is_known_cycle(model: &Model, cycle: &[Id]) -> bool {
    let next = cycle.iter().cycle().skip(1);
    let is_used =
        |(owner, target): (&Id, &Id)| model.next(*owner, Direction::Inputs).contains(target);
    let once: BTreeSet<_> = cycle.iter().collect();
    once.len() == cycle.len()
        && cycle.first() == once.first().copied()
        && cycle.iter().zip(next).all(is_used)
}

#[test]
fn random_graphs_agree_with_plain_searches_at_every_limit() {
    let mut random = Random(7);
    let (mut cycles, mut long_cycles, mut ways, mut parted, mut delayed) = (0, 0, 0, 0, 0);
    for _ in 0..4000 {
        let model = Model::random(&mut random);
        let (store, tip) = model.store();
        let graph = Graph::open(&store, tip).unwrap();
        let mut any = || model.nodes[random.draw() as usize % model.nodes.len()];
        let (a, b) = (any(), any());
        let starts = [a, b, a];
        let closure = model.closure();

        for direction in [Direction::Inputs, Direction::Readers] {
            let expected = model.reach(&starts, direction);
            let is_reached = |id: &&Id| {
                let mut starts = starts.iter();
                starts.any(|start| match direction {
                    Direction::Inputs => start == *id || closure.contains(&(*start, **id)),
                    Direction::Readers => start == *id || closure.contains(&(**id, *start)),
                })
            };
            let all: BTreeSet<_> = model.nodes.iter().filter(is_reached).collect();
            assert_eq!(all, expected.iter().collect(), "{model:?}");
            let needed = match direction {
                Direction::Inputs => expected.iter().map(|id| model.row(*id).count()).sum(),
                Direction::Readers => {
                    // Uses that do not count are found and read too.
                    let to = model.uses.iter().filter(|u| expected.contains(&u.target));
                    let owners: BTreeSet<_> = to.clone().map(|u| u.owner).collect();
                    let rows = owners.iter().map(|id| model.row(*id).count());
                    to.count() + rows.sum::<usize>()
                }
            };
            let found = within(needed, |limit| {
                reach(&graph, starts, direction, is_now, limit)
            });
            assert_eq!(found, Ok(expected), "{direction:?} {starts:?} {model:?}");
        }

        let expected = (0..=model.nodes.len()).find_map(|length| model.way(a, b, length));
        let visited = model.reach(&[a], Direction::Inputs);
        let last = expected.as_ref().map(|way| way.last().map(|(id, _)| *id));
        let read = match last {
            Some(None) => 0,
            Some(Some(last)) => 1 + visited.iter().position(|id| *id == last).unwrap(),
            None => visited.len(),
        };
        let needed = visited[..read]
            .iter()
            .map(|id| model.row(*id).count())
            .sum();
        let found = within(needed, |limit| path(&graph, a, b, is_now, limit)).unwrap();
        let slots = |way: Vec<Outgoing<'_>>| way.iter().map(|e| (e.owner, e.slot)).collect();
        assert_eq!(found.map(slots), expected, "{a} {b} {model:?}");
        ways += usize::from(expected.is_some_and(|way| way.len() > 1));

        let found = within(model.uses.len(), |limit| order(&graph, is_now, limit));
        let has_cycle = model.nodes.iter().any(|id| closure.contains(&(*id, *id)));
        match (model.order(), found) {
            (Some(expected), Ok(found)) => {
                assert_eq!(found, expected, "{model:?}");
                assert!(!has_cycle);
                delayed += usize::from(order(&graph, |_| true, ENOUGH).is_err());
            }
            (None, Err(Unordered::Cycle(cycle))) => {
                assert!(
                    has_cycle && is_known_cycle(&model, &cycle),
                    "{cycle:?} {model:?}"
                );
                cycles += 1;
                long_cycles += usize::from(cycle.len() > 2);
            }
            other => panic!("{other:?} {model:?}"),
        }
        parted += usize::from(model.reach(&model.nodes[..1], Direction::Inputs).len() == 1);
    }
    // Each kind of graph came up often enough to mean something.
    for count in [cycles, long_cycles, ways, parted, delayed] {
        assert!(
            count > 100,
            "{cycles} {long_cycles} {ways} {parted} {delayed}"
        );
    }
}
#[test]
fn unknown_occurrences_are_refused() {
    let (store, tip) = Model::new([(1, vec![(2, true)]), (2, vec![])]).store();
    let graph = Graph::open(&store, tip).unwrap();
    for direction in [Direction::Inputs, Direction::Readers] {
        for from in [vec![9], vec![1, 9]] {
            let found = reach(&graph, from, direction, is_now, ENOUGH);
            assert_eq!(found, Err(Error::Missing));
        }
        assert_eq!(reach(&graph, [], direction, is_now, 0), Ok(vec![]));
    }
    for (from, to) in [(1, 9), (9, 1), (9, 9)] {
        assert_eq!(path(&graph, from, to, is_now, ENOUGH), Err(Error::Missing));
    }
    let (store, tip) = Model::default().store();
    let graph = Graph::open(&store, tip).unwrap();
    assert_eq!(order(&graph, is_now, 0), Ok(vec![]));
}
#[test]
fn a_cycle_is_named_without_what_only_leads_to_it() {
    // 1 reads the cycle and 9 is read by it.
    let model = Model::new([
        (1, vec![(4, true)]),
        (3, vec![(9, true), (4, true)]),
        (4, vec![(4, false), (7, true)]),
        (7, vec![(3, true)]),
        (9, vec![]),
    ]);
    let (store, tip) = model.store();
    let graph = Graph::open(&store, tip).unwrap();
    let refused = order(&graph, is_now, ENOUGH).unwrap_err();
    assert_eq!(refused, Unordered::Cycle(vec![3, 4, 7]));
    assert_eq!(refused.to_string(), "a cycle: 3 reads 4 reads 7 reads 3");
}
/// A path from the highest ID down to 1, closed to a ring or not.
fn line(length: Id, is_ring: bool) -> Model {
    Model::new((1..=length).map(|id| match id {
        1 => (id, vec![(length, is_ring)]),
        _ => (id, vec![(id - 1, true)]),
    }))
}
/// On a stack that recursion would use up at once.
fn follow_a_line(length: Id) {
    let (store, tip) = line(length, false).store();
    let graph = Graph::open(&store, tip).unwrap();
    std::thread::scope(|scope| {
        let small = std::thread::Builder::new().stack_size(256 << 10);
        let all = || {
            let up: Vec<Id> = (1..=length).collect();
            let down: Vec<Id> = (1..=length).rev().collect();
            assert_eq!(order(&graph, is_now, length).as_ref(), Ok(&up));
            let inputs = reach(&graph, [length], Direction::Inputs, is_now, length);
            assert_eq!(inputs, Ok(down.clone()));
            let readers = reach(&graph, [1], Direction::Readers, is_now, 2 * length);
            assert_eq!(readers, Ok(up));
            let way = path(&graph, length, 1, is_now, length).unwrap().unwrap();
            assert!(way
                .iter()
                .map(|edge| edge.owner)
                .eq(down[..down.len() - 1].iter().copied()));
            // The last use closes a ring.
            let ring = order(&graph, |_| true, length);
            let mut around = down;
            around.rotate_right(1);
            assert_eq!(ring, Err(Unordered::Cycle(around)));
        };
        small.spawn_scoped(scope, all).unwrap().join().unwrap();
    });
}
#[test]
fn a_long_path_takes_no_recursion() {
    follow_a_line(50_000);
}
#[test]
#[ignore = "takes minutes without optimisation"]
fn a_path_of_a_million_takes_no_recursion() {
    follow_a_line(1_000_000);
}
/// Prints what the guide states. Run it by hand, in release mode.
#[test]
#[ignore = "a measurement"]
fn costs_at_a_million() {
    const NODES: Id = 1_000_000;
    let mut random = Random(1);
    // Each reads two that come before it, so that almost all are connected.
    let rows = (1..=NODES).map(|id| {
        let row = (0..2)
            .filter(|_| id > 1)
            .map(|_| (1 + random.draw() % (id - 1), true));
        (id, row.collect())
    });
    let (store, tip) = Model::new(rows.collect::<Vec<_>>()).store();
    let graph = Graph::open(&store, tip).unwrap();
    let most = 4 * NODES;
    for round in 0..3 {
        let timed = |name: &str, ask: &dyn Fn() -> usize| {
            let began = Instant::now();
            let found = ask();
            println!("round {round} {name}: {found} in {:?}", began.elapsed());
        };
        let reached = |from, direction| reach(&graph, [from], direction, is_now, most);
        timed("order", &|| order(&graph, is_now, most).unwrap().len());
        timed("inputs of the last", &|| {
            reached(NODES, Direction::Inputs).unwrap().len()
        });
        timed("readers of the first", &|| {
            reached(1, Direction::Readers).unwrap().len()
        });
        timed("readers of the last", &|| {
            reached(NODES, Direction::Readers).unwrap().len()
        });
        timed("path to the first", &|| {
            path(&graph, NODES, 1, is_now, most).unwrap().unwrap().len()
        });
        timed("inputs of the last, 1,000 uses allowed", &|| {
            let refused = reach(&graph, [NODES], Direction::Inputs, is_now, 1000);
            usize::from(refused.is_ok())
        });
    }
}
