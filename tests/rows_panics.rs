#![cfg(feature = "compute")]
//! A consumer that panics while a session looks at another graph leaves nothing behind
//! that it said of that graph.
use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use std::panic::{catch_unwind, AssertUnwindSafe};

const SOURCE: Id = 1;
const TARGET: Id = 2;
const READER: Id = 3;
const PANICS: Id = 4;

/// How a target is read depends on the number in it, and for one reader there is no
/// answer if that is odd.
struct Ops;
fn number(node: &Occurrence<'_>) -> u64 {
    match node.record.get("n") {
        Some(Value::Uint(n)) => n,
        _ => 0,
    }
}
impl Operations for Ops {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        if number(target).is_multiple_of(2) {
            return Dependence::History;
        }
        assert!(edge.owner != PANICS, "no rule for this");
        Dependence::Value
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        Ok(match call.node.id {
            SOURCE => *call.observed.unwrap_or(&0),
            // The same whatever it reads, so that only its history changes.
            TARGET => 0,
            _ => call.inputs.iter().filter_map(|input| input.value()).sum(),
        })
    }
}
fn put(id: Id, n: u64) -> Edit {
    Edit::PutNode(id, Body::new("N", 1, &[("n", Value::Uint(n))]).unwrap())
}
fn reads(id: Id, target: Id) -> Edit {
    let edge = EdgeDecl {
        id: id * 10,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new("R", 1, &[]).unwrap(),
    };
    Edit::SetRow(id, vec![edge])
}
#[test]
fn a_panic_leaves_no_answer_of_another_graph() {
    let mut store = Store::new();
    let mut edits: Vec<Edit> = (SOURCE..=PANICS).map(|id| put(id, 0)).collect();
    edits.extend([
        reads(TARGET, SOURCE),
        reads(READER, TARGET),
        reads(PANICS, TARGET),
    ]);
    let first = commit(&store, &[], &edits).unwrap();
    let first = first.admit(&mut store).unwrap();
    let odd = commit(&store, &[first], &[put(TARGET, 1)]).unwrap();
    let odd = odd.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let run = |is_tried: bool| {
        let mut session = Session::new(Ops, &graph, Options::DEFAULT).unwrap();
        for value in [1, 2] {
            session.observe(&graph, [(SOURCE, value)]).unwrap();
        }
        if is_tried {
            let to = Graph::open(&store, odd).unwrap();
            let revise = || session.revise(&to).map(|_| ());
            assert!(catch_unwind(AssertUnwindSafe(revise)).is_err());
            assert_eq!(session.revision(), first);
        }
        session.observe(&graph, [(SOURCE, 3)]).unwrap();
        session.intervene(&graph, 0, SOURCE, Some(9)).unwrap();
        let checked = session.check(&graph, 0..3).unwrap();
        let said = |tick, id| (session.cause(tick, id), session.provenance(tick, id));
        let places = (0..3).flat_map(|tick| (SOURCE..=PANICS).map(move |id| (tick, id)));
        let all: Vec<_> = places.map(|(tick, id)| said(tick, id)).collect();
        (format!("{checked:?}"), all)
    };
    assert!(run(true) == run(false));
}
