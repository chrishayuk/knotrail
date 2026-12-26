//! What a session needs to stop following a change early: an order in which
//! every operation comes after its undelayed inputs, and which provenance
//! something depends on.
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
    /// At least all occurrences whose provenance can reach a use that depends
    /// on history. So whatever these read is in here too.
    heard: BTreeSet<Id>,
}
/// What an edit changes in an order.
#[derive(Default)]
pub(super) struct Plan {
    pub heights: BTreeMap<Id, u64>,
    /// Whose provenance is needed from now on.
    pub heard: BTreeSet<Id>,
    /// Who depends on something else than before because a target declares
    /// something else. Their own rows can be unchanged.
    pub told: BTreeSet<Id>,
}
impl Order {
    /// None if undelayed uses form a cycle.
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
        let mut told = vec![];
        for root in roots {
            if order.heights.contains_key(&root) {
                continue;
            }
            let mut inputs_of = |id| {
                let uses = uses(ops, meter, &lookups, id)?;
                told.extend(uses.iter().filter(|u| u.is_told).map(|u| u.target));
                Ok::<_, Refusal<O::Error>>(undelayed(&uses))
            };
            // Inputs come first. The path down to them is on the stack.
            let mut path = vec![(root, inputs_of(root)?, 0)];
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
                    path.push((input, inputs_of(input)?, 0));
                    continue;
                }
                let (id, height) = (*id, above(inputs, |input| order.height(input)));
                order.set(id, Some(height));
                on_path.remove(&id);
                path.pop();
            }
        }
        order.heard = order.heard_from(ops, meter, &lookups, told)?;
        Ok(Some(order))
    }
    /// Whether something may depend on the provenance of an occurrence.
    pub fn is_heard(&self, id: Id) -> bool {
        self.heard.contains(&id)
    }
    /// Returns whether it was heard before.
    pub fn set_heard(&mut self, id: Id, is_heard: bool) -> bool {
        match is_heard {
            true => !self.heard.insert(id),
            false => self.heard.remove(&id),
        }
    }
    /// These and all that they rest on, except what is known to be heard.
    fn heard_from<O: Operations>(
        &self,
        ops: &O,
        meter: &Meter,
        graph: &Lookups<'_>,
        mut todo: Vec<Id>,
    ) -> Result<BTreeSet<Id>, Refusal<O::Error>> {
        let mut heard = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !self.is_heard(id) && heard.insert(id) {
                let uses = uses(ops, meter, graph, id)?;
                todo.extend(uses.iter().map(|u| u.target));
            }
        }
        Ok(heard)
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
    /// What has to change to follow an edited graph, or None if it has no such
    /// order any more. Heights only rise and what is heard stays so, which can
    /// be more than needed, so this looks no further than it has to.
    pub fn follow<O: Operations>(
        &self,
        ops: &O,
        meter: &Meter,
        before: &Graph<'_>,
        graph: &Graph<'_>,
        difference: &Difference,
    ) -> Result<Option<Plan>, Refusal<O::Error>> {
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
        let mut readers = BTreeSet::new();
        for id in difference.rewritten.difference(&difference.removed) {
            let uses = lookups.consumers(*id)?;
            meter.read(uses.len())?;
            readers.extend(uses.iter().map(|each| each.owner));
        }
        let mut told_otherwise = BTreeSet::new();
        for id in readers.difference(&difference.changed) {
            let row = lookups.complete_row(*id)?;
            meter.read(row.uses().len())?;
            for edge in row.uses() {
                if difference.rewritten.contains(&edge.target) {
                    // This row is the same as before, so its targets were there.
                    let old = ops.dependence(edge, &before.get(edge.target)?);
                    if old != ops.dependence(edge, &lookups.node(edge.target)?) {
                        told_otherwise.insert(*id);
                    }
                }
            }
        }
        todo.extend(readers);
        let mut told = vec![];
        for id in &todo {
            let uses = uses(ops, meter, &lookups, *id)?;
            let is_heard = self.is_heard(*id);
            let uses = uses.iter().filter(|u| u.is_told || is_heard);
            told.extend(uses.map(|u| u.target));
        }
        let heard = self.heard_from(ops, meter, &lookups, told)?;
        // No path is longer than the number of occurrences, so only a cycle
        // can lift anything above this.
        let most = self.highest + (self.heights.len() + plan.len()) as u64;
        while let Some(id) = todo.pop_front() {
            let height = |id: Id| plan.get(&id).copied().unwrap_or_else(|| self.height(id));
            let least = above(&undelayed(&uses(ops, meter, &lookups, id)?), height);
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
        Ok(Some(Plan {
            heights: plan,
            heard,
            told: told_otherwise,
        }))
    }
}
fn above(inputs: &[Id], height: impl Fn(Id) -> u64) -> u64 {
    let heights = inputs.iter().map(|input| height(*input) + 1);
    heights.max().unwrap_or(0)
}
struct Use {
    target: Id,
    is_undelayed: bool,
    /// Whether it depends on history.
    is_told: bool,
}
fn undelayed(uses: &[Use]) -> Vec<Id> {
    let undelayed = uses.iter().filter(|u| u.is_undelayed);
    undelayed.map(|u| u.target).collect()
}
fn uses<O: Operations>(
    ops: &O,
    meter: &Meter,
    graph: &Lookups<'_>,
    id: Id,
) -> Result<Vec<Use>, Refusal<O::Error>> {
    let row = graph.complete_row(id)?;
    meter.read(row.uses().len())?;
    let read = |edge| {
        let edge: &crate::ordered2::Outgoing<'_> = edge;
        Ok(Use {
            target: edge.target,
            is_undelayed: ops.delay(edge) == 0,
            is_told: ops.dependence(edge, &graph.node(edge.target)?) == Dependence::History,
        })
    };
    row.uses().iter().map(read).collect()
}
