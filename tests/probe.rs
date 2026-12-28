#![cfg(feature = "compute")]
//! A probe shows what a change does and leaves nothing behind.
#[path = "random/congruential.rs"]
mod random;

use knotrail::{
    compute::{
        Absent, Call, Dependence, Evaluation, Operations, Options, Outcome, Probe, Refusal,
        Session, Status, Topic, Trace, Wait, Work,
    },
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    pin, Id, Pin,
};
use random::Random;
use std::{
    collections::{BTreeMap, BTreeSet},
    panic::{catch_unwind, AssertUnwindSafe},
};

/// Shows what was observed, or waits for it.
const GIVEN: &str = "Given";
/// Adds up its inputs and its number, and is found under that number.
const SUM: &str = "Sum";
/// Counts what is found under its number.
const COUNT: &str = "Count";
/// Refuses if its input is a multiple of seven.
const PICKY: &str = "Picky";

const NUMBER: &str = "number";
const DELAY: &str = "delay";
const VALUE_ONLY: &str = "value_only";
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};
const NODES: u64 = 14;
const GIVENS: u64 = 4;
const NUMBERS: u64 = 3;

#[derive(Clone, Copy)]
struct Sheet;
fn number(node: &Occurrence<'_>) -> u64 {
    match node.record.get(NUMBER) {
        Some(Value::Uint(n)) => n,
        _ => 0,
    }
}
fn numbered(n: u64) -> Topic {
    Topic::new(NUMBER, &n.to_le_bytes())
}
impl Operations for Sheet {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(n)) => n,
            _ => 0,
        }
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.get(VALUE_ONLY) {
            Some(Value::Bool(true)) => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        let is_sum = node.record.label == SUM;
        is_sum.then(|| numbered(number(node))).into_iter().collect()
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        let is_count = node.record.label == COUNT;
        is_count
            .then(|| numbered(number(node)))
            .into_iter()
            .collect()
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Self::Error> {
        let is_open = call.node.record.label == GIVEN && call.observed.is_none();
        Ok(is_open.then_some(Wait::Observation).into_iter().collect())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        let sum: u64 = call.inputs.iter().filter_map(|i| i.value()).sum();
        match call.node.record.label {
            GIVEN => Ok(*call.observed.unwrap()),
            COUNT => Ok(call.found(&numbered(number(&call.node))).unwrap().len() as u64),
            PICKY if sum.is_multiple_of(7) => Err(call.node.id),
            // Small, so that different inputs often give the same value.
            _ => Ok((sum + number(&call.node)) % 5),
        }
    }
}
fn put(id: Id, label: &str, n: u64) -> Edit {
    Edit::PutNode(
        id,
        Body::new(label, 1, &[(NUMBER, Value::Uint(n))]).unwrap(),
    )
}
fn wire(id: Id, target: Id, delay: u64, value_only: bool) -> EdgeDecl {
    let properties = [
        (DELAY, Value::Uint(delay)),
        (VALUE_ONLY, Value::Bool(value_only)),
    ];
    let body = Body::new("READS", 1, &properties).unwrap();
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body,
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
/// A declaration and a row that reads lower IDs, or any earlier tick.
fn declare(random: &mut Random, graph: Option<&Graph<'_>>, id: Id) -> Vec<Edit> {
    if id <= GIVENS {
        return vec![put(id, GIVEN, 0)];
    }
    let label = [SUM, SUM, SUM, COUNT, PICKY][random.below(5) as usize];
    let mut row = vec![];
    for slot in 0..1 + random.below(3) {
        let delay = random.below(4) / 2;
        let target = 1 + random.below(if delay > 0 { GIVENS } else { id - 1 });
        if graph.is_none_or(|graph| graph.get(target).is_ok()) {
            row.push(wire(id * 100 + slot, target, delay, random.below(2) == 0));
        }
    }
    vec![put(id, label, random.below(NUMBERS)), Edit::SetRow(id, row)]
}
#[derive(Debug)]
enum Act {
    Observe(BTreeMap<Id, u64>),
    Revise(Pin),
    Intervene(u64, Id, Option<u64>),
    Judge(u64, Id, bool),
    Demand(u64, Id),
}
fn random_act(random: &mut Random, store: &mut Store<'_>, tip: Pin, ticks: u64) -> Act {
    let kind = if ticks == 0 { 0 } else { random.below(8) };
    let place = (random.below(ticks.max(1)), 1 + random.below(NODES));
    match kind {
        0 | 1 => {
            let count = 1 + random.below(GIVENS);
            Act::Observe(
                (0..count)
                    .map(|_| (1 + random.below(GIVENS), random.below(9)))
                    .collect(),
            )
        }
        2 | 3 => {
            let id = GIVENS + 1 + random.below(NODES - GIVENS);
            let graph = Graph::open(store, tip).unwrap();
            let edits = declare(random, Some(&graph), id);
            Act::Revise(build(store, &[tip], &edits))
        }
        4 => {
            // The last one, so nothing else can lose what it reads.
            let graph = Graph::open(store, tip).unwrap();
            let edits = match graph.get(NODES).is_ok() {
                true => vec![Edit::SetRow(NODES, vec![]), Edit::RemoveNode(NODES)],
                false => declare(random, Some(&graph), NODES),
            };
            Act::Revise(build(store, &[tip], &edits))
        }
        5 => Act::Intervene(
            place.0,
            place.1,
            (random.below(2) > 0).then(|| random.below(9)),
        ),
        6 => Act::Judge(place.0, 1 + random.below(GIVENS), random.below(2) > 0),
        _ => Act::Demand(place.0, place.1),
    }
}
/// The same calls on a session and on a probe.
macro_rules! perform {
    ($on:expr, $store:expr, $tip:expr, $act:expr) => {{
        let graph = Graph::open($store, $tip).unwrap();
        match $act {
            Act::Observe(values) => $on.observe(&graph, values.clone()),
            Act::Revise(next) => $on.revise(&Graph::open($store, *next).unwrap()),
            Act::Intervene(tick, id, value) => $on.intervene(&graph, *tick, *id, *value),
            Act::Judge(tick, id, true) => $on.withdraw(&graph, *tick, *id),
            Act::Judge(tick, id, false) => $on.reinstate(&graph, *tick, *id),
            Act::Demand(tick, id) => $on.demand(&graph, *tick, [*id]),
        }
    }};
}
type Seen = BTreeMap<(u64, Id), (Option<u64>, Vec<Wait>, Pin, Pin)>;
macro_rules! seen {
    ($on:expr) => {{
        let places = (0..$on.ticks()).flat_map(|t| (1..=NODES).map(move |id| (t, id)));
        let look = |(tick, id): (u64, Id)| {
            let (value, waits) = match $on.status(tick, id)? {
                Status::Value(value) => (Some(*value), vec![]),
                Status::Pending(waits) => (None, waits.to_vec()),
                Status::Lost => unreachable!("not made from a log"),
            };
            let pins = ($on.cause(tick, id)?, $on.provenance(tick, id)?);
            Some(((tick, id), (value, waits, pins.0, pins.1)))
        };
        places.filter_map(look).collect::<Seen>()
    }};
}
fn told(status: Option<Status<'_, u64>>) -> Option<(Option<u64>, Vec<Wait>)> {
    Some(match status? {
        Status::Value(value) => (Some(*value), vec![]),
        Status::Pending(waits) => (None, waits.to_vec()),
        Status::Lost => unreachable!("not made from a log"),
    })
}
/// Compares what a probe reports with a look at everything.
fn check_effects(probe: &Probe<'_, Sheet>, before: &Seen, old_ticks: u64) -> usize {
    let after = seen!(probe);
    let of = |seen: &Seen, place| {
        seen.get(&place)
            .map(|(value, waits, ..)| (*value, waits.clone()))
    };
    let effects = probe.effects();
    let listed: BTreeSet<_> = effects.iter().map(|e| (e.tick, e.node)).collect();
    assert_eq!(listed.len(), effects.len());
    let count = effects.len();
    for effect in effects {
        let place = (effect.tick, effect.node);
        assert_eq!(told(effect.before), of(before, place));
        assert_eq!(told(effect.after), of(&after, place));
    }
    for tick in 0..probe.ticks() {
        for id in 1..=NODES {
            let place = (tick, id);
            let differs = of(before, place) != of(&after, place);
            // At an added tick, what was not looked at is left out.
            if tick < old_ticks || !differs {
                assert_eq!(differs, listed.contains(&place), "{place:?}");
            }
        }
    }
    count
}
#[test]
fn a_probed_session_never_differs_from_one_that_was_not_probed() {
    let (mut effects, mut refused, mut added, mut removed) = (0, 0, 0, 0);
    for seed in 0..400 {
        let random = &mut Random(seed);
        let mut store = Store::new();
        let edits: Vec<Edit> = (1..=NODES)
            .flat_map(|id| declare(random, None, id))
            .collect();
        let mut tip = build(&mut store, &[], &edits);
        let open = |store: &Store<'_>| {
            Session::new(Sheet, &Graph::open(store, tip).unwrap(), LIMITS).unwrap()
        };
        let (mut probed, mut plain) = (open(&store), open(&store));
        if seed % 3 == 0 {
            probed.change_options(|o| o.evaluation = Evaluation::OnDemand);
            plain.change_options(|o| o.evaluation = Evaluation::OnDemand);
        }
        for _ in 0..12 {
            // Try a few things in a row, some of which are refused.
            let before = seen!(probed);
            let old_ticks = probed.ticks();
            let count = random.below(5);
            probed.probe(|probe| {
                let mut at = tip;
                for _ in 0..count {
                    let act = random_act(random, &mut store, at, probe.ticks());
                    let earlier = seen!(probe);
                    match perform!(probe, &store, at, &act) {
                        Ok(_) => {
                            at = if let Act::Revise(next) = act {
                                next
                            } else {
                                at
                            }
                        }
                        Err(_) => {
                            refused += 1;
                            assert_eq!(seen!(probe), earlier);
                        }
                    }
                    assert_eq!(probe.revision(), at);
                    if Graph::open(&store, at).unwrap().get(NODES).is_err() {
                        removed += 1;
                        assert!((0..probe.ticks()).all(|t| probe.status(t, NODES).is_none()));
                    }
                    effects += check_effects(probe, &before, old_ticks);
                }
                added += probe.ticks() - old_ticks;
            });
            assert_eq!(seen!(probed), before);
            assert_eq!((probed.ticks(), probed.revision()), (old_ticks, tip));

            let act = random_act(random, &mut store, tip, plain.ticks());
            let one = perform!(probed, &store, tip, &act);
            let other = perform!(plain, &store, tip, &act);
            assert_eq!(one.as_ref().err(), other.as_ref().err());
            assert_eq!(probed.spent().logical, plain.spent().logical);
            assert_eq!(probed.spent().invalidated, plain.spent().invalidated);
            let places =
                |trace: Trace| trace.events().map(|(t, id, _)| (t, id)).collect::<Vec<_>>();
            assert_eq!(one.ok().map(places), other.ok().map(places));
            assert_eq!(seen!(probed), seen!(plain));
            tip = plain.revision();
        }
        let graph = Graph::open(&store, tip).unwrap();
        let ticks = 0..probed.ticks();
        match probed.check(&graph, ticks) {
            Ok(checked) => assert_eq!(checked.mismatches, []),
            Err(refusal) => assert!(matches!(refusal, Refusal::Operation { .. })),
        }
    }
    assert!(
        effects > 5000 && refused > 300 && added > 500 && removed > 500,
        "{effects} {refused} {added} {removed}"
    );
}
/// Two givens, their sum, and a sum of that which only needs the value.
fn small(store: &mut Store<'_>) -> Pin {
    let mut edits = vec![
        put(1, GIVEN, 0),
        put(2, GIVEN, 0),
        put(3, SUM, 0),
        put(4, SUM, 1),
    ];
    edits.push(Edit::SetRow(
        3,
        vec![wire(1, 1, 0, false), wire(2, 2, 0, false)],
    ));
    edits.push(Edit::SetRow(4, vec![wire(3, 3, 0, true)]));
    build(store, &[], &edits)
}
#[test]
fn what_was_tried_runs_nothing_when_it_is_done_for_good() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sheet, &graph, LIMITS).unwrap();
    session.observe(&graph, [(1, 1), (2, 2)]).unwrap();
    let ran = session.probe(|probe| {
        let trace = probe.intervene(&graph, 0, 1, Some(2)).unwrap();
        let effects: Vec<Id> = probe.effects().iter().map(|e| e.node).collect();
        assert_eq!(effects, [1, 3, 4]);
        trace.ran()
    });
    assert_eq!(ran, 2);
    assert_eq!(session.value(0, 4), Some(&4));
    let trace = session.intervene(&graph, 0, 1, Some(2)).unwrap();
    assert_eq!(trace.ran(), 0);
    assert!(matches!(trace.outcome(0, 3), Outcome::Remembered(_)));
    assert_eq!(session.value(0, 4), Some(&0));
}
#[test]
fn a_changed_reason_with_the_same_value_is_not_an_effect() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let swapped = [Edit::SetRow(
        3,
        vec![wire(2, 2, 0, false), wire(1, 1, 0, false)],
    )];
    let swapped = build(&mut store, &[tip], &swapped);
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sheet, &graph, LIMITS).unwrap();
    session.observe(&graph, [(1, 1), (2, 2)]).unwrap();
    let provenance = session.provenance(0, 4);
    session.probe(|probe| {
        let trace = probe
            .revise(&Graph::open(&store, swapped).unwrap())
            .unwrap();
        assert_eq!(probe.effects(), []);
        assert_eq!(trace.ran(), 1);
        assert!(matches!(trace.outcome(0, 4), Outcome::NewProvenance(_)));
        assert_ne!(probe.provenance(0, 4), provenance);
    });
    assert_eq!(session.provenance(0, 4), provenance);
}
#[test]
fn a_panic_takes_everything_back_too() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sheet, &graph, LIMITS).unwrap();
    session.observe(&graph, [(1, 1), (2, 2)]).unwrap();
    let before = seen!(session);
    let run = || {
        session.probe(|probe| {
            probe.observe(&graph, [(1, 4)]).unwrap();
            probe.intervene(&graph, 0, 2, Some(8)).unwrap();
            panic!("the caller gives up");
        })
    };
    assert!(catch_unwind(AssertUnwindSafe(run)).is_err());
    assert_eq!(seen!(session), before);
    assert_eq!(session.ticks(), 1);
    // An unknown occurrence is refused, and the session still works.
    let unknown = session.probe(|probe| probe.observe(&graph, [(99, 0)]).map(|_| ()));
    assert_eq!(
        unknown,
        Err(Refusal::Absent(Absent::Occurrence { node: 99, tick: 1 }))
    );
    session.observe(&graph, [(1, 4), (2, 1)]).unwrap();
    assert_eq!(session.value(1, 3), Some(&0));
}
/// Everything that a session tells about a place.
fn told_of(session: &Session<Sheet>, graph: &Graph<'_>) -> Vec<String> {
    let ticks = 0..=session.ticks();
    let places = ticks.flat_map(|tick| (1..=5).map(move |id| (tick, id)));
    let tell = |(tick, id)| {
        let given: Vec<_> = session.observed(id).map(Result::unwrap).collect();
        let waits: Vec<_> = session.pending(tick).collect();
        let value = (session.value(tick, id), session.status(tick, id));
        let why = (
            session.blockers(graph, tick, id),
            session.basis(graph, tick, id),
        );
        format!("{tick} {id}: {given:?} {waits:?} {value:?} {why:?}")
    };
    places.map(tell).collect()
}
#[test]
fn a_probe_tells_what_the_session_would_after_the_same_changes() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Sheet, &graph, LIMITS).unwrap();
    session.observe(&graph, [(1, 1), (2, 2)]).unwrap();
    let before = told_of(&session, &graph);
    let tried = session.probe(|probe| {
        probe.observe(&graph, [(1, 4)]).unwrap();
        probe.withdraw(&graph, 0, 2).unwrap();
        told_of(probe, &graph)
    });
    assert_eq!(told_of(&session, &graph), before);
    session.observe(&graph, [(1, 4)]).unwrap();
    session.withdraw(&graph, 0, 2).unwrap();
    assert_eq!(told_of(&session, &graph), tried);
    // Something waits, or half of it would not be told.
    assert!(session.pending(1).next().is_some());
}
/// All that a trial of one change tells, whether or not it is refused.
fn attempt(
    session: &mut Session<Sheet>,
    store: &Store<'_>,
    tip: Pin,
    act: &Act,
    most: Work,
) -> String {
    session.change_options(|options| options.budget.physical = most);
    session.probe(|probe| {
        let trace = perform!(probe, store, tip, act);
        let trace = trace.map(|trace| trace.events().collect::<Vec<_>>());
        format!("{trace:?} {:?} {:?}", probe.spent(), seen!(probe))
    })
}
#[test]
fn trying_again_tells_and_costs_what_the_first_trial_did() {
    let (mut stopped, mut tried) = (0, 0);
    for seed in 0..150 {
        let random = &mut Random(seed);
        let mut store = Store::new();
        let edits: Vec<Edit> = (1..=NODES)
            .flat_map(|id| declare(random, None, id))
            .collect();
        let tip = build(&mut store, &[], &edits);
        let ticks = 1 + random.below(3);
        let given: Vec<_> = (0..ticks * GIVENS).map(|_| random.below(9)).collect();
        // Nothing is remembered, so only what was read can make a difference.
        let open = |store: &Store<'_>| {
            let graph = Graph::open(store, tip).unwrap();
            let mut session = Session::new(Sheet, &graph, LIMITS).unwrap();
            session.change_options(|options| {
                options.remembered = 0;
                if seed % 3 == 0 {
                    options.evaluation = Evaluation::OnDemand;
                }
            });
            for values in given.chunks(GIVENS as usize) {
                _ = session.observe(&graph, (1..).zip(values.iter().copied()));
            }
            if seed % 2 == 0 {
                _ = session.skip_provenance(&graph);
            }
            session
        };
        let mut worn = open(&store);
        let ticks = worn.ticks();
        let acts: Vec<_> = (0..6)
            .map(|_| random_act(random, &mut store, tip, ticks))
            .collect();
        for act in acts.iter().chain(&acts).chain(&acts) {
            let mut most = Work::UNLIMITED;
            if random.below(3) == 0 {
                most.reads = random.below(40);
            }
            let first = attempt(&mut open(&store), &store, tip, act, most);
            assert_eq!(attempt(&mut worn, &store, tip, act, most), first);
            stopped += usize::from(first.starts_with("Err(Budget"));
            tried += 1;
        }
    }
    assert!(tried > 2000 && stopped > 200, "{tried} {stopped}");
}

