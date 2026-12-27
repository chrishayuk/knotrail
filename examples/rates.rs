//! What waiting and learning cost at a given size. Prints one line per phase.
//!
//! cargo run --release --example rates --features compute -- 1000000 10000
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Evolution, Evolve, Operations, Options, Session, Wait},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Store},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use std::{env, time::Instant};
use support::{finish, percentiles, report, scatter, Outcome};

/// Every occurrence but the first of a chain reads the one before it.
const CHAIN: u64 = 10;
/// What the learner is told names an edge and its new weight.
const LEARNER: Id = 1;
/// Leaves room for a weight in the fraction of a told number.
const WEIGHTS: u64 = 1 << 22;
const DECLARED: f64 = 0.5;
const LABEL: &str = "Cell";
const ROLE: &str = "READS";
const LIMITS: Options = Options {
    operations: usize::MAX,
    workers: 1,
    remembered: 1 << 26,
    ..Options::DEFAULT
};

/// Adds its inputs. The first of a chain needs an observation.
struct Chains;
impl Operations for Chains {
    type Value = f64;
    type Error = String;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let is_missing = call.inputs.is_empty() && call.observed.is_none();
        Ok(is_missing
            .then_some(Wait::Observation)
            .into_iter()
            .collect())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, String> {
        let inputs = call.inputs.iter();
        let sum = inputs.filter_map(|input| Some(input.edge.weight * input.value()?));
        Ok(call.observed.copied().unwrap_or_else(|| sum.sum()))
    }
}
impl Evolve for Chains {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == LEARNER
    }
    fn edits(&self, _: &Occurrence<'_>, told: &f64) -> Vec<Edit> {
        let edge = reads(*told as Id, told.fract());
        edge.map(Edit::ReplaceEdge).into_iter().collect()
    }
}
/// The use of one occurrence, which has the same ID.
fn reads(owner: Id, weight: f64) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id: owner,
        target: owner - 1,
        port: 0,
        weight,
        body: Body::new(ROLE, 1, &[])?,
    })
}
fn is_first(id: Id) -> bool {
    id % CHAIN == 1
}
fn chains(nodes: u64) -> Outcome<Vec<Edit>> {
    let mut edits = vec![];
    for id in 1..=nodes {
        edits.push(Edit::PutNode(id, Body::new(LABEL, 1, &[])?));
        if !is_first(id) {
            edits.push(Edit::SetRow(id, vec![reads(id, DECLARED)?]));
        }
    }
    Ok(edits)
}
fn millis(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}
/// Everything waits. Then one chain at a time gets what it needs.
fn waiting(graph: &Graph<'_>, nodes: u64, ticks: u64) -> Outcome<()> {
    let mut session = Session::new(Chains, graph, LIMITS)?;
    let start = Instant::now();
    session.observe(graph, [])?;
    report("wait_all", start, 1);
    let (mut quiet, mut arrival, mut undo) = (vec![], vec![], vec![]);
    for i in 0..ticks {
        let start = Instant::now();
        let trace = session.observe(graph, [])?;
        quiet.push(millis(start));
        assert_eq!(trace.ran(), 0);

        let first = (scatter(i, nodes / CHAIN) - 1) * CHAIN + 1;
        let tick = session.ticks() - 1;
        // A value seen before would be remembered and nothing would run.
        let value = 1.0 + i as f64;
        let start = Instant::now();
        let trace = session.intervene(graph, tick, first, Some(value))?;
        arrival.push(millis(start));
        assert_eq!(trace.ran() as u64, CHAIN - 1);
        let start = Instant::now();
        session.intervene(graph, tick, first, None)?;
        undo.push(millis(start));
    }
    percentiles("wait_quiet_tick", quiet);
    percentiles("wait_arrival", arrival);
    percentiles("wait_take_back", undo);
    Ok(())
}
/// Every tick changes one weight. Then the past is changed and restored.
fn learning(store: &mut Store<'_>, base: Pin, nodes: u64, ticks: u64) -> Outcome<()> {
    let told = |i: u64| {
        let id = scatter(i, nodes);
        let owner = if is_first(id) { id + 1 } else { id };
        owner as f64 + (i % (WEIGHTS - 1) + 1) as f64 / WEIGHTS as f64
    };
    let mut evolution = Evolution::new(Chains, &Graph::open(store, base)?, LIMITS)?;
    let start = Instant::now();
    evolution.observe(store, [(LEARNER, told(0))])?;
    report("learn_first_tick", start, 1);
    let mut steps = vec![];
    for i in 1..ticks {
        let start = Instant::now();
        evolution.observe(store, [(LEARNER, told(i))])?;
        steps.push(millis(start));
    }
    percentiles("learn_tick", steps);
    let learned = evolution.session().revision();
    for (phase, tick) in [("correct_last", ticks - 1), ("correct_middle", ticks / 2)] {
        let start = Instant::now();
        let fixed = evolution.intervene(store, tick, LEARNER, Some(told(ticks + tick)))?;
        report(phase, start, 1);
        println!("{phase}_graphs={}", fixed.commits.len());
        evolution.intervene(store, tick, LEARNER, None)?;
        assert_eq!(evolution.session().revision(), learned);
    }
    Ok(())
}
fn run() -> Outcome<()> {
    let args: Vec<u64> = env::args()
        .skip(1)
        .map(|a| a.parse())
        .collect::<Result<_, _>>()?;
    let [nodes, ticks] = args[..] else {
        return Err("expected NODES and TICKS".into());
    };
    if nodes < CHAIN || nodes % CHAIN != 0 || ticks < 2 {
        return Err("expected a multiple of ten nodes and at least two ticks".into());
    }
    println!("nodes={nodes} ticks={ticks}");
    let mut store = Store::new();
    let base = commit(&store, &[], &chains(nodes)?)?.admit(&mut store)?;
    waiting(&Graph::open(&store, base)?, nodes, ticks)?;
    learning(&mut store, base, nodes, ticks)
}
fn main() {
    finish(run());
}
