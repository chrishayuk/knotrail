//! How far is the next clinic? The roads form a loop, so the distances settle
//! step by step. Before the first clinic opens, every town waits for something
//! that is nowhere in the graph.
//!
//! cargo run --example clinics --features compute
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Dependence, Operations, Options, Session, Wait},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    snapshot::{pin, Error as GraphError, Id, Pin},
};
use support::{finish, Outcome};

/// Lists all clinics. Whoever opens one adds it here in the same commit, so an
/// operation that needs any clinic reads this one place.
const REGISTER: &str = "Register";
const CLINIC: &str = "Clinic";
const TOWN: &str = "Town";
const LISTS: &str = "LISTS";
const ASKS: &str = "ASKS";
/// What the town at the other end knew one step ago.
const ROAD: &str = "ROAD";
const IN: &str = "in";

const CLINICS: Id = 100;
const NAMES: [&str; 6] = ["Ashby", "Brook", "Corley", "Denham", "Elton", "Farley"];
/// Kilometres from each town to the next, around the loop.
const ROADS: [u64; 6] = [4, 7, 3, 9, 5, 6];
const LIMITS: Options = Options {
    operations: 10_000,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

#[derive(Debug, PartialEq)]
enum Answer {
    Clinic(Id),
    Towns(Vec<Id>),
    /// Kilometres, if a clinic is known to be within reach.
    Distance(Option<u64>),
}
struct Region;
impl Region {
    fn distance(call: &Call<'_, Answer>) -> Option<u64> {
        let through = call.inputs.iter().filter_map(|input| match input.value()? {
            Answer::Towns(towns) => towns.contains(&call.node.id).then_some(0),
            Answer::Distance(far) => Some((*far)? + input.edge.weight as u64),
            Answer::Clinic(_) => None,
        });
        through.min()
    }
}
impl Operations for Region {
    type Value = Answer;
    type Error = &'static str;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, answer: &Answer) -> Pin {
        pin(format!("{answer:?}").as_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == ROAD).into()
    }
    /// With this, a town whose neighbours say the same as before does not run
    /// again. With history, every town would run at every step.
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn waits(&self, call: &Call<'_, Answer>) -> Result<Vec<Wait>, Self::Error> {
        let is_empty = call.node.record.label == REGISTER && call.inputs.is_empty();
        Ok(is_empty.then_some(Wait::Declaration).into_iter().collect())
    }
    fn run(&self, call: Call<'_, Answer>) -> Result<Answer, &'static str> {
        match call.node.record.label {
            CLINIC => match call.node.record.get(IN) {
                Some(Value::Uint(town)) => Ok(Answer::Clinic(town)),
                _ => Err("a clinic is in a town"),
            },
            REGISTER => {
                let town = |input: &Answer| match input {
                    Answer::Clinic(town) => Some(*town),
                    _ => None,
                };
                let inputs = call.inputs.iter().filter_map(|i| i.value());
                Ok(Answer::Towns(inputs.filter_map(town).collect()))
            }
            _ => Ok(Answer::Distance(Self::distance(&call))),
        }
    }
}
fn edge(id: Id, target: Id, role: &str, weight: u64) -> Result<EdgeDecl, GraphError> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: weight as f64,
        body: Body::new(role, 1, &[])?,
    })
}
/// Towns count from one. No clinic is declared yet.
fn map() -> Result<Vec<Edit>, GraphError> {
    let towns = 1..=NAMES.len() as Id;
    let mut edits = vec![Edit::PutNode(CLINICS, Body::new(REGISTER, 1, &[])?)];
    for id in towns.clone() {
        edits.push(Edit::PutNode(id, Body::new(TOWN, 1, &[])?));
    }
    for id in towns.clone() {
        let before = if id == 1 { *towns.end() } else { id - 1 };
        let after = id % towns.end() + 1;
        let row = vec![
            edge(id * 10, CLINICS, ASKS, 0)?,
            edge(id * 10 + 1, before, ROAD, ROADS[before as usize - 1])?,
            edge(id * 10 + 2, after, ROAD, ROADS[id as usize - 1])?,
        ];
        edits.push(Edit::SetRow(id, row));
    }
    Ok(edits)
}
/// Both edits belong in one commit. The register is wrong without the second.
fn open(clinic: Id, town: Id) -> Result<[Edit; 2], GraphError> {
    let body = Body::new(CLINIC, 1, &[(IN, Value::Uint(town))])?;
    let listed = edge(clinic * 10, clinic, LISTS, 1)?;
    Ok([
        Edit::PutNode(clinic, body),
        Edit::InsertEdge(CLINICS, 0, listed),
    ])
}
/// Go on until a step repeats the one before. Roads look one step back, so every
/// later step would be the same. That nothing had to run would not prove it: a
/// loop that swings between two states finds both of them remembered.
fn rest(session: &mut Session<Region>, graph: &Graph<'_>) -> Outcome<u64> {
    let ids: Vec<Id> = graph.nodes()?.iter().map(|node| node.id).collect();
    loop {
        session.observe(graph, [])?;
        let last = session.ticks() - 1;
        let is_same = |id: &Id| session.value(last, *id) == session.value(last - 1, *id);
        if ids.iter().all(is_same) {
            return Ok(last);
        }
    }
}
fn show(session: &Session<Region>, tick: u64) -> Vec<Option<u64>> {
    let distance = |id| match session.value(tick, id) {
        Some(Answer::Distance(far)) => *far,
        _ => None,
    };
    let all: Vec<_> = (1..=NAMES.len() as Id).map(distance).collect();
    for (name, far) in NAMES.iter().zip(&all) {
        match far {
            Some(far) => println!("  {name:<8}{far:>3} km"),
            None => println!("  {name:<8} waits"),
        }
    }
    all
}
fn demo() -> Outcome<()> {
    let mut store = Store::new();
    let none = commit(&store, &[], &map()?)?.admit(&mut store)?;
    let one = commit(&store, &[none], &open(101, 1)?)?.admit(&mut store)?;
    let two = commit(&store, &[one], &open(102, 4)?)?.admit(&mut store)?;
    let closes = [Edit::RemoveEdge(1010), Edit::RemoveNode(101)];
    let moved = commit(&store, &[two], &closes)?.admit(&mut store)?;
    let at = |commit| Graph::open(&store, commit);
    let [none, one, two, moved] = [at(none)?, at(one)?, at(two)?, at(moved)?];

    let mut session = Session::new(Region, &none, LIMITS)?;
    session.observe(&none, [])?;
    println!("No clinic");
    show(&session, 0);
    // A town waits for the register, and that waits for an edit.
    let blockers = session.blockers(&none, 0, 1)?;
    assert_eq!(blockers.into_iter().collect::<Vec<_>>(), [(0, CLINICS)]);

    for (what, graph, expected) in [
        ("A clinic opens in Ashby", &one, [0, 4, 11, 14, 11, 6]),
        ("Another opens in Denham", &two, [0, 4, 3, 0, 9, 6]),
        ("The one in Ashby closes", &moved, [14, 10, 3, 0, 9, 14]),
    ] {
        // Earlier steps are taken again as well, so no town can go on using a
        // distance to a clinic that has gone.
        session.revise(graph)?;
        let last = rest(&mut session, graph)?;
        println!("{what}. At rest after step {last}");
        assert_eq!(show(&session, last), expected.map(Some));
    }
    Ok(())
}
fn main() {
    finish(demo());
}
