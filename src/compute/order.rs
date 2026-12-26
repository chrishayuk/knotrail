//! An order in which every operation comes after its undelayed inputs, for
//! sessions in which all uses depend on values alone.
use super::{meter::Meter, reach::Difference, Dependence, Operations, Refusal};
use crate::{
    ordered2::{Graph, Lookups, Maps},
    snapshot::Id,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// A height for every occurrence, above those of all its undelayed inputs.
/// Candidate uses count, whether or not they are selected.
#[derive(Default)]
pub(super) struct Order {
    heights: BTreeMap<Id, u64>,
    /// No height was ever above this.
    highest: u64,
}
impl Order {
    /// None if a use depends on history or undelayed uses form a cycle.
    pub fn of<O: Operations>(
        ops: &O,
        meter: &Meter,
        graph: &Graph<'_>,
    ) -> Result<Option<Self>, Refusal<O::Error>> {
        let lookups = Lookups::new(*graph);
        let mut order = Self::default();
        let mut roots = vec![];
        graph.visit_nodes(|node| {
            meter.proceed()?;
            roots.push(node.id);
            Ok::<_, Refusal<O::Error>>(())
        })?;
        for root in roots {
            if order.heights.contains_key(&root) {
                continue;
            }
            let Some(inputs) = undelayed(ops, meter, &lookups, root)? else {
                return Ok(None);
            };
            // Inputs come first. The path down to them is on the stack.
            let mut path = vec![(root, inputs, 0)];
            let mut on_path = BTreeSet::from([root]);
            while let Some((id, inputs, next)) = path.last_mut() {
                if let Some(input) = inputs.get(*next).copied() {
                    *next += 1;
                    if order.heights.contains_key(&input) {
                        continue;
                    }
                    if !on_path.insert(input) {
                        return Ok(None);
                    }
                    let Some(inputs) = undelayed(ops, meter, &lookups, input)? else {
                        return Ok(None);
                    };
                    path.push((input, inputs, 0));
                    continue;
                }
                let (id, height) = (*id, above(inputs, |input| order.height(input)));
                order.set(id, Some(height));
                on_path.remove(&id);
                path.pop();
            }
        }
        Ok(Some(order))
    }
    pub fn height(&self, id: Id) -> u64 {
        self.heights.get(&id).copied().unwrap_or(0)
    }
    /// Returns the height before.
    pub fn set(&mut self, id: Id, height: Option<u64>) -> Option<u64> {
        self.highest = self.highest.max(height.unwrap_or(0));
        match height {
            Some(height) => self.heights.insert(id, height),
            None => self.heights.remove(&id),
        }
    }
    /// The heights that have to change to follow an edited graph, or None if
    /// it has no such order any more. Heights only rise, so this looks no
    /// further than it has to.
    pub fn follow<O: Operations>(
        &self,
        ops: &O,
        meter: &Meter,
        graph: &Graph<'_>,
        difference: &Difference,
    ) -> Result<Option<BTreeMap<Id, u64>>, Refusal<O::Error>> {
        let lookups = Lookups::new(*graph);
        let is_new = |id: &&Id| !self.heights.contains_key(id);
        let mut plan: BTreeMap<Id, u64> = difference
            .changed
            .iter()
            .filter(is_new)
            .map(|id| (*id, 0))
            .collect();
        let mut todo: VecDeque<Id> = difference.changed.iter().copied().collect();
        // What a use depends on may follow from the declaration of its target.
        for id in difference.rewritten.difference(&difference.removed) {
            let readers = lookups.consumers(*id)?;
            meter.read(readers.len())?;
            todo.extend(readers.iter().map(|reader| reader.owner));
        }
        // No path is longer than the number of occurrences, so only a cycle
        // can lift anything above this.
        let most = self.highest + (self.heights.len() + plan.len()) as u64;
        while let Some(id) = todo.pop_front() {
            let height = |id: Id| plan.get(&id).copied().unwrap_or_else(|| self.height(id));
            let Some(inputs) = undelayed(ops, meter, &lookups, id)? else {
                return Ok(None);
            };
            let least = above(&inputs, height);
            if least <= height(id) {
                continue;
            }
            if least > most {
                return Ok(None);
            }
            let readers = lookups.consumers(id)?;
            meter.read(readers.len())?;
            let owners = readers.iter().map(|reader| reader.owner);
            todo.extend(owners.filter(|owner| height(*owner) <= least));
            plan.insert(id, least);
        }
        Ok(Some(plan))
    }
}
fn above(inputs: &[Id], height: impl Fn(Id) -> u64) -> u64 {
    let heights = inputs.iter().map(|input| height(*input) + 1);
    heights.max().unwrap_or(0)
}
/// Targets that an occurrence reads at the same tick, or None if any of its
/// uses depends on history.
fn undelayed<O: Operations>(
    ops: &O,
    meter: &Meter,
    graph: &Lookups<'_>,
    id: Id,
) -> Result<Option<Vec<Id>>, Refusal<O::Error>> {
    let row = graph.complete_row(id)?;
    meter.read(row.uses().len())?;
    let mut inputs = vec![];
    for edge in row.uses() {
        if ops.dependence(edge, &graph.node(edge.target)?) != Dependence::Value {
            return Ok(None);
        }
        if ops.delay(edge) == 0 {
            inputs.push(edge.target);
        }
    }
    Ok(Some(inputs))
}
