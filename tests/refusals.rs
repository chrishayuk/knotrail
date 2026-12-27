#![cfg(feature = "compute")]
//! A refusal says what was wrong and where, and leaves the session as it was.
use knotrail::{
    compute::{Absent, Call, Operations, Options, Refusal, Session, Wait},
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
