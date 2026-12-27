//! A small signal graph and its history. Shared by the tests of sessions.
use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

const DELAY: &str = "delay";
const READS: &str = "READS";
/// Read only while its weight exceeds the sum of the operation's plain inputs.
const OFFERS: &str = "OFFERS";
/// Reads where a value came from instead of the value.
const AUDITS: &str = "AUDITS";
pub const SOURCE: &str = "Source";
pub const SUM: &str = "Sum";
pub const LATCH: &str = "Latch";
pub const GATE: &str = "Gate";
pub const NEVER: u64 = 0;
pub const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};

/// Output and hidden state. Only the output reaches undelayed readers' sums,
/// but the state is part of the identity because later ticks read it.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub out: f64,
    pub state: f64,
}
pub fn cell(out: f64) -> Cell {
    Cell { out, state: 0.0 }
}
#[derive(Debug, PartialEq)]
pub struct Blown;

/// A small signal graph. Sums are ordered, so slot order changes the bits.
#[derive(Default)]
pub struct Signals {
    pub runs: AtomicUsize,
    /// Occurrence that refuses to run.
    pub broken: AtomicU64,
    /// Uses that depend on a value alone, by the low bits of their ID.
    pub values: u64,
}
impl Signals {
    pub fn new(values: u64) -> Self {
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
pub fn node(id: u64, label: &str, bias: f64) -> Edit {
    let bias = [("bias", Value::Float(bias))];
    Edit::PutNode(id, Body::new(label, 1, &bias).unwrap())
}
pub fn wire(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    let properties = [(DELAY, Value::Uint(delay))];
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(READS, 1, &properties).unwrap(),
    }
}
pub fn offer(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
    labelled(OFFERS, id, target, weight, delay)
}
pub fn audit(id: u64, target: u64, weight: f64, delay: u64) -> EdgeDecl {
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
pub struct History {
    pub observations: Vec<Vec<(u64, f64)>>,
    pub replaced: BTreeMap<(u64, u64), f64>,
}
/// Reopen from packed bytes and compute everything from nothing.
pub fn cold(store: &Store<'_>, tip: Pin, history: &History, values: u64) -> Session<Signals> {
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
pub fn assert_same(g: &Graph<'_>, warm: &Session<Signals>, cold: &Session<Signals>) {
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
pub fn build(store: &mut Store<'_>, edits: &[Edit]) -> Pin {
    commit(store, &[], edits).unwrap().admit(store).unwrap()
}
pub fn edit(store: &mut Store<'_>, tip: Pin, edits: &[Edit]) -> Pin {
    commit(store, &[tip], edits).unwrap().admit(store).unwrap()
}
/// 1 and 2 are sources. 3 sums 1 twice through identical wires. 4 latches 3
/// and shows it a tick later. 5 lets 4 through when 2 is above its bias.
pub fn circuit(store: &mut Store<'_>) -> Pin {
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
pub fn out(s: &Session<Signals>, tick: u64, id: u64) -> f64 {
    s.value(tick, id).unwrap().out
}

pub fn ran(s: &Session<Signals>) -> usize {
    s.operations().runs.load(Ordering::Relaxed)
}
