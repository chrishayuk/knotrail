#![cfg(feature = "compute")]
//! A refusal says what was wrong and where, and leaves the session as it was.
use knotrail::{
    compute::{Absent, Call, Measure, Operations, Options, Refusal, Resource, Session, Wait},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Store},
    pin, Id, Pin,
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const GIVEN: Id = 1;
const SUM: Id = 2;
const UNKNOWN: Id = 77;
const OPTIONS: Options = Options {
    remembered: 1 << 20,
    ..Options::DEFAULT
};

#[derive(Default)]
struct Sums {
    is_unsure: AtomicBool,
}
impl Operations for Sums {
    type Value = u64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Self::Error> {
        match call.node.id == SUM && self.is_unsure.load(Relaxed) {
            true => Err("cannot say"),
            false => Ok(vec![]),
        }
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Self::Error> {
        let given: u64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        Ok(given + call.observed.copied().unwrap_or(0))
    }
}
fn graph(store: &mut Store<'_>) -> Pin {
    let body = |label| Body::new(label, 1, &[]).unwrap();
    let read = EdgeDecl {
        id: 1,
        target: GIVEN,
        port: 0,
        weight: 1.0,
        body: body("Reads"),
    };
    let edits = [
        Edit::PutNode(GIVEN, body("Given")),
        Edit::PutNode(SUM, body("Sum")),
        Edit::SetRow(SUM, vec![read]),
    ];
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}
#[test]
fn what_is_not_there_is_named() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let smaller = commit(
        &store,
        &[tip],
        &[Edit::SetRow(SUM, vec![]), Edit::RemoveNode(GIVEN)],
    );
    let smaller = smaller.unwrap().admit(&mut store).unwrap();
    let (open, smaller) = (
        Graph::open(&store, tip).unwrap(),
        Graph::open(&store, smaller).unwrap(),
    );
    let mut session = Session::new(Sums::default(), &open, OPTIONS).unwrap();
    let none_yet = Refusal::Absent(Absent::Tick(0));
    assert_eq!(session.demand(&open, 0, [SUM]).unwrap_err(), none_yet);
    session.observe(&open, [(GIVEN, 3)]).unwrap();

    let nobody = |tick| {
        Refusal::Absent(Absent::Occurrence {
            node: UNKNOWN,
            tick,
        })
    };
    let unseen = Refusal::Absent(Absent::Observation { node: SUM, tick: 0 });
    let too_late = Refusal::Absent(Absent::Tick(1));
    assert_eq!(
        session.observe(&open, [(UNKNOWN, 1)]).unwrap_err(),
        nobody(1)
    );
    assert_eq!(session.demand(&open, 0, [UNKNOWN]).unwrap_err(), nobody(0));
    let refused = session.intervene(&open, 0, UNKNOWN, Some(1));
    assert_eq!(refused.unwrap_err(), nobody(0));
    let refused = session.intervene(&open, 1, SUM, Some(1));
    assert_eq!(refused.unwrap_err(), too_late);
    assert_eq!(session.check(&open, [0, 1]).unwrap_err(), too_late);
    // A replacement is taken back with intervene, not with withdraw.
    session.intervene(&open, 0, SUM, Some(9)).unwrap();
    assert_eq!(session.withdraw(&open, 0, SUM).unwrap_err(), unseen);
    session.intervene(&open, 0, SUM, None).unwrap();

