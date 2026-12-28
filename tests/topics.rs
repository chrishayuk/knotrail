#![cfg(feature = "compute")]
//! Conclusions that rest on what is found under a topic, or on finding nothing.
//! Every warm result must equal a cold run and a plain recursion.
#[path = "random/congruential.rs"]
mod random;

use knotrail::{
    compute::{
        Budget, Call, Codec, Evaluation, Evolution, Evolve, Log, Measure, Operations, Options,
        Refusal, Resource, Schedule, Session, Status, Topic, Wait,
    },
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Record, Store, Value},
    pin, Id, Pin,
};
use random::Random;
use std::collections::{BTreeMap, BTreeSet};

/// Shows what was observed, or else 1.
const GIVEN: &str = "Given";
/// Its number and its inputs. Found under its key.
const ITEM: &str = "Item";
/// Adds up the numbers of all items with its key.
const TOTAL: &str = "Total";
/// Waits while there is any item with its key.
const CLEAR: &str = "Clear";
/// Counts the uses of the occurrence that its key names.
const USES: &str = "Uses";
/// Puts an item under a key that depends on its inputs.
const MOVER: &str = "Mover";

const KEY: &str = "key";
const NUMBER: &str = "number";
const DELAY: &str = "delay";
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 10,
    ..Options::DEFAULT
};
const KEYS: u64 = 3;

