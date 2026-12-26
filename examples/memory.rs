//! How many bytes a session takes for each operation: what it keeps, and what
//! the first tick needs for a while on top of that.
//!
//! cargo run --release --example memory --features compute -- 100000
//!
//! A second number computes the first tick on demand in that many parts, which
//! bounds what it needs at any one time.
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Evaluation, Limits, Operations, Session},
    ordered2::{load, Body, Declared, EdgeDecl, Graph, Store},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    env,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use support::{finish, Outcome};

/// Operations in a chain. Each reads the ones before it, three at most.
const CHAIN: u64 = 10;
const READS: u64 = 3;
/// Names where the graph came from.
const SOURCE: Pin = [1; 32];
const LABEL: &str = "Sum";
const ROLE: &str = "READS";
const LIMITS: Limits = Limits {
    operations: usize::MAX,
    workers: 1,
    remembered: 0,
};
/// More than this for each operation is a mistake. It is about 710 at
/// 100,000 and 750 at the most, depending on how full the tables happen to be.
const MOST: usize = 900;

/// Counts the bytes that are asked for. The allocator and the system add to
/// that, so a process is larger.
struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
// SAFETY: every call is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(live, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(pointer, layout);
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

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
        let inputs = call.inputs.iter();
        Ok(own + inputs.filter_map(|input| input.value()).sum::<f64>())
    }
}
fn row(id: Id) -> Result<Declared, GraphError> {
    let reads = ((id - 1) % CHAIN).min(READS);
    let uses = (1..=reads).map(|back| {
        Ok(EdgeDecl {
            id: READS * id + back,
            target: id - back,
            port: 0,
            weight: 1.0,
            body: Body::new(ROLE, 1, &[])?,
        })
    });
    let uses = uses.collect::<Result<Vec<_>, GraphError>>()?;
    Ok((id, Body::new(LABEL, 1, &[])?, uses))
}
/// Report bytes per operation since the last report, and start a new peak.
fn report(stage: &str, operations: u64) -> usize {
    let per = |bytes: usize| bytes / operations as usize;
    let (live, peak) = (LIVE.load(Relaxed), PEAK.load(Relaxed));
    println!("{stage}: kept={} peak={}", per(live), per(peak));
    PEAK.store(live, Relaxed);
    per(peak)
}
fn run() -> Outcome<()> {
    let mut args = env::args().skip(1).map(|n| n.parse::<u64>());
    let operations = CHAIN * args.next().unwrap_or(Ok(1000))?;
    let parts = args.next().transpose()?;

    let mut store = Store::new();
    let tip = load(&store, SOURCE, (1..=operations).map(row))?.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let mut session = Session::new(Sums, &graph, LIMITS)?;
    println!("operations={operations} bytes for each:");
    report("graph", operations);

    if let Some(parts) = parts {
        session.set_evaluation(Evaluation::OnDemand);
        session.observe(&graph, [])?;
        report("marked", operations);
        for part in 0..parts {
            let ids = part * operations / parts + 1..=(part + 1) * operations / parts;
            session.demand(&graph, 0, ids)?;
        }
        session.set_evaluation(Evaluation::Eager);
    } else {
        session.observe(&graph, [])?;
    }
    let peak = report("first tick", operations);
    assert!(peak <= MOST, "{peak} bytes for each operation");
    assert_eq!(session.value(0, operations).is_some(), operations > 0);
    session.observe(&graph, [(1, 0.5)])?;
    report("small change", operations);
    Ok(())
}
fn main() {
    finish(run());
}
