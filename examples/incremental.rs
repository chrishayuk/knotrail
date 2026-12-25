//! A small power grid that recomputes only what a change can reach, opens a
//! reserve line when supply runs short, and continues after a restart.
//!
//! cargo run --example incremental --features compute,sqlite
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Archive, Call, Codec, Evaluation, Input, Limits, Operations, Session, Trace},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository, Verify},
    snapshot::{Error as GraphError, Id, Pin},
};
use std::{env, fs, path::Path, process, sync::Arc};
use support::{finish, Outcome};

const PLANT: &str = "Plant";
const HUB: &str = "Hub";
const CITY: &str = "City";
const FEEDS: &str = "FEEDS";
const RESERVE: &str = "RESERVE";
const KEEPS: &str = "KEEPS";

const NORTH: Id = 1;
const SOUTH: Id = 2;
const SPARE: Id = 3;
const EAST: Id = 4;
const WEST: Id = 5;
const TOWN: Id = 6;
const TOWN_FROM_EAST: Id = 6;

/// A hub opens its reserve line when its ordinary supply falls below this.
const DEMAND: f64 = 50.0;
const MAIN: &str = "main";
const SESSION: &str = "grid";
const LIMITS: Limits = Limits {
    operations: 1_000,
    workers: 2,
    remembered: 1 << 20,
};

/// What the labels mean. Knotrail never interprets them.
struct Grid;
impl Grid {
    fn supply(call: &Call<'_, f64>) -> f64 {
        let flow = |i: &Input<'_, f64>| i.value().map(|v| v * i.edge.weight);
        call.inputs.iter().filter_map(flow).sum()
    }
}
impl Operations for Grid {
    type Value = f64;
    type Error = String;
    /// Change this whenever the meaning of an operation changes.
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        let mut pin = [0; 32];
        pin[..8].copy_from_slice(&value.to_bits().to_le_bytes());
        pin
    }
    /// A plant keeps its last known output, one tick back.
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == KEEPS).into()
    }
    /// Safe here because a value is everything a reader could see.
    fn is_transparent(&self, _: &Occurrence<'_>) -> bool {
        true
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == RESERVE
    }
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<Id>, String> {
        let is_short = Self::supply(call) < DEMAND;
        let reserves = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        Ok(reserves.filter(|_| is_short).map(|i| i.edge.id).collect())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, String> {
        match (call.node.record.label, call.observed) {
            (PLANT, Some(output)) => Ok(*output),
            (PLANT | HUB | CITY, _) => Ok(Self::supply(&call)),
            (label, _) => Err(format!("unknown operation {label}")),
        }
    }
}
/// How results are saved.
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        let bits = bytes.try_into().ok()?;
        Some(f64::from_bits(u64::from_le_bytes(bits)))
    }
}

fn line(id: Id, target: Id, weight: f64, role: &str) -> Result<EdgeDecl, GraphError> {
    let body = Body::new(role, 1, &[])?;
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body,
    })
}
fn grid() -> Result<Vec<Edit>, GraphError> {
    let rows = [
        (NORTH, PLANT, vec![line(1, NORTH, 1.0, KEEPS)?]),
        (SOUTH, PLANT, vec![line(2, SOUTH, 1.0, KEEPS)?]),
        (SPARE, PLANT, vec![line(3, SPARE, 1.0, KEEPS)?]),
        (
            EAST,
            HUB,
            vec![line(4, NORTH, 0.9, FEEDS)?, line(5, SPARE, 0.5, RESERVE)?],
        ),
        (WEST, HUB, vec![line(8, SOUTH, 0.9, FEEDS)?]),
        (
            TOWN,
            CITY,
            vec![
                line(TOWN_FROM_EAST, EAST, 0.8, FEEDS)?,
                line(7, WEST, 0.8, FEEDS)?,
            ],
        ),
    ];
    let mut edits = vec![];
    for (id, label, uses) in rows {
        edits.push(Edit::PutNode(id, Body::new(label, 1, &[])?));
        edits.push(Edit::SetRow(id, uses));
    }
    Ok(edits)
}
fn show(what: &str, session: &Session<Grid>, trace: &Trace) {
    let ran: Vec<Id> = trace.costs().map(|(_, node, _)| node).collect();
    let town = session.value(session.ticks() - 1, TOWN);
    println!("{what}: town receives {town:.2?}, ran {ran:?}");
}
fn run(dir: &Path) -> Outcome<()> {
    let mut repo = Repository::open(&dir.join("graph"))?;
    let mut store = repo.load(Verify::Now)?;
    let first = commit(&store, &[], &grid()?)?;
    repo.publish(MAIN, &first)?;
    let first = first.admit(&mut store)?;
    // Strengthen one line in a new revision. The old one stays readable.
    let stronger = Edit::ReplaceEdge(line(TOWN_FROM_EAST, EAST, 0.9, FEEDS)?);
    let second = commit(&store, &[first], &[stronger])?;
    repo.publish(MAIN, &second)?;
    let second = second.admit(&mut store)?;
    let (old, new) = (Graph::open(&store, first)?, Graph::open(&store, second)?);

    let mut session = Session::new(Grid, &old, LIMITS)?;
    let outputs = [(NORTH, 100.0), (SOUTH, 80.0), (SPARE, 60.0)];
    let trace = session.observe(&old, outputs)?;
    show("first observation", &session, &trace);

    let trace = session.revise(&new)?;
    show("one stronger line", &session, &trace);
    assert_eq!(trace.ran(), 1);

    // North fails. East now falls short, so its reserve line opens. Nothing
    // runs until a result is wanted.
    session.set_evaluation(Evaluation::OnDemand);
    session.observe(&new, [(NORTH, 10.0)])?;
    assert_eq!(session.value(1, TOWN), None);
    let trace = session.demand(&new, 1, [TOWN])?;
    show("north fails", &session, &trace);
    assert!(!trace.costs().any(|(_, node, _)| node == WEST));
    let expected = session.value(1, TOWN).copied();

    let archive = Archive::open(&dir.join("results"), Bits, 1 << 20)?;
    archive.save(SESSION, &session)?;
    drop((session, archive));

    let archive = Arc::new(Archive::open(&dir.join("results"), Bits, 1 << 20)?);
    let resumed = archive.resume(SESSION, Grid, &store, LIMITS)?;
    let mut session = resumed.ok_or("nothing was saved")?;
    let trace = session.demand(&new, 1, [TOWN])?;
    show("after a restart", &session, &trace);
    assert_eq!(
        (trace.ran(), session.value(1, TOWN).copied()),
        (0, expected)
    );
    Ok(())
}
fn main() {
    let dir = env::temp_dir().join(format!("knotrail-incremental-{}", process::id()));
    finish((|| {
        fs::create_dir(&dir)?;
        let outcome = run(&dir);
        fs::remove_dir_all(&dir)?;
        outcome
    })());
}
