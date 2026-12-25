//! A computation that follows a graph through revisions and observations.
use super::{memo::Memo, pass::Pass, plan::Plan, timeline::Timeline, trace::Trace, Operations};
use crate::{
    ordered2::{diff, Graph},
    snapshot::{Error, Id, Pin},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Why a pass produced nothing. The session is unchanged.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal<E> {
    /// The graph could not be read, or is not the one the session follows.
    Graph(Error),
    /// Undelayed uses form a cycle.
    Cycle,
    /// The pass would examine more operations than allowed.
    Limit,
    /// An operation refused.
    Operation {
        /// The occurrence that refused.
        node: Id,
        /// The tick it was computing.
        tick: u64,
        /// The consumer's reason.
        error: E,
    },
}
impl<E> From<Error> for Refusal<E> {
    fn from(e: Error) -> Self {
        Self::Graph(e)
    }
}
/// Bounds on one pass and on memory between passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Operations examined in one pass, whether run or reused.
    pub operations: usize,
    /// Threads used for independent operations. Results do not depend on it.
    pub workers: usize,
    /// Superseded results held in case a later revision needs them.
    pub remembered: usize,
}
type ByOccurrence<V> = BTreeMap<Id, Arc<V>>;

/// Everything that came from outside the graph.
pub(super) struct Supplied<V> {
    /// One map per tick.
    observations: Vec<ByOccurrence<V>>,
    replacements: BTreeMap<u64, ByOccurrence<V>>,
}
impl<V> Supplied<V> {
    pub fn observation(&self, tick: u64, node: Id) -> Option<&Arc<V>> {
        self.observations
            .get(usize::try_from(tick).ok()?)?
            .get(&node)
    }
    pub fn replacement(&self, tick: u64, node: Id) -> Option<&Arc<V>> {
        self.replacements.get(&tick)?.get(&node)
    }
    /// Occurrences with a value supplied at a tick.
    fn at(&self, tick: u64) -> impl Iterator<Item = Id> + '_ {
        let observed = usize::try_from(tick)
            .ok()
            .and_then(|t| self.observations.get(t));
        let replaced = self.replacements.get(&tick);
        observed
            .into_iter()
            .chain(replaced)
            .flat_map(|m| m.keys().copied())
    }
    fn names(&self, node: Id) -> bool {
        let mut maps = self.observations.iter().chain(self.replacements.values());
        maps.any(|m| m.contains_key(&node))
    }
}
/// Results of one graph revision over all observations so far.
///
/// The session does not borrow the graph. Pass the same revision to each call,
/// and use [`Session::revise`] to move to another one.
pub struct Session<O: Operations> {
    ops: O,
    limits: Limits,
    revision: Pin,
    results: Timeline<O::Value>,
    memo: Memo<O::Value>,
    supplied: Supplied<O::Value>,
    /// Occurrences with a delayed use. A new tick can always reach them.
    delayed: BTreeSet<Id>,
}
impl<O: Operations> Session<O> {
    /// Follow a graph from before its first tick. Nothing runs yet.
    pub fn new(ops: O, graph: &Graph<'_>, limits: Limits) -> Result<Self, Error> {
        let mut session = Self {
            ops,
            limits,
            revision: graph.commit(),
            results: Timeline::default(),
            memo: Memo::new(limits.remembered),
            supplied: Supplied {
                observations: vec![],
                replacements: BTreeMap::new(),
            },
            delayed: BTreeSet::new(),
        };
        for node in graph.nodes()? {
            if session.is_delayed(graph, node.id)? {
                session.delayed.insert(node.id);
            }
        }
        Ok(session)
    }
    /// The consumer's operations.
    pub fn operations(&self) -> &O {
        &self.ops
    }
    /// The commit whose results are held.
    pub fn revision(&self) -> Pin {
        self.revision
    }
    /// Number of ticks computed.
    pub fn ticks(&self) -> u64 {
        self.supplied.observations.len() as u64
    }
    /// Change the bounds for later passes. Already remembered results stay
    /// until the next one is added.
    pub fn set_limits(&mut self, limits: Limits) {
        if limits.remembered != self.limits.remembered {
            self.memo = Memo::new(limits.remembered);
        }
        self.limits = limits;
    }
    /// The result of an operation at a tick.
    pub fn value(&self, tick: u64, node: Id) -> Option<&O::Value> {
        let kept = self.results.at(node, tick).filter(|_| tick < self.ticks());
        kept.map(|k| &*k.value)
    }
    /// How that result came about. Equal causes imply equal results. Equal
    /// results do not imply equal causes.
    pub fn cause(&self, tick: u64, node: Id) -> Option<Pin> {
        let kept = self.results.at(node, tick).filter(|_| tick < self.ticks());
        kept.map(|k| k.cause)
    }
    fn is_delayed(&self, graph: &Graph<'_>, id: Id) -> Result<bool, Error> {
        Ok(graph.row(id)?.uses().iter().any(|u| self.ops.delay(u) > 0))
    }
    fn follow(&self, graph: &Graph<'_>) -> Result<(), Error> {
        (graph.commit() == self.revision)
            .then_some(())
            .ok_or(Error::Stale)
    }
    /// Compute the next tick with the given values supplied to occurrences.
    pub fn observe(
        &mut self,
        graph: &Graph<'_>,
        values: impl IntoIterator<Item = (Id, O::Value)>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.follow(graph)?;
        let values: ByOccurrence<_> = values
            .into_iter()
            .map(|(id, v)| (id, Arc::new(v)))
            .collect();
        for id in values.keys() {
            graph.get(*id)?;
        }
        let tick = self.ticks();
        self.supplied.observations.push(values);
        let outcome = self.next_tick(graph, tick);
        if outcome.is_err() {
            self.supplied.observations.pop();
        }
        outcome
    }
    fn next_tick(&mut self, graph: &Graph<'_>, tick: u64) -> Result<Trace, Refusal<O::Error>> {
        let seeds = match tick.checked_sub(1) {
            None => graph.nodes()?.iter().map(|n| n.id).collect(),
            // Anything else reads exactly what it read one tick ago.
            Some(last) => {
                let supplied = self.supplied.at(tick).chain(self.supplied.at(last));
                supplied.chain(self.delayed.iter().copied()).collect()
            }
        };
        self.pass(graph, seeds, tick)
    }
    /// Replace the result of an operation at one tick, or restore it with
    /// None, and recompute what depends on it.
    pub fn intervene(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
        value: Option<O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.follow(graph)?;
        graph.get(node)?;
        if tick >= self.ticks() {
            return Err(Error::Missing.into());
        }
        let before = self.replace(tick, node, value.map(Arc::new));
        let outcome = self.pass(graph, BTreeSet::from([node]), tick);
        if outcome.is_err() {
            self.replace(tick, node, before);
        }
        outcome
    }
    fn replace(
        &mut self,
        tick: u64,
        node: Id,
        value: Option<Arc<O::Value>>,
    ) -> Option<Arc<O::Value>> {
        let at = self.supplied.replacements.entry(tick).or_default();
        match value {
            Some(value) => at.insert(node, value),
            None => at.remove(&node),
        }
    }
    /// Move to another revision in the same store and bring every tick up to
    /// date. Only operations within reach of a difference are examined.
    pub fn revise(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        let before = Graph::open(graph.store(), self.revision)?;
        let changes = diff(&before, graph)?;
        let (mut seeds, mut removed) = (BTreeSet::new(), vec![]);
        for change in &changes.nodes {
            match change.after {
                Some(_) => _ = seeds.insert(change.id),
                None => removed.push(change.id),
            }
        }
        // A cold run could not supply a value to an occurrence that is gone.
        if removed.iter().any(|id| self.supplied.names(*id)) {
            return Err(Error::Missing.into());
        }
        for change in &changes.edges {
            seeds.extend(change.before.iter().chain(&change.after).map(|u| u.owner));
        }
        seeds.retain(|id| !removed.contains(id));
        let mut delayed = self.delayed.clone();
        removed.iter().for_each(|id| _ = delayed.remove(id));
        for id in &seeds {
            match self.is_delayed(graph, *id)? {
                true => delayed.insert(*id),
                false => delayed.remove(id),
            };
        }
        let trace = self.pass(graph, seeds, 0)?;
        self.delayed = delayed;
        self.revision = graph.commit();
        removed.iter().for_each(|id| self.results.remove(*id));
        Ok(trace)
    }
    /// Recompute from a tick to the latest one and keep the results together.
    fn pass(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Id>,
        from: u64,
    ) -> Result<Trace, Refusal<O::Error>> {
        let plan = Plan::downstream(&self.ops, graph, seeds)?;
        let Some(last) = self.ticks().checked_sub(1) else {
            return Ok(Trace::default());
        };
        let pass = Pass {
            ops: &self.ops,
            graph,
            limits: self.limits,
            kept: &self.results,
            memo: &self.memo,
            supplied: &self.supplied,
        };
        let done = pass.run(&plan, from..=last)?;
        for kept in self.results.splice(from, done.results) {
            self.memo.add(kept);
        }
        Ok(done.trace)
    }
}
