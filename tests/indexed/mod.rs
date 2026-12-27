//! Random graphs whose operations read earlier ticks, have topics and watch
//! others, and a count of how often they were asked for that.
#![allow(dead_code)]
#[path = "../random/congruential.rs"]
mod random;

use knotrail::{
    compute::{Call, Dependence, Evolve, Operations, Options, Topic},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Record, Store, Value},
    pin, Id, Pin,
};
pub use random::Random;
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

pub const NODES: u64 = 60;
/// Those from here on belong to movers.
pub const MOVED: Id = 1000;
pub const TOPICS: u64 = 5;
pub const VERSION: Pin = [7; 32];
const PLAIN: &str = "Plain";
const MOVER: &str = "Mover";
const DELAY: &str = "delay";
const VALUE_ONLY: &str = "value";
const HAS: [&str; 2] = ["has", "has_too"];
const WATCHES: &str = "watches";

/// What a consumer changed without a new version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slip {
    Delay,
    Topics,
    Watches,
    Editors,
}
#[derive(Clone, Default)]
pub struct Desk {
    /// How many occurrences were asked for their topics.
    pub asked: Arc<AtomicU64>,
    /// How many were asked whether they edit.
    pub asked_editors: Arc<AtomicU64>,
    pub slip: Option<Slip>,
    pub is_new: bool,
}
impl Desk {
    pub fn asked(&self) -> u64 {
        self.asked.load(Relaxed)
    }
}
pub fn number(record: &Record<'_>, name: &str) -> u64 {
    match record.get(name) {
        Some(Value::Uint(n)) => n,
        _ => 0,
    }
}
pub fn topic(n: u64) -> Topic {
    Topic::new("indexed", &n.to_le_bytes())
}
fn named(record: &Record<'_>, name: &str) -> Option<Topic> {
    number(record, name).checked_sub(1).map(topic)
}
impl Operations for Desk {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        match self.is_new {
            true => [8; 32],
            false => VERSION,
        }
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        let delay = number(&edge.record, DELAY);
        delay + u64::from(self.slip == Some(Slip::Delay) && delay > 0)
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match number(&edge.record, VALUE_ONLY) {
            0 => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn topics(&self, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Vec<Topic> {
        self.asked.fetch_add(1, Relaxed);
        if self.slip == Some(Slip::Topics) {
            return vec![];
        }
        // One of them follows from the row and not from the declaration.
        let long = (uses.len() > 2).then(|| topic(0));
        let own = HAS.iter().filter_map(|name| named(&node.record, name));
        own.chain(long).collect()
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        let watched = named(&node.record, WATCHES);
        let is_kept = self.slip != Some(Slip::Watches);
        watched.filter(|_| is_kept).into_iter().collect()
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let mut sum = call.observed.copied().unwrap_or(1) + call.node.id;
        for input in call.inputs {
            sum = sum
                .wrapping_mul(31)
                .wrapping_add(*input.value().unwrap_or(&5));
        }
        for watched in self.watches(&call.node) {
            for node in call.found(&watched).unwrap() {
                sum = sum.wrapping_mul(37).wrapping_add(node.id);
            }
        }
        // Few values, so that many changes end somewhere.
        Ok(sum % 11)
    }
}
impl Evolve for Desk {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.asked_editors.fetch_add(1, Relaxed);
        (node.record.label == MOVER) != (self.slip == Some(Slip::Editors))
    }
    fn edits(&self, node: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        let has = (HAS[0], Value::Uint(value % (TOPICS + 1)));
        let body = Body::new(PLAIN, 1, &[has]).unwrap();
        let moved = MOVED + node.id;
        let row = vec![wire(moved * 10, node.id, value % 3, false)];
        vec![Edit::PutNode(moved, body), Edit::SetRow(moved, row)]
    }
}
pub fn wire(id: Id, target: Id, delay: u64, value_only: bool) -> EdgeDecl {
    let properties = [
        (DELAY, Value::Uint(delay)),
        (VALUE_ONLY, Value::Uint(value_only.into())),
    ];
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new("READS", 1, &properties).unwrap(),
    }
}
pub fn put(id: Id, has: [u64; 2], watches: u64, is_mover: bool) -> Edit {
    let properties = [
        (HAS[0], Value::Uint(has[0])),
        (HAS[1], Value::Uint(has[1])),
        (WATCHES, Value::Uint(watches)),
    ];
    let label = if is_mover { MOVER } else { PLAIN };
    Edit::PutNode(id, Body::new(label, 1, &properties).unwrap())
}
pub fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    commit(store, parents, edits).unwrap().admit(store).unwrap()
}
/// A new declaration, which often declares nothing.
fn declaration(random: &mut Random, id: Id) -> Edit {
    let mut rarely = |n| random.draw().checked_rem(n).filter(|x| *x <= TOPICS);
    let mut some = || rarely(4 * TOPICS).unwrap_or(0);
    let (has, watches) = ([some(), some()], some());
    put(id, has, watches, random.draw().is_multiple_of(10))
}
/// Undelayed uses read lower IDs, so there is no cycle.
fn row(random: &mut Random, id: Id, targets: &[Id]) -> Edit {
    let uses = random.draw() % 4;
    let row = (0..uses).filter_map(|slot| {
        let target = targets[random.draw() as usize % targets.len()];
        let delay = (random.draw() % 12).saturating_sub(8);
        let is_ordered = delay > 0 || target < id;
        is_ordered.then(|| {
            wire(
                id * 10 + slot,
                target,
                delay,
                random.draw().is_multiple_of(3),
            )
        })
    });
    Edit::SetRow(id, row.collect())
}
/// The same graph without its order, which can then have cycles.
pub fn any_row(random: &mut Random, id: Id) -> Edit {
    let target = random.draw() % NODES + 1;
    Edit::SetRow(id, vec![wire(id * 10, target, 0, false)])
}
pub fn first(random: &mut Random) -> Vec<Edit> {
    let ids: Vec<Id> = (1..=NODES).collect();
    let mut edits: Vec<Edit> = ids.iter().map(|id| declaration(random, *id)).collect();
    edits.extend(ids.iter().map(|id| row(random, *id, &ids)));
    edits
}
/// A few edits of any kind.
pub fn edits(random: &mut Random, graph: &Graph<'_>, keep: &BTreeSet<Id>) -> Vec<Edit> {
    let nodes = graph.nodes().unwrap();
    let mut ids: Vec<Id> = nodes.iter().map(|node| node.id).collect();
    ids.retain(|id| *id < MOVED);
    let mut edits = vec![];
    for _ in 0..random.draw() % 4 + 1 {
        let id = ids[random.draw() as usize % ids.len()];
        match random.draw() % 6 {
            0 | 1 => edits.push(declaration(random, id)),
            2 | 3 => edits.push(row(random, id, &ids)),
            4 => {
                let new = random.draw() % (2 * NODES) + 1;
                edits.push(declaration(random, new));
                if !ids.contains(&new) {
                    ids.push(new);
                }
            }
            // Only one that nobody reads, and nothing else with it.
            _ if edits.is_empty()
                && !keep.contains(&id)
                && graph.incoming(id).unwrap().is_empty() =>
            {
                return vec![Edit::SetRow(id, vec![]), Edit::RemoveNode(id)];
            }
            _ => {}
        }
    }
    edits
}
pub const LIMITS: Options = Options {
    remembered: 1 << 10,
    ..Options::DEFAULT
};
