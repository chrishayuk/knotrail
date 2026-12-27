//! What it costs to try a change and take it back, as the graph grows and the
//! part that the change reaches does not.
//!
//! cargo run --release --example trials --features compute -- 100000
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Operations, Options, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Store},
    snapshot::{pin, Id, Pin},
};
use std::{env, time::Instant};
use support::{finish, percentiles, report, scatter, Outcome};

const LABEL: &str = "Sum";
const ROLE: &str = "READS";
/// Operations in one line. Each reads the one before, and lines do not touch.
const LINE: u64 = 10;
const ROUNDS: u64 = 200;
const LIMITS: Options = Options {
    operations: usize::MAX,
    workers: 1,
    remembered: 0,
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
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.node.id as f64 + inputs.sum::<f64>())
    }
}
fn graph(lines: u64) -> Outcome<Vec<Edit>> {
    let mut edits = vec![];
    for id in 1..=lines * LINE {
        edits.push(Edit::PutNode(id, Body::new(LABEL, 1, &[])?));
        if id % LINE != 1 {
            let before = EdgeDecl {
                id,
                target: id - 1,
                port: 0,
                weight: 1.0,
                body: Body::new(ROLE, 1, &[])?,
            };
            edits.push(Edit::SetRow(id, vec![before]));
        }
    }
    Ok(edits)
}
/// The first operation of some line.
fn head(round: u64, lines: u64) -> Id {
    (scatter(round, lines) - 1) * LINE + 1
}
fn run() -> Outcome<()> {
    let operations: u64 = env::args().nth(1).map_or(Ok(10_000), |n| n.parse())?;
    let lines = operations.div_ceil(LINE);
    let mut store = Store::new();
    let tip = commit(&store, &[], &graph(lines)?)?.admit(&mut store)?;
    let g = Graph::open(&store, tip)?;
    let mut session = Session::new(Sums, &g, LIMITS)?;
    println!("operations={}", lines * LINE);
    let start = Instant::now();
    session.observe(&g, [])?;
    report("first_tick", start, 1);

    let (mut tries, mut good) = (vec![], vec![]);
    let (mut ran, mut undone) = (0, 0);
    for round in 0..ROUNDS {
        let node = head(round, lines);
        let start = Instant::now();
        let effects = session.probe(|probe| {
            let trace = probe.intervene(&g, 0, node, Some(-1.0))?;
            ran += trace.ran();
            Outcome::Ok(probe.effects().len())
        })?;
        tries.push(start.elapsed().as_secs_f64() * 1e3);
        assert_eq!(effects as u64, LINE);
        undone += session.spent().undone;
        let start = Instant::now();
        session.intervene(&g, 0, node, Some(-1.0))?;
        good.push(start.elapsed().as_secs_f64() * 1e3);
        session.intervene(&g, 0, node, None)?;
    }
    println!(
        "for each trial: ran={} undone={}",
        ran as u64 / ROUNDS,
        undone / ROUNDS
    );
    percentiles("trial", tries);
    percentiles("for_good", good);
    Ok(())
}
fn main() {
    finish(run());
}