/// More inputs than are identified one by one, and at the edges of that.
#[test]
fn a_wide_operation_is_identified_the_same_however_it_was_reached() {
    const LAST: Id = 1_000;
    for width in [1, 63, 64, 65, 128, 129, 200] {
        for delay in [0, 1] {
            let mut store = Store::new();
            let mut edits: Vec<Edit> = (1..=width).map(|id| put(id, GIVEN, 0)).collect();
            edits.push(put(LAST, SUM, 0));
            let uses = (1..=width).map(|id| wire(LAST * 10 + id, id, delay, id % 3 == 0));
            edits.push(Edit::SetRow(LAST, uses.collect()));
            let tip = build(&mut store, &[], &edits);
            let graph = Graph::open(&store, tip).unwrap();
            let open = |changed: &[(Id, u64)]| {
                let mut session = Session::new(Sheet, &graph, LIMITS).unwrap();
                for tick in 0..2 {
                    let values = (1..=width).map(|id| (id, id + tick));
                    session.observe(&graph, values).unwrap();
                }
                for (id, value) in changed {
                    session.intervene(&graph, 0, *id, Some(*value)).unwrap();
                }
                session
            };
            let told = |session: &Session<Sheet>| {
                let at = |tick| (session.cause(tick, LAST), session.provenance(tick, LAST));
                (at(0), at(1))
            };
            let mut worn = open(&[]);
            let random = &mut Random(width);
            let mut kept = vec![];
            for round in 0..40 {
                let tried = (1 + random.below(width), 1_000 + random.below(5));
                let both: Vec<_> = kept.iter().copied().chain([tried]).collect();
                let seen = worn.probe(|probe| {
                    probe.intervene(&graph, 0, tried.0, Some(tried.1)).unwrap();
                    told(probe)
                });
                assert_eq!(seen, told(&open(&both)), "{width} {delay} {round}");
                assert_eq!(told(&worn), told(&open(&kept)));
                if round % 7 == 0 {
                    worn.intervene(&graph, 0, tried.0, Some(tried.1)).unwrap();
                    kept.push(tried);
                }
            }
        }
    }
}

