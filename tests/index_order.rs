#![cfg(feature = "compute")]
//! A session that takes its order from an index stops where one does that
//! worked it out.
mod indexed;

use indexed::*;
use knotrail::{
    compute::{Options, OrderIndex, Session, Trace},
    ordered2::{Graph, Store},
    Id, Pin,
};
use std::collections::BTreeSet;

fn stopping(graph: &Graph<'_>, order: Option<Pin>) -> (Session<Desk>, u64) {
    let options = Options { order, ..LIMITS };
    let mut session = Session::new(Desk::default(), graph, options).unwrap();
    assert!(session.skip_provenance(graph).unwrap());
    let looked = session.spent().physical.reads;
    (session, looked)
}
#[test]
fn an_order_from_an_index_never_differs_from_one_worked_out() {
    let (mut calls, mut stopped) = (0, 0);
    for seed in 1..80 {
        let (mut random, mut store) = (Random(seed), Store::new());
        let mut tip = build(&mut store, &[], &first(&mut random));
        let graph = Graph::open(&store, tip).unwrap();
        let Some(index) = OrderIndex::build(&Desk::default(), &graph).unwrap() else {
            continue;
        };
        let index = index.admit(&mut store).unwrap();
        let graph = Graph::open(&store, tip).unwrap();
        let (mut plain, looked) = stopping(&graph, None);
        let (mut indexed, indexed_looked) = stopping(&graph, Some(index));
        assert!(looked > 0 && indexed_looked == 0);
        for _ in 0..16 {
            if random.draw() % 3 == 0 {
                let before = Graph::open(&store, tip).unwrap();
                let edits = edits(&mut random, &before, &BTreeSet::new());
                tip = build(&mut store, &[tip], &edits);
            }
            let graph = Graph::open(&store, tip).unwrap();
            let nodes = graph.nodes().unwrap();
            let nodes: Vec<Id> = nodes.iter().map(|node| node.id).collect();
            let value = random.draw() % 9;
            let observed = nodes[random.draw() as usize % nodes.len()];
            let call = |session: &mut Session<Desk>| {
                let trace = match session.ticks() == 0 || value < 3 {
                    true => session.observe(&graph, [(observed, value)]),
                    false => session.intervene(&graph, 0, observed, Some(value)),
                };
                let ran = trace.as_ref().map(Trace::ran);
                let ran = ran.map_err(|why| format!("{why:?}"));
                let ticks = 0..session.ticks();
                let places = ticks.flat_map(|tick| nodes.iter().map(move |id| (tick, *id)));
                let look = |(tick, id)| {
                    let value = session.value(tick, id).copied();
                    (value, session.cause(tick, id), session.provenance(tick, id))
                };
                let results: Vec<_> = places.map(look).collect();
                (ran, results, session.spent(), session.traces_provenance())
            };
            let expected = call(&mut plain);
            stopped += usize::from(!expected.3);
            assert_eq!(call(&mut indexed), expected, "{seed}");
            calls += 1;
        }
    }
    assert!(calls > 200 && stopped > 100, "{calls} {stopped}");
}
#[test]
fn an_order_of_something_else_is_worked_out_instead() {
    let mut store = Store::new();
    let edits = [
        put(1, [0, 0], 0, false),
        put(2, [0, 0], 0, false),
        knotrail::ordered2::Edit::SetRow(2, vec![wire(20, 1, 0, false)]),
    ];
    let tip = build(&mut store, &[], &edits);
    let graph = Graph::open(&store, tip).unwrap();
    let index = OrderIndex::build(&Desk::default(), &graph)
        .unwrap()
        .unwrap();
    let index = index.admit(&mut store).unwrap();
    let next = build(&mut store, &[tip], &[put(900, [0, 0], 0, false)]);
    let graph = Graph::open(&store, tip).unwrap();
    let after = Graph::open(&store, next).unwrap();
    assert_eq!(stopping(&graph, Some(index)).1, 0);
    // Another graph, no index at all, and one that is not there.
    for (graph, pin) in [(&after, index), (&graph, tip), (&graph, [9; 32])] {
        assert!(stopping(graph, Some(pin)).1 > 0);
    }
}
