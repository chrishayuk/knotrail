//! What a tick costs where most results were never asked for.
#![cfg(feature = "compute")]
use knotrail::{
    compute::{Call, Evaluation, Operations, Options, Session},
    ordered2::{commit, Body, Edit, Graph, Store},
    snapshot::{pin, Id, Pin},
};

const OPTIONS: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..Options::DEFAULT
};
const ASKED: Id = 1;

struct Observed;
impl Operations for Observed {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        Ok(call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
/// Results put in doubt by the third tick. Every tick observes one occurrence
/// that nothing reads, and asks for no other.
fn doubted(occurrences: u64) -> usize {
    let body = || Body::new("Observed", 1, &[]).unwrap();
    let edits: Vec<_> = (1..=occurrences)
        .map(|id| Edit::PutNode(id, body()))
        .collect();
    let mut store = Store::new();
    let first = commit(&store, &[], &edits).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut session = Session::new(Observed, &graph, OPTIONS).unwrap();
    let mut doubted = 0;
    for tick in 0..3 {
        session.observe(&graph, [(ASKED, tick)]).unwrap();
        doubted = session.spent().invalidated as usize;
        session.demand(&graph, tick, [ASKED]).unwrap();
        assert_eq!(session.value(tick, ASKED), Some(&tick));
    }
    doubted
}
#[test]
fn a_tick_costs_nothing_for_what_was_never_asked_for() {
    assert_eq!(doubted(1_000), doubted(10));
}
