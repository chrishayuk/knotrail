//! A session that knows its ticks from one on only. Each thing that keeps it from answering
//! for an earlier one is tried here without the others, since they overlap: in a whole
//! session one of them can be gone and nobody notices.
use super::super::{past::Past, topics::Declared, *};
use crate::{
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Outgoing, Store},
    Id, Pin,
};
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
};

std::thread_local! {
    /// Whether a session that knows no earlier tick takes its longest delay for zero, as by a
    /// fault in how it finds out about them.
    pub(in crate::compute) static MISSES_DELAYS: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}
/// The first tick that is known.
const SINCE: u64 = 4;
const TICKS: u64 = 6;
const STRANGER: Id = 99;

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
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == "EARLIER")
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.observed.unwrap_or(&call.node.id) + 10 * inputs.sum::<u64>())
    }
}
/// 2 reads 1 at the same tick, and 3 reads 2 one tick back.
fn graph(store: &mut Store<'_>) -> Pin {
    let node = |id| Edit::PutNode(id, Body::new("SUM", 1, &[]).unwrap());
    let reads = |id: Id, target, name| {
        let edge = EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(name, 1, &[]).unwrap(),
        };
        Edit::SetRow(id, vec![edge])
    };
    let edits = [node(1), node(2), node(3)];
    let rows = [reads(2, 1, "NOW"), reads(3, 2, "EARLIER")];
    let all: Vec<Edit> = edits.into_iter().chain(rows).collect();
    commit(store, &[], &all).unwrap().admit(store).unwrap()
}
/// It has the evidence of all ticks, no result, and knows the graphs from [`SINCE`] on.
fn known_since(store: &Store<'_>, pin: Pin, options: Options) -> (Session<Sums>, Arc<AtomicBool>) {
    let graph = Graph::named(store, pin).unwrap();
    let options = Options {
        evaluation: Evaluation::OnDemand,
        ..options
    };
    let mut session = Session::new(Sums, &graph, options).unwrap();
    for tick in 0..TICKS {
        session.observe(&graph, [(1, tick)]).unwrap();
    }
    let asked = Arc::new(AtomicBool::new(false));
    let commits = [(0, pin), (SINCE, pin), (TICKS, pin)];
    session.run_since(store, &commits, asked.clone()).unwrap();
    assert!(!asked.load(Relaxed));
    (session, asked)
}
#[test]
fn whatever_is_not_there_of_an_earlier_tick_is_in_doubt() {
    let mut store = Store::new();
    let pin = graph(&mut store);
    let (mut session, _) = known_since(&store, pin, Options::DEFAULT);
    // No other mark is left that could say so.
    for tick in 0..TICKS {
        (1..=3).for_each(|id| session.state.unmark((tick, id)));
    }
    let stale = &session.state.stale;
    for tick in 0..TICKS {
        assert_eq!(stale.contains((tick, STRANGER)), tick < SINCE, "{tick}");
        assert!(!stale.contains((tick, 1)), "{tick}");
    }
}
#[test]
fn topics_of_an_earlier_tick_are_not_answered() {
    let mut store = Store::new();
    let pin = graph(&mut store);
    let (mut session, _) = known_since(&store, pin, Options::DEFAULT);
    let declared = Declared::default();
    session.state.set_topics(1, &(0..TICKS), &declared);
    for tick in 0..TICKS {
        let of = session.state.topics.of(1, tick);
        assert_eq!(matches!(of, Past::Unlooked), tick < SINCE, "{tick}");
    }
}
/// With the topics open, only this stands before what is computed.
#[test]
fn nothing_is_computed_at_an_earlier_tick() {
    let mut store = Store::new();
    let pin = graph(&mut store);
    for held_ticks in [u64::MAX, 1] {
        let options = Options {
            held_ticks,
            ..Options::DEFAULT
        };
        for (tick, id) in (0..TICKS).flat_map(|tick| (1..=3).map(move |id| (tick, id))) {
            let (mut session, asked) = known_since(&store, pin, options.clone());
            session.state.topics.known_since(0);
            let graph = Graph::named(&store, pin).unwrap();
            let done = session.evaluate(&graph, BTreeSet::from([(tick, id)]));
            // 3 at the first known tick reads the one before.
            let is_before = tick < SINCE || (tick, id) == (SINCE, 3);
            assert_eq!(done.is_err(), is_before, "{tick} {id} {done:?}");
            assert_eq!(asked.load(Relaxed), is_before, "{tick} {id}");
        }
    }
}
