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
    /// Let readers of most occurrences compare values and not causes.
    transparent: bool,
}
impl Toy {
    fn new(transparent: bool) -> Self {
        Self {
            transparent,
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
    fn is_transparent(&self, node: &Occurrence<'_>) -> bool {
        self.transparent && node.record.label != COUNT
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
            .fold(bias, |sum, input| match input.read {
                Read::Value(v) => sum + input.edge.weight * v,
                // A tick before the target existed must be told apart from zero.
                Read::BeforeStart => sum + 0.125,
                Read::Blocked => sum,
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
    transparent: bool,
) -> Result<Evolution<Toy>, Refused> {
    let packed = compact(store, &[base], 1 << 20).unwrap();
    let mut fresh = Store::new();
    fresh
        .attach(packed.bytes(), packed.pin(), Verify::Now)
        .unwrap();
    let mut e = Evolution::new(Toy::new(transparent), &Graph::open(&fresh, base)?, LIMITS)?;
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
        .map(|(edge, value)| Input {
            edge: *edge,
            read: value.as_ref().map_or(Read::BeforeStart, Read::Value),
        })
        .collect();
    let given = history.observations[tick as usize].iter().rev();
    let observed = given.clone().find(|(node, _)| *node == id).map(|(_, v)| v);
    let node = g.get(id).unwrap();
    let call = Call {
        node,
        inputs: &inputs,
        observed,
    };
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
        }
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
    let ops = Toy::new(e.session().operations().transparent);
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
    let transparent = seed.is_multiple_of(2);
    let mut warm = Evolution::new(Toy::new(transparent), &g, LIMITS).unwrap();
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
        assert_same(&warm, &cold(&store, first, &history, transparent).unwrap());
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
    // 0.125 makes learner 4 create a sum, and 7 stays quiet at 0.25 - 0.25.
    let learned = e.observe(&mut store, [(1, 0.125), (2, -0.25)]).unwrap();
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
/// Its input is a script: 1 removes the reader of the sum, 2 breaks a rule, and 3
/// and 4 make occurrence 8 read five or two ticks back.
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
        node.id == 1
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
