//! What it costs to find out how far a change goes, as more depends on it.
//! Counts and time come apart: one operation can run while many are examined.
//!
//! cargo run --release --example propagation --features compute -- 1000000
#[path = "support/counting.rs"]
mod counting;
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Dependence, Operations, Options, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use std::{env, time::Instant};
use support::{finish, Outcome};

const ONE: Id = 1;
const TWO: Id = 2;
/// Adds the first two. Everything after it follows from it.
const TOTAL: Id = 3;
const LABEL: &str = "Sum";
const ROLE: &str = "READS";
/// Like READS, by someone who needs to know where a value is from.
const AUDITS: &str = "AUDITS";
const ROUNDS: usize = 5;
const LIMITS: Options = Options {
    operations: usize::MAX,
    workers: 1,
    remembered: 1 << 30,
    ..Options::DEFAULT
};

#[derive(Clone, Copy, Debug)]
enum Shape {
    /// Each reads the one before.
    Chain,
    /// All read the total.
    Fan,
}
impl Shape {
    fn source(self, id: Id) -> Id {
        match self {
            Self::Chain => id - 1,
            Self::Fan => TOTAL,
        }
    }
}
struct Sums(Dependence);
impl Operations for Sums {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            AUDITS => Dependence::History,
            _ => self.0,
        }
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(match call.inputs.is_empty() {
            true => call.node.id as f64,
            false => inputs.sum(),
        })
    }
}
fn uses(role: &str, id: Id, target: Id) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(role, 1, &[])?,
    })
}
fn reads(id: Id, target: Id) -> Result<EdgeDecl, GraphError> {
    uses(ROLE, id, target)
}
fn graph(shape: Shape, last: Id) -> Outcome<Vec<Edit>> {
    let mut edits = vec![];
    for id in ONE..=last {
        edits.push(Edit::PutNode(id, Body::new(LABEL, 1, &[])?));
        if id > TOTAL {
            edits.push(Edit::SetRow(id, vec![reads(id, shape.source(id))?]));
        }
    }
    edits.push(Edit::SetRow(
        TOTAL,
        vec![reads(ONE, ONE)?, reads(TWO, TWO)?],
    ));
    Ok(edits)
}
/// How far to follow a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// To the end, so that all provenance is known.
    All,
    /// As far as values change.
    Values,
    /// The same, except that one more operation audits the total.
    ValuesAndAudit,
}
/// Swap the operands of the total again and again. No value ever changes.
fn measure(shape: Shape, dependence: Dependence, follow: Follow, behind: u64) -> Outcome<()> {
    let mut store = Store::new();
    let mut edits = graph(shape, TOTAL + behind)?;
    let last = TOTAL + behind;
    if follow == Follow::ValuesAndAudit {
        edits.push(Edit::PutNode(last + 1, Body::new(LABEL, 1, &[])?));
        let audit = uses(AUDITS, last + 1, TOTAL)?;
        edits.push(Edit::SetRow(last + 1, vec![audit]));
    }
    let mut tip = commit(&store, &[], &edits)?.admit(&mut store)?;
    let mut session = Session::new(Sums(dependence), &Graph::open(&store, tip)?, LIMITS)?;
    session.observe(&Graph::open(&store, tip)?, [])?;
    if follow != Follow::All {
        let kept = counting::live();
        counting::take_peak();
        let start = Instant::now();
        let is_skipping = session.skip_provenance(&Graph::open(&store, tip)?)?;
        assert!(is_skipping);
        let took = start.elapsed().as_secs_f64() * 1e3;
        let operations = (TOTAL + behind) as usize;
        let per = |bytes: usize| (bytes - kept) / operations;
        let (live, peak) = (per(counting::live()), per(counting::take_peak()));
        println!("setup_ms={took:.1} bytes for each: kept={live} peak={peak}");
    }
    let mut fastest = f64::INFINITY;
    let mut counts = String::new();
    for round in 0..ROUNDS {
        // A new weight for nothing would change values, so use a new edge ID.
        let fresh = 2 * (last + 1 + round as u64);
        let row = vec![reads(fresh, TWO)?, reads(fresh + 1, ONE)?];
        tip = commit(&store, &[tip], &[Edit::SetRow(TOTAL, row)])?.admit(&mut store)?;
        let next = Graph::open(&store, tip)?;
        let start = Instant::now();
        let trace = session.revise(&next)?;
        fastest = fastest.min(start.elapsed().as_secs_f64() * 1e3);
        let spent = session.spent();
        counts = format!(
            "invalidated={} examined={} executed={} reused={} reads={}",
            spent.invalidated,
            spent.logical.operations,
            spent.physical.operations,
            trace.reused(),
            spent.physical.reads
        );
    }
    println!(
        "{shape:?} {dependence:?} follow={follow:?} behind={behind} {counts} best_ms={fastest:.4}"
    );
    if follow != Follow::All {
        // The provenance that was not kept can still be found.
        let start = Instant::now();
        let found = session.find_provenance(&Graph::open(&store, tip)?, 0, last)?;
        assert!(found.is_some() && session.provenance(0, last).is_none());
        println!("found_ms={:.4}", start.elapsed().as_secs_f64() * 1e3);
    }
    Ok(())
}
fn run() -> Outcome<()> {
    let behind = env::args().nth(1).map_or(Ok(1000), |n| n.parse())?;
    for shape in [Shape::Chain, Shape::Fan] {
        measure(shape, Dependence::History, Follow::All, behind)?;
        measure(shape, Dependence::Value, Follow::All, behind)?;
        measure(shape, Dependence::Value, Follow::Values, behind)?;
        measure(shape, Dependence::Value, Follow::ValuesAndAudit, behind)?;
    }
    Ok(())
}
fn main() {
    finish(run());
}
