//! Opening with an index and results that are settled. Nobody has been asked
//! about the occurrences behind them, and some of those read an earlier tick.
use super::{super::*, State};
use crate::{
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Store, Value},
    Id, Pin,
};
use std::collections::BTreeSet;

struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        crate::pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &crate::ordered2::Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == "EARLIER")
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.observed.unwrap_or(&call.node.id) + 10 * inputs.sum::<u64>())
    }
}
fn reads(id: Id, target: Id, name: &str) -> Edit {
    let edge = EdgeDecl {
        id: 10 * id + target,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(name, 1, &[]).unwrap(),
    };
    Edit::SetRow(id, vec![edge])
}
const NODES: u64 = 5;
/// Only 3 depends on what 2 was, and 4 on what 3 is.
fn first() -> Vec<Edit> {
    let node = |id| Edit::PutNode(id, Body::new("SUM", 1, &[("a", Value::Uint(id))]).unwrap());
    let rows = [
        reads(2, 1, "NOW"),
        reads(3, 2, "EARLIER"),
        reads(4, 3, "NOW"),
    ];
    (1..=NODES).map(node).chain(rows).collect()
}
fn admit(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    commit(store, parents, edits).unwrap().admit(store).unwrap()
}
/// How results are taken over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Taken {
    /// Nothing is in doubt.
    Whole,
    /// Everything is in doubt first, and then all but one are not.
    OneByOne,
    /// The first is in doubt, and all that rest on it are not.
    Above,
}
/// Open again with an index of the graph, and take over all results as settled.
fn open(old: Session<Sums>, graph: &Graph<'_>, options: Options, taken: Taken) -> Session<Sums> {
    let mut new = Session::new(Sums, graph, options).unwrap();
    assert!(new.is_indexed() && new.state.delays.readers.is_empty());
    let State {
        evidence,
        revisions,
        results,
        ..
    } = old.state;
    (new.state.evidence, new.state.revisions) = (evidence, revisions);
    new.state.results = results;
    let settled = match taken {
        Taken::Whole => return new,
        Taken::OneByOne => 1..NODES,
        Taken::Above => 2..NODES + 1,
    };
    new.state.doubt_everything(graph.commit(), NODES);
    settled.for_each(|id| new.state.settle_between(id, 0, u64::MAX));
    new
}
type Seen = Vec<(Option<u64>, Option<Pin>, Option<Pin>)>;
fn seen(session: &mut Session<Sums>, graph: &Graph<'_>) -> Seen {
    let ticks = session.ticks();
    for tick in 0..ticks {
        session.demand(graph, tick, 1..=NODES).unwrap();
    }
    let places = (0..ticks).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    let look = |(tick, id)| {
        let value = session.value(tick, id).copied();
        (value, session.cause(tick, id), session.provenance(tick, id))
    };
    places.map(look).collect()
}
/// An observation that changes 1 and so 2 at the last tick is followed by a tick
/// in which only 3 can tell, and by one in which nothing changes.
#[test]
fn whoever_reads_an_earlier_tick_is_followed_after_opening_with_settled_results() {
    let edits = [
        None,
        // Another reader comes, the only one goes, and it reads something else.
        Some(reads(5, 2, "EARLIER")),
        Some(Edit::SetRow(3, vec![])),
        Some(reads(3, 1, "EARLIER")),
    ];
    let mut cases = 0;
    for edit in &edits {
        for taken in [Taken::Whole, Taken::OneByOne, Taken::Above] {
            for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
                for (is_edited_first, times) in [(true, 1), (false, 1), (true, 2), (false, 2)] {
                    let case =
                        format!("{edit:?} {taken:?} {evaluation:?} {is_edited_first} {times}");
                    let mut store = Store::new();
                    let tip = admit(&mut store, &[], &first());
                    let edits: Vec<_> = edit.clone().into_iter().collect();
                    let next = match edits.is_empty() {
                        true => tip,
                        false => admit(&mut store, &[tip], &edits),
                    };
                    let mut index = |tip| {
                        let graph = Graph::open(&store, tip).unwrap();
                        let index = DeclaredIndex::build(&Sums, &graph).unwrap();
                        index.admit(&mut store).unwrap()
                    };
                    let [old_index, new_index] = [tip, next].map(&mut index);
                    let before = Graph::open(&store, tip).unwrap();
                    let after = Graph::open(&store, next).unwrap();
                    let options = |index| Options {
                        index: Some(index),
                        needs_index: true,
                        evaluation,
                        ..Options::DEFAULT
                    };
                    let plain = || Session::new(Sums, &before, Options::DEFAULT).unwrap();
                    let mut session = plain();
                    session.observe(&before, [(1, 4)]).unwrap();
                    session.observe(&before, [(1, 5)]).unwrap();
                    if is_edited_first {
                        session.revise(&after).unwrap();
                    }
                    let (mut graph, mut index) = match is_edited_first {
                        true => (after, new_index),
                        false => (before, old_index),
                    };
                    for _ in 0..times {
                        session = open(session, &graph, options(index), taken);
                    }
                    if !is_edited_first {
                        session.revise(&after).unwrap();
                        (graph, index) = (after, new_index);
                    }
                    let mut cold = plain();
                    cold.revise(&graph).unwrap();
                    cold.observe(&graph, [(1, 4)]).unwrap();
                    cold.observe(&graph, [(1, 5)]).unwrap();
                    for ticks in 0..2 {
                        session.observe(&graph, []).unwrap();
                        cold.observe(&graph, []).unwrap();
                        let found = seen(&mut session, &graph);
                        assert_eq!(found, seen(&mut cold, &graph), "{case} {ticks}");
                        if times == 2 {
                            session = open(session, &graph, options(index), taken);
                        }
                    }
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 96);
}
/// Only what the index says about readers is read, and only once.
#[test]
fn nobody_else_is_learned_for_a_tick() {
    let mut store = Store::new();
    let tip = admit(&mut store, &[], &first());
    let graph = Graph::open(&store, tip).unwrap();
    let index = DeclaredIndex::build(&Sums, &graph).unwrap();
    let index = index.admit(&mut store).unwrap();
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sums, &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, []).unwrap();
    let options = Options {
        index: Some(index),
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    let mut session = open(session, &graph, options, Taken::Whole);
    session.observe(&graph, []).unwrap();
    let base = session.state.base.as_ref().unwrap();
    let known: Vec<Id> = (1..=NODES).filter(|id| base.is_known(*id)).collect();
    assert_eq!((known, base.has_readers), (vec![3], true));
    assert_eq!(session.state.delays.readers, BTreeSet::from([3]));
}
