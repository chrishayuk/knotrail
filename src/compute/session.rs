//! A computation that follows a graph through revisions and observations.
#[cfg(feature = "sqlite")]
use super::evidence::Evidence;
use super::{
    budget::{Budget, Spent},
    check,
    memo::{Memo, Recall},
    meter::Meter,
    order::Order,
    revisions::Graphs,
    state::State,
    step::{Context, Traces},
    timeline::{Held, Kept, Placed},
    topics::{Declared, FOREVER},
    trace::Trace,
    trail,
    unwind::concluded,
    Limits, Mismatch, Operations, Place, Refusal, Wait,
};
use crate::{
    ordered2::{Graph, Occurrence, Row},
    snapshot::{Error, Id, Pin},
};
use std::{collections::BTreeSet, sync::Arc};

mod change;
mod edit;
mod read;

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
/// In which order a call runs what it needs. Results, causes and provenance do
/// not depend on it, and neither does what a call that succeeds takes
/// logically.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Schedule {
    /// In waves of operations whose inputs are known, on as many threads as
    /// allowed. Asks for the whole wave what it waits for and costs before the
    /// first of it runs, so a budget is never spent on part of a wave.
    #[default]
    Waves,
    /// One operation after another on the calling thread, in the order of ticks
    /// and IDs, each right after the inputs it still needs. Nothing is asked
    /// about an operation before the one ahead of it has its result, so after a
    /// refusal nothing at all is called. If several would refuse, the one
    /// reported can be another one than in waves.
    OneByOne,
}
/// Where an operation stands at a tick.
#[derive(Debug, PartialEq, Eq)]
pub enum Status<'s, V> {
    /// It has this result.
    Value(&'s V),
    /// It waits for these. Once one arrives it is looked at again, and so is
    /// everything that waits for it in turn.
    Pending(&'s [Wait]),
}
impl<V> Kept<V> {
    pub(super) fn status(&self) -> Status<'_, V> {
        match &self.held {
            Held::Value { value, .. } => Status::Value(value),
            Held::Pending(waits) => Status::Pending(waits),
        }
    }
}
/// Results of a graph over all observations so far.
///
/// The session does not borrow the graph. Pass the revision it follows to each
/// call, and use [`Session::revise`] to move to another one. Every tick runs
/// on that revision. To let operations edit the graph as they go, use
/// [`super::Evolution`].
pub struct Session<O: Operations> {
    ops: O,
    limits: Limits,
    evaluation: Evaluation,
    schedule: Schedule,
    state: State<O::Value>,
    memo: Memo<O::Value>,
    archive: Option<Arc<dyn Recall<O::Value>>>,
    meter: Meter,
    /// Whether an evolution decides where one call ends and the next begins.
    is_driven: bool,
}
fn longest_delay<O: Operations>(ops: &O, row: &Row<'_>) -> u64 {
    let delays = row.uses().iter().map(|u| ops.delay(u));
    delays.max().unwrap_or(0)
}
fn declared<O: Operations>(ops: &O, node: &Occurrence<'_>, row: &Row<'_>) -> Declared {
    Declared {
        topics: ops.topics(node, row.uses()).into_iter().collect(),
        watches: ops.watches(node).into_iter().collect(),
    }
}
impl<O: Operations> Session<O> {
    /// Follow a graph from before its first tick. Nothing runs yet, but this
    /// looks at every use once. See [`Session::within`] to bound that.
    pub fn new(ops: O, graph: &Graph<'_>, limits: Limits) -> Result<Self, Error> {
        let mut session = Self::before(ops, graph, limits);
        session.declare(graph, |_, _| Ok::<_, Error>(()))?;
        Ok(session)
    }
    /// Like [`Session::new`], under a budget from the start. Creating the
    /// session is the first call that it bounds: every use counts as a physical
    /// read, and [`Budget::stop`] is asked before each row. The budget stays
    /// in force, as if passed to [`Session::set_budget`].
    pub fn within(
        ops: O,
        graph: &Graph<'_>,
        limits: Limits,
        budget: Budget,
    ) -> Result<Self, Refusal<O::Error>> {
        let mut session = Self::before(ops, graph, limits);
        session.set_budget(budget);
        session.declare(graph, Meter::read)?;
        Ok(session)
    }
    fn before(ops: O, graph: &Graph<'_>, limits: Limits) -> Self {
        Self {
            ops,
            limits,
            evaluation: Evaluation::default(),
            schedule: Schedule::default(),
            state: State::new(graph.commit()),
            memo: Memo::new(limits.remembered),
            archive: None,
            meter: Meter::default(),
            is_driven: false,
        }
    }
    /// Note what every occurrence declares. Asks before looking at a number of
    /// uses.
    fn declare<E: From<Error>>(
        &mut self,
        graph: &Graph<'_>,
        read: impl Fn(&Meter, usize) -> Result<(), E>,
    ) -> Result<(), E> {
        graph.visit_nodes(|node| {
            let row = graph.row(node.id)?;
            read(&self.meter, row.uses().len())?;
            let delay = longest_delay(&self.ops, &row);
            self.state.note_delay(node.id, delay);
            let declared = declared(&self.ops, &node, &row);
            self.state.set_topics(node.id, &(0..FOREVER), &declared);
            Ok(())
        })
    }
    /// Continue from saved evidence, on demand, with nothing computed yet.
    #[cfg(feature = "sqlite")]
    pub(super) fn resume(
        ops: O,
        graph: &Graph<'_>,
        limits: Limits,
        evidence: Evidence<O::Value>,
        archive: Arc<dyn Recall<O::Value>>,
        budget: Budget,
    ) -> Result<Self, Refusal<O::Error>> {
        let mut session = Self::within(ops, graph, limits, budget)?;
        graph.visit_nodes(|node| {
            session.meter.proceed()?;
            session.state.stale.insert(node.id, 0, evidence.ticks());
            Ok::<_, Refusal<O::Error>>(())
        })?;
        session.state.revisions =
            super::revisions::Revisions::fixed(graph.commit(), evidence.ticks());
        session.state.evidence = evidence;
        session.archive = Some(archive);
        session.evaluation = Evaluation::OnDemand;
        Ok(session)
    }
    /// The consumer's operations.
    pub fn operations(&self) -> &O {
        &self.ops
    }
    /// The commit this follows, on which the next tick will run.
    pub fn revision(&self) -> Pin {
        self.state.revisions.tip()
    }
    /// The commit that a tick ran on.
    pub fn revision_at(&self, tick: u64) -> Option<Pin> {
        let revision = self.state.revisions.at(tick);
        revision.filter(|_| tick < self.ticks())
    }
    /// Number of observations so far.
    pub fn ticks(&self) -> u64 {
        self.state.evidence.ticks()
    }
    /// Change the bounds for later passes.
    pub fn set_limits(&mut self, limits: Limits) {
        self.memo.resize(limits.remembered);
        self.limits = limits;
    }
    /// Bound each later call and everything it wakes. The default allows
    /// everything.
    ///
    /// Following a commit counts as well: physical reads include the uses
    /// compared with the commit before and those searched for delays. What a
    /// budget does not cover is creating a session, which looks at every use
    /// once, and saving it.
    pub fn set_budget(&mut self, budget: Budget) {
        self.meter.set_budget(budget);
    }
    /// What the last call spent, also if it was refused.
    pub fn spent(&self) -> Spent {
        self.meter.spent()
    }
    pub(super) fn meter(&self) -> &Meter {
        &self.meter
    }
    /// Let several calls count as one, until [`Session::restart`].
    pub(super) fn drive(&mut self) {
        self.is_driven = true;
    }
    /// Whether an evolution decides on which graph each tick runs.
    #[cfg(feature = "sqlite")]
    pub(super) fn is_driven(&self) -> bool {
        self.is_driven
    }
    pub(super) fn restart(&mut self) {
        self.meter.restart();
    }
    fn start_call(&mut self) {
        if !self.is_driven {
            self.restart();
        }
    }
    /// Choose when later changes are computed. This runs nothing by itself.
    /// Call [`Session::settle`] to catch up.
    pub fn set_evaluation(&mut self, evaluation: Evaluation) {
        self.evaluation = evaluation;
    }
    /// Change in which order operations run. Nothing is computed by this.
    pub fn set_schedule(&mut self, schedule: Schedule) {
        self.schedule = schedule;
    }
    /// Stop following a change where it leaves a value as it was, and keep
    /// provenance only where a use that depends on history can tell. There a
    /// change of provenance alone is still followed. This looks at every use.
    /// Returns false and changes nothing if undelayed uses form a cycle, even
    /// one that is never selected.
    ///
    /// Results, causes and statuses are the same as without it. Until
    /// [`Session::trace_provenance`], [`Session::provenance`] is None for all
    /// others, which [`Session::find_provenance`] works out, and a trace leaves
    /// out what a change did not reach. Logical work then counts
    /// only what was reached. So a change is still followed all the way
    /// while a [`Budget`] bounds logical work, and also on the first tick, on
    /// demand and while any result is in doubt.
    ///
    /// An edit that adds a use that depends on history finds the provenance
    /// behind it in the same call. One that adds such a cycle ends this. That
    /// call looks at every result again to find its provenance.
    pub fn skip_provenance(&mut self, graph: &Graph<'_>) -> Result<bool, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        if self.is_driven {
            return Ok(false);
        }
        self.state.order = Order::of(&self.ops, &self.meter, graph)?;
        Ok(self.state.order.is_some())
    }
    /// Work out all provenance again and keep it from now on. No operation runs
    /// whose result is held.
    pub fn trace_provenance(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        if self.traces_provenance() {
            return Ok(Trace::default());
        }
        self.attempt(|session| {
            session.state.drop_order();
            session.change_everywhere(graph)
        })
    }
    /// The provenance of a result, worked out from all that it rests on if it is
    /// not kept. Nothing runs and nothing is kept, so this takes as long each
    /// time. None if the result or anything behind it is not current, for
    /// example because it was [released](Session::release).
    pub fn find_provenance(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Option<Pin>, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        if tick >= self.ticks() {
            return Ok(None);
        }
        trail::provenance(&self.context(&self.graphs(graph)), (tick, node))
    }
    /// Whether all provenance is kept. See [`Session::skip_provenance`].
    pub fn traces_provenance(&self) -> bool {
        self.state.order.is_none()
    }
    /// Bytes of the results that hold at some tick, each counted once. This
    /// looks at all of them.
    pub fn retained(&self) -> usize {
        let values = self.state.results.values();
        values.map(|value| self.ops.size(value)).sum()
    }
    /// Bytes of superseded results held. See [`Limits::remembered`].
    pub fn remembered(&self) -> usize {
        self.memo.held()
    }
    /// The commit of any tick, the one still to come included.
    pub(super) fn pin(&self, tick: u64) -> Result<Pin, Error> {
        self.state.revisions.at(tick).ok_or(Error::Missing)
    }
    /// The first tick from the given one on with a stale result at any of
    /// these occurrences.
    pub(super) fn next_stale(&self, tick: u64, nodes: &BTreeSet<Id>) -> Option<u64> {
        let next = |id: &Id| self.state.stale.next(*id, tick);
        nodes.iter().filter_map(next).min()
    }
    pub(super) fn state(&self) -> &State<O::Value> {
        &self.state
    }
    /// Start changes of which either all are kept or none.
    pub(super) fn begin(&mut self) {
        self.state.begin();
    }
    /// End what [`Session::begin`] started.
    pub(super) fn end(&mut self, is_kept: bool) {
        self.conclude(None, is_kept);
    }
    fn conclude(&mut self, added: Option<u64>, is_kept: bool) {
        match is_kept {
            true => self.state.accept(added),
            false => {
                let changes = self.state.undo();
                self.meter.undid(changes);
            }
        }
        self.memo.trim();
    }
    /// End what [`Session::begin`] started before a new tick.
    pub(super) fn end_tick(&mut self, tick: u64, is_kept: bool) {
        self.conclude(Some(tick), is_kept);
        if !is_kept {
            self.state.drop_tick(tick);
        }
    }
    /// Superseded results still remembered, with their true causes.
    #[cfg(feature = "sqlite")]
    pub(super) fn superseded(&self) -> impl Iterator<Item = &Kept<O::Value>> {
        self.memo.iter()
    }
    fn current(&self, tick: u64, node: Id) -> Option<&Kept<O::Value>> {
        self.state.current((tick, node))
    }
    pub(super) fn begin_probe(&mut self) {
        self.state.begin_probe();
    }
    /// Take back what a probe did. Its results are remembered, since the caller
    /// may well do the same thing for good.
    pub(super) fn end_probe(&mut self) {
        let mut dropped = vec![];
        let changes = self.state.end_probe(|kept| dropped.push(kept));
        dropped.into_iter().for_each(|kept| self.remember(kept));
        self.meter.undid(changes);
    }
    fn remember(&mut self, old: Kept<O::Value>) {
        // Finding out again that something waits costs next to nothing.
        if let Some(size) = old.value().map(|value| self.ops.size(value)) {
            let note = old.seen.as_ref().map_or(0, |seen| seen.size());
            self.memo.add(size.saturating_add(note), old);
        }
    }
    pub(super) fn follow(&self, graph: &Graph<'_>) -> Result<(), Error> {
        (graph.commit() == self.revision())
            .then_some(())
            .ok_or(Error::Stale)
    }
    pub(super) fn graphs<'r, 'g>(&'r self, graph: &Graph<'g>) -> Graphs<'r, 'g> {
        Graphs::new(*graph, &self.state.revisions)
    }
    fn keep(&mut self, place: Place, result: Option<Placed<O::Value>>) {
        if let Some(old) = self.state.set_result(place, result) {
            self.remember(old);
        }
    }
    /// Change something, or nothing at all if that is refused or panics. An
    /// evolution takes back the whole trial that it began itself.
    fn attempt<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, Refusal<O::Error>>,
    ) -> Result<T, Refusal<O::Error>> {
        if self.state.is_trial() {
            return run(self);
        }
        self.begin();
        concluded(self, run, Self::end)
    }
    /// Compute something. That needs a way back only within a probe, since a
    /// pass that is refused has changed nothing.
    fn noted<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, Refusal<O::Error>>,
    ) -> Result<T, Refusal<O::Error>> {
        match self.state.is_probe() {
            true => self.attempt(run),
            false => run(self),
        }
    }
    /// Establish results at one tick, running only what they need.
    pub fn demand(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        self.noted(|session| session.establish(graph, tick, nodes))
    }
    /// Like [`Session::demand`], with any graph from the same store.
    pub(super) fn establish(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Result<Trace, Refusal<O::Error>> {
        if tick >= self.ticks() {
            return Err(Error::Missing.into());
        }
        let at = *self.graphs(graph).at(tick)?.graph();
        let mut wanted = BTreeSet::new();
        for id in nodes {
            at.get(id)?;
            if self.state.stale.contains((tick, id)) {
                wanted.insert((tick, id));
            }
        }
        self.evaluate(graph, wanted)
    }
    /// Establish every result at every tick.
    pub fn settle(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        self.noted(|session| session.evaluate(graph, session.state.stale.places().collect()))
    }
    /// Give up results at ticks before the given one to save memory. They are
    /// computed again if something needs them. Evidence is always kept.
    pub fn release(&mut self, graph: &Graph<'_>, before: u64) -> Result<(), Error> {
        self.follow(graph)?;
        let before = before.min(self.ticks());
        self.state.release(before);
        Ok(())
    }
    /// Compute the results at some ticks from nothing, compare them with those
    /// held and report where differences begin. This finds
    /// [wrong declarations](super::Dependence::Value) and operations that are
    /// not functions of their inputs. It is meant for tests and for an
    /// occasional audit, as it runs everything behind those results once per
    /// tick and holds all of that in memory meanwhile. The
    /// [limit on operations](Limits::operations) covers all of it.
    ///
    /// No result changes. Results that are not current are not compared. A
    /// wrong declaration shows only after a change has kept a result that
    /// should have run, so check after changes. Values are compared by
    /// [identity](Operations::identity), so what that leaves out shows only
    /// where it changes another result.
    pub fn check(
        &mut self,
        graph: &Graph<'_>,
        ticks: impl IntoIterator<Item = u64>,
    ) -> Result<Vec<Mismatch>, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        let ticks: Vec<_> = ticks.into_iter().collect();
        if ticks.iter().any(|tick| *tick >= self.ticks()) {
            return Err(Error::Missing.into());
        }
        check::run(&self.context(&self.graphs(graph)), self.limits, ticks)
    }
    pub(super) fn context<'c, 'g>(&'c self, graphs: &'c Graphs<'c, 'g>) -> Context<'c, 'g, O> {
        Context {
            ops: &self.ops,
            graphs,
            evidence: &self.state.evidence,
            results: &self.state.results,
            stale: &self.state.stale,
            topics: &self.state.topics,
            memo: &self.memo,
            archive: self.archive.as_deref(),
            meter: &self.meter,
            shares: true,
            schedule: self.schedule,
            traces: self.traces(),
        }
    }
    fn traces(&self) -> Traces<'_> {
        self.state.order.as_ref().map_or(Traces::All, Traces::Heard)
    }
}
