//! Which operations can propose edits.
use super::{meter::Meter, reach::between, Evolve, Refusal};
use crate::{
    ordered2::{Graph, Store},
    Error, Id, Pin,
};
use std::collections::{BTreeSet, HashSet};

/// The editors of one graph. Moving to a new graph costs time for what
/// differs, and going back to one seen before for each known editor.
pub(super) struct Editors {
    graph: Pin,
    now: BTreeSet<Id>,
    /// Every occurrence that was an editor in any graph seen so far.
    ever: BTreeSet<Id>,
    seen: HashSet<Pin>,
}
impl Editors {
    pub fn of<O: Evolve>(ops: &O, graph: &Graph<'_>) -> Result<Self, Error> {
        let mut now = BTreeSet::new();
        graph.visit_nodes(|node| {
            if ops.is_editor(&node) {
                now.insert(node.id);
            }
            Ok::<_, Error>(())
        })?;
        Ok(Self::given(graph, now))
    }
    /// All editors of this graph, from whoever knows them.
    pub fn given(graph: &Graph<'_>, now: impl IntoIterator<Item = Id>) -> Self {
        let now: BTreeSet<Id> = now.into_iter().collect();
        Self {
            graph: graph.commit(),
            ever: now.clone(),
            now,
            seen: HashSet::from([graph.commit()]),
        }
    }
    pub fn now(&self) -> &BTreeSet<Id> {
        &self.now
    }
    pub fn ever(&self) -> &BTreeSet<Id> {
        &self.ever
    }
    pub fn follow<O: Evolve>(
        &mut self,
        ops: &O,
        meter: &Meter,
        store: &Store<'_>,
        to: Pin,
    ) -> Result<(), Refusal<O::Error>> {
        if to == self.graph {
            return Ok(());
        }
        let after = Graph::open(store, to)?;
        self.now = match self.seen.contains(&to) {
            true => self.known(ops, &after)?,
            false => self.found(ops, meter, store, &after)?,
        };
        self.ever.extend(&self.now);
        self.seen.insert(to);
        self.graph = to;
        Ok(())
    }
    /// All editors of this graph are among those ever seen.
    fn known<O: Evolve>(&self, ops: &O, graph: &Graph<'_>) -> Result<BTreeSet<Id>, Error> {
        let mut now = BTreeSet::new();
        for id in &self.ever {
            if graph.contains(*id)? && ops.is_editor(&graph.get(*id)?) {
                now.insert(*id);
            }
        }
        Ok(now)
    }
    fn found<O: Evolve>(
        &self,
        ops: &O,
        meter: &Meter,
        store: &Store<'_>,
        after: &Graph<'_>,
    ) -> Result<BTreeSet<Id>, Refusal<O::Error>> {
        let Ok(before) = Graph::open(store, self.graph) else {
            // The caller went on with a store that lacks the last graph.
            return Ok(Self::of(ops, after)?.now);
        };
        let difference = between(meter, &before, after)?;
        let mut now = &self.now - &difference.removed;
        for id in difference.changed {
            match ops.is_editor(&after.get(id)?) {
                true => now.insert(id),
                false => now.remove(&id),
            };
        }
        Ok(now)
    }
}
