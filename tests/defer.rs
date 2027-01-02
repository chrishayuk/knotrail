#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Operations that wait. Every status and cause must equal a cold run, and
//! every status a plain recursive evaluation.
#[path = "random/xorshift.rs"]
mod random;
#[path = "saved/shelf.rs"]
mod shelf;

use knotrail::{compute::*, ordered2::*, Pin};
use random::Random;
use shelf::Shelf;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

/// Shows what was observed last and waits until something is.
const GIVEN: &str = "Given";
/// Needs every input.
const SUM: &str = "Sum";
/// Goes on with whatever is there once enough inputs are, and shows the largest.
const QUORUM: &str = "Quorum";
/// Waits for a use to appear, and for any use that bars it to go.
const LINK: &str = "Link";
/// Waits until a candidate is eligible.
const PICK: &str = "Pick";
/// A sum whose result gives the link its first use.
const GROW: &str = "Grow";
const LABELS: [&str; 6] = [GIVEN, SUM, SUM, QUORUM, LINK, PICK];

const READS: &str = "READS";
const PARTIAL: &str = "PARTIAL";
const OFFERS: &str = "OFFERS";
const BARS: &str = "BARS";
const ROLES: [&str; 6] = [READS, READS, READS, PARTIAL, OFFERS, BARS];

const NEED: &str = "need";
const DELAY: &str = "delay";
const NOBODY: u64 = 0;
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};

