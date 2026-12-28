//! A small power grid that recomputes only what a change can reach, opens a
//! reserve line when supply runs short, and continues after a restart.
//!
//! cargo run --example incremental --features compute,sqlite
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{
        Call, Codec, Dependence, Evaluation, Input, Operations, Options, Session, Sessions, Trace,
    },
    ordered2::{
        commit, Body, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository, Verify,
    },
    Error as GraphError, Id, Pin,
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
const LIMITS: Options = Options {
    operations: 1_000,
    workers: 2,
    remembered: 1 << 20,
    ..Options::DEFAULT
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
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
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
    fn version(&self) -> Pin {
        knotrail::pin(b"binary64, little endian")
    }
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
// The documentation reads these deterministic receipts, never wall-clock timings.
// "ran" is a set in tick/ID order, not the order of parallel completion.
fn show(step: &str, graph: &Graph<'_>, session: &Session<Grid>, trace: &Trace) -> Outcome<()> {
    let tick = session.ticks() - 1;
    let ran: Vec<_> = trace.costs().map(|(t, node, _)| [t, node]).collect();
    let values: Vec<_> = (NORTH..=TOWN)
        .map(|id| session.value(tick, id).copied())
        .collect();
    if env::var_os("KNOTRAIL_GRID_TRACE").is_none() {
        println!(
            "{step:>8}  tick {tick}  town {:.2?}  ran {ran:?}",
            values[5]
        );
        return Ok(());
    }
    use knotrail::compute::Outcome as Event;
    let outcomes = (NORTH..=TOWN)
        .map(|id| match trace.outcome(tick, id) {
            Event::Ran(_) => "ran",
            Event::NotExamined => "not examined",
            Event::SameCause(_) => "same cause",
            Event::NewProvenance(_) => "new provenance",
            Event::Unread(_) => "looked away",
            Event::Remembered(_) => "remembered",
            Event::Recalled(_) => "recalled",
            Event::Replaced(_) => "replaced",
            Event::Suspended(_) => "suspended",
            _ => "something newer than this example",
        })
        .collect::<Vec<_>>();
    let shown = values
        .iter()
        .map(|v| v.map_or("null".into(), |n| n.to_string()))
        .collect::<Vec<_>>()
        .join(",");
    let revision = session
        .revision()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let mut edges = Vec::new();
    for node in graph.nodes()? {
        for e in graph.row(node.id)?.uses() {
            edges.push(format!(
                r#"[{},{},{},{},"{}",{}]"#,
                e.id, e.owner, e.slot, e.target, e.record.label, e.weight
            ));
        }
    }
    let edges = edges.join(",");
    println!(
        r#"{{"step":"{step}","commit":"{revision}","tick":{tick},"values":[{shown}],"ran":{ran:?},"outcomes":{outcomes:?},"edges":[{edges}]}}"#
    );
    Ok(())
}
/// Write a supply-direction view for the CLI and Workbench, as a repository of
/// its own that names the commit it was made from. The session and delayed
/// self-reads stay where they are. Node values are tenths of a unit.
fn project(graph: &Graph<'_>, session: &Session<Grid>, path: &Path) -> Outcome<()> {
    use knotrail::ordered2::{load, Declared, Store, Value};
    let labels = ["North", "South", "Reserve", "East", "West", "Town"];
    let mut wires = vec![Vec::new(); labels.len()];
    for owner in NORTH..=TOWN {
        let row = graph.row(owner)?;
        for e in row.uses() {
            if e.record.label != KEEPS {
                wires[e.target as usize - 1].push((owner, *e));
            }
        }
    }
    // A supplier owns the line here, so every line gets an ID of its own.
    let mut lines = 0;
    let mut rows: Vec<Declared> = vec![];
    for (id, wires) in (NORTH..=TOWN).zip(&wires) {
        let value = (*session.value(0, id).unwrap() * 10.).round() as i64;
        let body = Body::new(labels[id as usize - 1], id, &[("value", Value::Int(value))])?;
        let mut uses = vec![];
        for (target, e) in wires {
            lines += 1;
            uses.push(EdgeDecl {
                id: lines,
                target: *target,
                port: e.port,
                weight: e.weight,
                body: Body::new(e.record.label, e.id, &[])?,
            });
        }
        rows.push((id, body, uses));
    }
    let view = load(&Store::new(), graph.commit(), rows.into_iter().map(Ok))?;
    Repository::create(path, Durability::Device)?.publish(MAIN, &view, &[])?;
    Ok(())
}
fn run(dir: &Path) -> Outcome<()> {
    use knotrail::ordered2::{merge, Merged};
    let mut repo = Repository::create(&dir.join("graph"), Durability::Device)?;
    let mut store = repo.load(Verify::Now)?;
    let first = commit(&store, &[], &grid()?)?;
    repo.publish(MAIN, &first, &[])?;
    let first = first.admit(&mut store)?;
    repo.branch("upgrade", MAIN)?;
    let stronger = Edit::ReplaceEdge(line(TOWN_FROM_EAST, EAST, 0.9, FEEDS)?);
    let second = commit(&store, &[first], &[stronger])?;
    repo.publish("upgrade", &second, &[])?;
    let second = second.admit(&mut store)?;
    let (old, new) = (Graph::open(&store, first)?, Graph::open(&store, second)?);

    let mut session = Session::new(Grid, &old, LIMITS)?;
    let outputs = [(NORTH, 100.0), (SOUTH, 80.0), (SPARE, 60.0)];
    let trace = session.observe(&old, outputs)?;
    show("run", &old, &session, &trace)?;
    if let Some(file) = env::var_os("KNOTRAIL_GRID_VIEW") {
        project(&old, &session, Path::new(&file))?;
    }
    let trace = session.revise(&new)?;
    show("weight", &new, &session, &trace)?;
    assert_eq!(trace.ran(), 1);

    session.change_options(|o| o.evaluation = Evaluation::OnDemand);
    let trace = session.observe(&new, [(NORTH, 10.0)])?;
    assert_eq!(session.value(1, TOWN), None);
    show("fail", &new, &session, &trace)?;
    let trace = session.demand(&new, 1, [TOWN])?;
    show("reserve", &new, &session, &trace)?;
    assert!(!trace.costs().any(|(_, node, _)| node == WEST));
    let expected = session.value(1, TOWN).copied().unwrap();

    let sessions = Sessions::of(&mut repo, Bits, 1 << 20)?;
    sessions.save(&mut repo, SESSION, &mut session)?;
    drop((session, sessions, repo));
    let status = process::Command::new(env::current_exe()?)
        .arg("--resume")
        .arg(dir)
        .arg(expected.to_bits().to_string())
        .status()?;
    if !status.success() {
        return Err("cold replay failed".into());
    }

    // Compare two disjoint changes under the same initial observations.
    let mut repo = Repository::open(&dir.join("graph"), Durability::Device)?;
    assert_eq!(repo.head(MAIN)?, Some(first));
    let mut alternative = Session::new(Grid, &old, LIMITS)?;
    alternative.observe(&old, outputs)?;
    let west = commit(
        &store,
        &[first],
        &[Edit::ReplaceEdge(line(8, SOUTH, 0.95, FEEDS)?)],
    )?;
    repo.publish(MAIN, &west, &[])?;
    let west = west.admit(&mut store)?;
    let g = Graph::open(&store, west)?;
    let trace = alternative.revise(&g)?;
    show("west", &g, &alternative, &trace)?;
    let Merged::Clean(both) = merge(&store, west, second, 1 << 20)? else {
        return Err("unexpected conflict".into());
    };
    repo.publish(MAIN, &both, &[])?;
    let both = both.admit(&mut store)?;
    let g = Graph::open(&store, both)?;
    assert_eq!(g.parents()?, [west, second]);
    let trace = alternative.revise(&g)?;
    show("merge", &g, &alternative, &trace)?;
    let old = Graph::open(&store, first)?;
    let trace = alternative.revise(&old)?;
    show("restore", &old, &alternative, &trace)?;
    assert_eq!(repo.head(MAIN)?, Some(both));
    Ok(())
}
fn resume(dir: &Path, expected: u64) -> Outcome<()> {
    let mut repo = Repository::open(&dir.join("graph"), Durability::Device)?;
    let store = repo.load(Verify::Now)?;
    let new = Graph::open(&store, repo.head("upgrade")?.ok_or("missing upgrade")?)?;
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 20)?);
    let mut session = sessions
        .open(&repo, SESSION, Grid, &store, LIMITS)?
        .ok_or("nothing was saved")?;
    let trace = session.demand(&new, 1, [TOWN])?;
    show("resume", &new, &session, &trace)?;
    assert_eq!(
        (trace.ran(), session.value(1, TOWN).map(|v| v.to_bits())),
        (0, Some(expected))
    );
    session.change_options(|o| o.evaluation = Evaluation::Eager);
    let trace = session.intervene(&new, 0, SOUTH, Some(90.0))?;
    show("correct", &new, &session, &trace)?;
    let trace = session.intervene(&new, 0, SOUTH, None)?;
    show("undo", &new, &session, &trace)?;
    assert_eq!(session.value(1, TOWN).map(|v| v.to_bits()), Some(expected));
    Ok(())
}
fn main() {
    let args: Vec<_> = env::args_os().collect();
    if args.len() == 4 && args[1] == "--resume" {
        finish(resume(
            Path::new(&args[2]),
            args[3].to_str().unwrap().parse().unwrap(),
        ));
        return;
    }
    let dir = env::temp_dir().join(format!("knotrail-incremental-{}", process::id()));
    finish((|| {
        fs::create_dir(&dir)?;
        let outcome = run(&dir);
        fs::remove_dir_all(&dir)?;
        outcome
    })());
}