fn number(record: &Record<'_>, name: &str) -> u64 {
    match record.get(name) {
        Some(Value::Uint(n)) => n,
        _ => 0,
    }
}
fn with_key(key: u64) -> Topic {
    Topic::new("with key", &key.to_le_bytes())
}
fn uses_of(id: Id) -> Topic {
    Topic::new("uses", &id.to_le_bytes())
}
struct Board;
impl Operations for Board {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        number(&edge.record, DELAY)
    }
    fn topics(&self, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Vec<Topic> {
        let item = (node.record.label == ITEM).then(|| with_key(number(&node.record, KEY)));
        let targets = uses.iter().map(|edge| uses_of(edge.target));
        item.into_iter().chain(targets).collect()
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        let key = number(&node.record, KEY);
        match node.record.label {
            TOTAL | CLEAR => vec![with_key(key)],
            USES => vec![uses_of(key)],
            _ => vec![],
        }
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Self::Error> {
        let topic = with_key(number(&call.node.record, KEY));
        let is_clear = || call.found(&topic).unwrap().is_empty();
        Ok(match call.node.record.label == CLEAR && !is_clear() {
            true => vec![Wait::Topic(topic)],
            false => vec![],
        })
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let record = &call.node.record;
        let key = number(record, KEY);
        let inputs: u64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        assert!(call.found(&Topic::new("other", b"")).is_none());
        Ok(match record.label {
            GIVEN => call.observed.copied().unwrap_or(1),
            ITEM => number(record, NUMBER) + inputs,
            TOTAL => {
                let found = call.found(&with_key(key)).unwrap();
                let numbers = found.iter().map(|item| number(&item.record, NUMBER));
                100 * numbers.sum::<u64>() + inputs
            }
            USES => call.found(&uses_of(key)).unwrap().len() as u64,
            _ => 1 + inputs,
        })
    }
}
/// What a mover puts somewhere.
const MOVED: Id = 100;
impl Evolve for Board {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == MOVER
    }
    fn edits(&self, node: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        vec![put(MOVED + node.id, ITEM, value % KEYS, *value)]
    }
}
fn put(id: Id, label: &str, key: u64, n: u64) -> Edit {
    let properties = [(KEY, Value::Uint(key)), (NUMBER, Value::Uint(n))];
    Edit::PutNode(id, Body::new(label, 1, &properties).unwrap())
}
fn wire(id: Id, target: Id, delay: u64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new("READS", 1, &[(DELAY, Value::Uint(delay))]).unwrap(),
    }
}
fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    commit(store, parents, edits).unwrap().admit(store).unwrap()
}
#[derive(Clone, Default)]
struct History {
    observed: Vec<BTreeMap<Id, u64>>,
    replaced: BTreeMap<(u64, Id), u64>,
}
/// None if it waits. Reads the graph of each tick directly, without any index.
fn plain(store: &Store<'_>, tips: &[Pin], history: &History, tick: u64, id: Id) -> Option<u64> {
    if let Some(value) = history.replaced.get(&(tick, id)) {
        return Some(*value);
    }
    let graph = Graph::open(store, tips[tick as usize]).unwrap();
    let node = graph.get(id).unwrap();
    let mut inputs = 0;
    for edge in graph.row(id).unwrap().uses() {
        let at = tick.checked_sub(number(&edge.record, DELAY));
        let Some(at) = at else { continue };
        let then = Graph::open(store, tips[at as usize]).unwrap();
        if then.get(edge.target).is_ok() {
            inputs += plain(store, tips, history, at, edge.target)?;
        }
    }
    let key = number(&node.record, KEY);
    let nodes = graph.nodes().unwrap();
    let items = || {
        let items = nodes.iter().filter(|n| n.record.label == ITEM);
        items.filter(|n| number(&n.record, KEY) == key)
    };
    Some(match node.record.label {
        GIVEN => *history.observed[tick as usize].get(&id).unwrap_or(&1),
        ITEM => number(&node.record, NUMBER) + inputs,
        TOTAL => 100 * items().map(|n| number(&n.record, NUMBER)).sum::<u64>() + inputs,
        CLEAR if items().count() > 0 => return None,
        USES => {
            let reads = |n: &&Occurrence<'_>| {
                let row = graph.row(n.id).unwrap();
                row.uses().iter().any(|edge| edge.target == key)
            };
            nodes.iter().filter(reads).count() as u64
        }
        _ => 1 + inputs,
    })
}
/// Results alone. How a withdrawn observation is recorded may differ from one
/// that was never made.
fn assert_agree(store: &Store<'_>, warm: &Session<Board>, cold: &Session<Board>) {
    for tick in 0..warm.ticks() {
        let tip = warm.revision_at(tick);
        assert_eq!(tip, cold.revision_at(tick));
        let graph = Graph::open(store, tip.unwrap()).unwrap();
        for node in graph.nodes().unwrap() {
            assert_eq!(warm.status(tick, node.id), cold.status(tick, node.id));
        }
    }
}
fn assert_true(store: &Store<'_>, warm: &Session<Board>, cold: &Session<Board>, history: &History) {
    assert_eq!(warm.ticks(), cold.ticks());
    let tips: Vec<Pin> = (0..warm.ticks())
        .map(|tick| warm.revision_at(tick).unwrap())
        .collect();
    for tick in 0..warm.ticks() {
        assert_eq!(warm.revision_at(tick), cold.revision_at(tick));
        let graph = Graph::open(store, tips[tick as usize]).unwrap();
        for node in graph.nodes().unwrap() {
            let id = node.id;
            let status = warm.status(tick, id);
            assert!(status.is_some());
            assert_eq!(status, cold.status(tick, id), "tick {tick}, {id}");
            assert_eq!(warm.cause(tick, id), cold.cause(tick, id));
            assert_eq!(warm.provenance(tick, id), cold.provenance(tick, id));
            let value = warm.value(tick, id).copied();
            assert_eq!(value, plain(store, &tips, history, tick, id));
        }
    }
}
fn cold(store: &Store<'_>, tip: Pin, history: &History) -> Session<Board> {
    let graph = Graph::open(store, tip).unwrap();
    let mut session = Session::new(Board, &graph, LIMITS).unwrap();
    for values in &history.observed {
        session.observe(&graph, values.clone()).unwrap();
    }
    for ((tick, id), value) in &history.replaced {
        session.intervene(&graph, *tick, *id, Some(*value)).unwrap();
    }
    session
}
impl Random {
    fn below(&mut self, end: u64) -> u64 {
        self.draw() % end
    }
}
const GIVENS: Id = 2;
const NODES: Id = 12;
const LABELS: [&str; 4] = [ITEM, TOTAL, CLEAR, USES];
/// A row that closes no loop within a tick.
fn row(random: &mut Random, id: Id) -> Vec<EdgeDecl> {
    let uses = random.below(3);
    let one = |slot| {
        let delay = random.below(3) / 2;
        let target = 1 + random.below(if delay == 0 { id - 1 } else { GIVENS });
        wire(id * 10 + slot, target, delay)
    };
    (0..uses).map(one).collect()
}
fn node(random: &mut Random, id: Id) -> Edit {
    let label = LABELS[random.below(LABELS.len() as u64) as usize];
    let key = match label {
        USES => 1 + random.below(NODES),
        _ => random.below(KEYS),
    };
    put(id, label, key, random.below(9))
}
fn first(random: &mut Random) -> Vec<Edit> {
    let givens = (1..=GIVENS).map(|id| put(id, GIVEN, 0, 0));
    let mut edits: Vec<Edit> = givens.collect();
    for id in GIVENS + 1..=NODES {
        edits.push(node(random, id));
    }
    for id in GIVENS + 1..=NODES {
        edits.push(Edit::SetRow(id, row(random, id)));
    }
    edits
}
/// One random edit that applies to this graph.
fn change(random: &mut Random, graph: &Graph<'_>) -> Vec<Edit> {
    let id = GIVENS + 1 + random.below(NODES - GIVENS);
    if !graph.get(id).is_ok() {
        return vec![node(random, id), Edit::SetRow(id, vec![])];
    }
    match random.below(4) {
        0 if graph.incoming(id).unwrap().is_empty() => {
            vec![Edit::SetRow(id, vec![]), Edit::RemoveNode(id)]
        }
        1 => {
            let mut row = row(random, id);
            row.retain(|edge| graph.get(edge.target).is_ok());
            vec![Edit::SetRow(id, row)]
        }
        _ => vec![node(random, id)],
    }
}
/// Returns how often a commit reached a watcher that it is not connected to.
fn random_history(seed: u64) -> usize {
    let random = &mut Random(seed);
    let mut store = Store::new();
    let mut tip = build(&mut store, &[], &first(random));
    let mut history = History::default();
    let mut session = {
        let graph = Graph::open(&store, tip).unwrap();
        Session::new(Board, &graph, LIMITS).unwrap()
    };
    let mut woken = 0;
    for _ in 0..40 {
        session.change_options(|o| {
            o.schedule = match random.below(2) {
                0 => Schedule::Waves,
                _ => Schedule::OneByOne,
            }
        });
        // Some calls are refused first and must leave nothing behind.
        let few = Options {
            operations: 1 + random.below(3) as usize,
            ..LIMITS
        };
        let is_tried = random.below(3) == 0;
        match random.below(4) {
            0 => {
                let graph = Graph::open(&store, tip).unwrap();
                let id = 1 + random.below(GIVENS);
                let values = BTreeMap::from([(id, random.below(5))]);
                if is_tried {
                    session.change_options(|o| {
                        o.operations = few.operations;
                    });
                    if session.observe(&graph, values.clone()).is_ok() {
                        history.observed.push(values.clone());
                    }
                    session.change_options(|o| {
                        o.operations = LIMITS.operations;
                    });
                }
                session.observe(&graph, values.clone()).unwrap();
                history.observed.push(values);
            }
            1 if session.ticks() > 0 => {
                let graph = Graph::open(&store, tip).unwrap();
                let place = (random.below(session.ticks()), 1 + random.below(NODES));
                if graph.get(place.1).is_ok() {
                    let value = (random.below(2) == 0).then(|| random.below(50));
                    session.intervene(&graph, place.0, place.1, value).unwrap();
                    match value {
                        Some(value) => history.replaced.insert(place, value),
                        None => history.replaced.remove(&place),
                    };
                }
            }
            _ => {
                let edits = change(random, &Graph::open(&store, tip).unwrap());
                let next = build(&mut store, &[tip], &edits);
                let graph = Graph::open(&store, next).unwrap();
                if is_tried {
                    session.change_options(|o| {
                        o.operations = few.operations;
                    });
                    let is_done = session.revise(&graph).is_ok();
                    session.change_options(|o| {
                        o.operations = LIMITS.operations;
                    });
                    if is_done {
                        tip = next;
                    }
                }
                if tip != next {
                    match session.revise(&graph) {
                        Ok(trace) => {
                            tip = next;
                            let touched: BTreeSet<Id> = edits
                                .iter()
                                .map(|edit| match edit {
                                    Edit::PutNode(id, _) | Edit::SetRow(id, _) => *id,
                                    Edit::RemoveNode(id) => *id,
                                    _ => unreachable!(),
                                })
                                .collect();
                            let ran = trace.events().map(|(_, id, _)| id);
                            woken += ran.filter(|id| !touched.contains(id)).count();
                        }
                        // It would take away an occurrence with a replacement.
                        Err(refused) => {
                            assert!(matches!(refused, Refusal::Stranded(_)))
                        }
                    }
                }
            }
        }
        let cold = cold(&store, tip, &history);
        assert_true(&store, &session, &cold, &history);
        let graph = Graph::open(&store, tip).unwrap();
        assert!(session
            .check(&graph, 0..session.ticks())
            .unwrap()
            .is_clean());
    }
    woken
}
#[test]
fn random_edits_give_what_a_cold_run_and_a_plain_recursion_give() {
    let woken: usize = (0..150).map(random_history).sum();
    assert!(woken > 1000, "{woken}");
}
#[test]
#[ignore = "takes minutes in a debug build"]
fn many_more_random_edits() {
    (1000..11_000).for_each(|seed| _ = random_history(seed));
}