#[derive(Debug, PartialEq)]
struct Blown;
#[derive(Default)]
struct Office {
    runs: AtomicUsize,
    broken: AtomicU64,
    /// Uses that depend on a value alone, by the low bits of their ID.
    values: u64,
}
impl Office {
    fn ran(&self) -> usize {
        self.runs.swap(0, Ordering::Relaxed)
    }
}
fn number(record: &Record<'_>, name: &str) -> u64 {
    match record.get(name) {
        Some(Value::Uint(n)) => n,
        _ => 0,
    }
}
fn values<'c>(call: &'c Call<'_, f64>) -> impl Iterator<Item = f64> + 'c {
    call.inputs.iter().filter_map(|i| i.value().copied())
}
impl Operations for Office {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [5; 32]
    }
    fn identity(&self, v: &f64) -> Pin {
        knotrail::pin(&v.to_bits().to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        number(&edge.record, DELAY)
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match self.values >> (edge.id % 64) & 1 == 1 {
            true => Dependence::Value,
            false => Dependence::History,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == OFFERS
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == PARTIAL
    }
    /// Candidates whose weight exceeds the plain inputs together.
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<u64>, Blown> {
        let plain: f64 = values(call).sum();
        let edges = call.inputs.iter().map(|i| i.edge);
        let chosen = edges.filter(|e| self.is_candidate(e) && e.weight > plain);
        Ok(chosen.map(|e| e.id).collect())
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let those = |is_wanted: fn(&Read<'_, f64>) -> bool| {
            let inputs = call.inputs.iter().filter(|i| is_wanted(&i.read()));
            let waits: Vec<_> = inputs.map(|i| Wait::Use(i.edge.id)).collect();
            match waits.is_empty() {
                true => vec![Wait::Declaration],
                false => waits,
            }
        };
        let arrived = values(call).count() as u64;
        let is_barred = || call.inputs.iter().any(|i| i.edge.record.label == BARS);
        Ok(match call.node.record.label {
            GIVEN if call.observed.is_none() && arrived == 0 => vec![Wait::Observation],
            QUORUM if arrived < number(&call.node.record, NEED) => {
                those(|read| matches!(read, Read::Pending))
            }
            LINK if call.inputs.is_empty() || is_barred() => vec![Wait::Declaration],
            PICK if arrived == 0 => those(|read| matches!(read, Read::Blocked)),
            _ => vec![],
        })
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        if self.broken.load(Ordering::Relaxed) == call.node.id {
            return Err(Blown);
        }
        let weighted = || {
            let inputs = call.inputs.iter();
            inputs.filter_map(|i| Some(i.edge.weight * i.value()?))
        };
        Ok(match call.node.record.label {
            GIVEN => match call.observed {
                Some(v) => *v,
                None => values(&call).next().ok_or(Blown)?,
            },
            QUORUM => values(&call).fold(f64::NEG_INFINITY, f64::max),
            _ => weighted().sum(),
        })
    }
}
/// The link in the tests of learning.
const JOINT: u64 = 3;
impl Evolve for Office {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == GROW
    }
    fn edits(&self, _: &Occurrence<'_>, _: &f64) -> Vec<Edit> {
        vec![Edit::SetRow(JOINT, vec![wire(90, 1, READS, 0, 1.0)])]
    }
}
fn node(id: u64, label: &str, need: u64) -> Edit {
    let body = Body::new(label, 1, &[(NEED, Value::Uint(need))]).unwrap();
    Edit::PutNode(id, body)
}
fn wire(id: u64, target: u64, role: &str, delay: u64, weight: f64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(role, 1, &[(DELAY, Value::Uint(delay))]).unwrap(),
    }
}
/// A source that keeps showing what it was given.
fn given(id: u64) -> Vec<Edit> {
    let own = wire(1000 + id, id, PARTIAL, 1, 1.0);
    vec![node(id, GIVEN, 0), Edit::SetRow(id, vec![own])]
}
fn reads(edge: u64, target: u64) -> EdgeDecl {
    wire(edge, target, READS, 0, 1.0)
}
fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    let commit = commit(store, parents, edits).unwrap();
    commit.admit(store).unwrap()
}
fn follow(g: &Graph<'_>) -> Session<Office> {
    Session::new(Office::default(), g, LIMITS).unwrap()
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        knotrail::pin(b"binary64, little endian")
    }
    fn encode(&self, v: &f64) -> Vec<u8> {
        v.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
const NAME: &str = "main";
/// Save, close the file and go on from a new one.
fn through_a_file(
    s: &mut Session<Office>,
    store: &Store<'_>,
    room: u64,
    dir: &Directory,
) -> Session<Office> {
    let open = || Shelf::open(&dir.0.join("graph"), Bits, room);
    open().save(NAME, store, s).unwrap();
    let ops = Office {
        values: s.operations().values,
        ..Office::default()
    };
    let resumed = open()
        .resume(NAME, ops, store, s.options().clone())
        .unwrap()
        .unwrap();
    resumed
}
/// Where one session is saved again and again.
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-defer-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

const A: u64 = 1;
const B: u64 = 2;
const C: u64 = 3;
const D: u64 = 4;
/// C = A + B and D = C * 2.
fn formula() -> Vec<Edit> {
    let mut edits = [given(A), given(B)].concat();
    edits.extend([
        node(C, SUM, 0),
        Edit::SetRow(C, vec![reads(1, A), reads(2, B)]),
        node(D, SUM, 0),
        Edit::SetRow(D, vec![wire(3, C, READS, 0, 2.0)]),
    ]);
    edits
}
#[test]
fn a_formula_waits_through_a_restart_and_completes_by_itself() {
    let mut store = Store::new();
    let tip = build(&mut store, &[], &formula());
    let g = Graph::open(&store, tip).unwrap();
    let dir = Directory::new();
    let mut s = follow(&g);
    let trace = s.observe(&g, [(A, 10.0)]).unwrap();
    assert_eq!(s.status(0, A), Some(Status::Value(&10.0)));
    assert_eq!(s.status(0, B), Some(Status::Pending(&[Wait::Observation])));
    assert_eq!(s.status(0, C), Some(Status::Pending(&[Wait::Use(2)])));
    assert_eq!(s.status(0, D), Some(Status::Pending(&[Wait::Use(3)])));
    assert!(matches!(trace.outcome(0, D), Outcome::Suspended(_)));
    assert_eq!(s.blockers(&g, 0, D).unwrap(), BTreeSet::from([(0, B)]));
    assert_eq!(s.operations().ran(), 1);

    let mut s = through_a_file(&mut s, &store, 1 << 20, &dir);
    s.settle(&g).unwrap();
    let waiting: Vec<_> = s.pending(0).map(|(id, _)| id).collect();
    assert_eq!(waiting, [B, C, D]);
    // Waiting costs nothing, and neither does another tick of it.
    s.change_options(|o| o.evaluation = Evaluation::Eager);
    s.observe(&g, []).unwrap();
    assert_eq!(s.operations().ran(), 1, "only A repeats what it was given");

    s.observe(&g, [(B, 5.0)]).unwrap();
    assert_eq!((s.value(2, C), s.value(2, D)), (Some(&15.0), Some(&30.0)));
    assert_eq!(s.pending(2).count(), 0);
    // What was unknown at the time still is.
    assert_eq!(s.pending(1).count(), 3);

    s.intervene(&g, 2, B, Some(7.0)).unwrap();
    assert_eq!((s.value(2, C), s.value(2, D)), (Some(&17.0), Some(&34.0)));
    s.intervene(&g, 2, B, None).unwrap();
    assert_eq!(s.value(2, D), Some(&30.0));

    // Withdraw the evidence, and everything waits again.
    s.withdraw(&g, 2, B).unwrap();
    assert_eq!(s.blockers(&g, 2, D).unwrap(), BTreeSet::from([(2, B)]));
    let mut s = through_a_file(&mut s, &store, 1 << 20, &dir);
    s.settle(&g).unwrap();
    assert_eq!(s.value(2, D), None);
    s.operations().ran();
    assert_eq!(s.pending(2).count(), 3);
    s.reinstate(&g, 2, B).unwrap();
    // On demand nobody has looked yet whether these still wait.
    assert_eq!(s.pending(2).count(), 0);
    s.settle(&g).unwrap();
    assert_eq!(s.value(2, D), Some(&30.0));
    assert!(matches!(
        s.withdraw(&g, 1, B),
        Err(Refusal::Absent(Absent::Observation { node: B, tick: 1 }))
    ));
}
/// Whoever goes on without a value need not care why there is none.
#[test]
fn a_new_reason_to_wait_runs_only_readers_that_depend_on_it() {
    for (values, ran) in [(0, 1), (u64::MAX, 0)] {
        let mut store = Store::new();
        let edits = [
            node(1, GIVEN, 1),
            node(2, SUM, 1),
            Edit::SetRow(2, vec![wire(1, 1, PARTIAL, 0, 1.0)]),
        ];
        let first = build(&mut store, &[], &edits);
        let next = build(&mut store, &[first], &[node(1, GIVEN, 2)]);
        let [old, new] = [first, next].map(|pin| Graph::open(&store, pin).unwrap());
        let ops = Office {
            values,
            ..Office::default()
        };
        let mut s = Session::new(ops, &old, LIMITS).unwrap();
        s.observe(&old, []).unwrap();
        let provenance = s.provenance(0, 2);
        let trace = s.revise(&new).unwrap();
        assert!(matches!(trace.outcome(0, 1), Outcome::Suspended(_)));
        assert_eq!(trace.ran(), ran);
        assert_ne!(s.provenance(0, 2), provenance);
    }
}
#[test]
fn one_arrival_wakes_a_long_chain() {
    const LENGTH: u64 = 5_000;
    let mut edits = given(1);
    for id in 2..=LENGTH {
        edits.push(node(id, SUM, 0));
        edits.push(Edit::SetRow(id, vec![reads(LENGTH + id, id - 1)]));
    }
    let mut store = Store::new();
    let tip = build(&mut store, &[], &edits);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = follow(&g);
    s.observe(&g, []).unwrap();
    assert_eq!(s.pending(0).count() as u64, LENGTH);
    assert_eq!(s.blockers(&g, 0, LENGTH).unwrap(), BTreeSet::from([(0, 1)]));
    assert_eq!(s.operations().ran(), 0);
    let trace = s.observe(&g, [(1, 2.5)]).unwrap();
    assert_eq!(trace.ran() as u64, LENGTH);
    assert_eq!(s.value(1, LENGTH), Some(&2.5));
}
#[test]
fn alternatives_share_work_and_keep_their_own_witnesses() {
    // 1 to 3 are readings of one text. 4 follows from 1 or 2, and 5 from 3.
    // 6 compares whatever is known.
    let mut edits: Vec<_> = (1..=3).flat_map(given).collect();
    edits.extend([
        node(4, QUORUM, 1),
        Edit::SetRow(
            4,
            vec![wire(1, 1, PARTIAL, 0, 1.0), wire(2, 2, PARTIAL, 0, 1.0)],
        ),
        node(5, SUM, 0),
        Edit::SetRow(5, vec![reads(3, 3)]),
        node(6, QUORUM, 1),
        Edit::SetRow(
            6,
            vec![wire(4, 4, PARTIAL, 0, 1.0), wire(5, 5, PARTIAL, 0, 1.0)],
        ),
    ]);
    let mut store = Store::new();
    let tip = build(&mut store, &[], &edits);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = follow(&g);
    s.observe(&g, []).unwrap();
    let origins = [(0, 1), (0, 2), (0, 3)];
    assert_eq!(s.blockers(&g, 0, 6).unwrap(), BTreeSet::from(origins));

    s.observe(&g, [(1, 3.0), (2, 3.0)]).unwrap();
    assert_eq!((s.value(1, 4), s.value(1, 6)), (Some(&3.0), Some(&3.0)));
    assert_eq!(s.status(1, 5), Some(Status::Pending(&[Wait::Use(3)])));
    // One witness goes. The conclusion stands for a different reason.
    let both = s.cause(1, 4);
    s.withdraw(&g, 1, 1).unwrap();
    assert_eq!(s.value(1, 4), Some(&3.0));
    assert_ne!(s.cause(1, 4), both);
    // The other goes too, and what followed from either waits again.
    s.withdraw(&g, 1, 2).unwrap();
    assert_eq!((s.value(1, 4), s.value(1, 6)), (None, None));
    // The remaining alternative can still win.
    s.observe(&g, [(3, 8.0)]).unwrap();
    assert_eq!((s.value(2, 4), s.value(2, 6)), (None, Some(&8.0)));
    s.operations().ran();
    s.reinstate(&g, 1, 1).unwrap();
    s.reinstate(&g, 1, 2).unwrap();
    assert_eq!(s.cause(1, 4), both);
}
#[test]
fn relationships_that_are_missing_or_in_the_way_end_a_wait_when_edited() {
    let mut store = Store::new();
    let mut edits = given(1);
    edits.push(node(2, LINK, 0));
    let empty = build(&mut store, &[], &edits);
    let barred = vec![reads(1, 1), wire(2, 1, BARS, 0, 1.0)];
    let barred = build(&mut store, &[empty], &[Edit::SetRow(2, barred)]);
    let free = build(&mut store, &[barred], &[Edit::SetRow(2, vec![reads(1, 1)])]);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = follow(&open(empty));
    s.observe(&open(empty), [(1, 4.0)]).unwrap();
    let edit = Some(Status::Pending(&[Wait::Declaration][..]));
    assert_eq!(s.status(0, 2), edit);
    s.revise(&open(barred)).unwrap();
    assert_eq!(s.status(0, 2), edit);
    assert_eq!(s.operations().ran(), 1);
    s.revise(&open(free)).unwrap();
    assert_eq!(s.value(0, 2), Some(&4.0));
    s.revise(&open(barred)).unwrap();
    assert_eq!(s.status(0, 2), edit);
}
#[test]
fn a_learned_relationship_wakes_what_waited_for_it() {
    let mut edits = [given(1), given(2)].concat();
    edits.extend([
        node(JOINT, LINK, 0),
        node(4, GROW, 0),
        Edit::SetRow(4, vec![reads(1, 2)]),
        node(5, SUM, 0),
        Edit::SetRow(5, vec![reads(2, JOINT)]),
    ]);
    let mut store = Store::new();
    let first = build(&mut store, &[], &edits);
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Office::default(), &g, LIMITS).unwrap();
    // The editor itself waits, so nothing is learned yet.
    let evolved = e.observe(&mut store, [(1, 6.0)]).unwrap();
    assert!(evolved.commits.is_empty());
    e.observe(&mut store, [(2, 1.0)]).unwrap();
    assert_eq!(e.session().value(1, 5), None);
    e.observe(&mut store, []).unwrap();
    assert_eq!(e.session().value(2, 5), Some(&6.0));
    // Without the evidence the relationship was never learned.
    e.withdraw(&mut store, 1, 2).unwrap();
    assert_eq!(e.session().revision(), first);
    assert_eq!(e.session().value(2, 5), None);
    e.reinstate(&mut store, 1, 2).unwrap();
    assert_eq!(e.session().value(2, 5), Some(&6.0));
}
/// Waits for these once something is observed, whether they are its own or not.
struct Confused(Vec<Wait>);
impl Operations for Confused {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [6; 32]
    }
    fn identity(&self, v: &f64) -> Pin {
        Office::default().identity(v)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        number(&edge.record, DELAY)
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        Ok(call.observed.map_or(vec![], |_| self.0.clone()))
    }
    fn run(&self, _: Call<'_, f64>) -> Result<f64, Blown> {
        Ok(3.0)
    }
}
#[test]
fn waiting_for_a_use_of_somebody_else_is_refused() {
    let mut store = Store::new();
    let itself = Edit::SetRow(1, vec![wire(10, 1, READS, 1, 1.0)]);
    let tip = build(&mut store, &[], &[node(1, SUM, 0), itself]);
    let g = Graph::open(&store, tip).unwrap();
    let start = |waits: &[Wait]| {
        let mut s = Session::new(Confused(waits.to_vec()), &g, LIMITS).unwrap();
        s.observe(&g, []).unwrap();
        s
    };
    let (own, foreign) = (Wait::Use(10), Wait::Use(77));
    let mut s = start(&[own]);
    s.observe(&g, [(1, 1.0)]).unwrap();
    assert_eq!(s.status(1, 1), Some(Status::Pending(&[own])));
    // One of its own beside it excuses nothing, whichever comes first.
    for waits in [vec![foreign], vec![own, foreign], vec![foreign, own]] {
        let mut s = start(&waits);
        let cause = s.cause(0, 1);
        let refused = s.observe(&g, [(1, 1.0)]);
        assert!(matches!(
            refused,
            Err(Refusal::Foreign { node: 1, tick: 1 })
        ));
        assert_eq!((s.ticks(), s.status(1, 1)), (1, None));
        assert_eq!((s.value(0, 1), s.cause(0, 1)), (Some(&3.0), cause));
    }
}