    assert_eq!(
        session.revise(&smaller).unwrap_err(),
        Refusal::Stranded(GIVEN)
    );
    let refused = session.observe(&smaller, []);
    assert_eq!(refused.unwrap_err(), Refusal::OtherGraph);
    assert_eq!((session.ticks(), session.value(0, SUM)), (1, Some(&3)));
    let text = nobody(4).to_string();
    assert_eq!(text, "the graph of tick 4 has no occurrence 77");
}
#[test]
fn an_operation_that_cannot_say_what_it_waits_for_refuses_the_change() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let open = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sums::default(), &open, OPTIONS).unwrap();
    session.observe(&open, [(GIVEN, 3)]).unwrap();
    session.intervene(&open, 0, GIVEN, Some(4)).unwrap();
    session.operations().is_unsure.store(true, Relaxed);
    let refused = session.intervene(&open, 0, GIVEN, Some(5)).unwrap_err();
    let expected = Refusal::Operation {
        node: SUM,
        tick: 0,
        error: "cannot say",
    };
    assert_eq!(refused, expected);
    assert_eq!(session.value(0, SUM), Some(&4));
    // What is remembered is known not to wait, so nobody is asked.
    session.intervene(&open, 0, GIVEN, None).unwrap();
    assert_eq!(session.value(0, SUM), Some(&3));
}
/// The first thing that is wrong is told, and an observation counts as before.
#[test]
fn a_refused_judgement_names_the_mistake_and_changes_nothing() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let other = commit(&store, &[tip], &[Edit::SetRow(SUM, vec![])]);
    let other = other.unwrap().admit(&mut store).unwrap();
    let open = Graph::open(&store, tip).unwrap();
    let other = Graph::open(&store, other).unwrap();
    let mut session = Session::new(Sums::default(), &open, OPTIONS).unwrap();
    session.observe(&open, [(GIVEN, 3)]).unwrap();
    let absent = |absent| Refusal::Absent(absent);
    let unseen = Absent::Observation { node: SUM, tick: 0 };
    let nobody = Absent::Occurrence {
        node: UNKNOWN,
        tick: 0,
    };
    let given = |session: &Session<Sums>| -> Vec<(u64, u64, bool)> {
        let all = session.observed(GIVEN).map(Result::unwrap);
        all.map(|o| (o.tick, *o.value(), o.counts)).collect()
    };
    for counts in [true, false] {
        for (graph, tick, node, expected) in [
            (&other, 0, GIVEN, Refusal::OtherGraph),
            (&open, 1, GIVEN, absent(Absent::Tick(1))),
            (&open, 0, UNKNOWN, absent(nobody)),
            (&open, 0, SUM, absent(unseen)),
        ] {
            let refused = session.withdraw(graph, tick, node);
            assert_eq!(refused.unwrap_err(), expected);
            assert_eq!(given(&session), [(0, 3, counts)], "{expected}");
            let refused = session.reinstate(graph, tick, node);
            assert_eq!(refused.unwrap_err(), expected);
            assert_eq!(given(&session), [(0, 3, counts)], "{expected}");
        }
        session.withdraw(&open, 0, GIVEN).unwrap();
    }
}
#[test]
fn every_refusal_has_its_own_words() {
    let (node, tick) = (7, 2);
    let refusals: [(Refusal<&str>, &str); 13] = [
        (Absent::Tick(tick).into(), "there is no tick 2 yet"),
        (
            Absent::Occurrence { node, tick }.into(),
            "the graph of tick 2 has no occurrence 7",
        ),
        (
            Absent::Observation { node, tick }.into(),
            "nothing was observed for 7 at tick 2",
        ),
        (
            Absent::Result { node, tick }.into(),
            "the result of 7 at tick 2 was released",
        ),
        (
            Refusal::Graph(knotrail::Error::Missing),
            &format!("the graph cannot be used: {}", knotrail::Error::Missing),
        ),
        (
            Refusal::OtherGraph,
            "this is not the graph that the session follows",
        ),
        (
            Refusal::Stranded(node),
            "a value was given to 7, which the new graph lacks",
        ),
        (
            Refusal::Foreign { node, tick },
            "operation 7 named a use at tick 2 that it does not have",
        ),
        (Refusal::Cycle, "undelayed uses form a cycle"),
        (Refusal::Limit, "the pass would examine too many operations"),
        (
            Refusal::Budget(Measure::Logical, Resource::Reads),
            "the budget has too few logical reads",
        ),
        (Refusal::Stopped, "the caller stopped the call"),
        (
            Refusal::Operation {
                node,
                tick,
                error: "no price",
            },
            "operation 7 refused at tick 2: no price",
        ),
    ];
    for (refusal, words) in refusals {
        assert_eq!(refusal.to_string(), words);
    }
}
