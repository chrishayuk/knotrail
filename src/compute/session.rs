//! A computation that follows a graph through revisions and observations.
use super::{
    budget::{Spent, Work},
    check,
    index::Base,
    log::{Note, Saved},
    memo::{Memo, Recall},
    meter::Meter,
    order::Order,
    revisions::Graphs,
    state::State,
    step::{Context, Traces},
    timeline::{Held, Kept, Placed},
    topics::{AsksEditor, Declared},
    trace::Trace,
    trail,
    unwind::concluded,
    Absent, Mismatch, Operations, Options, Place, Refusal, Unindexed, Wait,
};
#[cfg(feature = "sqlite")]
use super::{
    evidence::Evidence,
    tables::{Lost, Span, Spans},
};
use crate::{ordered2::Graph, Error, Hex, Id, Pin};
use std::{collections::BTreeSet, fmt, sync::Arc};

mod change;
#[cfg(all(test, feature = "sqlite"))]
mod cost;
mod edit;
mod read;
#[cfg(test)]
mod settled;

/// Where it stands. Results are read with its methods.
impl<O: Operations> fmt::Debug for Session<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("revision", &Hex(&self.revision()))
            .field("ticks", &self.ticks())
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}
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
    options: Options,
    state: State<O::Value>,
    memo: Memo<O::Value>,
    archive: Option<Arc<dyn Recall<O::Value>>>,
    meter: Meter,
    /// Whether an evolution decides where one call ends and the next begins.
    is_driven: bool,
    /// How an evolution asks who can edit the graph.
    asks_editor: Option<AsksEditor<O>>,
    /// Whether all calls count as one, because the log is followed again.
    is_remaking: bool,
    /// What this call of an evolution put in doubt, or would have. Nothing is
    /// followed through these twice. Whoever computes with each change computes
    /// them once the graphs are known.
    affected: BTreeSet<Place>,
}
impl<O: Operations> Session<O> {
    /// Follow a graph from before its first tick. Nothing runs yet, but without
    /// an [index](Options::index) this looks at every use once. That is the first call that [`Options::budget`]
    /// bounds: every use counts as a physical read, and [`super::Budget::stop`] is
    /// asked before each row.
    pub fn new(ops: O, graph: &Graph<'_>, options: Options) -> Result<Self, Refusal<O::Error>> {
        let mut session = Self::blank(ops, graph, options);
        if let Err(why) = session.open_index(graph) {
            if session.options.needs_index {
                return Err(Refusal::Unindexed(why));
            }
            session.declare(graph)?;
        }
        Ok(session)
    }
    /// Use the index that the options name, if it fits.
    fn open_index(&mut self, graph: &Graph<'_>) -> Result<(), Unindexed> {
        let pin = self.options.index.ok_or(Unindexed::Unnamed)?;
        let (base, longest) = Base::open(&self.ops, graph, pin)?;
        self.state.base = Some(base);
        self.state.lengthen(longest);
        Ok(())
    }
    /// Who can edit this graph, if the index says so.
    pub(super) fn indexed_editors(&self, graph: &Graph<'_>) -> Result<Vec<Id>, Unindexed> {
        let base = self.state.base.as_ref().ok_or(Unindexed::Unnamed)?;
        let editors = base.editors(graph).map_err(|_| Unindexed::Damaged)?;
        editors.ok_or(Unindexed::NoEditors)
    }
    /// Whether this rests on an [index](Options::index) and so has not asked the
    /// consumer about every occurrence.
    pub fn is_indexed(&self) -> bool {
        self.state.base.is_some()
    }
    /// Go on without the index, for example after a call was refused because a
    /// part of it is lost or damaged. This asks the consumer about every
    /// occurrence that the session does not know yet.
    pub fn forget_index(&mut self, graph: &Graph<'_>) -> Result<(), Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        if self.state.base.is_some() {
            self.declare(graph)?;
            self.state.base = None;
        }
        Ok(())
    }
    fn blank(ops: O, graph: &Graph<'_>, options: Options) -> Self {
        let mut meter = Meter::default();
        meter.set_budget(options.budget.clone());
        Self {
            ops,
            state: State::new(graph.commit(), options.budget.logical),
            memo: Memo::new(options.remembered),
            archive: None,
            meter,
            is_driven: false,
            asks_editor: None,
            is_remaking: false,
            affected: BTreeSet::new(),
            options,
        }
    }
    /// Note what every occurrence declares. Asks before looking at a number of
    /// uses.
    fn declare(&mut self, graph: &Graph<'_>) -> Result<(), Refusal<O::Error>> {
        graph.visit_rows(|node, row| {
            self.meter.read(row.uses().len())?;
            // Whatever an edit changed has been asked about since.
            let is_known = |base: &Base| base.is_known(node.id);
            if !self.state.base.as_ref().is_some_and(is_known) {
                let declared = Declared::of(&self.ops, &node, row.uses());
                self.state.know(node.id, &declared);
            }
            Ok(())
        })
    }
    /// Continue from saved evidence, with nothing computed yet.
    #[cfg(feature = "sqlite")]
    pub(super) fn resume(
        ops: O,
        graph: &Graph<'_>,
        options: Options,
        evidence: Evidence<O::Value>,
        archive: Option<Arc<dyn Recall<O::Value>>>,
    ) -> Result<Self, Refusal<O::Error>> {
        let mut session = Self::new(ops, graph, options)?;
        if evidence.ticks() > 0 {
            let (count, _) = graph.counts()?;
            session.state.doubt_everything(graph.commit(), count);
        }
        session.state.revisions =
            super::revisions::Revisions::fixed(graph.commit(), evidence.ticks());
        session.state.evidence = evidence;
        session.archive = archive;
        Ok(session)
    }
    /// Run each tick on a commit of its own, last the one for the next tick, while
    /// nothing is known of any.
    #[cfg(feature = "sqlite")]
    pub(super) fn run_on(
        &mut self,
        store: &crate::ordered2::Store<'_>,
        commits: &[Pin],
    ) -> Result<(), Refusal<O::Error>> {
        for (tick, commits) in (1..).zip(commits.windows(2)) {
            if commits[0] != commits[1] {
                self.redirect_rest(tick, &Graph::open(store, commits[1])?)?;
            }
        }
        Ok(())
    }
    /// Take over what a save says of results. What it does not vouch for stays in
    /// doubt.
    #[cfg(feature = "sqlite")]
    pub(super) fn restore(&mut self, turn: i64, spans: Spans<O::Value>) {
        let state = &mut self.state;
        let ticks = state.evidence.ticks();
        let changes = state.dirty.changes();
        state.dirty.saved(turn, changes);
        // What was computed to get here may have no row that says so. The next save
        // writes one.
        for node in state.results.nodes() {
            state.dirty.note(node, 0, u64::MAX, ticks);
        }
        // A damaged row can be in the place of another one, or belong nowhere. The
        // next save writes all of them.
        let mut held = spans.iter().flat_map(|(_, spans)| spans).map(|s| &s.held);
        if held.any(|held| matches!(held, Err(Lost::Damaged))) {
            state.dirty.everything();
        }
        for (node, spans) in spans {
            // Something was computed to get here, so it says already what holds.
            let is_known = state.results.has_runs(node);
            let mut whole = vec![];
            for Span { first, until, held } in spans {
                match held {
                    Ok(placed) if !is_known && first < ticks => {
                        state.settle_between(node, first, until);
                        whole.push((first, until, placed));
                    }
                    _ => state.dirty.note(node, first, until, ticks),
                }
            }
            state.results.restore(node, whole);
        }
    }
    #[cfg(feature = "sqlite")]
    pub(super) fn state_mut(&mut self) -> &mut State<O::Value> {
        &mut self.state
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
    /// How this session works.
    pub fn options(&self) -> &Options {
        &self.options
    }
    /// Work in another way from the next call on. This runs nothing by itself.
    /// After a time on demand, call [`Session::settle`] to catch up.
    ///
    /// ```
    /// # use knotrail::compute::{Budget, Operations, Session};
    /// # fn bound<O: Operations>(session: &mut Session<O>, budget: Budget) {
    /// session.change_options(|options| options.budget = budget);
    /// # }
    /// ```
    pub fn change_options(&mut self, change: impl FnOnce(&mut Options)) {
        // If this panics, nothing has changed.
        let mut options = self.options.clone();
        change(&mut options);
        self.meter.set_budget(options.budget.clone());
        self.options = options;
        self.memo.resize(self.options.remembered);
    }
    /// On demand in an evolution, because results must wait for the graph that
    /// they run on.
    fn evaluation(&self) -> Evaluation {
        match self.is_driven {
            true => Evaluation::OnDemand,
            false => self.options.evaluation,
        }
    }
    /// What the last call spent, also if it was refused.
    pub fn spent(&self) -> Spent {
        self.meter.spent()
    }
    pub(super) fn meter(&self) -> &Meter {
        &self.meter
    }
    /// Let several calls count as one, until [`Session::restart`].
    pub(super) fn drive(&mut self, asks_editor: AsksEditor<O>) {
        self.is_driven = true;
        self.asks_editor = Some(asks_editor);
    }
    /// Whether an evolution decides on which graph each tick runs.
    #[cfg(feature = "sqlite")]
    pub(super) fn is_driven(&self) -> bool {
        self.is_driven
    }
    pub(super) fn restart(&mut self) {
        if !self.is_remaking {
            self.meter.restart();
        }
        self.affected.clear();
    }
    fn start_call(&mut self) {
        if !self.is_driven {
            self.restart();
        }
    }
    /// Stop following a change where it leaves a value as it was, and keep
    /// provenance only where a use that depends on history can tell. There a
    /// change of provenance alone is still followed. This looks at every use.
    /// Returns false and changes nothing if undelayed uses form a cycle, even
    /// one that is never selected, or if ticks run on different commits.
    ///
    /// Results, causes and statuses are the same as without it. Until
    /// [`Session::trace_provenance`], [`Session::provenance`] is None for all
    /// others, which [`Session::find_provenance`] works out, and a trace leaves
    /// out what a change did not reach. Logical work then counts
    /// only what was reached. So a change is still followed all the way
    /// while a [budget](Options::budget) bounds logical work, and also on the first tick, on
    /// demand and while any result is in doubt.
    ///
    /// An edit that adds a use that depends on history finds the provenance
    /// behind it in the same call. One that adds such a cycle ends this. That
    /// call looks at every result again to find its provenance.
    pub fn skip_provenance(&mut self, graph: &Graph<'_>) -> Result<bool, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        if self.is_driven || !self.state.revisions.is_fixed() {
            return Ok(false);
        }
        self.state.order = match self.indexed_order(graph) {
            Some(order) => Some(order),
            None => Order::of(&self.ops, &self.meter, graph)?,
        };
        self.state.dirty.everything();
        Ok(self.state.order.is_some())
    }
    /// The order that an index holds, if it fits and is whole.
    fn indexed_order(&self, graph: &Graph<'_>) -> Option<Order> {
        let index = super::OrderIndex::open(graph.store(), self.options.order?).ok()?;
        let fits = (index.state(), index.version()) == (graph.state(), self.ops.version());
        fits.then(|| index.order().ok()).flatten()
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
    /// Bytes of superseded results held. See [`Options::remembered`].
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
    /// Let go of what a save has written. Call this once the save is certain,
    /// so after its transaction is committed. Until then every entry stays here,
    /// and the next save is refused if this was left out.
    ///
    /// Refused as [`Error::Stale`] if it is not the next save of this session.
    pub fn hand_over(&mut self, saved: Saved) -> Result<(), Error> {
        #[cfg(feature = "sqlite")]
        let turn = saved.turn();
        self.state.notes.hand_over(saved)?;
        #[cfg(feature = "sqlite")]
        if let Some((turn, changes)) = turn {
            self.state.dirty.saved(turn, changes);
        }
        Ok(())
    }
    /// Entries that no save has taken yet, without the first one.
    pub fn unsaved(&self) -> usize {
        self.state.notes.unsaved().len()
    }
    /// Follow a log again. Every call until [`Session::made`] counts as one.
    pub(super) fn make(&mut self) {
        self.is_remaking = true;
    }
    /// Forget what following an entry noted, since the log has it.
    pub(super) fn followed(&mut self) {
        self.state.notes.clear();
    }
    /// End what [`Session::make`] began, and work as the caller wants.
    pub(super) fn made(&mut self, options: Options, saved: Saved, base: (Pin, Option<Work>)) {
        self.is_remaking = false;
        self.affected.clear();
        self.state.notes.made(saved, base);
        self.change_options(|now| *now = options);
    }
    pub(super) fn tell(&mut self, note: Note<O::Value>) {
        self.state.tell(note);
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
            true => self.state.accept(added, self.options.budget.logical),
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
    fn follows(&self, graph: &Graph<'_>) -> bool {
        graph.commit() == self.revision()
    }
    pub(super) fn follow(&self, graph: &Graph<'_>) -> Result<(), Refusal<O::Error>> {
        match self.follows(graph) {
            true => Ok(()),
            false => Err(Refusal::OtherGraph),
        }
    }
    pub(super) fn graphs<'r, 'g>(&'r self, graph: &Graph<'g>) -> Graphs<'r, 'g> {
        Graphs::new(*graph, &self.state.revisions, self.state.base.as_ref())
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
            return Err(Absent::Tick(tick).into());
        }
        let at = *self.graphs(graph).at(tick)?.graph();
        let mut wanted = BTreeSet::new();
        for id in nodes {
            let unknown = Absent::Occurrence { node: id, tick };
            Refusal::unless(at.get(id), unknown.into())?;
            if self.state.stale.contains((tick, id)) {
                wanted.insert((tick, id));
            }
        }
        self.evaluate(graph, wanted)
    }
    /// Establish what this call of an evolution affected, and what is in doubt
    /// at a tick that it added. Anything else that was in doubt already, because
    /// it was released or has just been resumed, waits until something needs it.
    pub(super) fn settle_affected(
        &mut self,
        graph: &Graph<'_>,
        added: Option<u64>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let mut wanted = std::mem::take(&mut self.affected);
        // What an earlier graph had and the final one lacks is not in doubt.
        wanted.retain(|place| self.state.stale.contains(*place));
        if let Some(tick) = added {
            let in_doubt = self.in_doubt_at_last(graph)?;
            wanted.extend(in_doubt.into_iter().map(|id| (tick, id)));
        }
        self.evaluate(graph, wanted)
    }
    /// Establish every result at every tick. If this is refused or panics, what
    /// it established before may stay. All of that holds.
    pub fn settle(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        self.noted(|session| {
            let whole = session.in_doubt_everywhere(graph)?;
            let stale = session.state.stale.places(session.ticks(), &whole);
            session.evaluate(graph, stale.collect())
        })
    }
    /// Every occurrence that is in doubt at each tick because nobody asked for
    /// it yet. The graph lists them, so only a call that really goes through all
    /// of them asks this.
    fn in_doubt_everywhere(&self, graph: &Graph<'_>) -> Result<Vec<Id>, Refusal<O::Error>> {
        let mut nodes = vec![];
        let Some(commit) = self.state.stale.listed_in() else {
            return Ok(nodes);
        };
        Graph::open(graph.store(), commit)?.visit_nodes(|node| {
            self.meter.proceed()?;
            nodes.extend(Some(node.id).filter(|id| self.state.stale.is_everywhere(*id)));
            Ok::<_, Refusal<O::Error>>(())
        })?;
        Ok(nodes)
    }
    /// Every occurrence that is in doubt at the last tick, in no particular
    /// order.
    fn in_doubt_at_last(&self, graph: &Graph<'_>) -> Result<Vec<Id>, Refusal<O::Error>> {
        let mut nodes = self.in_doubt_everywhere(graph)?;
        nodes.extend(self.state.stale.at_last());
        Ok(nodes)
    }
    /// Give up results at ticks before the given one to save memory. They are
    /// computed again if something needs them. Evidence is always kept.
    ///
    /// This looks at every occurrence each time, whatever it gives up, and no
    /// budget bounds it. So release many ticks at once rather than one after
    /// every tick.
    pub fn release(&mut self, graph: &Graph<'_>, before: u64) -> Result<(), Error> {
        if !self.follows(graph) {
            return Err(Error::Stale);
        }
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
    /// [limit on operations](Options::operations) covers all of it.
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
        if let Some(tick) = ticks.iter().find(|tick| **tick >= self.ticks()) {
            return Err(Absent::Tick(*tick).into());
        }
        check::run(
            &self.context(&self.graphs(graph)),
            self.options.limits(),
            ticks,
        )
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
            schedule: self.options.schedule,
            traces: self.traces(),
            asks_editor: self.asks_editor,
        }
    }
    fn traces(&self) -> Traces<'_> {
        self.state.order.as_ref().map_or(Traces::All, Traces::Heard)
    }
}