#[derive(Clone, Default)]
struct History {
    observations: Vec<BTreeMap<u64, f64>>,
    replaced: BTreeMap<(u64, u64), f64>,
    withdrawn: BTreeSet<(u64, u64)>,
}
fn cold(store: &Store<'_>, tip: Pin, history: &History, values: u64) -> Session<Office> {
    let g = Graph::open(store, tip).unwrap();
    let ops = Office {
        values,
        ..Office::default()
    };
    let mut s = Session::new(ops, &g, LIMITS).unwrap();
    for (tick, values) in (0..).zip(&history.observations) {
        s.observe(&g, values.iter().map(|(id, v)| (*id, *v)))
            .unwrap();
        for (_, id) in history.withdrawn.range((tick, 0)..(tick + 1, 0)) {
            s.withdraw(&g, tick, *id).unwrap();
        }
        for ((_, id), v) in history.replaced.range((tick, 0)..(tick + 1, 0)) {
            s.intervene(&g, tick, *id, Some(*v)).unwrap();
        }
    }
    s
}
/// The meaning of waiting, without the engine.
struct Plain<'g> {
    g: Graph<'g>,
    ops: Office,
    history: &'g History,
    known: BTreeMap<(u64, u64), Result<f64, Vec<Wait>>>,
}
impl Plain<'_> {
    fn status(&mut self, tick: u64, id: u64) -> Result<f64, Vec<Wait>> {
        let place = (tick, id);
        if let Some(v) = self.history.replaced.get(&place) {
            return Ok(*v);
        }
        if let Some(known) = self.known.get(&place) {
            return known.clone();
        }
        let status = self.evaluate(tick, id);
        self.known.insert(place, status.clone());
        status
    }
    fn evaluate(&mut self, tick: u64, id: u64) -> Result<f64, Vec<Wait>> {
        // None stands for a tick before the first.
        type Seen = Option<Result<f64, Vec<Wait>>>;
        let g = self.g;
        let row = g.row(id).unwrap();
        let observed = self.history.observations[tick as usize].get(&id).copied();
        let observed = observed.filter(|_| !self.history.withdrawn.contains(&(tick, id)));
        let mut seen: Vec<Option<Seen>> = vec![None; row.uses().len()];
        let mut chosen = BTreeSet::new();
        for is_second in [false, true] {
            for (edge, seen) in row.uses().iter().zip(&mut seen) {
                let is_candidate = edge.record.label == OFFERS;
                if is_candidate == is_second && (!is_candidate || chosen.contains(&edge.id)) {
                    let at = tick.checked_sub(self.ops.delay(edge));
                    *seen = Some(at.map(|at| self.status(at, edge.target)));
                }
            }
            let pairs = row.uses().iter().zip(&seen);
            let stuck = pairs.filter(|(edge, seen)| {
                edge.record.label != PARTIAL && matches!(seen, Some(Some(Err(_))))
            });
            let stuck: Vec<_> = stuck.map(|(edge, _)| Wait::Use(edge.id)).collect();
            if !stuck.is_empty() {
                return Err(stuck);
            }
            let inputs: Vec<_> = row
                .uses()
                .iter()
                .zip(&seen)
                .map(|(edge, seen)| {
                    let read = match seen {
                        None => Read::Blocked,
                        Some(None) => Read::BeforeStart,
                        Some(Some(Ok(v))) => Read::Value(v),
                        Some(Some(Err(_))) => Read::Pending,
                    };
                    Input::new(*edge, read, None)
                })
                .collect();
            let call = Call::new(g.get(id).unwrap(), &inputs, observed.as_ref());
            if !is_second {
                chosen = self.ops.select(&call).unwrap().into_iter().collect();
                continue;
            }
            let waits = self.ops.waits(&call).unwrap();
            return match waits.is_empty() {
                true => Ok(self.ops.run(call).unwrap()),
                false => Err(waits),
            };
        }
        unreachable!()
    }
}
impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
    fn number(&mut self) -> f64 {
        self.next(9) as f64 / 4.0 - 0.5
    }
}
fn assert_true(
    store: &Store<'_>,
    tip: Pin,
    warm: &Session<Office>,
    history: &History,
) -> (usize, usize) {
    let g = Graph::open(store, tip).unwrap();
    let strict = cold(store, tip, history, 0);
    let cold = cold(store, tip, history, warm.operations().values);
    let mut plain = Plain {
        g,
        ops: Office::default(),
        history,
        known: BTreeMap::new(),
    };
    for id in plain.g.nodes().unwrap().iter().map(|n| n.id) {
        let ticks = (0u64..).zip(&history.observations);
        let observed = ticks.filter_map(|(tick, values)| {
            let counts = !history.withdrawn.contains(&(tick, id));
            Some((tick, values.get(&id)?, counts))
        });
        let listed: Vec<_> = warm.observed(id).map(Result::unwrap).collect();
        let listed = listed.iter().map(|o| (o.tick, o.value(), o.counts));
        assert!(listed.eq(observed), "node {id}");
    }
    let (mut done, mut waiting) = (0, 0);
    for tick in 0..warm.ticks() {
        for id in g.nodes().unwrap().iter().map(|n| n.id) {
            let expected = plain.status(tick, id);
            let is = match warm.status(tick, id).unwrap() {
                Status::Value(v) => Ok(v.to_bits()),
                Status::Pending(waits) => Err(waits.to_vec()),
                Status::Lost => unreachable!("not made from a log"),
            };
            *[&mut waiting, &mut done][usize::from(is.is_ok())] += 1;
            assert_eq!(is, expected.map(f64::to_bits), "node {id} tick {tick}");
            assert_eq!(warm.cause(tick, id), cold.cause(tick, id));
            assert_eq!(warm.provenance(tick, id), strict.cause(tick, id));
        }
        let waits = |s: &Session<Office>| {
            let pending = s.pending(tick).map(|(id, waits)| (id, waits.to_vec()));
            pending.collect::<Vec<_>>()
        };
        assert_eq!(waits(warm), waits(&cold));
    }
    (done, waiting)
}
/// Which uses depend on a value alone. Every fourth history has none and every
/// fourth only such uses. The others mix them.
fn mix(seed: u64) -> u64 {
    match seed % 4 {
        0 => 0,
        1 => u64::MAX,
        _ => seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
    }
}
fn random_history(seed: u64, steps: u64) -> (usize, usize) {
    const NODES: u64 = 16;
    let mut r = Random(seed * 7919);
    let mut store = Store::new();
    let mut last_edge = 0;
    let mut declare = |r: &mut Random, id: u64| {
        let uses = (0..r.next(4)).map(|_| {
            last_edge += 1;
            let role = ROLES[r.next(ROLES.len() as u64) as usize];
            // Undelayed uses point down, so they cannot form a cycle.
            match id == 1 || r.next(3) == 0 {
                true => wire(
                    last_edge,
                    1 + r.next(NODES),
                    role,
                    1 + r.next(2),
                    r.number(),
                ),
                false => wire(last_edge, 1 + r.next(id - 1), role, 0, r.number()),
            }
        });
        let row = Edit::SetRow(id, uses.collect());
        let label = LABELS[r.next(LABELS.len() as u64) as usize];
        [node(id, label, 1 + r.next(2)), row]
    };
    let edits: Vec<_> = (1..=NODES).flat_map(|id| declare(&mut r, id)).collect();
    let mut tip = build(&mut store, &[], &edits);
    let mut history = History::default();
    let ops = Office {
        values: mix(seed),
        ..Office::default()
    };
    let mut warm = Session::new(ops, &Graph::open(&store, tip).unwrap(), LIMITS).unwrap();
    let mut counts = (0, 0);
    let dir = Directory::new();
    for _ in 0..steps {
        warm.change_options(|o| {
            o.workers = 1 + r.next(3) as usize;
            o.remembered = [0, 64, 1 << 16][r.next(3) as usize];
        });
        warm.change_options(|o| {
            o.evaluation = [Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize]
        });
        if r.next(6) == 0 {
            warm = through_a_file(
                &mut warm,
                &store,
                [0, 100, 1 << 20][r.next(3) as usize],
                &dir,
            );
        }
        let ticks = warm.ticks();
        if r.next(8) == 0 {
            let g = Graph::open(&store, tip).unwrap();
            warm.release(&g, r.next(ticks + 1)).unwrap();
        }
        let next = match r.next(4) {
            0 => {
                let id = 1 + r.next(NODES);
                let edits = declare(&mut r, id);
                build(&mut store, &[tip], &edits)
            }
            _ => tip,
        };
        let g = Graph::open(&store, next).unwrap();
        let place = (r.next(ticks.max(1)), 1 + r.next(NODES));
        let recorded = history.observations.iter().zip(0..);
        let recorded: Vec<_> = recorded
            .flat_map(|(values, tick)| values.keys().map(move |id| (tick, *id)))
            .collect();
        let choice = r.next(5);
        let mut after = history.clone();
        let values: BTreeMap<_, _> = (0..r.next(4))
            .map(|_| (1 + r.next(NODES), r.number()))
            .collect();
        let given = (r.next(3) > 0).then(|| r.number());
        let pick = r.next(recorded.len().max(1) as u64) as usize;
        let step = |s: &mut Session<Office>, after: &mut History| {
            if next != tip {
                return s.revise(&g).map(|_| ());
            }
            let done = match (choice, recorded.get(pick)) {
                (0, _) if ticks > 0 => {
                    match given {
                        Some(v) => _ = after.replaced.insert(place, v),
                        None => _ = after.replaced.remove(&place),
                    }
                    s.intervene(&g, place.0, place.1, given)
                }
                (1, Some((tick, id))) => {
                    after.withdrawn.insert((*tick, *id));
                    s.withdraw(&g, *tick, *id)
                }
                (2, Some((tick, id))) => {
                    after.withdrawn.remove(&(*tick, *id));
                    s.reinstate(&g, *tick, *id)
                }
                _ => {
                    after.observations.push(values.clone());
                    s.observe(&g, values.clone())
                }
            };
            done.map(|_| ())
        };
        // A refusal must leave no trace, which the comparison below would show.
        let broken = [NOBODY, 1 + r.next(NODES)][r.next(2) as usize];
        warm.operations().broken.store(broken, Ordering::Relaxed);
        if step(&mut warm, &mut after).is_err() {
            assert_eq!((warm.ticks(), warm.revision()), (ticks, tip));
            warm.operations().broken.store(NOBODY, Ordering::Relaxed);
            if r.next(2) == 0 {
                // Compute everything again, so leftover evidence would show.
                let g = Graph::open(&store, tip).unwrap();
                warm.release(&g, ticks).unwrap();
                warm.settle(&g).unwrap();
                assert_true(&store, tip, &warm, &history);
            }
            after = history.clone();
            step(&mut warm, &mut after).unwrap();
        }
        warm.operations().broken.store(NOBODY, Ordering::Relaxed);
        (tip, history) = (next, after);
        if r.next(3) == 0 {
            warm.settle(&g).unwrap();
            let (done, waiting) = assert_true(&store, tip, &warm, &history);
            counts = (counts.0 + done, counts.1 + waiting);
            assert!(warm.check(&g, 0..warm.ticks()).unwrap().is_clean());
        }
    }
    counts
}
/// A loop that swings between two states runs nothing either, so only equal
/// values show that a loop is at rest.
#[test]
fn a_loop_that_runs_nothing_is_not_always_at_rest() {
    const LOOP: u64 = 2;
    for (weight, expected) in [(-1.0, [1.0, 0.0]), (0.0, [1.0, 1.0])] {
        let mut store = Store::new();
        let mut edits = given(A);
        edits.push(node(LOOP, SUM, 0));
        let own = wire(20, LOOP, READS, 1, weight);
        edits.push(Edit::SetRow(LOOP, vec![reads(21, A), own]));
        let pin = build(&mut store, &[], &edits);
        let g = Graph::open(&store, pin).unwrap();
        let ops = Office {
            values: u64::MAX,
            ..Office::default()
        };
        let mut s = Session::new(ops, &g, LIMITS).unwrap();
        s.observe(&g, [(A, 1.0)]).unwrap();
        for _ in 0..4 {
            s.observe(&g, []).unwrap();
        }
        assert_eq!(s.observe(&g, []).unwrap().ran(), 0);
        assert_eq!([4, 5].map(|tick| *s.value(tick, LOOP).unwrap()), expected);
    }
}
#[test]
fn random_waiting_histories_match_cold_runs_and_plain_recursion() {
    let counts = (1..=40).map(|seed| random_history(seed, 40));
    let (done, waiting) = counts.fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    // Neither kind may be so rare that the comparison says little.
    assert!(done * 4 > waiting && waiting * 4 > done, "{done} {waiting}");
}
#[test]
#[ignore = "slow"]
fn many_more_random_waiting_histories() {
    (1000..3000).for_each(|seed| _ = random_history(seed, 60));
}
