//! A computation that follows a graph through revisions and observations.
use super::{
    budget::{Spent, Work},
    check,
    evidence::Evidence,
    index::Base,
    log::{Note, Saved, Standings, Subject},
    memo::{Memo, Recall},
    meter::Meter,
    order::Order,
    revisions::{Graphs, Opened},
    rows::Rows,
    state::State,
    step::{Context, Traces},
    timeline::{Held, Kept, Placed},
    topics::Declared,
    trace::Trace,
    trail,
    unwind::concluded,
    window::Window,
    Absent, Checked, Operations, Options, Place, Refusal, Unindexed, Wait,
};
use crate::{
    ordered2::{Graph, Lookups},
    Error, Hex, Id, Pin,
};
use std::{
    collections::BTreeSet,
    fmt,
    sync::{atomic::AtomicBool, Arc},
};

#[cfg(feature = "sqlite")]
mod based;
mod before;
mod change;
mod checkpoint;
#[cfg(all(test, feature = "sqlite"))]
mod cost;
mod doubt;
mod edit;
mod held;
#[cfg(test)]
pub(super) mod known;
#[cfg(test)]
mod loses;
#[cfg(feature = "sqlite")]
mod opened;
mod read;
#[cfg(test)]
mod settled;
mod sliced;

pub use held::Settling;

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
    /// It has one of the two, but not here: this session was made again from its
    /// [log](super::Log), or [`Options::held_ticks`] left no room for it. Nothing has
    /// asked for this result since. [`Session::demand`] brings it back.
    Lost,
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
    /// What trials read of the graph.
    rows: Rows,
    /// What is saved, to look for results there.
    saved: Option<Arc<dyn Recall<O::Value>>>,
    meter: Meter,
    /// Whether an evolution decides where one call ends and the next begins.
    is_driven: bool,
    /// Whether all calls count as one, because the log is followed again.
    is_remaking: bool,
    /// The number of ticks before the checkpoint that this was made from, or zero.
    went_on_from: u64,
    /// What this call of an evolution put in doubt, or would have. Nothing is
    /// followed through these twice. Whoever computes with each change computes
    /// them once the graphs are known.
    affected: BTreeSet<Place>,
    doubt: doubt::Doubt,
    /// Where the last [`Session::settle`] ended, if it was refused.
    settling: Option<Settling>,
    /// What that one held, to go on with.
    front: Option<Window<O::Value>>,
    /// What the call under way can still read of ticks whose results do not stay.
    window: Window<O::Value>,
    /// Where a test lets go of what was asked for, as a fault here would.
    #[cfg(test)]
    loses: Option<loses::When>,
}
/// At which results an evolution looks to know which graph follows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    /// Those that this call put in doubt.
    Affected,
    /// All that are in doubt, since the graphs that were recorded do not count.
    InDoubt,
    /// Every one, since a graph may have been learned from a wrong result that was
    /// computed again since then and is in doubt no more.
    All,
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
        self.know_everything(graph)
    }
    /// Ask about every occurrence that only an index knows, and go on without it.
    fn know_everything(&mut self, graph: &Graph<'_>) -> Result<(), Refusal<O::Error>> {
        if self.state.base.is_some() {
            self.declare(graph)?;
            self.state.base = None;
        }
        Ok(())
    }
    fn blank(ops: O, graph: &Graph<'_>, options: Options) -> Self {
        let mut meter = Meter::default();
        meter.set_limits(&options);
        Self {
            ops,
            state: State::new(graph.commit(), options.budget.logical),
            memo: Memo::new(options.remembered),
            rows: Rows::default(),
            saved: None,
            meter,
            is_driven: false,
            #[cfg(test)]
            loses: None,
            is_remaking: false,
            went_on_from: 0,
            affected: BTreeSet::new(),
            doubt: doubt::Doubt::default(),
            settling: None,
            front: None,
            window: Window::default(),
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
    pub(super) fn resume(
        ops: O,
        graph: &Graph<'_>,
        options: Options,
        evidence: Evidence<O::Value>,
        saved: Option<Arc<dyn Recall<O::Value>>>,
    ) -> Result<Self, Refusal<O::Error>> {
        let mut session = Self::new(ops, graph, options)?;
        session.supply(graph, evidence)?;
        session.saved = saved;
        Ok(session)
    }
    /// Take over evidence, with every tick on this graph and all in doubt.
    fn supply(
        &mut self,
        graph: &Graph<'_>,
        evidence: Evidence<O::Value>,
    ) -> Result<(), Refusal<O::Error>> {
        if evidence.ticks() > 0 {
            let (count, _) = graph.counts()?;
            self.state.doubt_everything(graph.commit(), count);
        }
        self.state.revisions = super::revisions::Revisions::fixed(graph.commit(), evidence.ticks());
        self.state.evidence = evidence;
        Ok(())
    }
    /// The same for an evolution that started from another commit at some time and learned
    /// everything anew there. An index can describe the first commit or that one.
    pub(super) fn resume_anew(
        ops: O,
        first: Option<&Graph<'_>>,
        graph: &Graph<'_>,
        options: Options,
        evidence: Evidence<O::Value>,
    ) -> Result<Self, Refusal<O::Error>> {
        let Some(first) = first.filter(|_| options.index.is_some()) else {
            return Self::resume(ops, graph, options, evidence, None);
        };
        let mut session = Self::blank(ops, first, options);
        if session.open_index(first).is_err() {
            return Self::resume(session.ops, graph, session.options, evidence, None);
        }
        session.supply(first, evidence)?;
        session.redirect_rest(0, graph)?;
        Ok(session)
    }
    /// Run the ticks on these commits, each from its tick on, while nothing is known
    /// of any. This compares each commit with the one before it.
    pub(super) fn run_on(
        &mut self,
        store: &crate::ordered2::Store<'_>,
        commits: &[(u64, Pin)],
    ) -> Result<(), Refusal<O::Error>> {
        for (tick, pin) in &commits[1..] {
            self.redirect_rest(*tick, &Graph::named(store, *pin)?)?;
        }
        Ok(())
    }
    /// The same without a look at any graph before the last two, for a session that was
    /// made from the first of these. **It knows its ticks only from that one on.** Whoever
    /// needs an earlier one is refused and sets the flag, and then nothing counts that came
    /// of this session. See [`super::past`].
    ///
    /// A limit on the ticks that are held keeps as many as the longest delay reads back. The
    /// delays are those of the whole graph at the first tick that is known and of all that is
    /// learned from there. **If one were missing, this could find differences that are not
    /// there,** since too much would be let go of. No case is known in which it confirms
    /// something that is wrong then. A false finding goes no further only because
    /// `Verified::counts` lets none from here count.
    pub(super) fn run_since(
        &mut self,
        store: &crate::ordered2::Store<'_>,
        commits: &[(u64, Pin)],
        asked: Arc<AtomicBool>,
    ) -> Result<(), Refusal<O::Error>> {
        let (last, before) = commits.split_last().ok_or(Error::Missing)?;
        let Some((since, _)) = before.last() else {
            return Ok(());
        };
        for (tick, pin) in before {
            self.state.revisions.set_from(*tick, *pin);
        }
        // Unavailable is not absent: whatever is not there of an earlier tick is in doubt and
        // not settled, also of an occurrence that nobody names here.
        self.state.stale.known_since(*since);
        self.state.topics.known_since(*since);
        self.meter.known_since(*since, asked);
        self.redirect_rest(last.0, &Graph::named(store, last.1)?)?;
        #[cfg(test)]
        if known::MISSES_DELAYS.get() {
            self.state.delays.longest = 0;
        }
        Ok(())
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
        self.meter.set_limits(&options);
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
    /// What the last call spent, also if it was refused. For one that was refused for its
    /// budget, that is up to where it stopped, which can depend on what had to be restored.
    /// Which budget is enough and what a finished call is charged do not.
    pub fn spent(&self) -> Spent {
        self.meter.spent()
    }
    #[cfg(feature = "sqlite")]
    pub(super) fn went_on_from(&self) -> u64 {
        self.went_on_from
    }
    pub(super) fn meter(&self) -> &Meter {
        &self.meter
    }
    /// Let several calls count as one, until [`Session::restart`].
    pub(super) fn drive(&mut self) {
        self.is_driven = true;
    }
    /// Whether an evolution decides on which graph each tick runs.
    pub(super) fn subject(&self) -> Subject {
        match self.is_driven {
            true => Subject::Evolution,
            false => Subject::Session,
        }
    }
    pub(super) fn restart(&mut self) {
        if !self.is_remaking {
            self.meter.restart();
        }
        self.affected.clear();
        self.forget_beside();
    }
    /// End what a call held only for itself or its caller: the window, with all that was taken
    /// in beforehand, and what it handed out. **Whatever begins, ends or takes back a call or a
    /// probe goes through here.** What is known to have run follows [`State`], where every
    /// call and probe ends, too.
    fn forget_beside(&mut self) {
        self.state.forget_asked();
        self.window = Window::default();
    }
    fn start_call(&mut self) {
        if !self.state.is_probe() {
            self.rows.begin(self.revision());
            if self.ticks() == 0 {
                // A first tick reads the whole graph, and the next one may need little of it.
                self.rows.end();
            }
        }
        if !self.is_driven {
            self.notice();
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
        self.state.order = Order::of(&self.ops, &self.meter, graph)?;
        self.state.dirty.everything();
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
    /// Bytes of superseded results held. See [`Options::remembered`].
    pub fn remembered(&self) -> usize {
        self.memo.held()
    }
    /// The commit of any tick, the one still to come included.
    pub(super) fn pin(&self, tick: u64) -> Result<Pin, Error> {
        self.state.revisions.at(tick).ok_or(Error::Missing)
    }
    /// The first tick from this one on where one of these occurrences has to be
    /// computed to know which graph follows. See [`Session::is_to_learn`].
    pub(super) fn next_to_learn(
        &self,
        tick: u64,
        nodes: &BTreeSet<Id>,
        which: Which,
    ) -> Option<u64> {
        match which {
            Which::Affected => {}
            Which::InDoubt => {
                let next = |id: &Id| self.state.stale.next(*id, tick);
                return nodes.iter().filter_map(next).min();
            }
            Which::All => return (!nodes.is_empty()).then_some(tick),
        }
        let mut places = self.affected.range((tick, 0)..);
        let place = places.find(|(_, id)| nodes.contains(id));
        place.map(|(tick, _)| *tick)
    }
    /// Whether one of these occurrences has to be computed at a tick to know which
    /// graph follows.
    pub(super) fn is_to_learn(&self, tick: u64, nodes: &BTreeSet<Id>, which: Which) -> bool {
        let mut places = nodes.iter().map(|id| (tick, *id));
        places.any(|place| match which {
            Which::Affected => self.state.stale.contains(place) && self.affected.contains(&place),
            Which::InDoubt => self.state.stale.contains(place),
            Which::All => true,
        })
    }
    /// Whether something at a tick is in doubt at any of these occurrences, and not
    /// only because it was lost.
    pub(super) fn is_in_doubt(&self, tick: u64, nodes: &BTreeSet<Id>) -> bool {
        let state = &self.state;
        let mut places = nodes.iter().map(|id| (tick, *id));
        places.any(|place| state.stale.contains(place) && !state.is_lost(place))
    }
    pub(super) fn state(&self) -> &State<O::Value> {
        &self.state
    }
    /// Let go of what a save has written. Call this once the save is certain,
    /// so after its transaction is committed. Until then every entry stays here,
    /// and the next save is refused if this was left out.
    ///
    /// If another session of the repository found since that a checkpoint of its own
    /// was wrong, every result here is given up too, since both share results by
    /// their cause. The next call that needs one computes it again.
    ///
    /// Refused as [`Error::Stale`] if it is not the next save of this session.
    pub fn hand_over(&mut self, saved: Saved) -> Result<(), Error> {
        #[cfg(feature = "sqlite")]
        let found = saved.derived().zip(saved.verdict());
        self.state.notes.hand_over(saved)?;
        #[cfg(feature = "sqlite")]
        if let Some((written, verdict)) = found {
            self.state.saved(written);
            self.state.is_lent = true;
            if verdict.had_others || verdict.refuted.is_some() && !verdict.is_sound {
                self.give_up();
            }
            self.judged(&verdict);
        }
        Ok(())
    }
    /// Give up every result, wherever it is remembered.
    fn give_up(&mut self) {
        self.state.give_up();
        self.memo.clear();
        // Whatever is here from now on was computed or taken after this.
        self.state.taken = Default::default();
    }
    /// The number of entries and the digest of the last one in the last save that
    /// was handed over, or in the log that this was made from.
    pub fn last_save(&self) -> Option<(u64, Pin)> {
        let (_, entries, last) = self.state.notes.end()?;
        Some((entries, last))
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
    pub(super) fn made(
        &mut self,
        options: Options,
        saved: Saved,
        base: (Pin, Option<Work>),
        standings: Standings,
    ) {
        self.is_remaking = false;
        self.affected.clear();
        self.state.notes.made(saved, base, standings);
        // From here on a call pays only for what it puts in doubt itself.
        self.state.lose();
        self.change_options(|now| *now = options);
    }
    /// Whether a call can be charged for a result that is only [lost](Status::Lost). That
    /// is so after an opening if the repository cannot tell any more which of them there
    /// were, for example after a recovery. Such a call takes more than in a session that
    /// never stopped, and less only by what the opening itself established, from a checkpoint
    /// or by learning graphs again. [`Session::settle`] ends it step by step.
    pub fn owes(&self) -> bool {
        !self.state.lost.owed().is_empty()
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
                // Otherwise it would count as one of the ticks to hold.
                added
                    .into_iter()
                    .for_each(|tick| self.state.drop_tick(tick));
            }
        }
        self.forget_beside();
        self.drop_old();
        self.memo.trim();
    }
    /// End what [`Session::begin`] started before a new tick.
    pub(super) fn end_tick(&mut self, tick: u64, is_kept: bool) {
        self.conclude(Some(tick), is_kept);
    }
    fn current(&self, tick: u64, node: Id) -> Option<&Kept<O::Value>> {
        self.state.current((tick, node))
    }
    pub(super) fn begin_probe(&mut self) {
        self.rows.begin(self.revision());
        self.forget_beside();
        self.state.begin_probe();
    }
    /// Take back what a probe did. Its results are remembered, since the caller
    /// may well do the same thing for good.
    pub(super) fn end_probe(&mut self) {
        self.rows.end();
        let mut dropped = vec![];
        let changes = self.state.end_probe(|kept| dropped.push(kept));
        dropped.into_iter().for_each(|kept| self.remember(kept));
        self.meter.undid(changes);
        self.forget_beside();
        self.drop_old();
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
        self.graphs_of(Opened::own(*graph))
    }
    /// The same with what was read of the graph already.
    fn graphs_in<'r, 'g>(&'r self, graph: &'r Lookups<'g>) -> Graphs<'r, 'g> {
        self.graphs_of(Opened::Shared(graph))
    }
    fn graphs_of<'r, 'g>(&'r self, open: Opened<'r, 'g>) -> Graphs<'r, 'g> {
        let base = self.state.base.as_ref();
        Graphs::new(open, &self.state.revisions, &self.rows, base)
    }
    fn keep(&mut self, place: Place, result: Option<Placed<O::Value>>) {
        if let Some(old) = self.state.set_result(place, result) {
            self.remember(old);
        }
    }
    /// See [`State::establish`].
    fn establish_at(&mut self, place: Place, placed: Placed<O::Value>) {
        if let Some(old) = self.state.establish(place, placed) {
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
        match self.state.is_probe() || self.is_windowed() {
            true => self.attempt(run),
            false => {
                let done = run(self);
                self.drop_old();
                done
            }
        }
    }
    /// Establish results at one tick, running only what they need.
    ///
    /// They can be read until the next call, also at a tick that
    /// [`Options::held_ticks`] leaves no room for.
    pub fn demand(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        let nodes: BTreeSet<Id> = nodes.into_iter().collect();
        let (trace, asked) = self.noted(|session| {
            let trace = session.establish(graph, tick, nodes.iter().copied())?;
            Ok((trace, session.state.take_asked()))
        })?;
        self.state.hand_out(asked);
        Ok(trace)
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
        let mut asked = vec![];
        for id in nodes {
            asked.push(id);
            let unknown = Absent::Occurrence { node: id, tick };
            Refusal::unless(at.occurrence(id), unknown.into())?;
            if self.state.stale.contains((tick, id)) {
                wanted.insert((tick, id));
            }
        }
        self.window.handed.clear();
        self.window.asked = wanted.clone();
        let trace = self.evaluate(graph, wanted)?;
        self.hand_out(tick, asked.clone());
        #[cfg(test)]
        self.lose(loses::When::Unchecked);
        // Whoever asked reads them next, and would take one that is lost for one that waits.
        let is_there = |id: &Id| self.state.current((tick, *id)).is_some();
        if let Some(node) = asked.into_iter().find(|id| !is_there(id)) {
            return Err(Refusal::Stuck { node, tick });
        }
        #[cfg(test)]
        self.lose(loses::When::Checked);
        Ok(trace)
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
        // What the call has computed already and has no room for is lost.
        let is_open = |place: &Place| self.state.stale.contains(*place);
        wanted.retain(|place| is_open(place) && !self.state.is_lost(*place));
        if let Some(tick) = added {
            let in_doubt = self.in_doubt_at_last(graph)?;
            wanted.extend(in_doubt.into_iter().map(|id| (tick, id)));
        }
        self.evaluate(graph, wanted)
    }
    /// Every occurrence that is in doubt at each tick because nobody asked for
    /// it yet. The graph lists them, so only a call that really goes through all
    /// of them asks this.
    fn in_doubt_everywhere(&self, graph: &Graph<'_>) -> Result<Vec<Id>, Refusal<O::Error>> {
        let mut nodes = vec![];
        let Some(commit) = self.state.stale.listed_in() else {
            return Ok(nodes);
        };
        Graph::named(graph.store(), commit)?.visit_nodes(|node| {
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
    /// computed again if something needs them, which is logical work, also for one that
    /// was [lost](Status::Lost) before. Evidence is always kept.
    ///
    /// This looks at every occurrence each time, whatever it gives up, and no
    /// budget bounds it. So release many ticks at once rather than one after
    /// every tick.
    pub fn release(&mut self, graph: &Graph<'_>, before: u64) -> Result<(), Error> {
        if !self.follows(graph) {
            return Err(Error::Stale);
        }
        let before = before.min(self.ticks());
        let mut whole = vec![];
        let listed = self.state.lost.listed_in();
        if let Some(commit) = listed.filter(|_| before < self.ticks()) {
            Graph::named(graph.store(), commit)?.visit_nodes(|node| {
                whole.extend(Some(node.id).filter(|id| self.state.lost.is_everywhere(*id)));
                Ok::<_, Error>(())
            })?;
        }
        self.state.release(before, whole);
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
    /// No result changes and none is brought back. Results that are not here or not
    /// current are not compared, and [the answer](Checked::not_compared) says how
    /// many these are. A
    /// wrong declaration shows only after a change has kept a result that
    /// should have run, so check after changes. Values are compared by
    /// [identity](Operations::identity), so what that leaves out shows only
    /// where it changes another result.
    pub fn check(
        &mut self,
        graph: &Graph<'_>,
        ticks: impl IntoIterator<Item = u64>,
    ) -> Result<Checked, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        let ticks: Vec<_> = ticks.into_iter().collect();
        if let Some(tick) = ticks.iter().find(|tick| **tick >= self.ticks()) {
            return Err(Absent::Tick(*tick).into());
        }
        let whole = self.in_doubt_everywhere(graph)?;
        let graphs = self.graphs(graph);
        check::run(&self.context(&graphs), self.options.limits(), ticks, &whole)
    }
    pub(super) fn context<'c, 'g>(&'c self, graphs: &'c Graphs<'c, 'g>) -> Context<'c, 'g, O> {
        Context {
            ops: &self.ops,
            graphs,
            evidence: &self.state.evidence,
            results: &self.state.results,
            stale: &self.state.stale,
            lost: Some(&self.state.lost),
            replaced: Some(&self.state.replaced),
            ran: &self.state.ran,
            is_ahead: false,
            topics: &self.state.topics,
            memo: &self.memo,
            saved: self.lent(),
            meter: &self.meter,
            shares: true,
            schedule: self.options.schedule,
            traces: self.traces(),
        }
    }
    fn traces(&self) -> Traces<'_> {
        self.state.order.as_ref().map_or(Traces::All, Traces::Heard)
    }
}
