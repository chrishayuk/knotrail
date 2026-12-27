#![cfg(feature = "compute")]
//! A panic in any call to the consumer leaves a session as it was.
use knotrail::{
    compute::{Call, Operations, Options, Refusal, Session, Trace},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use std::{
    collections::HashSet,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Mutex,
    },
    thread::{self, ThreadId},
};

const SUM: &str = "Sum";
const READS: &str = "READS";
/// Reads one tick back.
const LAGS: &str = "LAGS";
const TICKS: u64 = 3;
/// A chain.
const NODES: Id = 5;
/// These all read the first occurrence, so they can run at the same time.
const SIDE_BY_SIDE: std::ops::RangeInclusive<Id> = 21..=28;
const NEVER: u64 = u64::MAX;

/// Adds everything up, and panics after a number of calls of any kind.
struct Fuse {
    left: AtomicU64,
    /// Where calls were made.
    threads: Mutex<HashSet<ThreadId>>,
}
impl Fuse {
    fn burn(&self) {
        self.threads.lock().unwrap().insert(thread::current().id());
        let mut left = self.left.load(Relaxed);
        while left != NEVER {
            assert!(left > 0, "burnt");
            let less = self.left.compare_exchange(left, left - 1, Relaxed, Relaxed);
            match less {
                Ok(_) => break,
                Err(now) => left = now,
            }
        }
    }
}
impl Operations for Fuse {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        self.burn();
        pin(&value.to_le_bytes())
    }
    fn size(&self, _: &u64) -> usize {
        self.burn();
        8
    }
    fn cost(&self, _: &Call<'_, u64>) -> u64 {
        self.burn();
        1
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.burn();
        u64::from(edge.record.label == LAGS)
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        self.burn();
        let inputs = call.inputs.iter().filter_map(|i| i.value());
        Ok(inputs.sum::<u64>() + call.observed.unwrap_or(&call.node.id))
    }
}
fn link(id: Id, target: Id, label: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &[]).unwrap(),
    }
}
/// A chain in which every other link also reads the tick before, occurrences
/// beside it, and a second commit that drops the last link and turns one around.
fn build(store: &mut Store<'_>) -> [Pin; 2] {
    let mut edits = vec![];
    for id in (1..=NODES).chain(SIDE_BY_SIDE) {
        edits.push(Edit::PutNode(id, Body::new(SUM, 1, &[]).unwrap()));
    }
    for id in 2..=NODES {
        edits.push(Edit::InsertEdge(id, 0, link(id, id - 1, READS)));
        if id % 2 == 0 {
            edits.push(Edit::InsertEdge(id, 1, link(10 + id, id, LAGS)));
        }
    }
    for id in SIDE_BY_SIDE {
        edits.push(Edit::InsertEdge(id, 0, link(id, 1, READS)));
    }
    let first = commit(store, &[], &edits).unwrap().admit(store).unwrap();
    let edits = [
        Edit::SetRow(NODES, vec![]),
        Edit::RemoveNode(NODES),
        Edit::InsertEdge(3, 1, link(40, 1, LAGS)),
    ];
    let second = commit(store, &[first], &edits).unwrap();
    [first, second.admit(store).unwrap()]
}
fn session(graph: &Graph<'_>, workers: usize) -> Session<Fuse> {
    let limits = Options {
        operations: 100,
        workers,
        remembered: 100,
        ..Options::DEFAULT
    };
    let fuse = Fuse {
        left: AtomicU64::new(NEVER),
        threads: Mutex::default(),
    };
    let mut session = Session::new(fuse, graph, limits).unwrap();
    for tick in 0..TICKS {
        session.observe(graph, [(1, 10 * tick)]).unwrap();
    }
    session
}
fn everything(session: &Session<Fuse>) -> Vec<(Option<u64>, Option<Pin>)> {
    let nodes = || (1..=NODES).chain(SIDE_BY_SIDE);
    let places = (0..=TICKS).flat_map(|tick| nodes().map(move |id| (tick, id)));
    let at = |(tick, id)| {
        let value = session.value(tick, id).copied();
        (value, session.provenance(tick, id))
    };
    places.map(at).collect()
}
type Change = fn(&mut Session<Fuse>, &[Graph<'_>; 2]) -> Result<Trace, Refusal<()>>;

#[test]
fn a_panic_anywhere_leaves_a_session_as_it_was() {
    assert_eq!(panicking_everywhere(1), 1);
}
/// Which call panics then differs from run to run.
#[test]
fn a_panic_on_any_of_several_workers_leaves_a_session_as_it_was() {
    assert!(panicking_everywhere(4) > 4);
}
/// Returns how many threads made calls.
fn panicking_everywhere(workers: usize) -> usize {
    let mut threads: HashSet<ThreadId> = HashSet::new();
    let mut store = Store::new();
    let graphs = build(&mut store).map(|pin| Graph::open(&store, pin).unwrap());
    let changes: [Change; 5] = [
        |s, [g, _]| s.observe(g, [(1, 7)]),
        |s, [g, _]| s.intervene(g, 0, 1, Some(9)),
        |s, [g, _]| s.withdraw(g, 1, 1),
        |s, [_, h]| s.revise(h),
        |s, [g, _]| s.intervene(g, 1, 3, Some(1)),
    ];
    for change in changes {
        let mut wanted = session(&graphs[0], workers);
        change(&mut wanted, &graphs).unwrap();
        let wanted = everything(&wanted);
        let mut held = session(&graphs[0], workers);
        let before = everything(&held);
        let mut panics = 0;
        loop {
            held.operations().left.store(panics, Relaxed);
            let outcome = catch_unwind(AssertUnwindSafe(|| change(&mut held, &graphs)));
            held.operations().left.store(NEVER, Relaxed);
            if let Ok(outcome) = outcome {
                outcome.unwrap();
                break;
            }
            assert!(everything(&held) == before, "after {panics} calls");
            panics += 1;
        }
        assert!(panics > 10);
        assert!(everything(&held) == wanted);
        threads.extend(held.operations().threads.lock().unwrap().iter());
    }
    threads.len()
}
/// What a session says about its options is what it goes by.
#[test]
fn a_panic_while_options_change_leaves_them_as_they_were() {
    let mut store = Store::new();
    let [pin, _] = build(&mut store);
    let graph = Graph::open(&store, pin).unwrap();
    let mut session = session(&graph, 1);
    session.intervene(&graph, 0, 1, Some(9)).unwrap();
    let remembered = session.remembered();
    assert!(remembered > 0);
    let change = |options: &mut Options| {
        options.remembered = 0;
        options.budget.logical.operations = 0;
        panic!("changed halfway");
    };
    catch_unwind(AssertUnwindSafe(|| session.change_options(change))).unwrap_err();
    assert_eq!(session.options().remembered, 100);
    assert_eq!(session.options().budget.logical.operations, u64::MAX);
    assert_eq!(session.remembered(), remembered);
    session.observe(&graph, [(1, 7)]).unwrap();
}
