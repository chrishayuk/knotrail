//! The operations of a graph that learns, as the engine is given them.
use crate::{
    lessons::{edits, Lessons},
    ops::Ops,
};
use knotrail::{
    compute::{Call, Dependence, Evolve, Operations, Wait},
    ordered2::{Edit, Occurrence, Outgoing},
    snapshot::{Error, Id, Pin},
};
use std::collections::BTreeMap;

/// The operations of the histories, some of which also edit the graph.
pub struct Learner {
    ops: Ops,
    edits: BTreeMap<Id, Vec<Vec<Edit>>>,
}
impl Learner {
    pub fn new(lessons: &Lessons) -> Result<Self, Error> {
        Ok(Self {
            ops: Ops { all_history: false },
            edits: edits(lessons)?,
        })
    }
}
impl Operations for Learner {
    type Value = u64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        self.ops.version()
    }
    fn identity(&self, value: &u64) -> Pin {
        self.ops.identity(value)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.ops.delay(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        self.ops.dependence(edge, target)
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.ops.accepts_pending(edge)
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, &'static str> {
        self.ops.waits(call)
    }
    fn cost(&self, call: &Call<'_, u64>) -> u64 {
        self.ops.cost(call)
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, &'static str> {
        self.ops.run(call)
    }
}
impl Evolve for Learner {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.edits.contains_key(&node.id)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        let by_value = self.edits.get(&node.id).map_or(&[][..], |all| all);
        match by_value.len() as u64 {
            0 => vec![],
            count => by_value[(*value % count) as usize].clone(),
        }
    }
}
