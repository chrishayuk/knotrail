#![cfg(feature = "compute")]
//! A session that stops where values stay the same agrees with one that goes on.
#[path = "random/congruential.rs"]
mod random;

use knotrail::{
    compute::{
        Budget, Call, Dependence, Evaluation, Operations, Options, Outcome, Refusal, Session,
        Trace, Wait, Work,
    },
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    snapshot::{pin, Id, Pin},
};
use random::Random;
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

const NUMBER: &str = "number";
const DELAY: &str = "delay";
const HISTORY: &str = "history";
const READS: &str = "READS";
/// Read only if the plain inputs add up to an even number.
const OFFERS: &str = "OFFERS";
const GIVEN: &str = "Given";
const SUM: &str = "Sum";
/// Refuses some inputs.
const PICKY: &str = "Picky";
/// Whoever reads it depends on its history, whatever the use says.
const LOUD: &str = "Loud";
const GIVENS: u64 = 3;
const NODES: u64 = 14;
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

struct Small;
fn number(node: &Occurrence<'_>) -> u64 {
    match node.record.get(NUMBER) {
        Some(Value::Uint(n)) => n,
        _ => 0,
    }
}
impl Operations for Small {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(ticks)) => ticks,
            _ => 0,
        }
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match edge.record.get(HISTORY) {
            _ if target.record.label == LOUD => Dependence::History,
            Some(Value::Bool(true)) => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == OFFERS
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, Id> {
        let sum: u64 = call.inputs.iter().filter_map(|i| i.value()).sum();
        let offers = call.inputs.iter().map(|i| i.edge);
        let offers = offers.filter(|e| self.is_candidate(e) && sum.is_multiple_of(2));
        Ok(offers.map(|e| e.id).collect())
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Self::Error> {
        let is_open = call.node.record.label == GIVEN && call.observed.is_none();
        Ok(is_open.then_some(Wait::Observation).into_iter().collect())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        let sum: u64 = call.inputs.iter().filter_map(|i| i.value()).sum();
        match call.node.record.label {
            GIVEN => Ok(*call.observed.unwrap()),
            PICKY if sum % 5 == 4 => Err(call.node.id),
            // Small, so that different inputs often give the same value.
            _ => Ok((sum + number(&call.node)) % 3),
        }
    }
}
fn put(id: Id, label: &str, n: u64) -> Edit {
    let body = Body::new(label, 1, &[(NUMBER, Value::Uint(n))]).unwrap();
    Edit::PutNode(id, body)
}
fn wire(label: &str, id: Id, target: Id, delay: u64, is_history: bool) -> EdgeDecl {
    let properties = [
        (DELAY, Value::Uint(delay)),
        (HISTORY, Value::Bool(is_history)),
    ];
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &properties).unwrap(),
    }
}
fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    commit(store, parents, edits).unwrap().admit(store).unwrap()
}
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
}
/// One in so many.
struct Chances {
    /// Uses that depend on history.
    history: u64,
    /// Offers that an edit may point the wrong way, which can close a cycle.
    backward: u64,
}
/// Where an operation may read from. Ranks change, so edits turn uses around.
fn declare(
    random: &mut Random,
    graph: Option<&Graph<'_>>,
    ranks: &[u64],
    chances: &Chances,
    id: Id,
) -> Vec<Edit> {
    if id <= GIVENS {
        return vec![put(id, GIVEN, 0)];
    }
    let rank = |id: Id| ranks[id as usize];
    let label = match random.below(chances.history * 2) {
        0 => LOUD,
        _ => [SUM, SUM, SUM, PICKY][(random.below(10) / 3) as usize],
    };
    let mut row = vec![];
    for slot in 0..1 + random.below(3) {
        let delay = random.below(5) / 3;
        let target = 1 + random.below(NODES);
        let is_there = graph.is_none_or(|graph| graph.get(target).is_ok());
        let kind = [READS, READS, OFFERS][random.below(3) as usize];
        let is_backward = delay == 0 && rank(target) >= rank(id);
        let is_allowed = graph.is_some() && kind == OFFERS && random.below(chances.backward) == 0;
        if !is_there || is_backward && !is_allowed {
            continue;
        }
        let is_history = random.below(chances.history) == 0;
        row.push(wire(kind, id * 100 + slot, target, delay, is_history));
    }
    vec![put(id, label, random.below(3)), Edit::SetRow(id, row)]
}
fn is_read(graph: &Graph<'_>, id: Id) -> bool {
    let owners = (1..=NODES).filter(|owner| *owner != id && graph.get(*owner).is_ok());
    let mut rows = owners.map(|owner| graph.row(owner).unwrap());
    rows.any(|row| row.uses().iter().any(|edge| edge.target == id))
}
type Called = Result<Trace, Refusal<Id>>;
/// The same results, causes and statuses, and the same provenance, whether it is
/// kept or has to be found. Returns how many are kept.
fn alike(plain: &Session<Small>, early: &mut Session<Small>, graph: &Graph<'_>) -> usize {
    let mut kept = 0;
    assert_eq!(plain.ticks(), early.ticks());
    for tick in 0..plain.ticks() {
        for id in 1..=NODES {
            assert_eq!(
                plain.status(tick, id),
                early.status(tick, id),
                "{tick} {id}"
            );
            assert_eq!(plain.cause(tick, id), early.cause(tick, id), "{tick} {id}");
            let provenance = plain.provenance(tick, id);
            let found = early.find_provenance(graph, tick, id).unwrap();
            assert_eq!(found, provenance, "{tick} {id}");
            if let Some(pin) = early.provenance(tick, id) {
                assert_eq!(Some(pin), provenance, "{tick} {id}");
                kept += 1;
            } else if early.traces_provenance() {
                assert_eq!(provenance, None);
            }
        }
    }
    kept
}
/// Two calls did the same, except for what was looked at.
fn agree(early: &Session<Small>, called: (&Called, &Called), remembers: bool) {
    assert_eq!(called.0.is_ok(), called.1.is_ok(), "{called:?}");
    let is_skipping = !early.traces_provenance();
    if let (Ok(plain), Ok(early)) = called {
        let all = plain.ran();
        // A cause that comes up in two waves of one pass runs in both. Here
        // the second finds the result of the first.
        let causes = |trace: &Trace, is_wanted: fn(Outcome) -> Option<Pin>| {
            let events = trace.events().map(|(.., outcome)| outcome);
            events.filter_map(is_wanted).collect::<BTreeSet<Pin>>()
        };
        let ran = |outcome| match outcome {
            Outcome::Ran(cause) => Some(cause),
            _ => None,
        };
        let recalled = |outcome| match outcome {
            Outcome::Remembered(cause) => Some(cause),
            _ => None,
        };
        // A call can be refused after some of its waves. Their results are
        // taken back like superseded ones, so they are remembered if any are.
        let (plain, early_ran) = (causes(plain, ran), causes(early, ran));
        assert!(early_ran.is_subset(&plain));
        let mut rest = plain.difference(&early_ran);
        let recalled = causes(early, recalled);
        assert!(rest.all(|cause| remembers && recalled.contains(cause)));
        if is_skipping {
            assert!(early.ran() <= all);
        }
    }
}
#[test]
fn stopping_early_changes_nothing_but_what_is_looked_at() {
    let (mut stopped, mut ended, mut refused, mut doubted) = (0, 0, 0, 0);
    let mut heard = 0;
    for seed in 0..500 {
        let mut random = Random(seed);
        let chances = Chances {
            history: [6, 60][seed as usize % 2],
            backward: [1, 4, 40, 40, 40][seed as usize % 5],
        };
        let mut ranks: Vec<u64> = (0..=NODES).collect();
        let mut store = Store::new();
        let edits: Vec<Edit> = (1..=NODES)
            .flat_map(|id| declare(&mut random, None, &ranks, &chances, id))
            .collect();
        // Uses may point ahead only with a delay, so all nodes come first.
        let (nodes, rows): (Vec<_>, Vec<_>) = edits
            .into_iter()
            .partition(|e| matches!(e, Edit::PutNode(..)));
        let all: Vec<Edit> = [nodes, rows].concat();
        let mut tip = build(&mut store, &[], &all);
        let limits = Options {
            remembered: [0, LIMITS.remembered][seed as usize % 3 % 2],
            ..LIMITS
        };
        let new =
            |tip| Session::new(Small, &Graph::open(&store, tip).unwrap(), limits.clone()).unwrap();
        let (mut plain, mut early) = (new(tip), new(tip));
        early
            .skip_provenance(&Graph::open(&store, tip).unwrap())
            .unwrap();
        let mut in_doubt = false;
        for _ in 0..30 {
            let was_skipping = !early.traces_provenance();
            let kind = if plain.ticks() == 0 {
                0
            } else {
                random.below(9)
            };
            let place = (random.below(plain.ticks().max(1)), 1 + random.below(NODES));
            let mut next = tip;
            if (2..=5).contains(&kind) {
                let graph = Graph::open(&store, tip).unwrap();
                let id = GIVENS + 1 + random.below(NODES - GIVENS);
                let edits = match kind {
                    // Nothing else may still read it.
                    2 if graph.get(id).is_ok() && !is_read(&graph, id) => {
                        vec![Edit::SetRow(id, vec![]), Edit::RemoveNode(id)]
                    }
                    // Turn a pair around, if no use says otherwise.
                    3 => {
                        let other = GIVENS + 1 + random.below(NODES - GIVENS);
                        ranks.swap(id as usize, other as usize);
                        let clear = [id, other].into_iter().filter(|id| graph.get(*id).is_ok());
                        let mut edits: Vec<_> = clear.map(|id| Edit::SetRow(id, vec![])).collect();
                        // Uses of either by others may now point the wrong way.
                        for owner in GIVENS + 1..=NODES {
                            if owner != id && owner != other && graph.get(owner).is_ok() {
                                edits.push(Edit::SetRow(owner, vec![]));
                            }
                        }
                        edits
                    }
                    _ => declare(&mut random, Some(&graph), &ranks, &chances, id),
                };
                next = build(&mut store, &[tip], &edits);
            }
            let values: Vec<(Id, u64)> = (0..random.below(3))
                .map(|_| (1 + random.below(GIVENS), random.below(3)))
                .collect();
            let replaced = (random.below(2) > 0).then(|| random.below(3));
            let graph = Graph::open(&store, next).unwrap();
            if graph.get(place.1).is_err() {
                continue;
            }
            let act = |session: &mut Session<Small>| match kind {
                0 | 1 => session.observe(&graph, values.clone()),
                2..=5 => session.revise(&graph),
                6 => session.intervene(&graph, place.0, place.1, replaced),
                7 => session.withdraw(&graph, place.0, 1 + place.1 % GIVENS),
                _ => session.reinstate(&graph, place.0, 1 + place.1 % GIVENS),
            };
            // Some changes leave results in doubt for later ones to find.
            // Now and then a change leaves results in doubt for the next.
            let is_later = !in_doubt && random.below(8) == 0;
            let evaluation = match is_later {
                true => Evaluation::OnDemand,
                false => Evaluation::Eager,
            };
            plain.change_options(|o| o.evaluation = evaluation);
            early.change_options(|o| o.evaluation = evaluation);
            let called = (act(&mut plain), act(&mut early));
            if in_doubt || is_later {
                let has_ended = was_skipping && early.traces_provenance();
                if called.0.is_ok() != called.1.is_ok() {
                    // One that has just ended looks at everything, and may
                    // find what the other has yet to refuse.
                    assert!(has_ended, "{called:?}");
                    break;
                }
                if called.0.is_ok() {
                    tip = next;
                    ended += usize::from(has_ended);
                }
                in_doubt = is_later;
                if is_later {
                    doubted += 1;
                    continue;
                }
                let graph = Graph::open(&store, tip).unwrap();
                let settled = (plain.settle(&graph).is_ok(), early.settle(&graph).is_ok());
                assert_eq!(settled.0, settled.1);
                if !settled.0 {
                    break;
                }
                alike(&plain, &mut early, &graph);
                continue;
            }
            agree(&early, (&called.0, &called.1), limits.remembered > 0);
            if called.0.is_ok() {
                tip = next;
            } else {
                refused += 1;
            }
            if let (Ok(a), Ok(b)) = &called {
                let is_shorter = b.events().count() < a.events().count();
                stopped += usize::from(is_shorter);
            }
            ended += usize::from(was_skipping && early.traces_provenance());
            let graph = Graph::open(&store, tip).unwrap();
            let kept = alike(&plain, &mut early, &graph);
            if !early.traces_provenance() {
                heard += kept;
            }
            match random.below(12) {
                0 => assert_eq!(early.trace_provenance(&graph).unwrap().ran(), 0),
                1..=4 if early.traces_provenance() => {
                    early.skip_provenance(&graph).unwrap();
                }
                _ => {}
            }
        }
        let graph = Graph::open(&store, tip).unwrap();
        plain.change_options(|o| o.evaluation = Evaluation::Eager);
        early.change_options(|o| o.evaluation = Evaluation::Eager);
        // What is still in doubt may be refused.
        if plain.settle(&graph).is_err() {
            continue;
        }
        early.settle(&graph).unwrap();
        if early.ticks() > 0 {
            assert!(early.check(&graph, 0..early.ticks()).unwrap().is_empty());
        }
        early.trace_provenance(&graph).unwrap();
        alike(&plain, &mut early, &graph);
        if early.ticks() > 0 {
            assert!(early.check(&graph, 0..early.ticks()).unwrap().is_empty());
        }
    }
    println!("stopped {stopped} ended {ended} refused {refused} doubted {doubted} heard {heard}");
    assert!(
        stopped > 500 && ended > 0 && refused > 500 && doubted > 200 && heard > 10_000,
        "{stopped} {ended} {refused} {doubted} {heard}"
    );
}
/// 1 and 2 are added by 3, and everything after it reads the one before.
fn chain(store: &mut Store<'_>, last: Id) -> Pin {
    let mut edits: Vec<Edit> = (1..=2).map(|id| put(id, GIVEN, 0)).collect();
    edits.extend((3..=last).map(|id| put(id, SUM, 0)));
    let operands = vec![wire(READS, 1, 1, 0, false), wire(READS, 2, 2, 0, false)];
    edits.push(Edit::SetRow(3, operands));
    edits.extend((4..=last).map(|id| Edit::SetRow(id, vec![wire(READS, id, id - 1, 0, false)])));
    build(store, &[], &edits)
}
fn at_most(operations: u64) -> Work {
    Work {
        operations,
        ..Work::UNLIMITED
    }
}
fn swapped(store: &mut Store<'_>, tip: Pin) -> Pin {
    let operands = vec![wire(READS, 2, 2, 0, false), wire(READS, 1, 1, 0, false)];
    build(store, &[tip], &[Edit::SetRow(3, operands)])
}
#[test]
fn what_lies_behind_an_unchanged_value_costs_nothing() {
    let mut figures = vec![];
    for last in [100, 10_000] {
        let mut store = Store::new();
        let first = chain(&mut store, last);
        let next = swapped(&mut store, first);
        let [old, new] = [first, next].map(|pin| Graph::open(&store, pin).unwrap());
        let mut s = Session::new(Small, &old, LIMITS).unwrap();
        s.observe(&old, [(1, 1), (2, 1)]).unwrap();
        assert!(s.skip_provenance(&old).unwrap());
        let trace = s.revise(&new).unwrap();
        let spent = s.spent();
        assert_eq!((trace.ran(), trace.events().count()), (1, 1));
        assert_eq!((spent.invalidated, spent.logical.operations), (1, 1));
        figures.push(spent.logical);
        // A bound on logical work has to mean the same as ever.
        s.change_options(|o| o.budget.logical = at_most(5));
        assert!(s.revise(&old).is_err());
        assert_eq!(s.revision(), next);
    }
    assert_eq!(figures[0], figures[1]);
}
/// 4 and 5 both read 3, and only 5 depends on its history.
#[test]
fn a_reader_of_an_unchanged_value_alone_is_not_looked_at() {
    let mut store = Store::new();
    let first = chain(&mut store, 5);
    let audit = Edit::SetRow(5, vec![wire(READS, 5, 3, 0, true)]);
    let audited = build(&mut store, &[first], &[audit]);
    let graph = Graph::open(&store, audited).unwrap();
    let mut s = Session::new(Small, &graph, LIMITS).unwrap();
    s.observe(&graph, [(1, 1), (2, 0)]).unwrap();
    assert!(s.skip_provenance(&graph).unwrap());
    // 1 and 4 leave the same remainder, so the value of 3 stays.
    let trace = s.intervene(&graph, 0, 1, Some(4)).unwrap();
    assert_eq!(s.value(0, 3), Some(&1));
    assert!(trace.events().map(|(_, id, _)| id).eq([1, 3, 5]));
    assert_eq!(s.spent().logical.operations, 3);
}
/// A declaration can decide what its readers depend on, so changing it can
/// matter to them although their own rows and its value stay the same.
#[test]
fn a_target_that_says_something_else_to_its_readers_is_read_again() {
    let mut store = Store::new();
    let first = chain(&mut store, 8);
    let loud = build(&mut store, &[first], &[put(5, LOUD, 0)]);
    let back = build(&mut store, &[loud], &[put(5, SUM, 0)]);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = Session::new(Small, &open(first), LIMITS).unwrap();
    let mut plain = Session::new(Small, &open(first), LIMITS).unwrap();
    for _ in 0..3 {
        s.observe(&open(first), [(1, 1), (2, 0)]).unwrap();
        plain.observe(&open(first), [(1, 1), (2, 0)]).unwrap();
    }
    assert!(s.skip_provenance(&open(first)).unwrap());
    for pin in [loud, back, loud, first] {
        s.revise(&open(pin)).unwrap();
        plain.revise(&open(pin)).unwrap();
        for (tick, id) in (0..3).flat_map(|tick| (1..=8).map(move |id| (tick, id))) {
            assert_eq!(s.cause(tick, id), plain.cause(tick, id), "{tick} {id}");
            let found = s.find_provenance(&open(pin), tick, id).unwrap();
            assert_eq!(found, plain.provenance(tick, id), "{tick} {id}");
        }
        assert!(s.check(&open(pin), 0..3).unwrap().is_empty());
        assert!(!s.traces_provenance());
    }
}
/// A use that needs history makes the engine look for what lies behind it. That
/// puts no result in doubt, and counts as no work that a plain session would
/// not do.
#[test]
fn finding_history_for_a_new_use_is_not_a_change() {
    let mut store = Store::new();
    let first = chain(&mut store, 20);
    let audit = Edit::SetRow(20, vec![wire(READS, 20, 19, 0, true)]);
    let audited = build(&mut store, &[first], &[audit]);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let start = |skips: bool| {
        let mut s = Session::new(Small, &open(first), LIMITS).unwrap();
        for _ in 0..3 {
            s.observe(&open(first), [(1, 1), (2, 0)]).unwrap();
        }
        assert!(!skips || s.skip_provenance(&open(first)).unwrap());
        s
    };
    for operations in 0..5 {
        let refused = [false, true].map(|skips| {
            let mut s = start(skips);
            s.change_options(|o| o.budget.logical = at_most(operations));
            s.revise(&open(audited)).is_err()
        });
        assert_eq!(refused, [operations < 3; 2]);
    }
    let [mut plain, mut early] = [false, true].map(|skips| {
        let mut s = start(skips);
        s.change_options(|o| o.evaluation = Evaluation::OnDemand);
        s.revise(&open(audited)).unwrap();
        assert_eq!(s.spent().invalidated, 3);
        let known = (0..3).flat_map(|tick| (1..=20).map(move |id| (tick, id)));
        assert_eq!(known.filter(|p| s.value(p.0, p.1).is_some()).count(), 57);
        s
    });
    assert!((1..20).all(|id| early.provenance(2, id) == plain.provenance(2, id)));
    for s in [&mut plain, &mut early] {
        assert_eq!(s.settle(&open(audited)).unwrap().events().count(), 3);
    }
    assert_eq!(early.provenance(2, 19), plain.provenance(2, 19));
    assert_eq!(early.cause(2, 20), plain.cause(2, 20));
}
/// A reader that looks back takes nothing from a new declaration before its
/// delay. Under a bound that has to cost the same as in a plain session.
#[test]
fn a_late_reader_of_a_new_declaration_needs_no_greater_budget() {
    let mut store = Store::new();
    let first = chain(&mut store, 4);
    let late = Edit::SetRow(4, vec![wire(READS, 4, 3, 2, false)]);
    let first = build(&mut store, &[first], &[late]);
    let loud = build(&mut store, &[first], &[put(3, LOUD, 0)]);
    let open = |pin| Graph::open(&store, pin).unwrap();
    // Three ticks of the target, and one of the reader.
    for operations in 0..8 {
        let refused = [false, true].map(|skips| {
            let mut s = Session::new(Small, &open(first), LIMITS).unwrap();
            for _ in 0..3 {
                s.observe(&open(first), [(1, 1), (2, 0)]).unwrap();
            }
            assert!(!skips || s.skip_provenance(&open(first)).unwrap());
            s.change_options(|o| o.budget.logical = at_most(operations));
            s.revise(&open(loud)).is_err()
        });
        assert_eq!(refused, [operations < 4; 2], "{operations}");
    }
}
/// History can rest on results that were released. Then it is worked out from
/// the beginning again, and never answered from before the last change.
#[test]
fn history_behind_released_results_is_found_again() {
    let mut store = Store::new();
    let row = |first, second| {
        vec![
            wire(READS, first, first, 0, false),
            wire(READS, second, second, 0, false),
            // What it was a tick ago.
            wire(READS, 3, 3, 1, false),
        ]
    };
    let mut edits: Vec<Edit> = (1..=2).map(|id| put(id, GIVEN, 0)).collect();
    edits.extend((3..=5).map(|id| put(id, SUM, 0)));
    edits.push(Edit::SetRow(3, row(1, 2)));
    edits.push(Edit::SetRow(4, vec![wire(READS, 4, 3, 0, false)]));
    edits.push(Edit::SetRow(5, vec![wire(READS, 5, 4, 0, false)]));
    let first = build(&mut store, &[], &edits);
    let turned = build(&mut store, &[first], &[Edit::SetRow(3, row(2, 1))]);
    let audit = Edit::SetRow(5, vec![wire(READS, 5, 4, 0, true)]);
    let audited = build(&mut store, &[turned], &[audit]);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let start = |pin| {
        let mut s = Session::new(Small, &open(pin), LIMITS).unwrap();
        for _ in 0..4 {
            s.observe(&open(pin), [(1, 1), (2, 1)]).unwrap();
        }
        s
    };
    for released in 0..=4 {
        let mut s = start(first);
        assert!(s.skip_provenance(&open(first)).unwrap());
        s.revise(&open(turned)).unwrap();
        s.release(&open(turned), released).unwrap();
        s.revise(&open(audited)).unwrap();
        let cold = start(audited);
        for (tick, id) in (0..4).flat_map(|tick| (3..=5).map(move |id| (tick, id))) {
            if let Some(found) = s.provenance(tick, id) {
                assert_eq!(
                    Some(found),
                    cold.provenance(tick, id),
                    "{released} {tick} {id}"
                );
            }
            if let Some(cause) = s.cause(tick, id) {
                assert_eq!(Some(cause), cold.cause(tick, id), "{released} {tick} {id}");
            }
        }
        s.settle(&open(audited)).unwrap();
        for (tick, id) in (0..4).flat_map(|tick| (3..=4).map(move |id| (tick, id))) {
            assert_eq!(s.provenance(tick, id), cold.provenance(tick, id));
        }
    }
}
/// Swap the operands of 3, then put a use at the end that needs to know.
#[test]
fn an_edit_that_needs_history_finds_it_in_the_same_call() {
    let mut store = Store::new();
    let first = chain(&mut store, 20);
    let next = swapped(&mut store, first);
    let audit = Edit::SetRow(20, vec![wire(READS, 20, 19, 0, true)]);
    let audited = build(&mut store, &[next], &[audit]);
    let back = {
        let operands = vec![wire(READS, 1, 1, 0, false), wire(READS, 2, 2, 0, false)];
        build(&mut store, &[audited], &[Edit::SetRow(3, operands)])
    };
    // A cycle that is only offered runs, but has no order.
    let offered = vec![wire(READS, 4, 3, 0, false), wire(OFFERS, 99, 20, 0, false)];
    let around = build(&mut store, &[audited], &[Edit::SetRow(4, offered)]);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let cold = |pin| {
        let mut cold = Session::new(Small, &open(pin), LIMITS).unwrap();
        cold.observe(&open(pin), [(1, 1), (2, 0)]).unwrap();
        cold
    };
    let mut s = Session::new(Small, &open(first), LIMITS).unwrap();
    // The sum of 3 is odd, so nothing is ever selected.
    s.observe(&open(first), [(1, 1), (2, 0)]).unwrap();
    assert!(s.skip_provenance(&open(first)).unwrap());
    let kept = |s: &Session<Small>| (1..=20).filter(|id| s.provenance(0, *id).is_some()).count();

    assert_eq!(s.revise(&open(next)).unwrap().events().count(), 1);
    assert_eq!(kept(&s), 0);
    alike(&cold(next), &mut s, &open(next));
    // Everything lies behind the new use except its reader.
    assert_eq!(s.revise(&open(audited)).unwrap().ran(), 1);
    assert_eq!(kept(&s), 19);
    alike(&cold(audited), &mut s, &open(audited));
    // The values stay, but now somebody can tell, and only that one runs.
    let trace = s.revise(&open(back)).unwrap();
    assert_eq!((trace.events().count(), trace.ran()), (18, 1));
    alike(&cold(back), &mut s, &open(back));
    assert!(!s.traces_provenance());

    s.revise(&open(around)).unwrap();
    assert!(s.traces_provenance());
    assert!(!s.skip_provenance(&open(around)).unwrap());
    alike(&cold(around), &mut s, &open(around));
}
/// Somebody's number is looked up through who they are. Another person with the
/// same number gives the same answer today, but not tomorrow.
#[test]
fn an_equal_answer_from_another_source_follows_that_source() {
    const EMMA: Id = 1;
    const JOHN: Id = 2;
    const FOUND: Id = 3;
    const ANSWER: Id = 4;
    const AUDIT: Id = 5;
    let mut store = Store::new();
    let mut edits: Vec<Edit> = [EMMA, JOHN].map(|id| put(id, GIVEN, 0)).into();
    edits.extend([FOUND, ANSWER, AUDIT].map(|id| put(id, SUM, 0)));
    let bound = |person| Edit::SetRow(FOUND, vec![wire(READS, 1, person, 0, false)]);
    edits.push(bound(EMMA));
    edits.push(Edit::SetRow(ANSWER, vec![wire(READS, 2, FOUND, 0, false)]));
    edits.push(Edit::SetRow(AUDIT, vec![wire(READS, 3, ANSWER, 0, true)]));
    let first = build(&mut store, &[], &edits);
    let rebound = build(&mut store, &[first], &[bound(JOHN)]);
    let [emma, john] = [first, rebound].map(|pin| Graph::open(&store, pin).unwrap());

    let mut s = Session::new(Small, &emma, LIMITS).unwrap();
    s.observe(&emma, [(EMMA, 1), (JOHN, 1)]).unwrap();
    assert!(s.skip_provenance(&emma).unwrap());
    let before = [FOUND, ANSWER, AUDIT].map(|id| (s.cause(0, id), s.provenance(0, id)));
    let ran = |trace: Trace| {
        let events = trace.events();
        let ran = events.filter(|(.., outcome)| matches!(outcome, Outcome::Ran(_)));
        ran.map(|(_, id, _)| id).collect::<Vec<Id>>()
    };
    // The answer is reused, and those who ask where it is from are told.
    assert_eq!(ran(s.revise(&john).unwrap()), [FOUND, AUDIT]);
    assert_eq!(s.value(0, ANSWER), Some(&1));
    assert_eq!(s.cause(0, ANSWER), before[1].0);
    assert_ne!(s.provenance(0, ANSWER), before[1].1);
    // The person who no longer counts changes nothing, the other one does.
    assert_eq!(ran(s.intervene(&john, 0, EMMA, Some(2)).unwrap()), []);
    assert_eq!(s.value(0, ANSWER), Some(&1));
    let trace = s.intervene(&john, 0, JOHN, Some(2)).unwrap();
    assert_eq!(ran(trace), [FOUND, ANSWER, AUDIT]);
    assert_eq!(s.value(0, ANSWER), Some(&2));

    let mut cold = Session::new(Small, &john, LIMITS).unwrap();
    cold.observe(&john, [(EMMA, 1), (JOHN, 1)]).unwrap();
    cold.intervene(&john, 0, EMMA, Some(2)).unwrap();
    cold.intervene(&john, 0, JOHN, Some(2)).unwrap();
    alike(&cold, &mut s, &john);
}
/// Refused anywhere, also while it is ended by an edit, nothing has changed.
#[test]
fn a_call_that_is_stopped_leaves_the_order_as_it_was() {
    let mut store = Store::new();
    let first = chain(&mut store, 12);
    // 3 moves behind 12, which lifts nothing else but itself.
    let edits = [
        Edit::SetRow(4, vec![wire(READS, 4, 1, 0, false)]),
        Edit::SetRow(3, vec![wire(READS, 1, 12, 0, false)]),
    ];
    let turned = build(&mut store, &[first], &edits);
    let audit = Edit::SetRow(12, vec![wire(READS, 12, 11, 0, true)]);
    let audited = build(&mut store, &[first], &[audit]);
    // Only offered, but this cycle ends the order.
    let offered = vec![wire(READS, 4, 3, 0, false), wire(OFFERS, 99, 12, 0, false)];
    let around = build(&mut store, &[first], &[Edit::SetRow(4, offered)]);
    let open = |pin| Graph::open(&store, pin).unwrap();
    for next in [turned, audited, around] {
        let mut stops = 0;
        for at in 0.. {
            let mut s = Session::new(Small, &open(first), LIMITS).unwrap();
            s.observe(&open(first), [(1, 1), (2, 0)]).unwrap();
            s.skip_provenance(&open(first)).unwrap();
            let asked = AtomicU64::new(0);
            let stop = move || asked.fetch_add(1, Relaxed) >= at;
            s.change_options(|o| {
                o.budget = Budget {
                    stop: Some(std::sync::Arc::new(stop)),
                    ..Budget::default()
                }
            });
            let is_done = s.revise(&open(next)).is_ok();
            s.change_options(|o| o.budget = Budget::default());
            if !is_done {
                stops += 1;
                assert!(!s.traces_provenance());
                assert_eq!(s.revision(), first);
                assert!((1..=12).all(|id| s.provenance(0, id).is_none()));
                s.revise(&open(next)).unwrap();
            }
            let mut cold = Session::new(Small, &open(next), LIMITS).unwrap();
            cold.observe(&open(next), [(1, 1), (2, 0)]).unwrap();
            alike(&cold, &mut s, &open(next));
            if is_done {
                break;
            }
        }
        assert!(stops > 10);
    }
}
/// An eager call settles all that it reaches, also behind a value that is the
/// same as the one in doubt.
#[test]
fn results_in_doubt_are_followed_all_the_way() {
    let mut store = Store::new();
    let first = chain(&mut store, 10);
    let next = swapped(&mut store, first);
    let [old, new] = [first, next].map(|pin| Graph::open(&store, pin).unwrap());
    let mut s = Session::new(Small, &old, LIMITS).unwrap();
    s.observe(&old, [(1, 1), (2, 1)]).unwrap();
    s.skip_provenance(&old).unwrap();
    let same = s.value(0, 3).copied();
    s.change_options(|o| o.evaluation = Evaluation::OnDemand);
    s.intervene(&old, 0, 3, same).unwrap();
    assert_eq!(s.value(0, 10), None);
    s.change_options(|o| o.evaluation = Evaluation::Eager);
    s.revise(&new).unwrap();
    let mut cold = Session::new(Small, &new, LIMITS).unwrap();
    cold.observe(&new, [(1, 1), (2, 1)]).unwrap();
    cold.intervene(&new, 0, 3, same).unwrap();
    for id in 1..=10 {
        assert!(s.value(0, id).is_some());
        assert_eq!(s.value(0, id), cold.value(0, id));
        assert_eq!(s.cause(0, id), cold.cause(0, id));
    }
}
/// 4 reads 1 and 3. A refused edit would have put 3 behind 4.
#[test]
fn a_refused_edit_makes_nothing_run_twice_later() {
    let mut store = Store::new();
    let read = |id, target| wire(READS, id, target, 0, false);
    let edits = [
        put(1, GIVEN, 0),
        put(3, SUM, 0),
        put(4, SUM, 0),
        Edit::SetRow(3, vec![read(1, 1)]),
        Edit::SetRow(4, vec![read(2, 1), read(3, 3)]),
    ];
    let first = build(&mut store, &[], &edits);
    let edits = [
        Edit::SetRow(4, vec![read(2, 1)]),
        Edit::SetRow(3, vec![read(1, 4)]),
    ];
    let turned = build(&mut store, &[first], &edits);
    let [old, new] = [first, turned].map(|pin| Graph::open(&store, pin).unwrap());
    let mut s = Session::new(Small, &old, LIMITS).unwrap();
    s.observe(&old, [(1, 1)]).unwrap();
    assert!(s.skip_provenance(&old).unwrap());
    s.change_options(|o| o.budget.physical = at_most(0));
    assert!(s.revise(&new).is_err());
    s.change_options(|o| o.budget = Budget::default());
    s.intervene(&old, 0, 1, Some(2)).unwrap();
    assert_eq!(s.spent().physical.operations, 2);
    assert_eq!((s.value(0, 3), s.value(0, 4)), (Some(&2), Some(&1)));
}
