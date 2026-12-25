//! Which operations a change can reach, and an order that respects them.
use super::{Operations, Refusal};
use crate::{
    ordered2::Graph,
    snapshot::{Error, Id},
};
use std::collections::{BTreeMap, BTreeSet};

/// Operations grouped so that each group needs only earlier groups within a
/// tick. Members of one group can run at the same time.
pub(super) struct Plan {
    pub levels: Vec<Vec<Id>>,
}
impl Plan {
    /// Everything downstream of the seeds, over current and delayed uses.
    pub fn downstream<O: Operations>(
        ops: &O,
        graph: &Graph<'_>,
        seeds: BTreeSet<Id>,
    ) -> Result<Self, Refusal<O::Error>> {
        let mut reached = seeds;
        let mut todo: Vec<Id> = reached.iter().copied().collect();
        while let Some(id) = todo.pop() {
            for reader in graph.incoming(id)? {
                if reached.insert(reader.owner) {
                    todo.push(reader.owner);
                }
            }
        }
        Self::ordered(ops, graph, &reached)
    }
    /// Order a set by its undelayed uses. A cycle among them has no meaning.
    fn ordered<O: Operations>(
        ops: &O,
        graph: &Graph<'_>,
        members: &BTreeSet<Id>,
    ) -> Result<Self, Refusal<O::Error>> {
        let mut waiting: BTreeMap<Id, usize> = BTreeMap::new();
        let mut readers: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for &id in members {
            let row = graph.row(id)?;
            let current = row.uses().iter().filter(|u| ops.delay(u) == 0);
            let inside: Vec<Id> = current
                .map(|u| u.target)
                .filter(|t| members.contains(t))
                .collect();
            waiting.insert(id, inside.len());
            for target in inside {
                readers.entry(target).or_default().push(id);
            }
        }
        let mut levels = vec![];
        let mut ready: Vec<Id> = waiting
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(id, _)| *id)
            .collect();
        let mut placed = 0;
        while !ready.is_empty() {
            placed += ready.len();
            let mut next = vec![];
            for id in &ready {
                for reader in readers.remove(id).unwrap_or_default() {
                    let left = waiting.get_mut(&reader).ok_or(Error::Invalid)?;
                    *left -= 1;
                    if *left == 0 {
                        next.push(reader);
                    }
                }
            }
            next.sort_unstable();
            levels.push(std::mem::replace(&mut ready, next));
        }
        match placed == members.len() {
            true => Ok(Self { levels }),
            false => Err(Refusal::Cycle),
        }
    }
}
