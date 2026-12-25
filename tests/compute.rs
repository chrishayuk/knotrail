#![cfg(feature = "compute")]
//! Every warm result must equal a cold run of the same graph and history.
use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

const DELAY: &str = "delay";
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
    transparent: bool,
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
    fn is_transparent(&self, _: &Occurrence<'_>) -> bool {
        self.transparent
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
        let bias = match call.node.record.get("bias") {
            Some(Value::Float(bias)) => bias,
            _ => 0.0,
        };
        let read = |i: usize| call.inputs.get(i).and_then(|x| x.value);
        let sum = call.inputs.iter().fold(bias, |sum, x| {
            sum + x.edge.weight * x.value.map_or(0.0, |v| v.out)
        });
        Ok(match call.node.record.label {
            SOURCE => call.observed.copied().unwrap_or(cell(bias)),
            SUM => cell(sum),
            // Remembers its input and shows it one tick later.
            LATCH => Cell {
                out: read(1).map_or(0.0, |own| own.state),
                state: call.inputs.first().map_or(bias, |x| {
                    bias + x.edge.weight * x.value.map_or(0.0, |v| v.out)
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
        body: Body::new("READS", 1, &properties).unwrap(),
    }
}
#[derive(Clone)]
struct History {
    observations: Vec<Vec<(u64, f64)>>,
    replaced: BTreeMap<(u64, u64), f64>,
}
/// Reopen from packed bytes and compute everything from nothing.
fn cold(store: &Store<'_>, tip: Pin, history: &History) -> Session<Signals> {
    let packed = compact(store, &[tip], 1 << 20).unwrap();
    let mut fresh = Store::new();
    fresh
        .attach(packed.bytes(), packed.pin(), Verify::Now)
        .unwrap();
    let g = Graph::open(&fresh, tip).unwrap();
    let mut session = Session::new(Signals::default(), &g, LIMITS).unwrap();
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
        }
    }
}
fn build(store: &mut Store<'_>, edits: &[Edit]) -> Pin {
    commit(store, &[], edits).unwrap().admit(store).unwrap()
}
fn edit(store: &mut Store<'_>, tip: Pin, edits: &[Edit]) -> Pin {
    commit(store, &[tip], edits).unwrap().admit(store).unwrap()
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
    const NODES: u64 = 24;
    for seed in 1..=12 {
        let mut r = Random(seed * 7919);
        let mut store = Store::new();
        let mut last_edge = 0;
        let mut row = |r: &mut Random, id: u64| {
            let uses = (0..r.next(4)).map(|_| {
                last_edge += 1;
                // Undelayed uses point down, so they cannot form a cycle.
                match r.next(3) == 0 || id == 1 {
                    true => wire(last_edge, 1 + r.next(NODES), r.number(), 1 + r.next(2)),
                    false => wire(last_edge, 1 + r.next(id - 1), r.number(), 0),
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
        let mut warm = Session::new(Signals::default(), &g, LIMITS).unwrap();
        let mut history = History {
            observations: vec![],
            replaced: BTreeMap::new(),
        };
        for step in 0..40 {
            warm.set_limits(Limits {
                workers: 1 + step % 3,
                remembered: [0, 5, 4096][step / 14],
                ..LIMITS
            });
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
            assert_same(&g, &warm, &cold(&store, tip, &history));
        }
    }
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
    assert_eq!(trace.outcome(0, 3), Outcome::OutOfReach);
    s.observe(&new, [(2, cell(1.0))]).unwrap();
    assert_eq!(out(&s, 1, 5), 1.0);
    let history = History {
        observations: vec![vec![(2, 1.0)]; 2],
        replaced: BTreeMap::new(),
    };
    assert_same(&new, &s, &cold(&store, next, &history));

    // Returning reproduces the original without running anything it had.
    let runs = s.operations().runs.load(Ordering::Relaxed);
    let trace = s.revise(&old).unwrap();
    assert_eq!(s.cause(0, 5), cause);
    assert!(matches!(trace.outcome(0, 4), Outcome::Remembered(_)));
    let again = s.operations().runs.load(Ordering::Relaxed) - runs;
    assert_eq!(again, trace.ran());
    assert_same(&old, &s, &cold(&store, first, &history));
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
    assert_eq!(trace.outcome(2, 3), Outcome::OutOfReach);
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
    assert_eq!(s.revise(&new), Err(refusal));
    s.operations().broken.store(NEVER, Ordering::Relaxed);
    s.set_limits(Limits {
        operations: 2,
        ..LIMITS
    });
    assert_eq!(s.revise(&new), Err(Refusal::Limit));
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
    assert_eq!(s.observe(&old, []), Err(Refusal::Graph(stale)));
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
fn transparent_values_stop_a_change_early_and_opaque_ones_do_not() {
    for transparent in [false, true] {
        let mut store = Store::new();
        let first = circuit(&mut store);
        // The gate stays closed at tick 0, whatever its bias above zero.
        let next = edit(&mut store, first, &[node(3, SUM, -0.0)]);
        let old = Graph::open(&store, first).unwrap();
        let ops = Signals {
            transparent,
            ..Signals::default()
        };
        let mut s = Session::new(ops, &old, LIMITS).unwrap();
        s.observe(&old, []).unwrap();
        let trace = s.revise(&Graph::open(&store, next).unwrap()).unwrap();
        assert!(matches!(trace.outcome(0, 3), Outcome::Ran(_)));
        let kept = matches!(trace.outcome(0, 4), Outcome::SameCause(_));
        assert_eq!(kept, transparent);
    }
}
