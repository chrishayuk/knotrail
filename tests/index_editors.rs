#![cfg(feature = "compute")]
//! An index says who can edit the graph only if somebody asked for that.
mod indexed;

use indexed::*;
use knotrail::{
    compute::{DeclaredIndex, Evaluation, Evolution, Options, Refusal, Session, Unindexed},
    ordered2::{Edit, Graph, Store},
    Error, Id, Pin,
};
use std::{collections::BTreeSet, sync::atomic::Ordering::Relaxed};

fn editors(graph: &Graph<'_>) -> Vec<Id> {
    let nodes = graph.nodes().unwrap();
    let movers = nodes.iter().filter(|node| node.record.label == "Mover");
    movers.map(|node| node.id).collect()
}
#[test]
fn following_edits_keeps_who_edits() {
    let (ops, mut found) = (Desk::default(), 0);
    for seed in 1..60 {
        let (mut random, mut store) = (Random(seed), Store::new());
        let mut tip = build(&mut store, &[], &first(&mut random));
        let indexes = {
            let graph = Graph::open(&store, tip).unwrap();
            let plain = DeclaredIndex::build(&ops, &graph).unwrap();
            [plain, DeclaredIndex::build_evolving(&ops, &graph).unwrap()]
        };
        let [mut plain, mut evolving] = indexes.map(|index| index.admit(&mut store).unwrap());
        for _ in 0..12 {
            let before = Graph::open(&store, tip).unwrap();
            let edits = edits(&mut random, &before, &BTreeSet::new());
            let next = build(&mut store, &[tip], &edits);
            let before = Graph::open(&store, tip).unwrap();
            let after = Graph::open(&store, next).unwrap();
            let [one, other] = [plain, evolving].map(|pin| DeclaredIndex::open(&store, pin));
            let (one, other) = (one.unwrap(), other.unwrap());
            // Neither can go on as the other.
            let stale = Some(Refusal::Graph(Error::Stale));
            assert_eq!(one.follow_evolving(&ops, &before, &after).err(), stale);
            assert_eq!(other.follow(&ops, &before, &after).err(), stale);
            assert_eq!(one.audit_evolving(&ops, &before).err(), stale);
            assert_eq!(other.audit(&ops, &before).err(), stale);
            assert_eq!((one.editors(), one.names_editors()), (Ok(None), Ok(false)));
            let one = one.follow(&ops, &before, &after).unwrap();
            let other = other.follow_evolving(&ops, &before, &after).unwrap();
            let made = DeclaredIndex::build(&ops, &after).unwrap();
            assert_eq!(one.pin(), made.pin());
            let made = DeclaredIndex::build_evolving(&ops, &after).unwrap();
            assert_eq!(other.pin(), made.pin());
            plain = one.admit(&mut store).unwrap();
            evolving = other.admit(&mut store).unwrap();
            tip = next;
            let graph = Graph::open(&store, tip).unwrap();
            let index = DeclaredIndex::open(&store, evolving).unwrap();
            index.audit_evolving(&ops, &graph).unwrap();
            let named = editors(&graph);
            found += named.len();
            assert_eq!(index.editors(), Ok(Some(named)));
        }
    }
    assert!(found > 500, "{found}");
}
/// 1 edits after each tick, and nothing else does.
fn one_mover(store: &mut Store<'_>, is_there: bool) -> Pin {
    let edits: Vec<Edit> = vec![
        put(1, [0, 0], 0, is_there),
        put(2, [0, 0], 0, false),
        put(3, [1, 0], 0, false),
        Edit::SetRow(2, vec![wire(20, 1, 1, false)]),
    ];
    build(store, &[], &edits)
}
fn options(index: Option<Pin>, needs_index: bool) -> Options {
    Options {
        index,
        needs_index,
        evaluation: Evaluation::Eager,
        ..LIMITS
    }
}
/// The commits that three ticks lead to.
fn learned(ops: &Desk, tip: Pin, store: &mut Store<'_>, options: Options) -> Vec<Pin> {
    let graph = Graph::open(store, tip).unwrap();
    let mut evolution = Evolution::new(ops.clone(), &graph, options).unwrap();
    let mut commits = vec![];
    for value in 0..3 {
        evolution.observe(store, [(1, value)]).unwrap();
        commits.push(evolution.session().revision());
    }
    commits
}
/// An index that was made without that question must never be read as "nobody
/// edits".
#[test]
fn an_index_that_does_not_name_editors_is_not_taken_for_one_without_any() {
    for is_there in [true, false] {
        let mut store = Store::new();
        let tip = one_mover(&mut store, is_there);
        let graph = Graph::open(&store, tip).unwrap();
        let ops = Desk::default();
        let plain = DeclaredIndex::build(&ops, &graph).unwrap();
        let evolving = DeclaredIndex::build_evolving(&ops, &graph).unwrap();
        assert_ne!(plain.pin(), evolving.pin());
        let plain = plain.admit(&mut store).unwrap();
        let evolving = evolving.admit(&mut store).unwrap();
        let index = DeclaredIndex::open(&store, evolving).unwrap();
        let named: Vec<Id> = is_there.then_some(1).into_iter().collect();
        assert_eq!(index.editors(), Ok(Some(named)));
        // Asked about each, asked about none, and refused to ask about all.
        let expected = learned(&ops, tip, &mut store, options(None, false));
        assert_eq!(expected.iter().any(|commit| *commit != tip), is_there);
        for (index, asked) in [(plain, 3), (evolving, 0)] {
            let ops = Desk::default();
            let graph = Graph::open(&store, tip).unwrap();
            let opened = Evolution::new(ops.clone(), &graph, options(Some(index), false));
            assert!(opened.unwrap().session().is_indexed());
            assert_eq!(ops.asked_editors.load(Relaxed), asked);
            let found = learned(&ops, tip, &mut store, options(Some(index), false));
            assert_eq!(found, expected);
        }
        let graph = Graph::open(&store, tip).unwrap();
        let ops = Desk::default();
        let refused = Evolution::new(ops.clone(), &graph, options(Some(plain), true));
        let why = Refusal::Unindexed(Unindexed::NoEditors);
        assert_eq!(refused.err(), Some(why));
        assert_eq!((ops.asked(), ops.asked_editors.load(Relaxed)), (0, 0));
        let found = learned(&ops, tip, &mut store, options(Some(evolving), true));
        assert_eq!(found, expected);
        // A session has no such question and can use either.
        let graph = Graph::open(&store, tip).unwrap();
        for index in [plain, evolving] {
            let mut session =
                Session::new(Desk::default(), &graph, options(Some(index), true)).unwrap();
            session.observe(&graph, []).unwrap();
            assert_eq!(session.check(&graph, [0]), Ok(vec![]));
        }
    }
}
/// The editors changed and the version did not. Whoever runs is asked again.
#[test]
fn another_answer_about_editors_is_refused_before_the_run() {
    let mut store = Store::new();
    let tip = one_mover(&mut store, true);
    let graph = Graph::open(&store, tip).unwrap();
    let index = DeclaredIndex::build_evolving(&Desk::default(), &graph).unwrap();
    let index = index.admit(&mut store).unwrap();
    let ops = Desk {
        slip: Some(Slip::Editors),
        ..Desk::default()
    };
    let graph = Graph::open(&store, tip).unwrap();
    let mut evolution = Evolution::new(ops, &graph, options(Some(index), true)).unwrap();
    let refused = evolution.observe(&mut store, []).map(|_| ());
    assert_eq!(refused, Err(Refusal::Redeclared { node: 1, tick: 0 }));
    assert_eq!(evolution.session().ticks(), 0);
}
