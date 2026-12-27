//! How many bytes a session takes for each operation: what it keeps, and what
//! the first tick needs for a while on top of that.
//!
//! cargo run --release --example memory --features compute -- 100000
//!
//! A second number computes the first tick on demand in that many parts, which
//! bounds what it needs at any one time.
#[path = "support/counting.rs"]
mod counting;
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Evaluation, Operations, Options, Session},
    ordered2::{load, Body, Declared, EdgeDecl, Graph, Store},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use std::env;
use support::{finish, Outcome};

/// Operations in a chain. Each reads the ones before it, three at most.
const CHAIN: u64 = 10;
const READS: u64 = 3;
/// Names where the graph came from.
const SOURCE: Pin = [1; 32];
const LABEL: &str = "Sum";
const ROLE: &str = "READS";
const LIMITS: Options = Options {
    operations: usize::MAX,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};
/// More than this for each operation is a mistake. It is about 710 at
/// 100,000 and 750 at the most, depending on how full the tables happen to be.
const MOST: usize = 900;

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
    let (live, peak) = (counting::live(), counting::take_peak());
    println!("{stage}: kept={} peak={}", per(live), per(peak));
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
        session.change_options(|o| o.evaluation = Evaluation::OnDemand);
        session.observe(&graph, [])?;
        report("marked", operations);
        for part in 0..parts {
            let ids = part * operations / parts + 1..=(part + 1) * operations / parts;
            session.demand(&graph, 0, ids)?;
        }
        session.change_options(|o| o.evaluation = Evaluation::Eager);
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
