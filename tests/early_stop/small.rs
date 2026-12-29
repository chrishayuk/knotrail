//! Small numbers that often stay the same, on graphs that are edited at random.
#![allow(dead_code)]
use super::random::Random;
use std::{panic::resume_unwind, sync::mpsc, thread, time::Duration};

use knotrail::{
    compute::{Call, Dependence, Operations, Options, Wait},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    pin, Id, Pin,
};

pub const NUMBER: &str = "number";
pub const DELAY: &str = "delay";
pub const HISTORY: &str = "history";
pub const READS: &str = "READS";
/// Read only if the plain inputs add up to an even number.
pub const OFFERS: &str = "OFFERS";
pub const GIVEN: &str = "Given";
pub const SUM: &str = "Sum";
/// Refuses some inputs.
pub const PICKY: &str = "Picky";
/// Whoever reads it depends on its history, whatever the use says.
pub const LOUD: &str = "Loud";
pub const GIVENS: u64 = 3;
pub const NODES: u64 = 14;
pub const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

pub struct Small;
pub fn number(node: &Occurrence<'_>) -> u64 {
    match node.record.get(NUMBER) {
        Some(Value::Uint(n)) => n,
        _ => 0,
    }
}
impl Operations for Small {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(ticks)) => ticks,
            _ => 0,
        }
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match edge.record.get(HISTORY) {
            _ if target.record.label == LOUD => Dependence::History,
            Some(Value::Bool(true)) => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == OFFERS
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, Id> {
        let sum: u64 = call.inputs.iter().filter_map(|i| i.value()).sum();
        let offers = call.inputs.iter().map(|i| i.edge);
        let offers = offers.filter(|e| self.is_candidate(e) && sum.is_multiple_of(2));
        Ok(offers.map(|e| e.id).collect())
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Self::Error> {
        let is_open = call.node.record.label == GIVEN && call.observed.is_none();
        Ok(is_open.then_some(Wait::Observation).into_iter().collect())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        let sum: u64 = call.inputs.iter().filter_map(|i| i.value()).sum();
        match call.node.record.label {
            GIVEN => Ok(*call.observed.unwrap()),
            PICKY if sum % 5 == 4 => Err(call.node.id),
            // Small, so that different inputs often give the same value.
            _ => Ok((sum + number(&call.node)) % 3),
        }
    }
}
pub fn put(id: Id, label: &str, n: u64) -> Edit {
    let body = Body::new(label, 1, &[(NUMBER, Value::Uint(n))]).unwrap();
    Edit::PutNode(id, body)
}
pub fn wire(label: &str, id: Id, target: Id, delay: u64, is_history: bool) -> EdgeDecl {
    let properties = [
        (DELAY, Value::Uint(delay)),
        (HISTORY, Value::Bool(is_history)),
    ];
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &properties).unwrap(),
    }
}
pub fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    commit(store, parents, edits).unwrap().admit(store).unwrap()
}
impl Random {
    pub fn below(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
}
/// One in so many.
pub struct Chances {
    /// Uses that depend on history.
    pub history: u64,
    /// Offers that an edit may point the wrong way, which can close a cycle.
    pub backward: u64,
}
/// Where an operation may read from. Ranks change, so edits turn uses around.
pub fn declare(
    random: &mut Random,
    graph: Option<&Graph<'_>>,
    ranks: &[u64],
    chances: &Chances,
    id: Id,
) -> Vec<Edit> {
    if id <= GIVENS {
        return vec![put(id, GIVEN, 0)];
    }
    let rank = |id: Id| ranks[id as usize];
    let label = match random.below(chances.history * 2) {
        0 => LOUD,
        _ => [SUM, SUM, SUM, PICKY][(random.below(10) / 3) as usize],
    };
    let mut row = vec![];
    for slot in 0..1 + random.below(3) {
        let delay = random.below(5) / 3;
        let target = 1 + random.below(NODES);
        let is_there = graph.is_none_or(|graph| graph.get(target).is_ok());
        let kind = [READS, READS, OFFERS][random.below(3) as usize];
        let is_backward = delay == 0 && rank(target) >= rank(id);
        let is_allowed = graph.is_some() && kind == OFFERS && random.below(chances.backward) == 0;
        if !is_there || is_backward && !is_allowed {
            continue;
        }
        let is_history = random.below(chances.history) == 0;
        row.push(wire(kind, id * 100 + slot, target, delay, is_history));
    }
    vec![put(id, label, random.below(3)), Edit::SetRow(id, row)]
}
pub fn is_read(graph: &Graph<'_>, id: Id) -> bool {
    let owners = (1..=NODES).filter(|owner| *owner != id && graph.get(*owner).is_ok());
    let mut rows = owners.map(|owner| graph.row(owner).unwrap());
    rows.any(|row| row.uses().iter().any(|edge| edge.target == id))
}
/// What makes a graph to begin with.
pub fn first_edits(random: &mut Random, ranks: &[u64], chances: &Chances) -> Vec<Edit> {
    let edits: Vec<Edit> = (1..=NODES)
        .flat_map(|id| declare(random, None, ranks, chances, id))
        .collect();
    // Uses may point ahead only with a delay, so all nodes come first.
    let (nodes, rows): (Vec<_>, Vec<_>) = edits
        .into_iter()
        .partition(|e| matches!(e, Edit::PutNode(..)));
    [nodes, rows].concat()
}
pub fn first(random: &mut Random, store: &mut Store<'_>, ranks: &[u64], chances: &Chances) -> Pin {
    build(store, &[], &first_edits(random, ranks, chances))
}
/// More than any history takes, also on a busy machine.
const PATIENCE: Duration = Duration::from_secs(120);
/// Run something beside the test, so that a call that never ends fails it.
pub fn in_time<T: Send + 'static>(name: String, run: impl FnOnce() -> T + Send + 'static) -> T {
    let (tell, hear) = mpsc::channel();
    let work = thread::spawn(move || _ = tell.send(run()));
    match hear.recv_timeout(PATIENCE) {
        Ok(done) => done,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("{name} does not end"),
        Err(mpsc::RecvTimeoutError::Disconnected) => resume_unwind(work.join().unwrap_err()),
    }
}
/// Remove an occurrence and every use of it.
pub fn without(graph: &Graph<'_>, id: Id) -> Vec<Edit> {
    let mut edits = vec![Edit::SetRow(id, vec![])];
    for owner in (1..=NODES).filter(|owner| *owner != id && graph.get(*owner).is_ok()) {
        let row = graph.row(owner).unwrap();
        let of_it = row.uses().iter().filter(|edge| edge.target == id);
        edits.extend(of_it.map(|edge| Edit::RemoveEdge(edge.id)));
    }
    edits.push(Edit::RemoveNode(id));
    edits
}
/// One of the edits 2 to 5.
pub fn edits(
    random: &mut Random,
    (store, tip): (&Store<'_>, Pin),
    ranks: &mut [u64],
    chances: &Chances,
    kind: u64,
) -> Vec<Edit> {
    let graph = Graph::open(store, tip).unwrap();
    let id = GIVENS + 1 + random.below(NODES - GIVENS);
    match kind {
        // Nothing else may still read it.
        2 if graph.get(id).is_ok() && !is_read(&graph, id) => {
            vec![Edit::SetRow(id, vec![]), Edit::RemoveNode(id)]
        }
        // Turn a pair around, if no use says otherwise.
        3 => {
            let other = GIVENS + 1 + random.below(NODES - GIVENS);
            ranks.swap(id as usize, other as usize);
            let clear = [id, other].into_iter().filter(|id| graph.get(*id).is_ok());
            let mut edits: Vec<_> = clear.map(|id| Edit::SetRow(id, vec![])).collect();
            // Uses of either by others may now point the wrong way.
            for owner in GIVENS + 1..=NODES {
                if owner != id && owner != other && graph.get(owner).is_ok() {
                    edits.push(Edit::SetRow(owner, vec![]));
                }
            }
            edits
        }
        _ => declare(random, Some(&graph), ranks, chances, id),
    }
}
