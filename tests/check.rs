#![cfg(feature = "compute")]
//! A check finds wrong declarations that a normal run cannot notice.
use knotrail::{
    compute::{
        Absent, Budget, Call, Checked, Dependence, Mismatch, Operations, Options, Refusal,
        Resource, Session, Wait, Work,
    },
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    pin, Id, Pin,
};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const GIVEN: &str = "Given";
const COPY: &str = "Copy";
/// Everything but the last digit of its input.
const TENS: &str = "Tens";
/// Takes its last input if the first is above zero.
const PICK: &str = "Pick";
/// Reads a number that the engine does not know about.
const OUTSIDE: &str = "Outside";
const READS: &str = "READS";
const OFFERS: &str = "OFFERS";
/// Reads one tick back.
const LAGS: &str = "LAGS";
/// Depends on the whole history, whatever the others do.
const AUDITS: &str = "AUDITS";
const LIMITS: Options = Options {
    operations: 100,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};

/// Numbers count as equal if they agree in their last digit. That is wrong,
/// because some operations can see more. A copy cannot tell, but passes it on.
struct LastDigit {
    dependence: Dependence,
    outside: AtomicU64,
}
impl LastDigit {
    fn new(dependence: Dependence) -> Self {
        Self {
            dependence,
            outside: AtomicU64::new(0),
        }
    }
}
impl Operations for LastDigit {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&(value % 10).to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == LAGS)
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            AUDITS => Dependence::History,
            _ => self.dependence,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == OFFERS
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, ()> {
        let is_open = call.inputs[0].value().is_some_and(|v| *v > 0);
        let offers = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        Ok(offers.filter(|_| is_open).map(|i| i.edge.id).collect())
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Self::Error> {
        Ok(match (call.node.record.label, call.observed) {
            (GIVEN, None) => vec![Wait::Observation],
            _ => vec![],
        })
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let mut inputs = call.inputs.iter().filter_map(|i| i.value());
        Ok(match call.node.record.label {
            GIVEN => *call.observed.ok_or(())?,
            OUTSIDE => self.outside.load(Relaxed),
            TENS => inputs.sum::<u64>() / 10,
            _ => *inputs.next_back().ok_or(())?,
        })
    }
}
fn node(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, 1, &[]).unwrap())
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
/// 1 is given, 2 copies 1, 3 takes the tens of 2, 4 picks 2 depending on 1, 5 reads
/// something from outside, and 6 waits for a value that never comes.
fn build(store: &mut Store<'_>) -> Pin {
    let edits = [
        node(1, GIVEN),
        node(2, COPY),
        node(3, TENS),
        node(4, PICK),
        node(5, OUTSIDE),
        node(6, GIVEN),
        Edit::SetRow(2, vec![link(1, 1, READS)]),
        Edit::SetRow(3, vec![link(2, 2, READS)]),
        Edit::SetRow(4, vec![link(3, 1, READS), link(4, 2, OFFERS)]),
    ];
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}
/// Observe a first number, then correct it by withdrawing and replacing it.
fn change(dependence: Dependence, before: u64, after: u64) -> (Vec<Named>, Vec<Option<u64>>) {
    let mut store = Store::new();
    let first = build(&mut store);
    let g = Graph::open(&store, first).unwrap();
    let mut s = Session::new(LastDigit::new(dependence), &g, LIMITS).unwrap();
    s.observe(&g, [(1, before)]).unwrap();
    assert!(s.check(&g, 0..1).unwrap().is_clean());
    s.intervene(&g, 0, 1, Some(after)).unwrap();
    let values = (1..=5).map(|id| s.value(0, id).copied()).collect();
    (named(s.check(&g, 0..1).unwrap()), values)
}
/// Tick, operation, uses of a value alone and uses that were not checked.
type Named = (u64, Id, Vec<Id>, Vec<Id>);
fn named(checked: Checked) -> Vec<Named> {
    let parts = |m: Mismatch| (m.tick, m.node, m.value_only, m.unchecked);
    assert_eq!(checked.not_compared, 0);
    checked.mismatches.into_iter().map(parts).collect()
}
fn mismatch(node: Id, value_only: &[Id]) -> Named {
    (0, node, value_only.to_vec(), vec![])
}
/// A session on a small graph that has seen the given numbers at node 1.
fn with_session(
    edits: &[Edit],
    observed: &[u64],
    test: impl FnOnce(&Graph<'_>, &mut Session<LastDigit>),
) {
    let mut store = Store::new();
    let first = commit(&store, &[], edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let g = Graph::open(&store, first).unwrap();
    let mut s = Session::new(LastDigit::new(Dependence::Value), &g, LIMITS).unwrap();
    for value in observed {
        s.observe(&g, [(1, *value)]).unwrap();
    }
    test(&g, &mut s);
}

#[test]
fn a_use_that_needs_more_than_the_declared_value_is_named() {
    // 3 and 13 look the same, so nothing behind the change ran.
    let (found, values) = change(Dependence::Value, 3, 13);
    assert_eq!(values, [13, 3, 0, 3, 0].map(Some));
    // The copy looks right. The first operation that can tell is named.
    assert_eq!(found, [mismatch(3, &[2])]);

    // Which offers to take is asked again each time, so that choice is right.
    let (found, values) = change(Dependence::Value, 10, 0);
    assert_eq!((found, values[3]), (vec![mismatch(3, &[2])], Some(0)));

    // The strict default is right without any thought about identities.
    let (found, values) = change(Dependence::History, 3, 13);
    assert_eq!((found, values[3]), (vec![], Some(13)));
}

#[test]
fn a_change_from_outside_shows_without_a_suspect_use() {
    let mut store = Store::new();
    let first = build(&mut store);
    let g = Graph::open(&store, first).unwrap();
    let mut s = Session::new(LastDigit::new(Dependence::Value), &g, LIMITS).unwrap();
    s.observe(&g, [(1, 3)]).unwrap();
    s.operations().outside.store(7, Relaxed);
    let causes = [1, 2, 3, 4, 5, 6].map(|id| s.cause(0, id));
    assert_eq!(named(s.check(&g, 0..1).unwrap()), [mismatch(5, &[])]);

    // Looking changes nothing, and it has to be paid for.
    assert_eq!([1, 2, 3, 4, 5, 6].map(|id| s.cause(0, id)), causes);
    assert_eq!(s.value(0, 5), Some(&0));
    let spent = s.spent().logical;
    assert_eq!((spent.operations, spent.reads), (6, 4));
    let logical = Work {
        operations: 4,
        ..Work::UNLIMITED
    };
    s.change_options(|o| {
        o.budget = Budget {
            logical,
            ..Budget::UNLIMITED
        }
    });
    let refused = s.check(&g, 0..1);
    assert!(matches!(
        refused,
        Err(Refusal::Budget(_, Resource::Operations))
    ));
    s.change_options(|o| o.budget = Budget::UNLIMITED);
    assert!(matches!(
        s.check(&g, 0..2),
        Err(Refusal::Absent(Absent::Tick(1)))
    ));
}

#[test]
fn results_shared_between_ticks_are_checked_apart() {
    let edits = [
        node(1, GIVEN),
        node(2, COPY),
        node(3, TENS),
        Edit::SetRow(2, vec![link(1, 1, READS)]),
        Edit::SetRow(3, vec![link(2, 2, READS)]),
    ];
    with_session(&edits, &[3, 13], |g, s| {
        assert_eq!((s.value(0, 3), s.value(1, 3)), (Some(&0), Some(&0)));
        let expected = [(1, 3, vec![2], vec![])];
        assert_eq!(named(s.check(g, 1..2).unwrap()), expected);
        assert_eq!(named(s.check(g, 0..2).unwrap()), expected);
    });
}

#[test]
fn a_use_that_was_not_read_hides_nothing() {
    // 2 copies 1, which could read 2 but does not.
    let edits = [
        node(1, OUTSIDE),
        node(2, COPY),
        Edit::SetRow(1, vec![link(1, 2, OFFERS)]),
        Edit::SetRow(2, vec![link(2, 1, READS)]),
    ];
    with_session(&edits, &[], |g, s| {
        s.observe(g, []).unwrap();
        s.operations().outside.store(7, Relaxed);
        assert_eq!(named(s.check(g, 0..1).unwrap()), [mismatch(1, &[])]);
    });
}

#[test]
fn an_input_without_a_current_result_is_reported_as_unchecked() {
    let edits = [
        node(1, OUTSIDE),
        node(2, TENS),
        Edit::SetRow(2, vec![link(1, 1, LAGS)]),
    ];
    with_session(&edits, &[], |g, s| {
        s.observe(g, []).unwrap();
        s.observe(g, []).unwrap();
        s.operations().outside.store(17, Relaxed);
        s.release(g, 1).unwrap();
        let expected = [(1, 1, vec![], vec![]), (1, 2, vec![1], vec![1])];
        assert_eq!(named(s.check(g, 1..2).unwrap()), expected);
    });
}

#[test]
fn an_operation_that_audits_another_history_is_not_blamed() {
    // The copy looks the same either way, but came about differently.
    let edits = [
        node(1, OUTSIDE),
        node(2, GIVEN),
        node(3, PICK),
        node(4, COPY),
        node(5, TENS),
        Edit::SetRow(3, vec![link(1, 1, READS), link(2, 2, OFFERS)]),
        Edit::SetRow(4, vec![link(3, 3, READS)]),
        Edit::SetRow(5, vec![link(4, 4, AUDITS)]),
    ];
    with_session(&edits, &[], |g, s| {
        s.observe(g, [(2, 20)]).unwrap();
        s.operations().outside.store(5, Relaxed);
        assert_eq!(named(s.check(g, 0..1).unwrap()), [mismatch(1, &[])]);
    });
}