fn learned(store: &mut Store<'_>, base: Pin, history: &History) -> Evolution<Board> {
    let graph = Graph::open(store, base).unwrap();
    let mut evolution = Evolution::new(Board, &graph, LIMITS).unwrap();
    for values in &history.observed {
        evolution.observe(store, values.clone()).unwrap();
    }
    for ((tick, id), value) in &history.replaced {
        evolution
            .intervene(store, *tick, *id, Some(*value))
            .unwrap();
    }
    evolution
}
/// Movers put items under topics that others watch, so what is found differs
/// from tick to tick, and a change to the past moves it again.
#[test]
fn learned_graphs_and_corrected_pasts_are_followed_at_every_tick() {
    for seed in 0..60 {
        let random = &mut Random(seed);
        let mut store = Store::new();
        let mut edits = first(random);
        for (id, given) in [(20, 1), (21, 2)] {
            edits.push(put(id, MOVER, 0, 0));
            edits.push(Edit::SetRow(id, vec![wire(id * 10, given, 0)]));
        }
        let base = build(&mut store, &[], &edits);
        let mut history = History::default();
        let mut evolution = learned(&mut store, base, &history);
        for _ in 0..14 {
            let ticks = evolution.session().ticks();
            if ticks == 0 || random.below(3) > 0 {
                let id = 1 + random.below(GIVENS);
                let values = BTreeMap::from([(id, random.below(5))]);
                evolution.observe(&mut store, values.clone()).unwrap();
                history.observed.push(values);
            } else {
                let place = (random.below(ticks), 1 + random.below(GIVENS));
                let value = random.below(5);
                if random.below(3) == 0 {
                    let few = Options {
                        operations: 2,
                        ..LIMITS
                    };
                    evolution.change_options(|o| {
                        o.operations = few.operations;
                    });
                    let tried = evolution.intervene(&mut store, place.0, place.1, Some(value));
                    if tried.is_ok() {
                        history.replaced.insert(place, value);
                    }
                    evolution.change_options(|o| {
                        o.operations = LIMITS.operations;
                    });
                } else {
                    evolution
                        .intervene(&mut store, place.0, place.1, Some(value))
                        .unwrap();
                    history.replaced.insert(place, value);
                }
            }
            evolution.settle(&store).unwrap();
            // What a tick was told can stop counting and count again.
            let place = (random.below(evolution.session().ticks()), 1);
            if history.observed[place.0 as usize].contains_key(&place.1) {
                evolution.withdraw(&mut store, place.0, place.1).unwrap();
                evolution.settle(&store).unwrap();
                let mut without = history.clone();
                without.observed[place.0 as usize].remove(&place.1);
                let cold = learned(&mut store, base, &without);
                assert_agree(&store, evolution.session(), cold.session());
                evolution.reinstate(&mut store, place.0, place.1).unwrap();
                evolution.settle(&store).unwrap();
            }
            let cold = learned(&mut store, base, &history);
            assert_true(&store, evolution.session(), cold.session(), &history);
        }
    }
}

struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        [6; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
/// The graphs that follow from the evidence, by plain commits and plain recursion.
fn plain_graphs(store: &mut Store<'_>, base: Pin, history: &History) -> Vec<Pin> {
    let mut tips = vec![base];
    for tick in 0..history.observed.len() as u64 {
        let tip = tips[tick as usize];
        let nodes = Graph::open(store, tip).unwrap().nodes().unwrap();
        let movers = nodes.iter().filter(|node| Board.is_editor(node));
        let edits: Vec<Edit> = movers
            .filter_map(|node| Some((node, plain(store, &tips, history, tick, node.id)?)))
            .flat_map(|(node, value)| Board.edits(node, &value))
            .collect();
        tips.push(match edits.is_empty() {
            true => tip,
            false => build(store, &[tip], &edits),
        });
    }
    tips
}
/// A change of the past reaches later ticks through what is found there too, also
/// where every result was given up or lost in a restart. The graphs are compared before anything else is
/// computed.
#[test]
fn a_change_reaches_through_topics_what_was_given_up() {
    let (mut moved, mut kept, mut based, mut restarts) = (0, 0, 0, 0);
    for seed in 0..80 {
        let random = &mut Random(seed + 500);
        let mut store = Store::new();
        let mut edits = first(random);
        // The second mover reads what is found, so graphs depend on earlier ones.
        for (id, read, delay) in [(20, 1, 0), (21, 19, 1)] {
            edits.push(put(id, MOVER, 0, 0));
            edits.push(Edit::SetRow(id, vec![wire(id * 10, read, delay)]));
        }
        edits.push(put(19, TOTAL, random.below(KEYS), 0));
        let mut base = build(&mut store, &[], &edits);
        let mut history = History::default();
        let mut evolution = learned(&mut store, base, &history);
        let made = Log::of([8; 32], "board", &Bytes, evolution.session());
        let (mut log, saved) = made.unwrap();
        evolution.hand_over(saved).unwrap();
        for _ in 0..30 {
            if random.below(5) == 0 {
                // It goes on from its log alone, and every result is lost.
                let saved = log.add(&Bytes, evolution.session()).unwrap();
                evolution.hand_over(saved).unwrap();
                let made = log.evolution(Board, &Bytes, &mut store, LIMITS, Budget::UNLIMITED);
                evolution = made.unwrap();
                restarts += 1;
            }
            evolution.change_options(|o| {
                o.evaluation = [Evaluation::Eager, Evaluation::OnDemand][random.below(2) as usize];
                o.remembered = [0, LIMITS.remembered][random.below(2) as usize];
            });
            let ticks = evolution.session().ticks();
            if random.below(2) == 0 {
                let before = random.below(ticks + 1);
                evolution.release(&store, before).unwrap();
            }
            let tip = evolution.session().revision();
            match random.below(6) {
                0..=2 => {
                    let id = 1 + random.below(GIVENS);
                    let values = BTreeMap::from([(id, random.below(5))]);
                    evolution.observe(&mut store, values.clone()).unwrap();
                    history.observed.push(values);
                }
                3 | 4 if ticks > 0 => {
                    let place = (random.below(ticks), 1 + random.below(GIVENS));
                    let value = random.below(5);
                    evolution
                        .intervene(&mut store, place.0, place.1, Some(value))
                        .unwrap();
                    history.replaced.insert(place, value);
                    match evolution.session().revision() == tip {
                        true => kept += 1,
                        false => moved += 1,
                    }
                }
                _ => {
                    let edits = change(random, &Graph::open(&store, base).unwrap());
                    let next = build(&mut store, &[base], &edits);
                    evolution.rebase(&mut store, next).unwrap();
                    base = next;
                    based += 1;
                }
            }
            let session = evolution.session();
            let mut is: Vec<Pin> = (0..session.ticks())
                .map(|tick| session.revision_at(tick).unwrap())
                .collect();
            is.push(session.revision());
            assert_eq!(is, plain_graphs(&mut store, base, &history), "seed {seed}");
            if random.below(4) == 0 {
                evolution.settle(&store).unwrap();
                let cold = learned(&mut store, base, &history);
                assert_true(&store, evolution.session(), cold.session(), &history);
            }
        }
    }
    println!("moved {moved} kept {kept} based {based} restarts {restarts}");
    assert!(moved > 100 && kept > 100 && based > 100 && restarts > 100);
}

const GATE: Id = 1;
const AFTER: Id = 2;
const OTHER: Id = 3;
const BLOCKER: Id = 9;
fn gates(store: &mut Store<'_>) -> Pin {
    let edits = [
        put(GATE, CLEAR, 1, 0),
        put(AFTER, "Sum", 0, 0),
        put(OTHER, CLEAR, 2, 0),
        Edit::SetRow(AFTER, vec![wire(1, GATE, 0)]),
    ];
    build(store, &[], &edits)
}
#[test]
fn something_new_ends_a_conclusion_that_it_is_not_connected_to() {
    let mut store = Store::new();
    let clear = gates(&mut store);
    let blocked = build(&mut store, &[clear], &[put(BLOCKER, ITEM, 1, 0)]);
    let (clear, blocked) = (
        Graph::open(&store, clear).unwrap(),
        Graph::open(&store, blocked).unwrap(),
    );
    let mut session = Session::new(Board, &clear, LIMITS).unwrap();
    session.observe(&clear, []).unwrap();
    assert_eq!(session.value(0, AFTER), Some(&2));

    let trace = session.revise(&blocked).unwrap();
    let waits = [Wait::Topic(with_key(1))];
    assert_eq!(session.status(0, GATE), Some(Status::Pending(&waits)));
    assert!(session.value(0, AFTER).is_none());
    let blockers = session.blockers(&blocked, 0, AFTER).unwrap();
    assert_eq!(blockers, BTreeSet::from([(0, GATE)]));
    // Nobody looks at the gate with another key.
    assert!(trace.events().all(|(_, id, _)| id != OTHER));

    // Once it is gone the conclusion holds again, and nothing has to run.
    assert_eq!(session.revise(&clear).unwrap().ran(), 0);
    assert_eq!(session.value(0, AFTER), Some(&2));
}
#[test]
fn what_is_found_is_paid_for_before_it_is_read() {
    let mut store = Store::new();
    let tip = gates(&mut store);
    let items: Vec<Edit> = (0..50).map(|i| put(10 + i, ITEM, 1, 0)).collect();
    let tip = build(&mut store, &[tip], &items);
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Board, &graph, LIMITS).unwrap();
    session.observe(&graph, []).unwrap();
    // One use and fifty items.
    let spent = session.spent();
    assert_eq!(spent.logical.reads, 51);
    assert!(spent.physical.reads >= 51);

    let mut session = Session::new(Board, &graph, LIMITS).unwrap();
    let mut budget = Budget::UNLIMITED;
    budget.logical.reads = 50;
    session.change_options(|o| o.budget = budget);
    let refused = session.observe(&graph, []).unwrap_err();
    assert_eq!(refused, Refusal::Budget(Measure::Logical, Resource::Reads));
    assert_eq!(session.ticks(), 0);
}
/// Many are used by one occurrence and watch who uses them. Only those that
/// gain or lose a use are asked again when its row changes.
#[test]
fn a_new_row_wakes_only_those_it_gains_or_loses() {
    const MANY: u64 = 200;
    let mut store = Store::new();
    let watcher = |id| put(id, USES, id, 0);
    let mut edits: Vec<Edit> = (1..=MANY + 1).map(watcher).collect();
    let row = |targets: std::ops::Range<u64>| {
        let uses = targets.map(|target| wire(1000 + target, target, 0));
        Edit::SetRow(500, uses.collect())
    };
    edits.extend([put(500, "Sum", 0, 0), row(1..MANY + 1)]);
    let before = build(&mut store, &[], &edits);
    let after = build(&mut store, &[before], &[row(2..MANY + 2)]);
    let (before, after) = (
        Graph::open(&store, before).unwrap(),
        Graph::open(&store, after).unwrap(),
    );
    let mut session = Session::new(Board, &before, LIMITS).unwrap();
    session.observe(&before, []).unwrap();
    session.revise(&after).unwrap();
    // Both ends and the sum.
    assert_eq!(session.spent().logical.operations, 3);
    let uses = [1, 2, MANY + 1].map(|id| *session.value(0, id).unwrap());
    assert_eq!(uses, [0, 1, 1]);
}
