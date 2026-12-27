//! What one small change costs in a graph of any size. The graph is many blocks
//! that do not touch each other, so a change can reach ten operations at most.
//!
//! cargo run --release --example isolated --features compute -- 100000
//!
//! Add `stops` to measure instead how soon a first tick ends once it is told to.
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Budget, Call, Operations, Options, Refusal, Session, Work},
    ordered2::{commit, load, Body, Declared, EdgeDecl, Edit, Graph, Store},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use std::{
    env,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use support::{finish, percentiles, scatter, Outcome};

/// Operations in a block. Each reads the ones before it, three at most.
const BLOCK: u64 = 10;
const READS: u64 = 3;
/// Names where the graph came from.
const SOURCE: Pin = [1; 32];
const LABEL: &str = "Sum";
const ROLE: &str = "READS";
const ROUNDS: u64 = 50;
/// Parts that a run is divided into, with a stop between each two.
const STOPS: u32 = 20;
const STOPS_ONLY: &str = "stops";
const LIMITS: Options = Options {
    operations: usize::MAX,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

struct Sums;
impl Operations for Sums {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        let own = call.observed.copied().unwrap_or(call.node.id as f64);
        let read = |input: &knotrail::compute::Input<'_, f64>| {
            input.value().map(|value| value * input.edge.weight)
        };
        Ok(own + call.inputs.iter().filter_map(read).sum::<f64>())
    }
}
fn reads(id: Id, target: Id, weight: f64) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(ROLE, 1, &[])?,
    })
}
fn row(id: Id) -> Result<Declared, GraphError> {
    let place = (id - 1) % BLOCK;
    let uses = (1..=place.min(READS)).map(|back| reads(READS * id + back, id - back, 0.5));
    Ok((
        id,
        Body::new(LABEL, 1, &[])?,
        uses.collect::<Result<_, _>>()?,
    ))
}
/// Repeat a change in one block after another and report how long it takes.
fn repeat(name: &str, blocks: u64, mut change: impl FnMut(u64, Id) -> Outcome<f64>) -> Outcome<()> {
    let first = |round| BLOCK * (scatter(round, blocks) - 1) + 1;
    let times = (0..ROUNDS).map(|round| change(round, first(round)));
    percentiles(name, times.collect::<Outcome<_>>()?);
    Ok(())
}
fn timed<T>(work: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let out = work();
    (out, start.elapsed().as_secs_f64() * 1e3)
}
/// Stop the first tick at evenly spaced moments. The engine notices when it
/// next asks, and returns once everything is undone.
fn stops(graph: &Graph<'_>) -> Outcome<()> {
    let whole = {
        let mut session = Session::new(Sums, graph, LIMITS)?;
        let (trace, ms) = timed(|| session.observe(graph, []));
        println!("first_tick_ms={ms:.1} runs={}", trace?.ran());
        Duration::from_secs_f64(ms / 1e3)
    };
    let (mut noticed, mut returned) = (vec![], vec![]);
    for part in 1..STOPS {
        let mut session = Session::new(Sums, graph, LIMITS)?;
        let due = Instant::now() + whole * part / STOPS;
        let seen = Arc::new(OnceLock::new());
        let note = seen.clone();
        let is_due = move || {
            let now = Instant::now();
            now >= due && *note.get_or_init(|| now) <= now
        };
        session.change_options(|o| {
            o.budget = Budget {
                stop: Some(Arc::new(is_due)),
                ..Budget::default()
            }
        });
        let trace = session.observe(graph, []);
        let end = Instant::now();
        match trace {
            Err(Refusal::Stopped) => assert_eq!(session.ticks(), 0),
            // It was done before it was told to stop.
            trace => _ = trace?,
        }
        if let Some(seen) = seen.get() {
            noticed.push((*seen - due).as_secs_f64() * 1e3);
            returned.push((end - due).as_secs_f64() * 1e3);
        }
    }
    percentiles("noticed", noticed);
    percentiles("returned", returned);
    Ok(())
}
fn run() -> Outcome<()> {
    let mut args = env::args().skip(1);
    let blocks: u64 = args.next().map_or(Ok(1000), |n| n.parse())?;
    let mut store = Store::new();
    let built = load(&store, SOURCE, (1..=blocks * BLOCK).map(row))?;
    let mut tip = built.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    println!("operations={} uses={}", blocks * BLOCK, graph.counts()?.1);
    match args.next().as_deref() {
        None => {}
        Some(STOPS_ONLY) => return stops(&graph),
        Some(other) => return Err(format!("unknown task {other}").into()),
    }
    let (session, ms) = timed(|| Session::new(Sums, &graph, LIMITS));
    let mut session = session?;
    println!("create_ms={ms:.1}");
    let (trace, ms) = timed(|| session.observe(&graph, []));
    println!("first_tick_ms={ms:.1} runs={}", trace?.ran());

    repeat("revise", blocks, |round, id| {
        // Later ticks would each run again, so do this at the first one.
        let edge = reads(READS * (id + 1) + 1, id, round as f64)?;
        let edit = [Edit::ReplaceEdge(edge)];
        tip = commit(&store, &[tip], &edit)?.admit(&mut store)?;
        let next = Graph::open(&store, tip)?;
        let (trace, ms) = timed(|| session.revise(&next));
        assert!(trace?.ran() as u64 <= BLOCK);
        Ok(ms)
    })?;
    println!("revise_physical_reads={}", session.spent().physical.reads);
    let graph = Graph::open(&store, tip)?;

    repeat("observe", blocks, |round, id| {
        let (trace, ms) = timed(|| session.observe(&graph, [(id, round as f64)]));
        // The block that was observed a tick ago goes back as well.
        assert!(trace?.ran() as u64 <= 2 * BLOCK);
        Ok(ms)
    })?;
    session.change_options(|o| {
        o.budget = Budget {
            logical: Work {
                operations: BLOCK / 2,
                ..Work::UNLIMITED
            },
            ..Budget::default()
        }
    });
    repeat("refused", blocks, |_, id| {
        let (trace, ms) = timed(|| session.observe(&graph, [(id, -2.0)]));
        assert!(matches!(trace, Err(Refusal::Budget(..))));
        assert!(session.spent().undone <= 4 * BLOCK);
        Ok(ms)
    })?;
    session.change_options(|o| o.budget = Budget::default());
    let tick = session.ticks() - 1;
    repeat("intervene", blocks, |_, id| {
        let (trace, ms) = timed(|| session.intervene(&graph, tick, id, Some(-1.0)));
        assert!(trace?.ran() as u64 <= BLOCK);
        Ok(ms)
    })?;
    repeat("pending", blocks, |_, _| {
        let (count, ms) = timed(|| session.pending(tick).count());
        assert_eq!(count, 0);
        Ok(ms)
    })?;
    Ok(())
}
fn main() {
    finish(run());
}
