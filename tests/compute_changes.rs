#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a change reaches in a session, what it leaves alone and what it runs.
mod signals;

use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use signals::{
    assert_same, audit, build, cell, circuit, cold, edit, node, offer, out, ran, wire, Blown,
    History, Signals, LIMITS, NEVER, SOURCE, SUM,
};
use std::{collections::BTreeMap, sync::atomic::Ordering};

#[test]
fn an_edit_without_visible_effect_still_changes_the_future() {
    let mut store = Store::new();
    let first = circuit(&mut store);
    let next = edit(&mut store, first, &[Edit::ReplaceEdge(wire(3, 3, 5.0, 0))]);
    let old = Graph::open(&store, first).unwrap();
    let new = Graph::open(&store, next).unwrap();
    let mut s = Session::new(Signals::default(), &old, LIMITS).unwrap();
    s.observe(&old, [(2, cell(1.0))]).unwrap();
    let (output, cause) = (out(&s, 0, 5), s.cause(0, 5));
    let trace = s.revise(&new).unwrap();
    // The answer at this tick is identical, yet it is a different result.
    assert_eq!(out(&s, 0, 5).to_bits(), output.to_bits());
    assert_ne!(s.cause(0, 5), cause);
    assert!(matches!(trace.outcome(0, 4), Outcome::Ran(_)));
    assert_eq!(trace.outcome(0, 3), Outcome::NotExamined);
    s.observe(&new, [(2, cell(1.0))]).unwrap();
    assert_eq!(out(&s, 1, 5), 1.0);
    let history = History {
        observations: vec![vec![(2, 1.0)]; 2],
        replaced: BTreeMap::new(),
    };
    assert_same(&new, &s, &cold(&store, next, &history, 0));

    // Returning reproduces the original without running anything it had.
    let runs = s.operations().runs.load(Ordering::Relaxed);
    let trace = s.revise(&old).unwrap();
    assert_eq!(s.cause(0, 5), cause);
    assert!(matches!(trace.outcome(0, 4), Outcome::Remembered(_)));
    let again = s.operations().runs.load(Ordering::Relaxed) - runs;
    assert_eq!(again, trace.ran());
    assert_same(&old, &s, &cold(&store, first, &history, 0));
}
#[test]
fn identical_connections_are_edited_and_traced_separately() {
    let mut store = Store::new();
    let first = circuit(&mut store);
    let one = edit(&mut store, first, &[Edit::ReplaceEdge(wire(1, 1, 0.2, 0))]);
    let two = edit(&mut store, first, &[Edit::ReplaceEdge(wire(2, 1, 0.2, 0))]);
    let sessions = [one, two].map(|tip| {
        let g = Graph::open(&store, first).unwrap();
        let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
        s.observe(&g, []).unwrap();
        s.revise(&Graph::open(&store, tip).unwrap()).unwrap();
        s
    });
    let [a, b] = &sessions;
    assert_eq!(out(a, 0, 3).to_bits(), out(b, 0, 3).to_bits());
    assert_ne!(a.cause(0, 3), b.cause(0, 3));
}
#[test]
fn an_observation_makes_a_blocked_use_eligible() {
    let mut store = Store::new();
    let tip = circuit(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
    s.observe(&g, []).unwrap();
    s.observe(&g, []).unwrap();
    assert_eq!(out(&s, 1, 5), 0.0);
    let trace = s.observe(&g, [(2, cell(1.0))]).unwrap();
    assert_eq!(out(&s, 2, 5), 0.2);
    // The sum did not depend on anything new.
    assert_eq!(trace.outcome(2, 3), Outcome::NotExamined);
    // The supplied value applies to its own tick only.
    s.observe(&g, []).unwrap();
    assert_eq!(out(&s, 3, 5), 0.0);
}
#[test]
fn a_refused_pass_changes_nothing_and_can_be_retried() {
    let mut store = Store::new();
    let first = circuit(&mut store);
    let next = edit(&mut store, first, &[node(1, SOURCE, 3.0)]);
    let old = Graph::open(&store, first).unwrap();
    let new = Graph::open(&store, next).unwrap();
    let mut s = Session::new(Signals::default(), &old, LIMITS).unwrap();
    s.observe(&old, []).unwrap();
    let before: Vec<_> = (1..=5).map(|id| s.cause(0, id)).collect();
    s.operations().broken.store(4, Ordering::Relaxed);
    let refusal = Refusal::Operation {
        node: 4,
        tick: 0,
        error: Blown,
    };
    assert_eq!(s.revise(&new).unwrap_err(), refusal);
    s.operations().broken.store(NEVER, Ordering::Relaxed);
    s.change_options(|o| {
        o.operations = 2;
    });
    assert_eq!(s.revise(&new).unwrap_err(), Refusal::Limit);
    s.change_options(|o| {
        o.operations = LIMITS.operations;
    });
    assert_eq!(s.revision(), first);
    let after: Vec<_> = (1..=5).map(|id| s.cause(0, id)).collect();
    assert_eq!(before, after);
    // Operations 1 and 3 succeeded in the refused attempts. Nothing tentative
    // was kept, so they run again.
    let trace = s.revise(&new).unwrap();
    assert!(matches!(trace.outcome(0, 1), Outcome::Ran(_)));
    assert!(matches!(trace.outcome(0, 3), Outcome::Ran(_)));
    // The session refuses a graph it does not follow.
    let stale = knotrail::snapshot::Error::Stale;
    assert_eq!(s.observe(&old, []).unwrap_err(), Refusal::Graph(stale));
}
#[test]
fn undelayed_cycles_are_refused_and_delayed_ones_run() {
    for (delay, runs) in [(0, false), (1, true)] {
        let mut store = Store::new();
        let edits = [
            node(1, SUM, 1.0),
            node(2, SUM, 0.0),
            Edit::SetRow(1, vec![wire(1, 2, 1.0, delay)]),
            Edit::SetRow(2, vec![wire(2, 1, 1.0, 0)]),
        ];
        let tip = build(&mut store, &edits);
        let g = Graph::open(&store, tip).unwrap();
        let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
        assert_eq!(s.observe(&g, []).is_ok(), runs);
        assert_eq!(s.ticks(), runs.into());
    }
}
#[test]
fn a_change_stops_at_a_use_that_depends_on_the_value_alone() {
    for values in [0, u64::MAX] {
        let mut store = Store::new();
        let first = circuit(&mut store);
        // The gate stays closed at tick 0, whatever its bias above zero.
        let next = edit(&mut store, first, &[node(3, SUM, -0.0)]);
        let old = Graph::open(&store, first).unwrap();
        let mut s = Session::new(Signals::new(values), &old, LIMITS).unwrap();
        s.observe(&old, []).unwrap();
        let trace = s.revise(&Graph::open(&store, next).unwrap()).unwrap();
        assert!(matches!(trace.outcome(0, 3), Outcome::Ran(_)));
        let kept = matches!(trace.outcome(0, 4), Outcome::NewProvenance(_));
        assert_eq!(kept, values != 0);
    }
}

/// Exchanging the operands of an addition changes the graph and no number.
#[test]
fn an_exchange_that_changes_no_value_stops_where_values_are_all_that_counts() {
    const LAST: u64 = 17;
    for (values, expected) in [(0, 15), (u64::MAX, 1)] {
        let mut store = Store::new();
        let mut edits = vec![node(1, SOURCE, 0.25), node(2, SOURCE, 0.5)];
        edits.extend((3..=LAST).map(|id| node(id, SUM, 0.0)));
        edits.push(Edit::SetRow(
            3,
            vec![wire(1, 1, 1.0, 0), wire(2, 2, 1.0, 0)],
        ));
        let chain = (4..=LAST).map(|id| Edit::SetRow(id, vec![wire(id, id - 1, 1.0, 0)]));
        edits.extend(chain);
        let first = build(&mut store, &edits);
        let swapped = Edit::SetRow(3, vec![wire(2, 2, 1.0, 0), wire(1, 1, 1.0, 0)]);
        let next = edit(&mut store, first, &[swapped]);
        let old = Graph::open(&store, first).unwrap();
        let new = Graph::open(&store, next).unwrap();
        let mut s = Session::new(Signals::new(values), &old, LIMITS).unwrap();
        s.observe(&old, []).unwrap();
        let provenance = s.provenance(0, LAST);
        let causes = [3, LAST].map(|id| s.cause(0, id));

        let trace = s.revise(&new).unwrap();
        assert_eq!(trace.ran(), expected);
        assert_ne!(old.state(), new.state());
        // The addition itself always shows that it came about differently.
        // What follows shows it only if history counts there.
        assert_ne!(s.cause(0, 3), causes[0]);
        assert_eq!(s.cause(0, LAST) == causes[1], values != 0);
        // Either way the record of where the last value came from is current.
        assert_ne!(s.provenance(0, LAST), provenance);
        // Every later operation was still looked at.
        let spent = s.spent();
        assert_eq!((spent.invalidated, spent.logical.operations), (15, 15));
        assert_eq!(spent.physical.operations as usize, expected);
        assert_eq!(trace.reused(), 15 - expected);
        assert_eq!(s.revise(&old).unwrap().ran(), 0);
        assert_eq!(s.provenance(0, LAST), provenance);
    }
}
/// 3 adds 1 and 2. 4 passes the sum on. 5 passes that on, and 6 audits it.
fn audited(store: &mut Store<'_>) -> (Pin, Pin) {
    let operands = [wire(1, 1, 1.0, 0), wire(2, 2, 1.0, 0)];
    let mut edits = vec![node(1, SOURCE, 3.0), node(2, SOURCE, 4.0)];
    edits.extend((3..=6).map(|id| node(id, SUM, 0.0)));
    edits.push(Edit::SetRow(3, operands.to_vec()));
    edits.push(Edit::SetRow(4, vec![wire(3, 3, 1.0, 0)]));
    edits.push(Edit::SetRow(5, vec![wire(4, 4, 1.0, 0)]));
    edits.push(Edit::SetRow(6, vec![audit(5, 4, 1.0, 0)]));
    let first = build(store, &edits);
    let swapped = operands.into_iter().rev().collect();
    (first, edit(store, first, &[Edit::SetRow(3, swapped)]))
}
/// The audit does not read the sum itself. The change reaches it through a
/// result that was kept.
#[test]
fn an_audit_runs_when_only_the_evidence_changed_and_others_do_not() {
    let mut store = Store::new();
    let (first, next) = audited(&mut store);
    let [old, new] = [first, next].map(|pin| Graph::open(&store, pin).unwrap());
    let mut s = Session::new(Signals::new(u64::MAX), &old, LIMITS).unwrap();
    s.observe(&old, []).unwrap();
    let found = out(&s, 0, 6);
    let provenance = s.provenance(0, 5);

    let trace = s.revise(&new).unwrap();
    assert_eq!(out(&s, 0, 5), 7.0);
    let outcomes = [3, 4, 5, 6].map(|id| trace.outcome(0, id));
    use Outcome::{NewProvenance, Ran};
    assert!(matches!(
        outcomes,
        [Ran(_), NewProvenance(_), NewProvenance(_), Ran(_)]
    ));
    assert_ne!(out(&s, 0, 6), found);
    assert_ne!(s.provenance(0, 5), provenance);

    // Nothing is reported about a result that is in doubt.
    s.change_options(|o| o.evaluation = Evaluation::OnDemand);
    s.revise(&old).unwrap();
    assert_eq!((s.cause(0, 5), s.provenance(0, 5)), (None, None));
    s.demand(&old, 0, [6]).unwrap();
    // The audit is current, and what nobody asked for is still in doubt.
    assert_eq!((out(&s, 0, 6), s.provenance(0, 5)), (found, None));
    s.revise(&new).unwrap();
    s.settle(&new).unwrap();
    s.change_options(|o| o.evaluation = Evaluation::Eager);

    // A refused change leaves values and records as they were.
    let current = [3, 4, 5, 6].map(|id| (s.cause(0, id), s.provenance(0, id)));
    let changed = edit(&mut store, next, &[node(1, SOURCE, 3.5)]);
    let changed = Graph::open(&store, changed).unwrap();
    s.operations().broken.store(6, Ordering::Relaxed);
    assert!(s.revise(&changed).is_err());
    s.operations().broken.store(NEVER, Ordering::Relaxed);
    let after = [3, 4, 5, 6].map(|id| (s.cause(0, id), s.provenance(0, id)));
    assert_eq!(after, current);

    let old = Graph::open(&store, first).unwrap();
    assert_eq!(s.revise(&old).unwrap().ran(), 0);
    assert_eq!((out(&s, 0, 6), s.provenance(0, 5)), (found, provenance));
}

/// 3 reads 1 through an offer that only opens while 2 is below 0.5.
fn guarded(store: &mut Store<'_>) -> Pin {
    let edits = [
        node(1, SOURCE, 7.0),
        node(2, SOURCE, 1.0),
        node(3, SUM, 0.0),
        node(4, SUM, 0.0),
        Edit::SetRow(3, vec![wire(1, 2, 1.0, 0), offer(2, 1, 0.5, 0)]),
        Edit::SetRow(4, vec![wire(3, 1, 1.0, 0)]),
    ];
    build(store, &edits)
}

#[test]
fn a_blocked_input_is_not_run_until_an_observation_makes_it_eligible() {
    let mut store = Store::new();
    let first = guarded(&mut store);
    let next = edit(&mut store, first, &[node(1, SOURCE, 9.0)]);
    let (old, new) = (
        Graph::open(&store, first).unwrap(),
        Graph::open(&store, next).unwrap(),
    );
    let mut s = Session::new(Signals::default(), &old, LIMITS).unwrap();
    s.change_options(|o| o.evaluation = Evaluation::OnDemand);
    s.observe(&old, []).unwrap();
    assert_eq!((ran(&s), s.value(0, 3).is_none()), (0, true));
    let trace = s.demand(&old, 0, [3]).unwrap();
    assert_eq!((out(&s, 0, 3), trace.ran()), (1.0, 2));
    assert_eq!(trace.outcome(0, 1), Outcome::NotExamined);

    // An edit behind the blocked use reaches the reader and changes nothing.
    s.revise(&new).unwrap();
    assert!(s.value(0, 3).is_none());
    let trace = s.demand(&new, 0, [3]).unwrap();
    assert!(matches!(trace.outcome(0, 3), Outcome::SameCause(_)));
    assert_eq!(trace.outcome(0, 1), Outcome::NotExamined);

    // New evidence opens it, and the reader sees the edit made meanwhile.
    s.observe(&new, [(2, cell(0.25))]).unwrap();
    s.demand(&new, 1, [3]).unwrap();
    assert_eq!(out(&s, 1, 3), 0.25 + 0.5 * 9.0);
    s.observe(&new, []).unwrap();
    s.settle(&new).unwrap();
    let history = History {
        observations: vec![vec![], vec![(2, 0.25)], vec![]],
        replaced: BTreeMap::new(),
    };
    assert_same(&new, &s, &cold(&store, next, &history, 0));
}
#[test]
fn editing_a_blocked_use_changes_the_cause_of_its_reader() {
    let mut store = Store::new();
    let first = guarded(&mut store);
    let next = edit(&mut store, first, &[Edit::ReplaceEdge(offer(2, 1, 0.6, 0))]);
    let causes = [first, next].map(|tip| {
        let g = Graph::open(&store, tip).unwrap();
        let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
        s.observe(&g, []).unwrap();
        assert_eq!(out(&s, 0, 3), 1.0);
        s.cause(0, 3)
    });
    // The operation can see the weight although it reads nothing through it.
    assert_ne!(causes[0], causes[1]);
}
#[test]
fn undoing_a_replacement_runs_nothing() {
    let mut store = Store::new();
    let tip = circuit(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
    for _ in 0..6 {
        s.observe(&g, []).unwrap();
    }
    for node in 1..=4 {
        for tick in 0..6 {
            s.intervene(&g, tick, node, Some(cell(99.0))).unwrap();
            let runs = ran(&s);
            s.intervene(&g, tick, node, None).unwrap();
            assert_eq!(ran(&s), runs, "node {node} tick {tick}");
        }
    }
}
