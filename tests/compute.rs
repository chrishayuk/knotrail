#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Every warm result must equal a cold run of the same graph and history.
use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    path::PathBuf,
    process,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
};

const DELAY: &str = "delay";
const READS: &str = "READS";
/// Read only while its weight exceeds the sum of the operation's plain inputs.
const OFFERS: &str = "OFFERS";
/// Reads where a value came from instead of the value.
const AUDITS: &str = "AUDITS";
const SOURCE: &str = "Source";
const SUM: &str = "Sum";
const LATCH: &str = "Latch";
const GATE: &str = "Gate";
const NEVER: u64 = 0;
const LIMITS: Limits = Limits {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
};

/// Output and hidden state. Only the output reaches undelayed readers' sums,
/// but the state is part of the identity because later ticks read it.
#[derive(Clone, Copy, Debug)]
struct Cell {
    out: f64,
    state: f64,
}
fn cell(out: f64) -> Cell {
    Cell { out, state: 0.0 }
}
#[derive(Debug, PartialEq)]
struct Blown;

/// A small signal graph. Sums are ordered, so slot order changes the bits.
#[derive(Default)]
struct Signals {
    runs: AtomicUsize,
    /// Occurrence that refuses to run.
    broken: AtomicU64,
    /// Uses that depend on a value alone, by the low bits of their ID.
    values: u64,
}
impl Signals {
    fn new(values: u64) -> Self {
        Self {
            values,
            ..Self::default()
        }
    }
}
/// The number that a use contributes to a sum.
fn seen(input: &Input<'_, Cell>) -> f64 {
    match input
        .history()
        .filter(|_| input.edge.record.label == AUDITS)
    {
        Some([a, b, c, d, ..]) => u32::from_le_bytes([a, b, c, d]).into(),
        None => input.value().map_or(0.0, |v| v.out),
    }
}
impl Operations for Signals {
    type Value = Cell;
    type Error = Blown;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(ticks)) => ticks,
            _ => 0,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == OFFERS
    }
    fn select(&self, call: &Call<'_, Cell>) -> Result<Vec<u64>, Blown> {
        let plain: f64 = call
            .inputs
            .iter()
            .filter_map(Input::value)
            .map(|v| v.out)
            .sum();
        let offers = call
            .inputs
            .iter()
            .map(|i| i.edge)
            .filter(|e| self.is_candidate(e));
        Ok(offers.filter(|e| e.weight > plain).map(|e| e.id).collect())
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match self.values >> (edge.id % 64) & 1 == 1 && edge.record.label != AUDITS {
            true => Dependence::Value,
            false => Dependence::History,
        }
    }
    fn identity(&self, v: &Cell) -> Pin {
        let mut h = Sha256::new();
        h.update(v.out.to_bits().to_le_bytes());
        h.update(v.state.to_bits().to_le_bytes());
        h.finalize().into()
    }
    fn run(&self, call: Call<'_, Cell>) -> Result<Cell, Blown> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        if self.broken.load(Ordering::Relaxed) == call.node.id {
            return Err(Blown);
        }
        for input in call.inputs {
            // A reader must not see what it said it does not depend on.
            let depends = self.dependence(&input.edge, &call.node) == Dependence::History;
            let is_told = depends && input.value().is_some();
            assert_eq!(input.history().is_some(), is_told);
        }
        let bias = match call.node.record.get("bias") {
            Some(Value::Float(bias)) => bias,
            _ => 0.0,
        };
        let read = |i: usize| call.inputs.get(i).and_then(|x| x.value());
        let sum = call
            .inputs
            .iter()
            .fold(bias, |sum, x| sum + x.edge.weight * seen(x));
        Ok(match call.node.record.label {
            SOURCE => call.observed.copied().unwrap_or(cell(bias)),
            SUM => cell(sum),
            // Remembers its input and shows it one tick later.
            LATCH => Cell {
                out: read(1).map_or(0.0, |own| own.state),
                state: call.inputs.first().map_or(bias, |x| {
                    bias + x.edge.weight * x.value().map_or(0.0, |v| v.out)
                }),
            },
            // Input 1 decides whether input 0 is eligible.
            GATE => match read(1) {
                Some(control) if control.out > bias => cell(read(0).map_or(0.0, |v| v.out)),
                _ => cell(0.0),
            },
            _ => return Err(Blown),
        })
    }
}
fn node(id: u64, label: &str, bias: f64) -> Edit {
    let bias = [("bias", Value::Float(bias))];
    Edit::PutNode(id, Body::new(label, 1, &bias).unwrap())
}
fn wire(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    let properties = [(DELAY, Value::Uint(delay))];
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(READS, 1, &properties).unwrap(),
    }
}
fn offer(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    labelled(OFFERS, id, target, weight, delay)
}
fn audit(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    labelled(AUDITS, id, target, weight, delay)
}
fn labelled(label: &str, id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    let properties = [(DELAY, Value::Uint(delay))];
    let body = Body::new(label, 1, &properties).unwrap();
    EdgeDecl {
        body,
        ..wire(id, target, weight, delay)
    }
}
#[derive(Clone)]
struct History {
    observations: Vec<Vec<(u64, f64)>>,
    replaced: BTreeMap<(u64, u64), f64>,
}
/// Reopen from packed bytes and compute everything from nothing.
fn cold(store: &Store<'_>, tip: Pin, history: &History, values: u64) -> Session<Signals> {
    let packed = compact(store, &[tip], 1 << 20).unwrap();
    let mut fresh = Store::new();
    fresh
        .attach(packed.bytes(), packed.pin(), Verify::Now)
        .unwrap();
    let g = Graph::open(&fresh, tip).unwrap();
    let mut session = Session::new(Signals::new(values), &g, LIMITS).unwrap();
    for values in &history.observations {
        let values = values.iter().map(|(id, v)| (*id, cell(*v)));
        session.observe(&g, values).unwrap();
    }
    for ((tick, id), v) in &history.replaced {
        session.intervene(&g, *tick, *id, Some(cell(*v))).unwrap();
    }
    session
}
fn assert_same(g: &Graph<'_>, warm: &Session<Signals>, cold: &Session<Signals>) {
    assert_eq!(warm.ticks(), cold.ticks());
    for n in g.nodes().unwrap() {
        for tick in 0..warm.ticks() {
            let bits = |s: &Session<Signals>| {
                let v = s.value(tick, n.id).unwrap();
                (v.out.to_bits(), v.state.to_bits())
            };
            assert_eq!(bits(warm), bits(cold), "node {} tick {tick}", n.id);
            assert_eq!(warm.cause(tick, n.id), cold.cause(tick, n.id));
            assert_eq!(warm.provenance(tick, n.id), cold.provenance(tick, n.id));
        }
    }
}
fn build(store: &mut Store<'_>, edits: &[Edit]) -> Pin {
    commit(store, &[], edits).unwrap().admit(store).unwrap()
}
fn edit(store: &mut Store<'_>, tip: Pin, edits: &[Edit]) -> Pin {
    commit(store, &[tip], edits).unwrap().admit(store).unwrap()
}
/// The meaning of a result, by plain recursion without the engine.
struct Naive<'g> {
    g: Graph<'g>,
    /// Computed with every use depending on history, so its causes say
    /// everything there is to say about where a value came from.
    strict: &'g Session<Signals>,
    ops: Signals,
    history: &'g History,
    known: BTreeMap<(u64, u64), Cell>,
}
impl Naive<'_> {
    fn value(&mut self, tick: u64, id: u64) -> Cell {
        if let Some(v) = self.history.replaced.get(&(tick, id)) {
            return cell(*v);
        }
        if let Some(v) = self.known.get(&(tick, id)) {
            return *v;
        }
        let row = self.g.row(id).unwrap();
        let mut values = vec![None; row.uses().len()];
        self.read(tick, row.uses(), &mut values, |ops, e| !ops.is_candidate(e));
        let given = self.history.observations[tick as usize].iter();
        // A later value for the same occurrence wins.
        let observed = given
            .rev()
            .find(|(node, _)| *node == id)
            .map(|(_, v)| cell(*v));
        let node = self.g.get(id).unwrap();
        let known = self.inputs(tick, row.uses(), &values);
        let call = Call::new(node, &known, observed.as_ref());
        let chosen = self.ops.select(&call).unwrap();
        self.read(tick, row.uses(), &mut values, |_, e| chosen.contains(&e.id));
        let known = self.inputs(tick, row.uses(), &values);
        let call = Call::new(node, &known, observed.as_ref());
        let value = self.ops.run(call).unwrap();
        self.known.insert((tick, id), value);
        value
    }
    fn read(
        &mut self,
        tick: u64,
        uses: &[Outgoing<'_>],
        values: &mut [Option<Cell>],
        wanted: impl Fn(&Signals, &Outgoing<'_>) -> bool,
    ) {
        for (edge, value) in uses.iter().zip(values) {
            if wanted(&self.ops, edge) {
                let at = tick.checked_sub(self.ops.delay(edge));
                *value = at.map(|at| self.value(at, edge.target));
            }
        }
    }
    fn is_told(&self, edge: &Outgoing<'_>) -> bool {
        let target = self.g.get(edge.target).unwrap();
        self.ops.dependence(edge, &target) == Dependence::History
    }
    fn inputs<'c>(
        &self,
        tick: u64,
        uses: &[Outgoing<'c>],
        values: &'c [Option<Cell>],
    ) -> Vec<Input<'c, Cell>> {
        let pair = uses.iter().zip(values);
        pair.map(|(edge, value)| {
            let read = value.as_ref().map_or(Read::Blocked, Read::Value);
            let history = value.filter(|_| self.is_told(edge)).and_then(|_| {
                let at = tick - self.ops.delay(edge);
                self.strict.cause(at, edge.target)
            });
            Input::new(*edge, read, history)
        })
        .collect()
    }
}
fn assert_true(g: &Graph<'_>, s: &Session<Signals>, strict: &Session<Signals>, history: &History) {
    let mut naive = Naive {
        g: *g,
        strict,
        ops: Signals::default(),
        history,
        known: BTreeMap::new(),
    };
    for n in g.nodes().unwrap() {
        for tick in 0..s.ticks() {
            let (a, b) = (naive.value(tick, n.id), s.value(tick, n.id).unwrap());
            let bits = |c: &Cell| (c.out.to_bits(), c.state.to_bits());
            assert_eq!(bits(&a), bits(b), "node {} tick {tick}", n.id);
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
        [0.1, 0.2, 0.3, -0.7, 1e16, -1e16, -0.0][self.next(7) as usize]
    }
}

#[test]
fn long_random_histories_match_cold_runs_after_every_step() {
    (1..=16).for_each(random_history);
}
#[test]
#[ignore = "slow"]
fn many_more_long_random_histories() {
    (100..500).for_each(random_history);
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
fn random_history(seed: u64) {
    const NODES: u64 = 24;
    {
        let mut r = Random(seed * 7919);
        let mut store = Store::new();
        let mut last_edge = 0;
        let mut row = |r: &mut Random, id: u64| {
            let uses = (0..r.next(4)).map(|_| {
                last_edge += 1;
                // Undelayed uses point down, so they cannot form a cycle.
                let make = [wire, wire, offer, audit][r.next(4) as usize];
                match r.next(3) == 0 || id == 1 {
                    true => make(last_edge, 1 + r.next(NODES), r.number(), 1 + r.next(2)),
                    false => make(last_edge, 1 + r.next(id - 1), r.number(), 0),
                }
            });
            Edit::SetRow(id, uses.collect())
        };
        let kind = |r: &mut Random| [SOURCE, SUM, SUM, LATCH, GATE][r.next(5) as usize];
        let mut edits = vec![];
        for id in 1..=NODES {
            edits.push(node(id, kind(&mut r), r.number()));
            edits.push(row(&mut r, id));
        }
        let mut tip = build(&mut store, &edits);
        let first = tip;
        let g = Graph::open(&store, tip).unwrap();
        let mut warm = Session::new(Signals::new(mix(seed)), &g, LIMITS).unwrap();
        let mut history = History {
            observations: vec![],
            replaced: BTreeMap::new(),
        };
        for step in 0..40 {
            let remembered = [0, 100, 1 << 16][step / 14];
            warm.set_limits(Limits {
                workers: 1 + step % 3,
                remembered,
                ..LIMITS
            });
            warm.set_evaluation(match r.next(2) {
                0 => Evaluation::Eager,
                _ => Evaluation::OnDemand,
            });
            if r.next(8) == 0 {
                let g = Graph::open(&store, tip).unwrap();
                warm.release(&g, r.next(warm.ticks() + 1)).unwrap();
            }
            if r.next(6) == 0 {
                warm = through_a_file(&warm, &store, [0, 200, 1 << 20][r.next(3) as usize]);
            }
            let before = tip;
            let choice = r.next(6);
            if choice < 3 {
                let id = 1 + r.next(NODES);
                let change = match choice {
                    0 => node(id, kind(&mut r), r.number()),
                    _ => row(&mut r, id),
                };
                tip = edit(&mut store, tip, &[change]);
            } else if choice == 3 && step % 2 == 0 {
                tip = first;
            }
            let g = Graph::open(&store, tip).unwrap();
            // A broken operation must leave no trace of the attempt.
            let broken = 1 + r.next(NODES);
            warm.operations().broken.store(broken, Ordering::Relaxed);
            if tip != before {
                if warm.revise(&g).is_err() {
                    assert_eq!(warm.revision(), before);
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.revise(&g).unwrap();
                }
            } else if choice == 4 && warm.ticks() > 0 {
                let at = (r.next(warm.ticks()), 1 + r.next(NODES));
                let value = (r.next(3) > 0).then(|| r.number());
                let attempt = warm.intervene(&g, at.0, at.1, value.map(cell));
                if attempt.is_err() {
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.intervene(&g, at.0, at.1, value.map(cell)).unwrap();
                }
                match value {
                    Some(v) => _ = history.replaced.insert(at, v),
                    None => _ = history.replaced.remove(&at),
                }
            } else {
                let values: Vec<_> = (0..r.next(4))
                    .map(|_| (1 + r.next(NODES), r.number()))
                    .collect();
                let cells = || values.iter().map(|(id, v)| (*id, cell(*v)));
                if warm.observe(&g, cells()).is_err() {
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.observe(&g, cells()).unwrap();
                }
                history.observations.push(values);
            }
            assert!(warm.remembered() <= remembered);
            let strict = cold(&store, tip, &history, 0);
            let cold = cold(&store, tip, &history, mix(seed));
            assert_true(&g, &cold, &strict, &history);
            for (tick, n) in
                (0..cold.ticks()).flat_map(|t| g.nodes().unwrap().into_iter().map(move |n| (t, n)))
            {
                // Declarations change what runs and never what is on record.
                let cause = strict.cause(tick, n.id);
                assert_eq!(strict.provenance(tick, n.id), cause);
                assert_eq!(cold.provenance(tick, n.id), cause);
            }
            if warm.ticks() > 0 {
                // One result alone, first with an operation that may refuse.
                let (tick, id) = (r.next(warm.ticks()), 1 + r.next(NODES));
                if warm.demand(&g, tick, [id]).is_err() {
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.demand(&g, tick, [id]).unwrap();
                }
                assert_eq!(warm.cause(tick, id).unwrap(), cold.cause(tick, id).unwrap());
                assert_eq!(warm.provenance(tick, id), cold.provenance(tick, id));
            }
            warm.operations().broken.store(NEVER, Ordering::Relaxed);
            // Some results may still be in doubt, and those are left out.
            assert_eq!(warm.check(&g, 0..warm.ticks()).unwrap(), []);
            if r.next(2) == 0 {
                warm.settle(&g).unwrap();
                assert_same(&g, &warm, &cold);
            }
        }
    }
}

struct Bits;
impl Codec for Bits {
    type Value = Cell;
    fn encode(&self, v: &Cell) -> Vec<u8> {
        [v.out, v.state]
            .iter()
            .flat_map(|v| v.to_bits().to_le_bytes())
            .collect()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Cell> {
        let (out, state) = bytes.split_at_checked(8)?;
        let read = |b: &[u8]| Some(f64::from_bits(u64::from_le_bytes(b.try_into().ok()?)));
        Some(Cell {
            out: read(out)?,
            state: read(state)?,
        })
    }
}
const NAME: &str = "main";
struct Place(PathBuf);
impl Place {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-compute-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn open(&self, capacity: u64) -> Arc<Archive<Bits>> {
        Arc::new(Archive::open(&self.0.join("archive"), Bits, capacity).unwrap())
    }
    fn sql(&self, sql: &str) -> usize {
        let db = rusqlite::Connection::open(self.0.join("archive")).unwrap();
        db.execute(sql, []).unwrap()
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// Save, forget everything and continue from the file.
fn through_a_file(s: &Session<Signals>, store: &Store<'_>, capacity: u64) -> Session<Signals> {
    let place = Place::new();
    let archive = place.open(capacity);
    archive.save(NAME, s).unwrap();
    assert!(archive.held().unwrap() <= capacity);
    drop(archive);
    let archive = place.open(capacity);
    let resumed = archive.resume(NAME, Signals::new(s.operations().values), store, LIMITS);
    resumed.unwrap().unwrap()
}

/// 1 and 2 are sources. 3 sums 1 twice through identical wires. 4 latches 3
/// and shows it a tick later. 5 lets 4 through when 2 is above its bias.
fn circuit(store: &mut Store<'_>) -> Pin {
    let edits = [
        node(1, SOURCE, 1.0),
        node(2, SOURCE, 0.0),
        node(3, SUM, 0.0),
        node(4, LATCH, 0.0),
        node(5, GATE, 0.5),
        Edit::SetRow(3, vec![wire(1, 1, 0.1, 0), wire(2, 1, 0.1, 0)]),
        Edit::SetRow(4, vec![wire(3, 3, 1.0, 0), wire(4, 4, 1.0, 1)]),
        Edit::SetRow(5, vec![wire(5, 4, 1.0, 0), wire(6, 2, 1.0, 0)]),
    ];
    build(store, &edits)
}
fn out(s: &Session<Signals>, tick: u64, id: u64) -> f64 {
    s.value(tick, id).unwrap().out
}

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
    s.set_limits(Limits {
        operations: 2,
        ..LIMITS
    });
    assert_eq!(s.revise(&new).unwrap_err(), Refusal::Limit);
    s.set_limits(LIMITS);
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
    s.set_evaluation(Evaluation::OnDemand);
    s.revise(&old).unwrap();
    assert_eq!((s.cause(0, 5), s.provenance(0, 5)), (None, None));
    s.demand(&old, 0, [6]).unwrap();
    // The audit is current, and what nobody asked for is still in doubt.
    assert_eq!((out(&s, 0, 6), s.provenance(0, 5)), (found, None));
    s.revise(&new).unwrap();
    s.settle(&new).unwrap();
    s.set_evaluation(Evaluation::Eager);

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

fn ran(s: &Session<Signals>) -> usize {
    s.operations().runs.load(Ordering::Relaxed)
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
    s.set_evaluation(Evaluation::OnDemand);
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
fn a_resumed_session_runs_only_what_the_archive_lost() {
    let mut store = Store::new();
    let tip = circuit(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
    for _ in 0..3 {
        s.observe(&g, [(2, cell(1.0))]).unwrap();
    }
    let place = Place::new();
    let resume = |archive: &Arc<Archive<Bits>>| {
        let resumed = archive.resume(NAME, Signals::default(), &store, LIMITS);
        resumed.unwrap().unwrap()
    };
    let archive = place.open(1 << 20);
    assert!(archive
        .resume(NAME, Signals::default(), &store, LIMITS)
        .unwrap()
        .is_none());
    archive.save(NAME, &s).unwrap();

    let mut intact = resume(&archive);
    let trace = intact.settle(&g).unwrap();
    assert_eq!(ran(&intact), 0);
    assert!(matches!(trace.outcome(0, 3), Outcome::Recalled(_)));
    assert_same(&g, &intact, &s);

    // Damage costs a rerun, is counted, and the next save repairs it.
    assert!(place.sql("UPDATE compute_result SET value=randomblob(16) WHERE sequence=2") == 1);
    let mut damaged = resume(&archive);
    damaged.settle(&g).unwrap();
    assert_eq!((ran(&damaged), archive.rejected()), (1, 1));
    assert_same(&g, &damaged, &s);
    archive.save(NAME, &damaged).unwrap();
    let mut repaired = resume(&archive);
    repaired.settle(&g).unwrap();
    assert_eq!((ran(&repaired), archive.rejected()), (0, 1));

    // Without any saved result everything runs, and nothing else differs.
    let empty = place.open(0);
    empty.save(NAME, &s).unwrap();
    assert_eq!(empty.held().unwrap(), 0);
    let mut lost = resume(&empty);
    lost.settle(&g).unwrap();
    assert!(ran(&lost) > 0);
    assert_same(&g, &lost, &s);

    // Evidence is not a cache. Damage to it is refused.
    place.sql("UPDATE compute_session SET evidence=zeroblob(length(evidence))");
    assert!(archive
        .resume(NAME, Signals::default(), &store, LIMITS)
        .is_err());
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
#[test]
fn released_results_return_when_they_are_needed() {
    let mut store = Store::new();
    let tip = circuit(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let limits = Limits {
        remembered: 0,
        ..LIMITS
    };
    let mut s = Session::new(Signals::default(), &g, limits).unwrap();
    for i in 0..5 {
        s.observe(&g, [(1, cell(f64::from(i)))]).unwrap();
    }
    let latest = out(&s, 4, 4);
    s.release(&g, 4).unwrap();
    assert!(s.value(3, 4).is_none());
    assert_eq!(out(&s, 4, 4), latest);
    // The next tick needs the latch as it was at tick 4, and nothing older.
    let runs = ran(&s);
    s.observe(&g, []).unwrap();
    assert!(ran(&s) - runs <= 5);
    s.demand(&g, 1, [4]).unwrap();
    s.settle(&g).unwrap();
    let mut observations: Vec<_> = (0..5).map(|i| vec![(1, f64::from(i))]).collect();
    observations.push(vec![]);
    let history = History {
        observations,
        replaced: BTreeMap::new(),
    };
    assert_same(&g, &s, &cold(&store, tip, &history, 0));
}