/// The same operations, but whoever reads something with an odd number depends on
/// the value alone. So the declaration of a target decides, too.
struct Odd;
impl Operations for Odd {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [10; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        Sheet.identity(value)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        Sheet.delay(edge)
    }
    fn dependence(&self, _: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match number(target) % 2 {
            1 => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn topics(&self, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Vec<Topic> {
        Sheet.topics(node, uses)
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        Sheet.watches(node)
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Id> {
        Sheet.waits(call)
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        Sheet.run(call)
    }
}
/// What a session read of one commit is kept for the next one. One that has gone
/// through many edits tells and costs the same as one that begins there.
#[test]
fn a_session_after_many_edits_equals_one_that_begins_there() {
    let (mut compared, mut edited) = (0, 0);
    for seed in 0..300 {
        let random = &mut Random(seed);
        let mut store = Store::new();
        let edits: Vec<Edit> = (1..=NODES)
            .flat_map(|id| declare(random, None, id))
            .collect();
        let mut tip = build(&mut store, &[], &edits);
        let options = Options {
            // Else what was remembered would make a difference.
            remembered: 0,
            evaluation: match seed % 3 {
                0 => Evaluation::OnDemand,
                _ => Evaluation::Eager,
            },
            ..LIMITS
        };
        let open = |store: &Store<'_>, tip: Pin, done: &[Act]| {
            let graph = Graph::open(store, tip).unwrap();
            let mut session = Session::new(Odd, &graph, options.clone()).ok()?;
            for act in done {
                perform!(session, store, tip, act).ok()?;
            }
            session.settle(&graph).ok()?;
            if seed % 2 == 0 {
                session.skip_provenance(&graph).ok()?;
            }
            Some(session)
        };
        let Some(mut worn) = open(&store, tip, &[]) else {
            continue;
        };
        // Everything but the edits, which a new session has behind it.
        let mut done: Vec<Act> = vec![];
        for _ in 0..25 {
            let act = random_act(random, &mut store, tip, worn.ticks());
            let settled = worn.settle(&Graph::open(&store, tip).unwrap()).is_ok();
            let fresh = open(&store, tip, &done).filter(|_| settled);
            let one = perform!(worn, &store, tip, &act);
            if let Some(mut fresh) = fresh {
                let other = perform!(fresh, &store, tip, &act);
                assert_eq!(one.as_ref().err(), other.as_ref().err(), "{seed}");
                if worn.traces_provenance() == fresh.traces_provenance() {
                    // One that skips it may know more than it needs after an edit,
                    // and then it follows more.
                    let is_whole = worn.traces_provenance();
                    if is_whole {
                        assert_eq!(worn.spent().logical, fresh.spent().logical, "{seed}");
                        assert_eq!(worn.spent().physical, fresh.spent().physical, "{seed}");
                    }
                    let pairs = told_by(&worn).into_iter().zip(told_by(&fresh));
                    for ((place, one, known), (_, other, new)) in pairs {
                        assert_eq!(one, other, "{seed} {place:?} {act:?}");
                        let is_same = known == new || (!is_whole && new.is_none());
                        assert!(is_same, "{seed} {place:?} {act:?}");
                    }
                    compared += 1;
                }
            }
            if one.is_err() {
                continue;
            }
            match act {
                Act::Revise(next) => {
                    tip = next;
                    edited += 1;
                }
                Act::Demand(..) => {}
                act => done.push(act),
            }
        }
        let graph = Graph::open(&store, tip).unwrap();
        let ticks = 0..worn.ticks();
        if let Ok(checked) = worn.check(&graph, ticks) {
            assert_eq!(checked.mismatches, [], "{seed}");
        }
    }
    assert!(compared > 2_000 && edited > 1_000, "{compared} {edited}");
}
/// Ticks run on many commits, and what is kept of one serves the others only where
/// they are the same. A check reads everything for itself.
#[test]
fn ticks_on_many_commits_are_told_apart() {
    let (mut checked, mut moved) = (0, 0);
    for seed in 0..300 {
        let random = &mut Random(seed);
        let mut store = Store::new();
        let edits: Vec<Edit> = (1..=NODES)
            .flat_map(|id| declare(random, None, id))
            .collect();
        let mut tip = build(&mut store, &[], &edits);
        let first = Graph::open(&store, tip).unwrap();
        let Ok(mut session) = Session::new(Odd, &first, LIMITS) else {
            continue;
        };
        for _ in 0..25 {
            let act = random_act(random, &mut store, tip, session.ticks());
            let is_done = match act {
                Act::Revise(next) => {
                    let graph = Graph::open(&store, next).unwrap();
                    // Mostly the ticks to come, as if something was learned.
                    let from = match random.below(4) {
                        0 => random.below(session.ticks() + 1),
                        _ => session.ticks(),
                    };
                    let is_done = session.revise_from(&graph, from, None).is_ok();
                    if is_done {
                        tip = next;
                        moved += 1;
                    }
                    is_done
                }
                act => perform!(session, &store, tip, &act).is_ok(),
            };
            let graph = Graph::open(&store, tip).unwrap();
            if !is_done || session.settle(&graph).is_err() {
                continue;
            }
            if let Ok(found) = session.check(&graph, 0..session.ticks()) {
                assert_eq!(found.mismatches, [], "{seed}");
                checked += 1;
            }
        }
    }
    assert!(checked > 2_000 && moved > 1_000, "{checked} {moved}");
}
type Told = ((u64, Id), String, Option<Pin>);
fn told_by(session: &Session<Odd>) -> Vec<Told> {
    let places = (0..session.ticks()).flat_map(|t| (1..=NODES).map(move |id| (t, id)));
    let look = |(tick, id)| {
        let stands = format!(
            "{:?} {:?}",
            session.status(tick, id),
            session.cause(tick, id)
        );
        ((tick, id), stands, session.provenance(tick, id))
    };
    places.map(look).collect()
}
