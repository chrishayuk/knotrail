#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Operations that edit the graph they run on. Every warm result, cause and
//! learned commit must equal a cold run and a plain recursive evaluation.
use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs, process,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
};

const SOURCE: &str = "Source";
const SUM: &str = "Sum";
/// Reads itself one tick back and counts.
const COUNT: &str = "Count";
/// Proposes edits. Its first input decides which.
const LEARNER: &str = "Learner";
/// An editor that some graphs have and others do not.
const LATE: &str = "Late";
const BIAS: &str = "bias";
const DELAY: &str = "delay";
const NOBODY: u64 = 0;
/// Occurrences that learners create, change and remove.
const LEARNED: u64 = 100;
const LIMITS: Limits = Limits {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
};

#[derive(Debug, PartialEq)]
struct Blown;
#[derive(Default)]
struct Toy {
    runs: AtomicUsize,
    broken: AtomicU64,
    /// Uses that depend on a value alone, by the low bits of their ID.
    values: u64,
}
impl Toy {
    fn new(values: u64) -> Self {
        Self {
            values,
            ..Self::default()
        }
    }
}
fn body(label: &str, bias: f64) -> Body {
    Body::new(label, 1, &[(BIAS, Value::Float(bias))]).unwrap()
}
fn wire(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new("READS", 1, &[(DELAY, Value::Uint(delay))]).unwrap(),
    }
}
impl Operations for Toy {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(ticks)) => ticks,
            _ => 0,
        }
    }
    /// Depends on the declaration, which learning can change between ticks.
    fn dependence(&self, edge: &Outgoing<'_>, node: &Occurrence<'_>) -> Dependence {
        match self.values >> (edge.id % 64) & 1 == 1 && node.record.label != COUNT {
            true => Dependence::Value,
            false => Dependence::History,
        }
    }
    fn identity(&self, v: &f64) -> Pin {
        Sha256::digest(v.to_bits().to_le_bytes()).into()
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        if self.broken.load(Ordering::Relaxed) == call.node.id {
            return Err(Blown);
        }
        let Some(Value::Float(bias)) = call.node.record.get(BIAS) else {
            return Err(Blown);
        };
        let sum = call
            .inputs
            .iter()
            .fold(bias, |sum, input| match input.read() {
                Read::Value(v) => sum + input.edge.weight * v,
                // A tick before the target existed must be told apart from zero.
                Read::BeforeStart => sum + 0.125,
                Read::Blocked | Read::Pending => sum,
            });
        Ok(match call.node.record.label {
            SOURCE => call.observed.copied().unwrap_or(bias),
            COUNT => sum + 1.0,
            _ => sum,
        })
    }
}
impl Evolve for Toy {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARNER
    }
    /// Learner L owns occurrence LEARNED + L and use 10 * (LEARNED + L), and
    /// adjusts the first use of the sum below itself.
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let (own, edge) = (LEARNED + node.id, 10 * (LEARNED + node.id));
        let choice = (value.abs() * 8.0) as u64 % 7;
        match choice {
            0 => vec![],
            1 | 2 => vec![
                Edit::PutNode(own, body(SUM, *value)),
                Edit::SetRow(own, vec![wire(edge, 1, 0.5, choice)]),
            ],
            // A learned occurrence that reads a delayed learned one.
            3 => vec![
                Edit::PutNode(own, body(COUNT, 0.0)),
                Edit::SetRow(own, vec![wire(edge, own, 1.0, 1)]),
            ],
            // Learning can create a learner.
            4 => vec![
                Edit::PutNode(
                    own,
                    body(if node.id < LEARNED { LEARNER } else { SUM }, *value),
                ),
                Edit::SetRow(own, vec![wire(edge, 2, 1.0, 0)]),
            ],
            // Everything that reads the total sees this a tick later.
            5 => vec![Edit::PutNode(TOTAL, body(SUM, *value))],
            _ => vec![
                Edit::PutNode(own, body(SOURCE, *value)),
                Edit::SetRow(own, vec![]),
                Edit::SetRow(READER, vec![wire(9, own, 1.0, 3), wire(8, TOTAL, 1.0, 0)]),
            ],
        }
    }
}
const TOTAL: u64 = 5;
const READER: u64 = 6;
const NODES: u64 = 8;

