//! A computation that follows a graph through revisions and observations.
#[cfg(feature = "sqlite")]
use super::evidence::Evidence;
use super::{
    budget::{Budget, Spent},
    check,
    evidence::{ByOccurrence, Correction, Observed},
    memo::{Memo, Recall},
    meter::Meter,
    order::{Order, Plan},
    pass,
    reach::{between, downstream, everything, Difference, Listed},
    revisions::Graphs,
    state::State,
    step::{Context, Traces},
    timeline::{Held, Kept, Placed},
    topics::{moved, Declared, FOREVER},
    trace::Trace,
    trail,
    unwind::concluded,
    Limits, Mismatch, Operations, Place, Refusal, Wait,
};
use crate::{
    ordered2::{Graph, Lookups, Maps, Occurrence, Row},
    snapshot::{Error, Id, Pin},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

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
/// What readers can see of a place.
#[derive(PartialEq, Eq)]
struct Shown {
    /// All that a use sees which depends on the value alone: nothing, or a
    /// pending result, or the identity of a value.
    value: Option<Option<Pin>>,
    /// None if nobody may look.
    provenance: Option<Pin>,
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
    /// The result of an operation at a tick, or None if it is pending or not
    /// computed.
    pub fn value(&self, tick: u64, node: Id) -> Option<&O::Value> {
        self.current(tick, node)?.value()
    }
    /// The result of an operation or what it waits for, or None if neither is
    /// computed.
    pub fn status(&self, tick: u64, node: Id) -> Option<Status<'_, O::Value>> {
        self.current(tick, node).map(Kept::status)
    }
    /// When an occurrence was observed, and what. Withdrawn observations are
    /// listed too, as they can be reinstated. This looks at every tick once.
    pub fn observed(&self, node: Id) -> impl Iterator<Item = Observed<'_, O::Value>> {
        self.state.evidence.observed(node)
    }
    /// Every operation known to be pending at a tick, with what it waits for.
    /// This looks at every occurrence that has been pending at any tick held.
    pub fn pending(&self, tick: u64) -> impl Iterator<Item = (Id, &[Wait])> {
        let is_known = tick < self.ticks();
        let pending = self.state.results.pending(tick);
        pending.filter(move |(id, _)| is_known && !self.state.stale.contains((tick, *id)))
    }
    /// Where the waiting of a pending operation starts, as tick and occurrence:
    /// operations that wait for an observation or an edit, and candidates that
    /// were not selected. Empty unless the operation is known to be pending.
    pub fn blockers(
        &self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<BTreeSet<(u64, Id)>, Error> {
        self.follow(graph)?;
        let (mut todo, mut seen) = (vec![(tick, node)], BTreeSet::new());
        let mut blockers = BTreeSet::new();
        while let Some(place) = todo.pop() {
            let Some(Status::Pending(waits)) = self.status(place.0, place.1) else {
                // Something waits for this although it is not pending.
                if place != (tick, node) {
                    blockers.insert(place);
                }
                continue;
            };
            if !seen.insert(place) {
                continue;
            }
            let row = self.graphs(graph).at(place.0)?.complete_row(place.1)?;
            for wait in waits {
                let Wait::Use(id) = wait else {
                    blockers.insert(place);
                    continue;
                };
                let edge = row.uses().iter().find(|edge| edge.id == *id);
                let edge = edge.ok_or(Error::Missing)?;
                let at = place.0.checked_sub(self.ops.delay(edge));
                match at {
                    Some(at) => todo.push((at, edge.target)),
                    None => _ = blockers.insert(place),
                }
            }
        }
        Ok(blockers)
    }
    /// How that result came about. Equal causes imply equal results. Equal
    /// results do not imply equal causes.
    pub fn cause(&self, tick: u64, node: Id) -> Option<Pin> {
        self.current(tick, node).map(|k| k.cause)
    }
    /// All of the history behind a result, also what its operation does not
    /// depend on. It equals the cause unless some use upstream depends on a
    /// value alone, and is the same whichever uses do. Equal provenance implies
    /// an equal cause.
    ///
    /// It covers declarations, uses, versions, observations and replacements.
    /// It does not say why a learned graph has the uses it has.
    ///
    /// None also where [it is skipped](Session::skip_provenance).
    pub fn provenance(&self, tick: u64, node: Id) -> Option<Pin> {
        self.current(tick, node)
            .filter(|_| self.traces().covers(node))?;
        let origin = self.state.results.origin((tick, node));
        origin.map(|origin| origin.provenance)
    }
    /// Follow a change to the graph that some ticks run on: which uses read
    /// earlier ticks, and what is found where. Returns everyone who watches a
    /// topic that this touches.
    fn follow_rows(
        &mut self,
        graph: &Graph<'_>,
        difference: &Difference,
        ticks: Range<u64>,
    ) -> Result<BTreeSet<Id>, Refusal<O::Error>> {
        let mut touched = BTreeSet::new();
        for id in &difference.removed {
            touched.extend(self.state.topics.of(*id, ticks.start));
            self.state.set_topics(*id, &ticks, &Declared::default());
            if ticks.end == FOREVER {
                self.state.set_delayed(*id, false);
            }
        }
        for id in &difference.changed {
            let row = graph.row(*id)?;
            self.meter.read(row.uses().len())?;
            let delay = longest_delay(&self.ops, &row);
            match ticks.end == FOREVER {
                true => self.state.note_delay(*id, delay),
                // The next tick does not run on this graph.
                false => self.state.lengthen(delay),
            }
            let before = self.state.topics.of(*id, ticks.start).collect();
            let declared = declared(&self.ops, &graph.get(*id)?, &row);
            self.state.set_topics(*id, &ticks, &declared);
            let is_rewritten = difference.rewritten.contains(id);
            touched.extend(moved(before, &declared.topics, is_rewritten));
        }
        Ok(self.state.topics.watchers(&touched, ticks.start))
    }
    pub(super) fn follow(&self, graph: &Graph<'_>) -> Result<(), Error> {
        (graph.commit() == self.revision())
            .then_some(())
            .ok_or(Error::Stale)
    }
    pub(super) fn graphs<'r, 'g>(&'r self, graph: &Graph<'g>) -> Graphs<'r, 'g> {
        Graphs::new(*graph, &self.state.revisions)
    }
    /// Start the next tick with the given values supplied to occurrences.
    pub fn observe(
        &mut self,
        graph: &Graph<'_>,
        values: impl IntoIterator<Item = (Id, O::Value)>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        let values: ByOccurrence<_> = values
            .into_iter()
            .map(|(id, v)| (id, Arc::new(v)))
            .collect();
        for id in values.keys() {
            graph.get(*id)?;
        }
        let tick = self.ticks();
        // An evolution ends its own trial, after learning from this tick.
        let is_outermost = !self.state.is_trial();
        if is_outermost {
            self.begin();
        }
        self.state.evidence.observations.push(values);
        let run = |session: &mut Self| session.next_tick(graph, tick);
        concluded(self, run, |session, is_done| {
            if is_done {
                session.state.revisions.extend();
            }
            if is_outermost {
                session.end_tick(tick, is_done);
            }
        })
    }
    fn next_tick(&mut self, graph: &Graph<'_>, tick: u64) -> Result<Trace, Refusal<O::Error>> {
        let seeds: BTreeSet<Id> = match tick.checked_sub(1) {
            None => {
                let all = everything(&self.meter, graph, tick)?;
                return self.change_fully(graph, all);
            }
            // Anything else reads exactly what it read one tick ago, so it is
            // as current now as it was then.
            Some(last) => {
                let difference = between(&self.meter, self.graphs(graph).at(last)?.graph(), graph)?;
                let evidence = &self.state.evidence;
                let supplied = evidence.at(tick).chain(evidence.at(last));
                let delayed = self.state.delays.readers.iter().copied();
                let topics = &self.state.topics;
                let others = difference.changed.iter().chain(&difference.removed);
                let touched = others
                    .flat_map(|id| {
                        let (before, after) = (topics.of(*id, last), topics.of(*id, tick));
                        let is_rewritten = difference.rewritten.contains(id);
                        moved(before.collect(), &after.collect(), is_rewritten)
                    })
                    .collect();
                let seeds: BTreeSet<Id> = supplied
                    .chain(delayed)
                    .chain(self.state.stale.at(last))
                    .chain(topics.watchers(&touched, tick))
                    .chain(difference.changed)
                    .collect();
                self.clear(tick, &difference.removed);
                &seeds - &difference.removed
            }
        };
        self.change(graph, seeds.into_iter().map(|id| (tick, id)).collect())
    }
    /// Record that occurrences are absent at a tick.
    fn clear(&mut self, tick: u64, removed: &BTreeSet<Id>) {
        for id in removed {
            self.state.unmark((tick, *id));
            self.keep((tick, *id), None);
        }
    }
    fn keep(&mut self, place: Place, result: Option<Placed<O::Value>>) {
        if let Some(old) = self.state.set_result(place, result) {
            self.remember(old);
        }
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
        let correction = Correction::Replace(value.map(Arc::new));
        self.correct(graph, (tick, node), correction)
    }
    /// Let an observation no longer count. The operation is looked at as if
    /// nothing had been observed there. The record stays, and
    /// [`Session::reinstate`] makes it count again.
    pub fn withdraw(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.judge(graph, (tick, node), true)
    }
    /// Let a withdrawn observation count again.
    pub fn reinstate(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.judge(graph, (tick, node), false)
    }
    fn judge(
        &mut self,
        graph: &Graph<'_>,
        place: Place,
        is_withdrawn: bool,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        if self.state.evidence.recorded(place).is_none() {
            return Err(Error::Missing.into());
        }
        self.correct(graph, place, Correction::Withdraw(is_withdrawn))
    }
    fn correct(
        &mut self,
        graph: &Graph<'_>,
        place: Place,
        correction: Correction<O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        if place.0 >= self.ticks() {
            return Err(Error::Missing.into());
        }
        self.graphs(graph).at(place.0)?.node(place.1)?;
        self.attempt(|session| {
            session.state.correct(place, correction);
            session.change(graph, BTreeSet::from([place]))
        })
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
    /// Move to another revision in the same store. Only operations within
    /// reach of a difference are affected.
    pub fn revise(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        let before = Graph::open(graph.store(), self.revision())?;
        let difference = between(&self.meter, &before, graph)?;
        // A cold run could not supply a value to an occurrence that is gone.
        let is_gone = |id| difference.removed.contains(&id);
        if self.state.evidence.occurrences().any(is_gone) {
            return Err(Error::Missing.into());
        }
        let ticks = self.ticks();
        let trace = self.attempt(|session| {
            let watchers = session.follow_rows(graph, &difference, 0..FOREVER)?;
            session.state.fix_revision(graph.commit());
            if session.state.is_probe() {
                // Their results have to come back when the probe ends.
                (0..ticks).for_each(|tick| session.clear(tick, &difference.removed));
            }
            let Some(plan) = session.reorder(&before, graph, &difference)? else {
                return session.change_everywhere(graph);
            };
            let everywhere = |ids: BTreeSet<Id>| -> BTreeSet<Place> {
                let places = ids.into_iter();
                places
                    .flat_map(|id| (0..ticks).map(move |tick| (tick, id)))
                    .collect()
            };
            let mut changed = difference.changed.clone();
            changed.extend(&watchers);
            if session.can_stop() {
                // Otherwise all that follows from the target is looked at anyway.
                changed.extend(&plan.told);
            }
            let changed = everywhere(changed);
            session.change_and_hear(graph, changed, plan.heard, everywhere)
        })?;
        for id in difference.removed {
            self.state.results.forget(id);
            self.state.stale.forget(id);
        }
        Ok(trace)
    }
    /// Run one tick on another commit, or the next one if it is still to
    /// come. This marks what that can affect and runs nothing.
    pub(super) fn redirect(
        &mut self,
        tick: u64,
        graph: &Graph<'_>,
    ) -> Result<Difference, Refusal<O::Error>> {
        let before = *self.graphs(graph).at(tick)?.graph();
        let difference = between(&self.meter, &before, graph)?;
        if tick == self.ticks() {
            self.follow_rows(graph, &difference, tick..FOREVER)?;
            self.state.set_revision(tick, graph.commit());
            return Ok(difference);
        }
        let watchers = self.follow_rows(graph, &difference, tick..tick + 1)?;
        self.state.set_revision(tick, graph.commit());
        self.clear(tick, &difference.removed);
        // A later tick may have read a result that is gone now.
        let changed = difference.changed.iter().chain(&difference.removed);
        let ids = changed.chain(&watchers);
        let mut affected = self.downstream(graph, ids.map(|id| (tick, *id)).collect())?;
        affected.retain(|(at, id)| *at > tick || !difference.removed.contains(id));
        self.mark(affected);
        Ok(difference)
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
    /// Keep the order in step with an edited graph, except for what is heard
    /// from now on. Returns what else follows, or None if that ended the order.
    fn reorder(
        &mut self,
        before: &Graph<'_>,
        graph: &Graph<'_>,
        difference: &Difference,
    ) -> Result<Option<Plan>, Refusal<O::Error>> {
        let Some(order) = &self.state.order else {
            return Ok(Some(Plan::default()));
        };
        let plan = order.follow(&self.ops, &self.meter, before, graph, difference)?;
        let Some(mut plan) = plan else {
            self.state.drop_order();
            return Ok(None);
        };
        for (id, height) in std::mem::take(&mut plan.heights) {
            self.state.set_height(id, Some(height));
        }
        for id in &difference.removed {
            self.state.set_height(*id, None);
            self.state.set_heard(*id, false);
        }
        Ok(Some(plan))
    }
    fn hear(&mut self, heard: &BTreeSet<Id>) {
        heard.iter().for_each(|id| self.state.set_heard(*id, true));
    }
    /// Follow a change after which some provenance is needed that was not kept.
    fn change_and_hear(
        &mut self,
        graph: &Graph<'_>,
        mut seeds: BTreeSet<Place>,
        heard: BTreeSet<Id>,
        everywhere: impl Fn(BTreeSet<Id>) -> BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        if heard.is_empty() {
            return self.change(graph, seeds);
        }
        if self.can_stop() {
            self.hear(&heard);
            seeds.extend(everywhere(heard));
            return self.change_values(graph, seeds);
        }
        // Whatever the change does not reach keeps its result. Only the
        // provenance has to be found, before anything asks for it.
        let mut affected = self.downstream(graph, seeds)?;
        let places = &everywhere(heard.clone()) - &affected;
        let graphs = self.graphs(graph);
        let (found, missing) = trail::provenances(&self.context(&graphs), places)?;
        self.hear(&heard);
        for (place, placed) in found {
            self.keep(place, Some(placed));
        }
        // Something behind these was released or is in doubt.
        affected.extend(self.downstream(graph, missing)?);
        self.change_affected(graph, affected)
    }
    /// Look at every result at every tick again.
    fn change_everywhere(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        let mut all = BTreeSet::new();
        for tick in 0..self.ticks() {
            all.extend(everything::<O::Error>(&self.meter, graph, tick)?);
        }
        self.change_fully(graph, all)
    }
    fn downstream(
        &self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        let longest = self.state.delays.longest;
        let graphs = self.graphs(graph);
        let ticks = self.ticks();
        let affected = downstream(&self.ops, &self.meter, &graphs, seeds, ticks, longest)?;
        Ok(affected)
    }
    /// Put results in doubt and return those that were not before.
    fn mark(&mut self, places: impl IntoIterator<Item = Place>) -> Vec<Place> {
        let marked = self.state.mark(places);
        self.meter.invalidated(marked.len());
        marked
    }
    /// Follow a change from where it begins. If this fails, the trial that it
    /// is part of must be taken back.
    fn change(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        match self.can_stop() {
            true => self.change_values(graph, seeds),
            false => self.change_fully(graph, seeds),
        }
    }
    /// Whether a change has to be followed only as far as it can be told.
    fn can_stop(&self) -> bool {
        self.state.order.is_some()
            && self.evaluation == Evaluation::Eager
            && self.state.stale.is_empty()
            && !self.meter.bounds_logical_work()
    }
    /// Compute what a change reaches, as far as it changes values, or provenance
    /// that something depends on. All of a tick comes before the next, and within it lower operations come first,
    /// so whatever is computed has all its inputs.
    fn change_values(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        // Something replaced in one wave may be needed in a later one.
        self.memo.keep_all();
        let (lookups, ticks) = (Lookups::new(*graph), self.ticks());
        let height = |session: &Self, id| session.state.order.as_ref().map(|o| o.height(id));
        let mut todo: BTreeMap<_, BTreeSet<Place>> = BTreeMap::new();
        for place in seeds {
            let level = (place.0, height(self, place.1));
            todo.entry(level).or_default().insert(place);
        }
        let (mut listed, mut trace) = (Listed::default(), Trace::default());
        let mut limits = self.limits;
        while let Some((_, wave)) = todo.pop_first() {
            let before: Vec<_> = wave
                .iter()
                .map(|place| (*place, self.shown(*place)))
                .collect();
            self.mark(wave.iter().copied());
            let size = wave.len();
            trace.extend(self.evaluate_within(graph, wave, limits)?);
            limits.operations = limits.operations.saturating_sub(size);
            for (place, before) in before {
                let after = self.shown(place);
                if after == before {
                    continue;
                }
                let is_new_value = after.value != before.value;
                for reader in listed.of(&self.ops, &self.meter, &lookups, place.1)? {
                    let tick = place.0.saturating_add(reader.delay);
                    let is_told = reader.is_told || self.traces().covers(reader.id);
                    if tick < ticks && (is_new_value || is_told) {
                        let level = (tick, height(self, reader.id));
                        todo.entry(level).or_default().insert((tick, reader.id));
                    }
                }
            }
        }
        Ok(trace)
    }
    fn shown(&self, place: Place) -> Shown {
        let kept = self.state.results.at(place);
        let origin = self.state.results.origin(place);
        Shown {
            value: kept.map(|kept| match &kept.held {
                Held::Value { identity, .. } => Some(*identity),
                Held::Pending(_) => None,
            }),
            provenance: origin
                .filter(|_| self.traces().covers(place.1))
                .map(|origin| origin.provenance),
        }
    }
    /// Mark everything downstream as stale, and compute it now if eager.
    fn change_fully(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let affected = self.downstream(graph, seeds)?;
        self.change_affected(graph, affected)
    }
    /// The same for a set that has everything downstream of it already.
    fn change_affected(
        &mut self,
        graph: &Graph<'_>,
        affected: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.mark(affected.iter().copied());
        if self.evaluation == Evaluation::OnDemand {
            return Ok(Trace::default());
        }
        self.evaluate(graph, affected)
    }
    fn evaluate(
        &mut self,
        graph: &Graph<'_>,
        wanted: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.evaluate_within(graph, wanted, self.limits)
    }
    fn evaluate_within(
        &mut self,
        graph: &Graph<'_>,
        wanted: BTreeSet<Place>,
        limits: Limits,
    ) -> Result<Trace, Refusal<O::Error>> {
        let fresh = pass::run(&self.context(&self.graphs(graph)), limits, wanted)?;
        let mut trace = Trace::default();
        for (place, done) in fresh {
            trace.record(place, &done);
            self.state.unmark(place);
            let (kept, provenance) = (done.kept, done.provenance);
            self.keep(place, Some(Placed { kept, provenance }));
        }
        Ok(trace)
    }
}
