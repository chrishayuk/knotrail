//! What a caller changes: observations, corrections and revisions.
use super::{before::Before, Session};
use crate::{
    compute::{
        evidence::{Correction, Tick},
        log::Note,
        reach::{between, everything, Difference},
        topics::{moved, Declared, FOREVER},
        unwind::concluded,
        Absent, Evaluation, Operations, Place, Refusal, Trace,
    },
    ordered2::{Graph, Lookups, Maps},
    Id, Pin,
};
use std::{collections::BTreeSet, ops::Range, sync::Arc};

impl<O: Operations> Session<O> {
    /// Follow a change to the graph that some ticks run on: which uses read
    /// earlier ticks, and what is found where. Returns everyone who watches a
    /// topic that this touches.
    fn follow_rows(
        &mut self,
        graph: &Graph<'_>,
        difference: &Difference,
        ticks: Range<u64>,
    ) -> Result<BTreeSet<Id>, Refusal<O::Error>> {
        if let Some(listed) = self.state.stale.listed_in() {
            let listed = Graph::named(graph.store(), listed)?;
            for id in &difference.rewritten - &difference.removed {
                if !listed.contains(id)? {
                    self.state.announce(id);
                }
            }
        }
        let mut touched = BTreeSet::new();
        let edited = || difference.changed.iter().chain(&difference.removed);
        self.state.learn(graph, edited().copied())?;
        if let Some(base) = &mut self.state.base {
            base.note_edits(edited());
        }
        for id in &difference.removed {
            let topics = self.state.topics.of(*id, ticks.start);
            touched.extend(topics.or_ask(&self.meter)?);
            self.state.set_topics(*id, &ticks, &Declared::default());
            if ticks.end == FOREVER {
                self.state.set_delayed(*id, false);
            }
        }
        for id in &difference.changed {
            let row = graph.row(*id)?;
            self.meter.read(row.uses().len())?;
            let declared = Declared::of(&self.ops, &graph.get(*id)?, row.uses());
            match ticks.end == FOREVER {
                true => self.state.note_delay(*id, declared.delay),
                // The next tick does not run on this graph.
                false => self.state.lengthen(declared.delay),
            }
            let before = self.state.topics.of(*id, ticks.start);
            let before = before.or_ask(&self.meter)?.collect();
            self.state.set_topics(*id, &ticks, &declared);
            let is_rewritten = difference.rewritten.contains(id);
            touched.extend(moved(before, &declared.topics, is_rewritten));
        }
        let meter = &self.meter;
        self.state.watchers((graph, meter), &touched, ticks.start)
    }
    /// Start the next tick with the given values supplied to occurrences.
    pub fn observe(
        &mut self,
        graph: &Graph<'_>,
        values: impl IntoIterator<Item = (Id, O::Value)>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        let tick = self.ticks();
        let values = Tick::from_iter(values);
        for id in values.ids() {
            let unknown = Absent::Occurrence { node: *id, tick };
            Refusal::unless(graph.occurrence(*id), unknown.into())?;
        }
        // An evolution ends its own trial, after learning from this tick.
        let is_outermost = !self.state.is_trial();
        if is_outermost {
            self.begin();
        }
        self.state.evidence.push(values);
        self.state.tell(Note::Observe { tick });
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
        let (seeds, lost): (BTreeSet<Id>, _) = match tick.checked_sub(1) {
            // Nothing is known of any occurrence yet, and nobody asks for one. A
            // probe has to name what it touches.
            None if self.options.evaluation == Evaluation::OnDemand && !self.state.is_probe() => {
                self.meter.proceed()?;
                let (count, _) = graph.counts()?;
                self.state.doubt_everything(graph.commit(), count);
                self.meter.invalidated(count as usize);
                return Ok(Trace::default());
            }
            None => {
                let all = everything(&self.meter, graph, tick)?;
                return self.change_fully(graph, all);
            }
            // Anything else reads exactly what it read one tick ago, so it is
            // as current now as it was then.
            Some(last) => {
                let difference = between(&self.meter, self.graphs(graph).at(last)?.graph(), graph)?;
                self.state.learn_readers(graph)?;
                let evidence = &self.state.evidence;
                let supplied = evidence.at(tick)?.into_iter().chain(evidence.at(last)?);
                // A reader of an earlier tick that is in doubt at the last one
                // is in doubt here by itself, like anything else, and so is all
                // above it. One that is lost counts as settled.
                let delayed = self.state.delays.settled.iter().copied();
                let topics = &self.state.topics;
                let mut touched = BTreeSet::new();
                for id in difference.changed.iter().chain(&difference.removed) {
                    let before = topics.of(*id, last).or_ask(&self.meter)?;
                    let after = topics.of(*id, tick).or_ask(&self.meter)?;
                    let is_rewritten = difference.rewritten.contains(id);
                    touched.extend(moved(before.collect(), &after.collect(), is_rewritten));
                }
                // What was in doubt stays so by itself. Only a change that is
                // computed at once has to go through it. What is lost is no part of
                // the change, but this tick has to have it too.
                let is_eager = self.evaluation() == Evaluation::Eager;
                let in_doubt = match is_eager {
                    true => self.in_doubt_at_last(graph)?,
                    false => vec![],
                };
                let (lost, in_doubt): (Vec<Id>, _) = in_doubt
                    .into_iter()
                    .partition(|id| self.state.is_lost((last, *id)));
                let seeds: BTreeSet<Id> = supplied
                    .chain(delayed)
                    .chain(in_doubt)
                    .chain(self.state.watchers((graph, &self.meter), &touched, tick)?)
                    .chain(difference.changed)
                    .collect();
                self.clear(tick, &difference.removed);
                (&seeds - &difference.removed, lost)
            }
        };
        let seeds = seeds.into_iter().map(|id| (tick, id)).collect();
        let mut trace = self.change(graph, seeds, Before::tick())?;
        let lost = lost.into_iter().map(|id| (tick, id));
        let lost: BTreeSet<Place> = lost.filter(|place| self.state.is_lost(*place)).collect();
        trace.extend(self.evaluate(graph, lost)?);
        Ok(trace)
    }
    /// Record that occurrences are absent at a tick.
    fn clear(&mut self, tick: u64, removed: &BTreeSet<Id>) {
        for id in removed {
            self.state.unmark((tick, *id));
            self.keep((tick, *id), None);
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
            return Err(Absent::Tick(place.0).into());
        }
        let (tick, node) = place;
        let graphs = self.graphs(graph);
        if graphs.kept(tick, node).is_none() {
            let unknown = Absent::Occurrence { node, tick };
            Refusal::unless(graphs.at(tick)?.node_if_there(node), unknown.into())?;
        }
        let is_judged = matches!(correction, Correction::Withdraw(_));
        if is_judged && self.state.evidence.recorded(place)?.is_none() {
            return Err(Absent::Observation { node, tick }.into());
        }
        self.attempt(|session| {
            session.state.tell(Note::Correct(place, correction.clone()));
            let before = session.before_correction(place, &correction);
            session.state.correct(place, correction);
            session.change(graph, BTreeSet::from([place]), before)
        })
    }
    /// Move to another revision in the same store. Only operations within
    /// reach of a difference are affected.
    pub fn revise(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.revise_from(graph, 0, None)
    }
    /// Move to another revision from a tick on. Earlier ticks keep the commit
    /// they ran on, with their results. Zero moves all of them, as
    /// [`Session::revise`] does, and the number of ticks only those to come.
    ///
    /// The reason is the pin of something that the caller keeps, such as a
    /// [receipt](crate::substitution). It goes into the log as it is.
    ///
    /// While ticks run on different commits, [`Session::skip_provenance`] is not
    /// possible. If it was on, this ends it and works out all provenance first.
    /// The cost is that of comparing the two revisions once for each tick.
    pub fn revise_from(
        &mut self,
        graph: &Graph<'_>,
        from: u64,
        reason: Option<Pin>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        if from > self.ticks() {
            return Err(Absent::Tick(from).into());
        }
        let note = Note::Revise {
            from,
            reason: reason.map(Box::new),
        };
        let trace = match from == 0 && self.state.revisions.is_fixed() {
            true => self.revise_all(graph, note),
            false => self.revise_rest(graph, from, note),
        }?;
        #[cfg(feature = "sqlite")]
        self.look_at_base(graph.store());
        Ok(trace)
    }
    fn revise_rest(
        &mut self,
        graph: &Graph<'_>,
        from: u64,
        note: Note<O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let ticks = self.ticks();
        let mut supplied = BTreeSet::new();
        match from {
            0 => supplied.extend(self.state.evidence.occurrences()),
            _ => {
                for tick in from..ticks {
                    supplied.extend(self.state.evidence.at(tick)?);
                }
            }
        }
        for id in supplied {
            Refusal::unless(graph.occurrence(id), Refusal::Stranded(id))?;
        }
        self.attempt(|session| {
            session.state.tell(note);
            let mut trace = Trace::default();
            if !session.traces_provenance() {
                // There is an order only while all ticks run on one commit.
                let before = Graph::named(graph.store(), session.revision())?;
                session.state.drop_order();
                trace = session.change_everywhere(&before)?;
            }
            let mut affected = BTreeSet::new();
            for tick in from..=ticks {
                affected.extend(session.redirect(tick, graph)?);
            }
            if from == 0 {
                session.state.fix_revision(graph.commit());
            }
            // What an earlier graph had and this one lacks is not in doubt.
            affected.retain(|place| session.state.stale.contains(*place));
            if session.evaluation() == Evaluation::Eager {
                trace.extend(session.evaluate(graph, affected)?);
            }
            Ok(trace)
        })
    }
    fn revise_all(
        &mut self,
        graph: &Graph<'_>,
        note: Note<O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let before = Graph::named(graph.store(), self.revision())?;
        let difference = between(&self.meter, &before, graph)?;
        // A cold run could not supply a value to an occurrence that is gone.
        let is_gone = |id: &Id| difference.removed.contains(id);
        if let Some(node) = self.state.evidence.occurrences().find(is_gone) {
            return Err(Refusal::Stranded(node));
        }
        let ticks = self.ticks();
        let trace = self.attempt(|session| {
            session.state.tell(note);
            let was = session.before_revision(before);
            let watchers = session.follow_rows(graph, &difference, 0..FOREVER)?;
            session.state.fix_revision(graph.commit());
            if !session.state.is_probe() {
                let after = Lookups::new(*graph);
                session
                    .rows
                    .advance(&session.ops, &before, &after, &difference);
            }
            let trace = session.revise_values(graph, &before, &difference, &watchers, was)?;
            if session.state.is_probe() {
                // Their results have to come back when the probe ends. Until here somebody
                // could need them to tell what others were before.
                (0..ticks).for_each(|tick| session.clear(tick, &difference.removed));
            }
            Ok(trace)
        })?;
        for id in difference.removed {
            self.state.results.forget(id);
            self.state.forget_marks(id);
        }
        if !self.state.is_probe() {
            self.state.list_in(graph.commit());
        }
        Ok(trace)
    }
    /// Follow what is different in all ticks, which run on the new graph by now.
    fn revise_values(
        &mut self,
        graph: &Graph<'_>,
        before: &Graph<'_>,
        difference: &Difference,
        watchers: &BTreeSet<Id>,
        was: Before<'_, O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let ticks = self.ticks();
        let Some(plan) = self.reorder(before, graph, difference)? else {
            return self.change_everywhere(graph);
        };
        let everywhere = |ids: BTreeSet<Id>| -> BTreeSet<Place> {
            let places = ids.into_iter();
            places
                .flat_map(|id| (0..ticks).map(move |tick| (tick, id)))
                .collect()
        };
        let mut changed = difference.changed.clone();
        changed.extend(watchers);
        if self.can_stop() {
            // Otherwise all that follows from the target is looked at anyway.
            changed.extend(&plan.told);
        }
        let changed = everywhere(changed);
        self.change_and_hear(graph, changed, plan.heard, everywhere, was)
    }
    /// Run one tick on another commit, or the next one if it is still to
    /// come. This marks what that can affect, returns it and runs nothing.
    pub(in crate::compute) fn redirect(
        &mut self,
        tick: u64,
        graph: &Graph<'_>,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        let before = *self.graphs(graph).at(tick)?.graph();
        let difference = between(&self.meter, &before, graph)?;
        if tick == self.ticks() {
            self.follow_rows(graph, &difference, tick..FOREVER)?;
            self.state.set_revision(tick, graph.commit());
            if !self.state.is_probe() {
                // The next call starts from this commit.
                let after = Lookups::new(*graph);
                self.rows.advance(&self.ops, &before, &after, &difference);
            }
            return Ok(BTreeSet::new());
        }
        let watchers = self.follow_rows(graph, &difference, tick..tick + 1)?;
        self.state.set_revision(tick, graph.commit());
        self.clear(tick, &difference.removed);
        // A later tick may have read a result that is gone now.
        let changed = difference.changed.iter().chain(&difference.removed);
        let ids = changed.chain(&watchers);
        let seeds = ids.map(|id| (tick, *id)).collect();
        let mut affected = self.further_downstream(graph, seeds)?;
        affected.retain(|(at, id)| *at > tick || !difference.removed.contains(id));
        self.mark(affected.iter().copied());
        Ok(affected)
    }
    /// Run this tick and all after it on another commit, while nothing is known
    /// from there on. This costs what is different, however many ticks follow.
    pub(in crate::compute) fn redirect_rest(
        &mut self,
        tick: u64,
        graph: &Graph<'_>,
    ) -> Result<(), Refusal<O::Error>> {
        let before = *self.graphs(graph).at(tick)?.graph();
        let difference = between(&self.meter, &before, graph)?;
        self.follow_rows(graph, &difference, tick..FOREVER)?;
        self.state.redirect_rest(tick, graph.commit(), &difference);
        Ok(())
    }
}
