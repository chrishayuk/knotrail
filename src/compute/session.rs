//! A computation that follows a graph through revisions and observations.
use super::{
    evidence::{ByOccurrence, Evidence},
    memo::{Memo, Recall},
    pass,
    reach::downstream,
    stale::Stale,
    step::Context,
    timeline::{Kept, Timeline},
    trace::Trace,
    Limits, Operations, Place, Refusal,
};
use crate::{
    ordered2::{diff, Graph},
    snapshot::{Error, Id, Pin},
};
use std::{collections::BTreeSet, sync::Arc};

/// When affected results are computed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Evaluation {
    /// With the change. Either both succeed or neither happens.
    #[default]
    Eager,
    /// When [`Session::demand`] asks. A change is accepted before anything
    /// runs, so an operation that refuses does so later.
    OnDemand,
}
/// Results of one graph revision over all observations so far.
///
/// The session does not borrow the graph. Pass the same revision to each call,
/// and use [`Session::revise`] to move to another one.
pub struct Session<O: Operations> {
    ops: O,
    limits: Limits,
    evaluation: Evaluation,
    revision: Pin,
    evidence: Evidence<O::Value>,
    results: Timeline<O::Value>,
    stale: Stale,
    memo: Memo<O::Value>,
    archive: Option<Arc<dyn Recall<O::Value>>>,
    /// Occurrences with a delayed use. A new tick can always reach them.
    delayed: BTreeSet<Id>,
}
impl<O: Operations> Session<O> {
    /// Follow a graph from before its first tick. Nothing runs yet.
    pub fn new(ops: O, graph: &Graph<'_>, limits: Limits) -> Result<Self, Error> {
        let mut session = Self {
            ops,
            limits,
            evaluation: Evaluation::default(),
            revision: graph.commit(),
            evidence: Evidence::default(),
            results: Timeline::default(),
            stale: Stale::default(),
            memo: Memo::new(limits.remembered),
            archive: None,
            delayed: BTreeSet::new(),
        };
        for node in graph.nodes()? {
            if session.is_delayed(graph, node.id)? {
                session.delayed.insert(node.id);
            }
        }
        Ok(session)
    }
    /// Continue from saved evidence, on demand, with nothing computed yet.
    #[cfg(feature = "sqlite")]
    pub(super) fn resume(
        ops: O,
        graph: &Graph<'_>,
        limits: Limits,
        evidence: Evidence<O::Value>,
        archive: Arc<dyn Recall<O::Value>>,
    ) -> Result<Self, Error> {
        let mut session = Self::new(ops, graph, limits)?;
        for id in evidence.occurrences() {
            graph.get(id)?;
        }
        for node in graph.nodes()? {
            session.stale.insert(node.id, 0, evidence.ticks());
        }
        session.evidence = evidence;
        session.archive = Some(archive);
        session.evaluation = Evaluation::OnDemand;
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
    /// Number of observations so far.
    pub fn ticks(&self) -> u64 {
        self.evidence.ticks()
    }
    /// Change the bounds for later passes.
    pub fn set_limits(&mut self, limits: Limits) {
        self.memo.resize(limits.remembered);
        self.limits = limits;
    }
    /// Choose when later changes are computed. This runs nothing by itself.
    /// Call [`Session::settle`] to catch up.
    pub fn set_evaluation(&mut self, evaluation: Evaluation) {
        self.evaluation = evaluation;
    }
    /// Bytes of superseded results held. See [`Limits::remembered`].
    pub fn remembered(&self) -> usize {
        self.memo.held()
    }
    #[cfg(feature = "sqlite")]
    pub(super) fn evidence(&self) -> &Evidence<O::Value> {
        &self.evidence
    }
    /// Every result held, with its true cause. Repeats are possible.
    #[cfg(feature = "sqlite")]
    pub(super) fn held(&self) -> impl Iterator<Item = &Kept<O::Value>> {
        self.memo.iter().chain(self.results.iter())
    }
    fn current(&self, tick: u64, node: Id) -> Option<&Kept<O::Value>> {
        let place = (tick, node);
        let is_current = tick < self.ticks() && !self.stale.contains(place);
        self.results.at(place).filter(|_| is_current)
    }
    /// The result of an operation at a tick, or None if it is not computed.
    pub fn value(&self, tick: u64, node: Id) -> Option<&O::Value> {
        self.current(tick, node).map(|k| &*k.value)
    }
    /// How that result came about. Equal causes imply equal results. Equal
    /// results do not imply equal causes.
    pub fn cause(&self, tick: u64, node: Id) -> Option<Pin> {
        self.current(tick, node).map(|k| k.cause)
    }
    fn is_delayed(&self, graph: &Graph<'_>, id: Id) -> Result<bool, Error> {
        Ok(graph.row(id)?.uses().iter().any(|u| self.ops.delay(u) > 0))
    }
    fn follow(&self, graph: &Graph<'_>) -> Result<(), Error> {
        (graph.commit() == self.revision)
            .then_some(())
            .ok_or(Error::Stale)
    }
    /// Start the next tick with the given values supplied to occurrences.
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
        self.evidence.observations.push(values);
        let outcome = self.next_tick(graph, tick);
        if outcome.is_err() {
            self.evidence.observations.pop();
        }
        outcome
    }
    fn next_tick(&mut self, graph: &Graph<'_>, tick: u64) -> Result<Trace, Refusal<O::Error>> {
        let seeds: BTreeSet<Id> = match tick.checked_sub(1) {
            None => graph.nodes()?.iter().map(|n| n.id).collect(),
            // Anything else reads exactly what it read one tick ago, so it is
            // as current now as it was then.
            Some(last) => {
                let evidence = self.evidence.at(tick).chain(self.evidence.at(last));
                let carried = self.stale.at(last);
                evidence
                    .chain(self.delayed.iter().copied())
                    .chain(carried)
                    .collect()
            }
        };
        self.change(graph, seeds.into_iter().map(|id| (tick, id)).collect())
    }
    /// Replace the result of an operation at one tick, or restore it with
    /// None.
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
        let place = (tick, node);
        let before = self.evidence.replace(place, value.map(Arc::new));
        let outcome = self.change(graph, BTreeSet::from([place]));
        if outcome.is_err() {
            self.evidence.replace(place, before);
        }
        outcome
    }
    /// Move to another revision in the same store. Only operations within
    /// reach of a difference are affected.
    pub fn revise(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        let before = Graph::open(graph.store(), self.revision)?;
        let changes = diff(&before, graph)?;
        let (mut seeds, mut removed) = (BTreeSet::new(), BTreeSet::new());
        for change in &changes.nodes {
            match change.after {
                Some(_) => seeds.insert(change.id),
                None => removed.insert(change.id),
            };
        }
        // A cold run could not supply a value to an occurrence that is gone.
        if self.evidence.occurrences().any(|id| removed.contains(&id)) {
            return Err(Error::Missing.into());
        }
        for change in &changes.edges {
            seeds.extend(change.before.iter().chain(&change.after).map(|u| u.owner));
        }
        let seeds = &seeds - &removed;
        let mut delayed = &self.delayed - &removed;
        for id in &seeds {
            match self.is_delayed(graph, *id)? {
                true => delayed.insert(*id),
                false => delayed.remove(id),
            };
        }
        let ticks = self.ticks();
        let places = seeds
            .iter()
            .flat_map(|id| (0..ticks).map(|tick| (tick, *id)));
        let trace = self.change(graph, places.collect())?;
        self.delayed = delayed;
        self.revision = graph.commit();
        for id in removed {
            self.results.forget(id);
            self.stale.forget(id);
        }
        Ok(trace)
    }
    /// Establish results at one tick, running only what they need.
    pub fn demand(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.follow(graph)?;
        if tick >= self.ticks() {
            return Err(Error::Missing.into());
        }
        let mut wanted = BTreeSet::new();
        for id in nodes {
            graph.get(id)?;
            if self.stale.contains((tick, id)) {
                wanted.insert((tick, id));
            }
        }
        self.evaluate(graph, wanted)
    }
    /// Establish every result at every tick.
    pub fn settle(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.follow(graph)?;
        self.evaluate(graph, self.stale.places().collect())
    }
    /// Give up results at ticks before the given one to save memory. They are
    /// computed again if something needs them. Evidence is always kept.
    pub fn release(&mut self, graph: &Graph<'_>, before: u64) -> Result<(), Error> {
        self.follow(graph)?;
        let before = before.min(self.ticks());
        for node in graph.nodes()? {
            self.stale.insert(node.id, 0, before);
        }
        self.results.release(before, self.ticks());
        Ok(())
    }
    /// Mark everything downstream as stale, and compute it now if eager.
    fn change(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let affected = downstream(&self.ops, graph, seeds, self.ticks())?;
        let marked = self.stale.mark(affected.iter().copied());
        if self.evaluation == Evaluation::OnDemand {
            return Ok(Trace::default());
        }
        let outcome = self.evaluate(graph, affected);
        if outcome.is_err() {
            marked
                .into_iter()
                .for_each(|place| self.stale.remove(place));
        }
        outcome
    }
    fn evaluate(
        &mut self,
        graph: &Graph<'_>,
        wanted: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let context = Context {
            ops: &self.ops,
            graph,
            evidence: &self.evidence,
            results: &self.results,
            stale: &self.stale,
            memo: &self.memo,
            archive: self.archive.as_deref(),
        };
        let fresh = pass::run(&context, self.limits, wanted)?;
        let (ticks, mut trace) = (self.ticks(), Trace::default());
        for (place, done) in fresh {
            trace.record(place, &done);
            self.stale.remove(place);
            if let Some(old) = self.results.set(place, ticks, done.kept) {
                self.memo.add(self.ops.size(&old.value), old);
            }
        }
        Ok(trace)
    }
}