/// 1 and 2 are sources, 3 counts, 4 and 7 learn, 5 sums, 6 reads 5 and
/// whatever a learner points it at, and 8 reads 6 two ticks back.
fn base(extra: f64) -> Vec<Edit> {
    let nodes = [
        (1, SOURCE, 0.25),
        (2, SOURCE, 0.5),
        (3, COUNT, 0.0),
        (4, LEARNER, 0.0),
        (5, SUM, extra),
        (6, SUM, 0.0),
        (7, LEARNER, 0.25),
        (8, SUM, 0.0),
    ];
    let rows = [
        (3, vec![wire(1, 3, 1.0, 1)]),
        (4, vec![wire(2, 1, 1.0, 0)]),
        (5, vec![wire(3, 1, 0.3, 0), wire(4, 2, 0.3, 0)]),
        (6, vec![wire(8, 5, 1.0, 0)]),
        (7, vec![wire(5, 2, 1.0, 0), wire(6, 8, 0.125, 1)]),
        (8, vec![wire(7, 6, 1.0, 2)]),
    ];
    let puts = nodes.map(|(id, label, bias)| Edit::PutNode(id, body(label, bias)));
    let rows = rows.map(|(id, row)| Edit::SetRow(id, row));
    puts.into_iter().chain(rows).collect()
}
fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    let commit = commit(store, parents, edits).unwrap();
    commit.admit(store).unwrap()
}
#[derive(Clone, Default)]
struct History {
    observations: Vec<Vec<(u64, f64)>>,
    replaced: BTreeMap<(u64, u64), f64>,
}
type Refused = Refusal<Blown>;
/// Learn everything from the first commit in a store that holds nothing else.
fn cold(
    store: &Store<'_>,
    base: Pin,
    history: &History,
    values: u64,
) -> Result<Evolution<Toy>, Refused> {
    let packed = compact(store, &[base], 1 << 20).unwrap();
    let mut fresh = Store::new();
    fresh
        .attach(packed.bytes(), packed.pin(), Verify::Now)
        .unwrap();
    let mut e = Evolution::new(Toy::new(values), &Graph::open(&fresh, base)?, LIMITS)?;
    for (tick, values) in (0..).zip(&history.observations) {
        e.observe(&mut fresh, values.iter().copied())?;
        for ((_, id), v) in history.replaced.range((tick, 0)..(tick + 1, 0)) {
            e.intervene(&mut fresh, tick, *id, Some(*v))?;
        }
    }
    Ok(e)
}
/// The meaning of an evolution, without the engine. Graphs come from plain
/// commits and values from plain recursion.
fn plain(store: &mut Store<'_>, base: Pin, history: &History) -> Vec<(Pin, BTreeMap<u64, f64>)> {
    let ops = Toy::default();
    let mut ticks: Vec<(Pin, BTreeMap<u64, f64>)> = vec![];
    let mut pin = base;
    for tick in 0..history.observations.len() as u64 {
        let mut edits = vec![];
        let mut now = BTreeMap::new();
        let g = Graph::open(store, pin).unwrap();
        for node in g.nodes().unwrap() {
            let v = value(&ops, &g, history, &ticks, &mut now, (tick, node.id));
            if ops.is_editor(&node) {
                edits.extend(ops.edits(&node, &v));
            }
        }
        ticks.push((pin, now));
        if !edits.is_empty() {
            pin = build(store, &[pin], &edits);
        }
    }
    ticks.push((pin, BTreeMap::new()));
    ticks
}
fn value(
    ops: &Toy,
    g: &Graph<'_>,
    history: &History,
    past: &[(Pin, BTreeMap<u64, f64>)],
    now: &mut BTreeMap<u64, f64>,
    (tick, id): (u64, u64),
) -> f64 {
    let known = history.replaced.get(&(tick, id)).or(now.get(&id));
    if let Some(v) = known.copied() {
        now.insert(id, v);
        return v;
    }
    let row = g.row(id).unwrap();
    let mut values = vec![];
    for edge in row.uses() {
        values.push(match ops.delay(edge) {
            0 => Some(value(ops, g, history, past, now, (tick, edge.target))),
            delay => tick
                .checked_sub(delay)
                .and_then(|at| past[at as usize].1.get(&edge.target).copied()),
        });
    }
    let inputs: Vec<_> = row
        .uses()
        .iter()
        .zip(&values)
        .map(|(edge, value)| {
            let read = value.as_ref().map_or(Read::BeforeStart, Read::Value);
            Input::new(*edge, read, None)
        })
        .collect();
    let given = history.observations[tick as usize].iter().rev();
    let observed = given.clone().find(|(node, _)| *node == id).map(|(_, v)| v);
    let node = g.get(id).unwrap();
    let call = Call::new(node, &inputs, observed);
    let v = ops.run(call).unwrap();
    now.insert(id, v);
    v
}
/// Compare everything, including that nothing exists where nothing should.
fn assert_true(store: &mut Store<'_>, e: &Evolution<Toy>, base: Pin, history: &History) {
    let ticks = plain(store, base, history);
    let s = e.session();
    assert_eq!(s.ticks() as usize + 1, ticks.len());
    assert_eq!(s.revision(), ticks[ticks.len() - 1].0);
    for (tick, (pin, values)) in (0..s.ticks()).zip(&ticks) {
        assert_eq!(s.revision_at(tick), Some(*pin), "graph at tick {tick}");
        for id in 0..=2 * LEARNED + NODES {
            let bits = |v: Option<&f64>| v.map(|v| v.to_bits());
            let (is, should) = (bits(s.value(tick, id)), bits(values.get(&id)));
            assert_eq!(is, should, "node {id} tick {tick}");
        }
    }
}
fn assert_same(a: &Evolution<Toy>, b: &Evolution<Toy>) {
    let (a, b) = (a.session(), b.session());
    assert_eq!((a.ticks(), a.revision()), (b.ticks(), b.revision()));
    for tick in 0..a.ticks() {
        for id in 0..=2 * LEARNED + NODES {
            assert_eq!(
                a.cause(tick, id),
                b.cause(tick, id),
                "node {id} tick {tick}"
            );
            assert_eq!(a.provenance(tick, id), b.provenance(tick, id));
        }
    }
}
/// Whatever uses depend on, the record is that of a run in which all of them
/// depend on history.
fn assert_recorded(e: &Evolution<Toy>, strict: &Evolution<Toy>) {
    let (e, strict) = (e.session(), strict.session());
    for tick in 0..e.ticks() {
        for id in 0..=2 * LEARNED + NODES {
            assert_eq!(e.provenance(tick, id), strict.cause(tick, id));
        }
    }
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
struct Random(u64);
impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn number(&mut self) -> f64 {
        self.next(24) as f64 / 8.0
    }
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn encode(&self, v: &f64) -> Vec<u8> {
        v.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
const NAME: &str = "main";
/// Save, forget the learned graphs and derive them again from the first.
fn through_a_file(store: &Store<'_>, e: &Evolution<Toy>, base: Pin, room: u64) -> Evolution<Toy> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("knotrail-evolution-{}-{n}", process::id()));
    fs::create_dir(&dir).unwrap();
    let open = || Arc::new(Archive::open(&dir.join("archive"), Bits, room).unwrap());
    open().save_evolution(NAME, e).unwrap();
    let mut fresh = only(store, base);
    let ops = Toy::new(e.session().operations().values);
    let resumed = open().resume_evolution(NAME, ops, &mut fresh, LIMITS);
    let (resumed, _) = resumed.unwrap().unwrap();
    // A plain session must not pass for one that learns.
    let as_session = open().resume(NAME, Toy::default(), store, LIMITS);
    assert!(as_session.is_err());
    fs::remove_dir_all(&dir).unwrap();
    resumed
}
fn only(store: &Store<'_>, base: Pin) -> Store<'static> {
    let packed = compact(store, &[base], 1 << 20).unwrap();
    let mut fresh = Store::new();
    fresh
        .attach(packed.bytes().to_vec(), packed.pin(), Verify::Now)
        .unwrap();
    fresh
}
/// Try with an operation that may refuse, then without. A refusal must leave
/// no trace, which the comparison after each step would show.
fn retry<T>(
    e: &mut Evolution<Toy>,
    mut call: impl FnMut(&mut Evolution<Toy>) -> Result<T, Refused>,
) {
    let before = (e.session().ticks(), e.session().revision());
    if call(e).is_err() {
        assert_eq!((e.session().ticks(), e.session().revision()), before);
        e.session()
            .operations()
            .broken
            .store(NOBODY, Ordering::Relaxed);
        assert!(call(e).is_ok());
    }
    e.session()
        .operations()
        .broken
        .store(NOBODY, Ordering::Relaxed);
}
fn random_history(seed: u64, steps: u64) {
    let mut r = Random(seed * 7919);
    let mut store = Store::new();
    let bases = [0.0, 1.0].map(|extra| build(&mut store, &[], &base(extra)));
    let mut first = bases[0];
    let mut history = History::default();
    let g = Graph::open(&store, first).unwrap();
    let mut warm = Evolution::new(Toy::new(mix(seed)), &g, LIMITS).unwrap();
    for _ in 0..steps {
        warm.set_limits(Limits {
            workers: 1 + r.next(3) as usize,
            remembered: [0, 100, 1 << 16][r.next(3) as usize],
            ..LIMITS
        });
        warm.set_evaluation([Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize]);
        let ticks = history.observations.len() as u64;
        if r.next(6) == 0 {
            warm.release(&store, r.next(ticks + 1)).unwrap();
        }
        if r.next(6) == 0 {
            // The evolution continues where only the first commit exists.
            let room = [0, 200, 1 << 20][r.next(3) as usize];
            warm = through_a_file(&store, &warm, first, room);
            store = only(&store, first);
            for base in bases {
                let edits = base_edits(base == bases[1]);
                assert_eq!(build(&mut store, &[], &edits), base);
            }
            // Bring back what the evolution runs on.
            plain(&mut store, first, &history);
        }
        let broken = [NOBODY, 1 + r.next(NODES), LEARNED + 4][r.next(3) as usize];
        let ops = warm.session().operations();
        ops.broken.store(broken, Ordering::Relaxed);
        let choice = r.next(8);
        if choice < 2 && ticks > 0 {
            let at = (r.next(ticks), 1 + r.next(NODES));
            let value = (r.next(3) > 0).then(|| r.number());
            retry(&mut warm, |e| e.intervene(&mut store, at.0, at.1, value));
            match value {
                Some(v) => _ = history.replaced.insert(at, v),
                None => _ = history.replaced.remove(&at),
            }
        } else if choice == 2 {
            first = bases[r.next(2) as usize];
            retry(&mut warm, |e| e.rebase(&mut store, first));
        } else {
            let values: Vec<_> = (0..r.next(4))
                .map(|_| (1 + r.next(2), r.number()))
                .collect();
            retry(&mut warm, |e| e.observe(&mut store, values.iter().copied()));
            history.observations.push(values);
        }
        if r.next(3) > 0 {
            continue;
        }
        warm.settle(&store).unwrap();
        assert_true(&mut store, &warm, first, &history);
        assert_same(&warm, &cold(&store, first, &history, mix(seed)).unwrap());
        assert_recorded(&warm, &cold(&store, first, &history, 0).unwrap());
        let ticks = 0..warm.session().ticks();
        assert_eq!(warm.check(&store, ticks).unwrap(), []);
    }
}
fn base_edits(is_second: bool) -> Vec<Edit> {
    base(if is_second { 1.0 } else { 0.0 })
}

#[test]
fn random_learning_histories_match_cold_runs_and_plain_recursion() {
    (1..=16).for_each(|seed| random_history(seed, 40));
}
#[test]
#[ignore = "slow"]
fn many_more_random_learning_histories() {
    (1000..1300).for_each(|seed| random_history(seed, 60));
}
fn start(store: &mut Store<'_>) -> (Pin, Evolution<Toy>) {
    let first = build(store, &[], &base(0.0));
    let e = Evolution::new(Toy::default(), &Graph::open(store, first).unwrap(), LIMITS).unwrap();
    (first, e)
}
#[test]
fn an_edit_holds_from_the_next_tick_and_never_before() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    // 0.125 makes learner 4 create a sum, and learner 7 stays quiet at zero.
    let learned = e.observe(&mut store, [(1, 0.125), (2, -0.375)]).unwrap();
    assert_eq!(learned.commits.len(), 1);
    assert_eq!(e.session().revision_at(0), Some(first));
    assert_eq!(e.session().revision(), learned.commits[0].pin());
    assert_eq!(e.session().value(0, LEARNED + 4), None);
    e.observe(&mut store, []).unwrap();
    assert!(e.session().value(1, LEARNED + 4).is_some());
    assert_eq!(e.session().value(0, LEARNED + 4), None);
}
#[test]
fn changing_what_was_learned_changes_every_later_graph_and_can_be_undone() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    let quiet = [(1, 0.0), (2, -0.25)];
    e.observe(&mut store, [(1, 0.125), (2, -0.25)]).unwrap();
    for _ in 0..3 {
        e.observe(&mut store, quiet).unwrap();
    }
    let tip = e.session().revision();
    let cause = e.session().cause(3, LEARNED + 4);
    assert!(cause.is_some());
    e.intervene(&mut store, 0, 4, Some(0.0)).unwrap();
    assert_ne!(e.session().revision(), tip);
    assert_eq!(e.session().value(3, LEARNED + 4), None);
    let mut history = History::default();
    history.observations.push(vec![(1, 0.125), (2, -0.25)]);
    history.observations.extend(vec![quiet.to_vec(); 3]);
    history.replaced.insert((0, 4), 0.0);
    assert_true(&mut store, &e, first, &history);

    let runs = e.session().operations().runs.load(Ordering::Relaxed);
    e.intervene(&mut store, 0, 4, None).unwrap();
    assert_eq!(e.session().revision(), tip);
    assert_eq!(e.session().cause(3, LEARNED + 4), cause);
    assert_eq!(e.session().operations().runs.load(Ordering::Relaxed), runs);
}
/// Its input is a script: 1 removes the reader of the sum, 2 breaks a rule, 3
/// and 4 make occurrence 8 read five or two ticks back, and 5 makes it an editor
/// that reads three ticks back and adds an occurrence when it sees 9.
struct Editor;
impl Operations for Editor {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, v: &f64) -> Pin {
        Toy::default().identity(v)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        Toy::default().delay(edge)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        Toy::default().run(call)
    }
}
impl Evolve for Editor {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1 || node.record.label == LATE
    }
    fn edits(&self, _: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        match *value {
            1.0 => vec![
                Edit::SetRow(8, vec![]),
                Edit::SetRow(READER, vec![]),
                Edit::RemoveNode(READER),
            ],
            // Occurrence 5 still reads this one.
            2.0 => vec![Edit::RemoveNode(2)],
            3.0 => vec![Edit::SetRow(8, vec![wire(7, READER, 1.0, 5)])],
            4.0 => vec![Edit::SetRow(8, vec![wire(7, READER, 1.0, 2)])],
            5.0 => vec![
                Edit::PutNode(8, body(LATE, 0.0)),
                Edit::SetRow(8, vec![wire(7, READER, 1.0, 3)]),
            ],
            9.0 => vec![Edit::PutNode(LEARNED, body(SOURCE, 0.0))],
            _ => vec![],
        }
    }
}
#[test]
fn an_edit_that_does_not_apply_refuses_the_observation() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    e.observe(&mut store, []).unwrap();
    let refused = e.observe(&mut store, [(1, 2.0)]);
    assert!(matches!(refused, Err(Refusal::Graph(_))));
    assert_eq!((e.session().ticks(), e.session().revision()), (1, first));
    let refused = e.intervene(&mut store, 0, 1, Some(2.0));
    assert!(matches!(refused, Err(Refusal::Graph(_))));
    assert_eq!(e.session().value(0, 1), Some(&0.25));
    let ok = e.observe(&mut store, [(1, 7.0)]).unwrap();
    assert!(ok.commits.is_empty());
}
#[test]
fn a_refused_observation_leaves_nothing_for_a_different_one_to_find() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    e.observe(&mut store, []).unwrap();
    // Learner 4 reads the new value before occurrence 3 refuses.
    let ops = e.session().operations();
    ops.broken.store(3, Ordering::Relaxed);
    assert!(e.observe(&mut store, [(1, 0.625)]).is_err());
    let ops = e.session().operations();
    ops.broken.store(NOBODY, Ordering::Relaxed);
    e.observe(&mut store, []).unwrap();
    let history = History {
        observations: vec![vec![]; 2],
        ..History::default()
    };
    assert_true(&mut store, &e, first, &history);
}
#[test]
fn a_long_delay_that_only_middle_ticks_have_is_followed() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for _ in 0..8 {
        e.observe(&mut store, []).unwrap();
    }
    e.intervene(&mut store, 6, 1, Some(4.0)).unwrap();
    e.intervene(&mut store, 4, 1, Some(3.0)).unwrap();
    // Tick 5 now reads tick 0, further back than any other tick reads.
    let before = *e.session().value(5, 8).unwrap();
    e.intervene(&mut store, 0, READER, Some(9.0)).unwrap();
    assert_ne!(before, 9.0);
    assert_eq!(e.session().value(5, 8), Some(&9.0));
}
#[test]
fn an_edit_can_remove_an_occurrence_from_the_next_tick_on() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for value in [0.0, 1.0, 0.0] {
        e.observe(&mut store, [(1, value)]).unwrap();
    }
    let there = |e: &Evolution<Editor>| [0, 1, 2].map(|t| e.session().value(t, READER).is_some());
    assert_eq!(there(&e), [true, true, false]);
    assert!(e.observe(&mut store, [(READER, 1.0)]).is_err());
    assert!(e.demand(&store, 2, [READER]).is_err());
    // Removing it a tick earlier takes the evidence of a later tick with it.
    e.intervene(&mut store, 1, READER, Some(5.0)).unwrap();
    assert!(e.intervene(&mut store, 0, 1, Some(1.0)).is_err());
    assert_eq!(there(&e), [true, true, false]);
    e.intervene(&mut store, 1, READER, None).unwrap();
    e.intervene(&mut store, 1, 1, Some(0.0)).unwrap();
    assert_eq!(there(&e), [true, true, true]);
}
/// Everything a caller can see of one call.
type Account = (Vec<(u64, u64, Outcome)>, Vec<Pin>);
fn account(evolved: Result<Evolved, Refused>) -> Result<Account, String> {
    let evolved = evolved.map_err(|refused| format!("{refused:?}"))?;
    let commits = evolved.commits.iter().map(Commit::pin).collect();
    Ok((evolved.trace.events().collect(), commits))
}
#[test]
fn the_number_of_workers_changes_nothing_that_can_be_seen() {
    let run = |workers| {
        let mut store = Store::new();
        let (_, mut e) = start(&mut store);
        e.set_limits(Limits { workers, ..LIMITS });
        let mut r = Random(97);
        let mut seen = vec![];
        for tick in 0..40 {
            let broken = [NOBODY, NOBODY, 1 + r.next(NODES)][r.next(3) as usize];
            let ops = e.session().operations();
            ops.broken.store(broken, Ordering::Relaxed);
            let values = [(1, r.number()), (2, r.number())];
            seen.push(account(e.observe(&mut store, values)));
            if tick % 5 == 4 && e.session().ticks() > 0 {
                let at = (r.next(e.session().ticks()), 1 + r.next(NODES));
                let value = Some(r.number());
                seen.push(account(e.intervene(&mut store, at.0, at.1, value)));
            }
        }
        seen
    };
    let one = run(1);
    assert!(one.iter().any(Result::is_err));
    assert!(one.iter().flatten().any(|(_, commits)| !commits.is_empty()));
    for workers in [2, 3, 8, 64] {
        assert!(run(workers) == one, "{workers} workers");
    }
}
/// Every source also edits the same row, each in its own way.
struct Rivals;
impl Operations for Rivals {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [4; 32]
    }
    fn identity(&self, v: &f64) -> Pin {
        Toy::default().identity(v)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        Toy::default().delay(edge)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        Toy::default().run(call)
    }
}
impl Evolve for Rivals {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == SOURCE
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        match *value {
            0.0 => vec![],
            v => vec![Edit::SetRow(READER, vec![wire(20 + node.id, 5, v, 0)])],
        }
    }
}
#[test]
fn rival_edits_apply_in_the_order_of_their_editors() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Rivals, &g, LIMITS).unwrap();
    // The order in which values are supplied must not matter.
    e.observe(&mut store, [(2, 7.0), (1, 3.0)]).unwrap();
    let uses = |store: &Store<'_>, e: &Evolution<Rivals>| {
        let g = Graph::open(store, e.session().revision()).unwrap();
        let row = g.row(READER).unwrap();
        let uses = row.uses().iter();
        uses.map(|e| (e.id, e.weight)).collect::<Vec<_>>()
    };
    assert_eq!(uses(&store, &e), [(22, 7.0)]);
    // Without the later rival the earlier one stands.
    e.intervene(&mut store, 0, 2, Some(0.0)).unwrap();
    assert_eq!(uses(&store, &e), [(21, 3.0)]);
}
#[test]
fn two_evolved_graphs_merge_and_learning_continues_from_the_result() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let mut tips = vec![];
    // Learner 4 acts in one branch and learner 7 in the other.
    for script in [[(1, 0.125), (2, -0.375)], [(1, 0.0), (2, 0.0)]] {
        let g = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Toy::default(), &g, LIMITS).unwrap();
        e.observe(&mut store, script).unwrap();
        tips.push(e.session().revision());
    }
    let Merged::Clean(merged) = merge(&store, tips[0], tips[1], 100).unwrap() else {
        panic!("the learners changed different occurrences");
    };
    let merged = merged.admit(&mut store).unwrap();
    let g = Graph::open(&store, merged).unwrap();
    assert!([4, 7]
        .iter()
        .all(|learner| g.get(LEARNED + learner).is_ok()));

    let mut e = Evolution::new(Toy::default(), &g, LIMITS).unwrap();
    let mut history = History::default();
    let mut r = Random(5);
    for _ in 0..6 {
        let values = vec![(1, r.number()), (2, r.number())];
        e.observe(&mut store, values.clone()).unwrap();
        history.observations.push(values);
    }
    e.intervene(&mut store, 1, 1, Some(0.125)).unwrap();
    history.replaced.insert((1, 1), 0.125);
    assert_true(&mut store, &e, merged, &history);
    // The same evidence can also be learned again from either side alone.
    e.rebase(&mut store, tips[0]).unwrap();
    assert_true(&mut store, &e, tips[0], &history);
}
#[test]
fn a_correction_that_teaches_nothing_new_leaves_later_ticks_alone() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for _ in 0..50 {
        e.observe(&mut store, []).unwrap();
    }
    // Occurrence 1 is the only editor, and it does not read this one.
    let evolved = e.intervene(&mut store, 10, 5, Some(9.0)).unwrap();
    assert!(evolved.commits.is_empty());
    assert_eq!(e.session().value(12, 8), Some(&9.0));
    assert_eq!(evolved.trace.outcome(10, 1), Outcome::NotExamined);
    let last = evolved.trace.events().map(|(tick, ..)| tick).max();
    // Occurrence 8 reads it two ticks back and 7 one tick after that.
    assert_eq!(last, Some(13));
}
#[test]
fn a_correction_reaches_editors_that_only_later_graphs_have() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let g = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Editor, &g, LIMITS).unwrap();
    for value in [0.0, 5.0, 0.0, 0.0, 0.0, 0.0] {
        e.observe(&mut store, [(1, value)]).unwrap();
    }
    assert_eq!(e.session().value(4, LEARNED), None);
    // Nothing at tick 0 or 1 learns from this. Occurrence 8 reads it at tick 3.
    e.intervene(&mut store, 0, READER, Some(9.0)).unwrap();
    assert_eq!(e.session().value(3, 8), Some(&9.0));
    assert_eq!(e.session().value(3, LEARNED), None);
    assert_eq!(e.session().value(4, LEARNED), Some(&0.0));
}
#[test]
fn a_refused_correction_does_not_need_its_graphs_later() {
    let mut store = Store::new();
    let (_, mut e) = start(&mut store);
    let mut history = History::default();
    for _ in 0..3 {
        let quiet = vec![(1, 0.0), (2, -0.375)];
        e.observe(&mut store, quiet.clone()).unwrap();
        history.observations.push(quiet);
    }
    // 0.5 makes learner 4 create another learner, which then refuses.
    let ops = e.session().operations();
    ops.broken.store(LEARNED + 4, Ordering::Relaxed);
    assert!(e.intervene(&mut store, 0, 4, Some(0.5)).is_err());
    let ops = e.session().operations();
    ops.broken.store(NOBODY, Ordering::Relaxed);
    // This store never held the graph with that learner.
    let mut fresh = Store::new();
    build(&mut fresh, &[], &base(0.0));
    let other = build(&mut fresh, &[], &base(1.0));
    e.rebase(&mut fresh, other).unwrap();
    assert_true(&mut fresh, &e, other, &history);
}
#[test]
fn a_resumed_evolution_derives_its_graphs_without_running_anything() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    for n in 0..12 {
        e.observe(&mut store, [(1, n as f64 / 8.0)]).unwrap();
    }
    assert_ne!(e.session().revision(), first);
    let mut resumed = through_a_file(&store, &e, first, 1 << 20);
    resumed.settle(&store).unwrap();
    assert_same(&resumed, &e);
    let ops = resumed.session().operations();
    assert_eq!(ops.runs.load(Ordering::Relaxed), 0);
}
#[test]
fn learned_commits_publish_to_a_repository_in_order() {
    let dir = env::temp_dir().join(format!("knotrail-learned-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let mut repo = Repository::open(&dir.join("graph")).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &base(0.0)).unwrap();
    repo.publish(NAME, &first).unwrap();
    let pin = first.admit(&mut store).unwrap();
    let g = Graph::open(&store, pin).unwrap();
    let mut e = Evolution::new(Toy::default(), &g, LIMITS).unwrap();
    for n in 0..12 {
        let evolved = e.observe(&mut store, [(1, n as f64 / 8.0)]).unwrap();
        for commit in &evolved.commits {
            repo.publish(NAME, commit).unwrap();
        }
    }
    let loaded = repo.load(Verify::Now).unwrap();
    let head = repo.head(NAME).unwrap().unwrap();
    assert_eq!(head, e.session().revision());
    audit(&loaded, head).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
/// The bits of a value, its cause and its provenance.
type Known = (Option<u64>, Option<Pin>, Option<Pin>);
/// Everything that can be seen of an evolution, by tick and occurrence.
#[derive(Debug, PartialEq)]
struct Seen {
    ticks: u64,
    graphs: Vec<Option<Pin>>,
    results: BTreeMap<(u64, u64), Known>,
}
fn seen(session: &Session<Toy>) -> Seen {
    let ticks = session.ticks();
    let places = (0..ticks).flat_map(|tick| (0..=2 * LEARNED + NODES).map(move |id| (tick, id)));
    let result = |(tick, id)| {
        let value = session.value(tick, id).map(|v| v.to_bits());
        let how = (session.cause(tick, id), session.provenance(tick, id));
        ((tick, id), (value, how.0, how.1))
    };
    Seen {
        ticks,
        graphs: (0..=ticks).map(|tick| session.revision_at(tick)).collect(),
        results: places.map(result).collect(),
    }
}
/// One change to a history, applied to an evolution in or out of a probe.
#[derive(Clone, Copy, Debug)]
enum Change {
    Replace(u64, u64, Option<f64>),
    Observe(u64, f64),
}
impl Change {
    fn random(r: &mut Random, ticks: u64) -> Self {
        match r.next(3) {
            0 => Self::Observe(1 + r.next(2), r.number()),
            _ => {
                let value = (r.next(4) > 0).then(|| r.number());
                Self::Replace(r.next(ticks), 1 + r.next(NODES), value)
            }
        }
    }
    fn note(self, history: &mut History) {
        match self {
            Self::Replace(tick, id, Some(v)) => _ = history.replaced.insert((tick, id), v),
            Self::Replace(tick, id, None) => _ = history.replaced.remove(&(tick, id)),
            Self::Observe(id, v) => history.observations.push(vec![(id, v)]),
        }
    }
    fn apply(self, e: &mut Evolution<Toy>, store: &mut Store<'_>) -> Result<Evolved, Refused> {
        match self {
            Self::Replace(tick, id, v) => e.intervene(store, tick, id, v),
            Self::Observe(id, v) => e.observe(store, [(id, v)]),
        }
    }
    fn attempt(
        self,
        e: &mut EvolutionProbe<'_, Toy>,
        store: &mut Store<'_>,
    ) -> Result<Evolved, Refused> {
        match self {
            Self::Replace(tick, id, v) => e.intervene(store, tick, id, v),
            Self::Observe(id, v) => e.observe(store, [(id, v)]),
        }
    }
}
fn break_at(session: &Session<Toy>, node: u64) {
    session.operations().broken.store(node, Ordering::Relaxed);
}
#[test]
fn a_probe_learns_what_a_cold_run_would_and_leaves_nothing_behind() {
    let (mut refused, mut changed, mut redirected) = (0, 0, 0);
    for seed in 1..=60 {
        let r = &mut Random(seed * 104_729);
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let mut history = History::default();
        let g = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Toy::new(mix(seed)), &g, LIMITS).unwrap();
        for _ in 0..3 {
            let change = Change::Observe(1 + r.next(2), r.number());
            change.apply(&mut e, &mut store).unwrap();
            change.note(&mut history);
        }
        for _ in 0..6 {
            let before = seen(e.session());
            let mut imagined = history.clone();
            let mut done = vec![];
            e.probe(|probe| {
                for _ in 0..=r.next(3) {
                    let change = Change::random(r, probe.session().ticks());
                    let here = seen(probe.session());
                    break_at(
                        probe.session(),
                        [NOBODY, 1 + r.next(NODES)][r.next(2) as usize],
                    );
                    let outcome = change.attempt(probe, &mut store);
                    break_at(probe.session(), NOBODY);
                    if outcome.is_err() {
                        assert_eq!(seen(probe.session()), here);
                        refused += 1;
                        continue;
                    }
                    change.note(&mut imagined);
                    done.push(change);
                }
                let after = seen(probe.session());
                let other = cold(&store, first, &imagined, mix(seed)).unwrap();
                assert_eq!(after, seen(other.session()));
                redirected += usize::from(before.graphs[..] != after.graphs[..before.graphs.len()]);
                // Whatever has another value is listed, and nothing else.
                let value =
                    |seen: &Seen, place: &(u64, u64)| seen.results.get(place).and_then(|r| r.0);
                let differs = |place: &&(u64, u64)| value(&before, place) != value(&after, place);
                let old = |place: &&(u64, u64)| place.0 < before.ticks;
                let expected: Vec<_> = after.results.keys().filter(old).filter(differs).collect();
                let effects = probe.effects();
                let places: Vec<_> = effects.iter().map(|e| (e.tick, e.node)).collect();
                let listed: Vec<_> = places.iter().filter(old).collect();
                assert_eq!(listed, expected);
                assert!(places
                    .iter()
                    .all(|place| value(&after, place).is_some() || old(&place)));
                changed += places.len();
            });
            assert_eq!(seen(e.session()), before);
            // Go on from here, sometimes with what was just tried.
            if done.is_empty() || r.next(2) == 0 {
                done = vec![Change::random(r, before.ticks)];
            }
            for change in done {
                change.apply(&mut e, &mut store).unwrap();
                change.note(&mut history);
            }
            let other = cold(&store, first, &history, mix(seed)).unwrap();
            assert_eq!(seen(e.session()), seen(other.session()));
        }
    }
    assert!(
        refused > 50 && changed > 1000 && redirected > 50,
        "{refused} {changed} {redirected}"
    );
}
#[test]
fn a_probe_that_panics_leaves_nothing_behind() {
    let mut store = Store::new();
    let (_, mut e) = start(&mut store);
    e.observe(&mut store, [(1, 1.0)]).unwrap();
    let before = seen(e.session());
    let run = || {
        e.probe(|probe| {
            probe.observe(&mut store, [(1, 2.0)]).unwrap();
            probe.intervene(&mut store, 0, 1, Some(0.5)).unwrap();
            panic!("the caller's own");
        })
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    assert!(outcome.is_err());
    assert_eq!(seen(e.session()), before);
}
