//! What a session needs to stop following a change early: an order in which
//! every operation comes after its undelayed inputs, and which provenance
//! something depends on.
use super::{
    meter::Meter,
    reach::Difference,
    rows::{Known, Rows, Said},
    Dependence, Operations, Refusal,
};
use crate::{
    ordered2::{Graph, Lookups, Maps, Outgoing},
    Error, Id,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Where an order is kept.
pub(super) trait Heights {
    fn height(&self, id: Id) -> Result<Option<u64>, Error>;
    /// Whether something may depend on the provenance of an occurrence.
    fn is_heard(&self, id: Id) -> Result<bool, Error>;
    /// No height was ever above this.
    fn highest(&self) -> u64;
    fn count(&self) -> Result<u64, Error>;
}
impl Heights for Order {
    fn height(&self, id: Id) -> Result<Option<u64>, Error> {
        Ok(self.heights.get(&id).copied())
    }
    fn is_heard(&self, id: Id) -> Result<bool, Error> {
        Ok(self.heard.contains(&id))
    }
    fn highest(&self) -> u64 {
        self.highest
    }
    fn count(&self) -> Result<u64, Error> {
        Ok(self.heights.len() as u64)
    }
}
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
        order.heard = heard_from(&order, ops, meter, &lookups, told)?;
        Ok(Some(order))
    }
    /// Every occurrence with its height and whether it is heard, by ID.
    pub fn iter(&self) -> impl Iterator<Item = (Id, u64, bool)> + '_ {
        let heights = self.heights.iter();
        heights.map(|(id, height)| (*id, *height, self.heard.contains(id)))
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
}
/// These and all that they rest on, except what is known to be heard.
fn heard_from<O: Operations>(
    kept: &impl Heights,
    ops: &O,
    meter: &Meter,
    graph: &Lookups<'_>,
    mut todo: Vec<Id>,
) -> Result<BTreeSet<Id>, Refusal<O::Error>> {
    let mut heard = BTreeSet::new();
    while let Some(id) = todo.pop() {
        if !kept.is_heard(id)? && heard.insert(id) {
            let uses = uses(ops, meter, graph, id)?;
            todo.extend(uses.iter().map(|u| u.target));
        }
    }
    Ok(heard)
}
/// What has to change to follow an edited graph, or None if it has no such
/// order any more. Heights only rise and what is heard stays so, which can
/// be more than needed, so this looks no further than it has to.
pub(super) fn follow<O: Operations>(
    kept: &impl Heights,
    ops: &O,
    meter: &Meter,
    before: &Graph<'_>,
    graph: &Graph<'_>,
    difference: &Difference,
    rows: &Rows,
) -> Result<Option<Plan>, Refusal<O::Error>> {
    let lookups = Lookups::new(*graph);
    let mut plan = BTreeMap::new();
    for id in &difference.changed {
        if kept.height(*id)?.is_none() {
            plan.insert(*id, 0);
        }
    }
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
        let row = match kept_row(rows, graph, *id) {
            Some(uses) => uses.collect(),
            None => lookups.complete_row(*id)?.into_uses(),
        };
        meter.read(row.len())?;
        for edge in &row {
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
        let uses = uses_in(rows, ops, meter, &lookups, *id)?;
        let is_heard = kept.is_heard(*id)?;
        let uses = uses.iter().filter(|u| u.is_told || is_heard);
        told.extend(uses.map(|u| u.target));
    }
    let heard = heard_from(kept, ops, meter, &lookups, told)?;
    // No path is longer than the number of occurrences, so only a cycle
    // can lift anything above this.
    let count = kept.count()?.saturating_add(plan.len() as u64);
    let most = kept.highest().saturating_add(count);
    while let Some(id) = todo.pop_front() {
        let height = |id: Id| match plan.get(&id) {
            Some(height) => Ok(*height),
            None => Ok::<_, Error>(kept.height(id)?.unwrap_or(0)),
        };
        let mut least = 0;
        for input in undelayed(&uses_in(rows, ops, meter, &lookups, id)?) {
            least = least.max(height(input)? + 1);
        }
        if least <= height(id)? {
            continue;
        }
        if least > most {
            return Ok(None);
        }
        let readers = lookups.consumers(id)?;
        meter.read(readers.len())?;
        for reader in readers {
            if height(reader.owner)? <= least {
                todo.push_back(reader.owner);
            }
        }
        plan.insert(id, least);
    }
    Ok(Some(Plan {
        heights: plan,
        heard,
        told: told_otherwise,
    }))
}
/// The uses of an occurrence, if they were kept.
fn kept_row<'r>(
    rows: &'r Rows,
    graph: &Graph<'_>,
    id: Id,
) -> Option<impl Iterator<Item = Outgoing<'r>>> {
    rows.get(graph.commit(), id)?.uses()
}
/// The same as [`uses`], and charged like it, from what was kept.
fn uses_in<O: Operations>(
    rows: &Rows,
    ops: &O,
    meter: &Meter,
    graph: &Lookups<'_>,
    id: Id,
) -> Result<Vec<Use>, Refusal<O::Error>> {
    let row = rows.get(graph.graph().commit(), id);
    let Some(told) = row.and_then(Known::told) else {
        return uses(ops, meter, graph, id);
    };
    meter.read(told.len())?;
    let read = |(target, said): (Id, Said)| Use {
        target,
        is_undelayed: said.delay == 0,
        is_told: said.dependence == Dependence::History,
    };
    Ok(told.map(read).collect())
}
fn above(inputs: &[Id], height: impl Fn(Id) -> u64) -> u64 {
    let heights = inputs.iter().map(|input| height(*input) + 1);
    heights.max().unwrap_or(0)
}
pub(super) struct Use {
    pub target: Id,
    pub is_undelayed: bool,
    /// Whether it depends on history.
    pub is_told: bool,
}
fn undelayed(uses: &[Use]) -> Vec<Id> {
    let undelayed = uses.iter().filter(|u| u.is_undelayed);
    undelayed.map(|u| u.target).collect()
}
pub(super) fn uses<O: Operations>(
    ops: &O,
    meter: &Meter,
    graph: &Lookups<'_>,
    id: Id,
) -> Result<Vec<Use>, Refusal<O::Error>> {
    let row = graph.complete_row(id)?;
    meter.read(row.uses().len())?;
    let read = |edge| {
        let edge: &Outgoing<'_> = edge;
        Ok(Use {
            target: edge.target,
            is_undelayed: ops.delay(edge) == 0,
            is_told: ops.dependence(edge, &graph.node(edge.target)?) == Dependence::History,
        })
    };
    row.uses().iter().map(read).collect()
}
