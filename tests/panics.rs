#![cfg(feature = "compute")]
//! A panic in any call to the consumer leaves a session as it was.
use knotrail::{
    compute::{Call, Operations, Options, Refusal, Session, Trace},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

const SUM: &str = "Sum";
const READS: &str = "READS";
/// Reads one tick back.
const LAGS: &str = "LAGS";
const TICKS: u64 = 3;
const NODES: Id = 5;
const NEVER: u64 = u64::MAX;

/// Adds everything up, and panics after a number of calls of any kind.
struct Fuse(AtomicU64);
impl Fuse {
    fn burn(&self) {
        let left = self.0.load(Relaxed);
        assert!(left > 0, "burnt");
        self.0.store(left - u64::from(left != NEVER), Relaxed);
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
/// A chain in which every other link also reads the tick before, and a second
/// commit that drops the last occurrence and turns one link around.
fn build(store: &mut Store<'_>) -> [Pin; 2] {
    let mut edits = vec![];
    for id in 1..=NODES {
        edits.push(Edit::PutNode(id, Body::new(SUM, 1, &[]).unwrap()));
    }
    for id in 2..=NODES {
        edits.push(Edit::InsertEdge(id, 0, link(id, id - 1, READS)));
        if id % 2 == 0 {
            edits.push(Edit::InsertEdge(id, 1, link(10 + id, id, LAGS)));
        }
    }
    let first = commit(store, &[], &edits).unwrap().admit(store).unwrap();
    let edits = [
        Edit::SetRow(NODES, vec![]),
        Edit::RemoveNode(NODES),
        Edit::InsertEdge(3, 1, link(20, 1, LAGS)),
    ];
    let second = commit(store, &[first], &edits).unwrap();
    [first, second.admit(store).unwrap()]
}
fn session(graph: &Graph<'_>) -> Session<Fuse> {
    let limits = Options {
        operations: 100,
        workers: 1,
        remembered: 100,
        ..Options::DEFAULT
    };
    let mut session = Session::new(Fuse(AtomicU64::new(NEVER)), graph, limits).unwrap();
    for tick in 0..TICKS {
        session.observe(graph, [(1, 10 * tick)]).unwrap();
    }
    session
}
fn everything(session: &Session<Fuse>) -> Vec<(Option<u64>, Option<Pin>)> {
    let places = (0..=TICKS).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    let at = |(tick, id)| {
        let value = session.value(tick, id).copied();
        (value, session.provenance(tick, id))
    };
    places.map(at).collect()
}
type Change = fn(&mut Session<Fuse>, &[Graph<'_>; 2]) -> Result<Trace, Refusal<()>>;

#[test]
fn a_panic_anywhere_leaves_a_session_as_it_was() {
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
        let mut wanted = session(&graphs[0]);
        change(&mut wanted, &graphs).unwrap();
        let wanted = everything(&wanted);
        let mut held = session(&graphs[0]);
        let before = everything(&held);
        let mut panics = 0;
        loop {
            held.operations().0.store(panics, Relaxed);
            let outcome = catch_unwind(AssertUnwindSafe(|| change(&mut held, &graphs)));
            held.operations().0.store(NEVER, Relaxed);
            if let Ok(outcome) = outcome {
                outcome.unwrap();
                break;
            }
            assert!(everything(&held) == before, "after {panics} calls");
            panics += 1;
        }
        assert!(panics > 10);
        assert!(everything(&held) == wanted);
    }
}
