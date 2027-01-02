//! Following a change through all that it can affect.
use super::{before::Before, Evaluation, Session};
use crate::{
    compute::{
        options::Limits,
        order::{self, Plan},
        pass,
        reach::{downstream, everything, Difference, Listed},
        step::{Done, Fresh},
        timeline::{Held, Kept, Placed},
        trail, Operations, Place, Refusal, Trace,
    },
    ordered2::{Graph, Lookups},
    Id, Pin,
};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
};

/// What readers can see of a place.
pub(super) struct Shown<V> {
    /// All that a use sees which depends on the value alone: nothing, or a pending
    /// result, or a value by its identity. The result itself is kept, so that its
    /// identity is worked out only if a comparison needs it (#164).
    value: Option<Kept<V>>,
    /// None if nobody may look.
    provenance: Option<Pin>,
}
impl<V> Shown<V> {
    /// Whether a use that depends on the value alone sees the same. Two results of one
    /// cause are one result, so only results of two causes are compared by identity.
    fn has_same_value<O: Operations<Value = V>>(&self, other: &Self, ops: &O) -> bool {
        match (&self.value, &other.value) {
            (None, None) => true,
            (Some(a), Some(b)) => match (&a.held, &b.held) {
                (Held::Pending(_), Held::Pending(_)) => true,
                (Held::Value { .. }, Held::Value { .. }) => {
                    a.cause == b.cause || a.identity(ops) == b.identity(ops)
                }
                _ => false,
            },
            _ => false,
        }
    }
}
impl<O: Operations> Session<O> {
    /// Keep the order in step with an edited graph, except for what is heard
    /// from now on. Returns what else follows, or None if that ended the order.
    pub(super) fn reorder(
        &mut self,
        before: &Graph<'_>,
        graph: &Graph<'_>,
        difference: &Difference,
    ) -> Result<Option<Plan>, Refusal<O::Error>> {
        let Some(order) = &self.state.order else {
            return Ok(Some(Plan::default()));
        };
        let plan = order::follow(
            order,
            &self.ops,
            &self.meter,
            before,
            graph,
            difference,
            &self.rows,
        )?;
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
    pub(super) fn change_and_hear(
        &mut self,
        graph: &Graph<'_>,
        mut seeds: BTreeSet<Place>,
        heard: BTreeSet<Id>,
        everywhere: impl Fn(BTreeSet<Id>) -> BTreeSet<Place>,
        before: Before<'_, O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        if heard.is_empty() {
            return self.change(graph, seeds, before);
        }
        if self.can_stop() {
            self.hear(&heard);
            seeds.extend(everywhere(heard));
            return self.change_values(graph, seeds, before);
        }
        // Whatever the change does not reach keeps its result. Only the
        // provenance has to be found, before anything asks for it.
        let lookups = Lookups::new(*graph);
        let mut affected = self.downstream(&lookups, seeds)?;
        let places = &everywhere(heard.clone()) - &affected;
        let graphs = self.graphs_in(&lookups);
        let found = trail::provenances(&self.context(&graphs), places)?;
        let (mut missing, mut again) = (found.missing, found.behind_lost);
        if self.state.may_lack_released() {
            // Nobody knows here whether what was let go of rests on that.
            let lost = everywhere(heard.clone()).into_iter();
            missing.extend(lost.filter(|p| self.state.is_lost(*p) && !affected.contains(p)));
            missing.append(&mut again);
        }
        self.hear(&heard);
        for (place, placed) in found.placed {
            self.keep(place, Some(placed));
        }
        // Something behind these was released or is in doubt.
        affected.extend(self.downstream(&lookups, missing)?);
        self.mark(affected.iter().copied());
        // Something behind these only has to be restored, and then their provenance is found
        // too. Without a limit it would have been there, so nobody is told and nobody pays.
        again.retain(|place| !affected.contains(place));
        self.state.look_again(&again);
        let limits = Limits {
            operations: usize::MAX,
            ..self.options.limits()
        };
        self.evaluate_within(&lookups, again, limits)?;
        self.change_affected(&lookups, affected)
    }
    /// Look at every result at every tick again.
    pub(super) fn change_everywhere(
        &mut self,
        graph: &Graph<'_>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let mut all = BTreeSet::new();
        for tick in 0..self.ticks() {
            all.extend(everything::<O::Error>(&self.meter, graph, tick)?);
        }
        self.change_fully(graph, all)
    }
    fn downstream(
        &mut self,
        graph: &Lookups<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        self.downstream_until(graph, seeds, |_, _| false)
    }
    /// The same without what this call of an evolution has put in doubt already
    /// and what follows from that, once the graph of a tick has changed.
    ///
    /// An evolution goes from tick to tick and computes nothing ahead of itself.
    /// So whatever reads a place that is still in doubt is still in doubt too.
    /// The only new readers are in the graph that has changed, and whoever
    /// asks this has to name them as seeds.
    pub(super) fn further_downstream(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        self.downstream_until(&Lookups::new(*graph), seeds, |session, place| {
            session.affected.contains(&place) && session.state.stale.contains(place)
        })
    }
    fn downstream_until(
        &mut self,
        graph: &Lookups<'_>,
        seeds: BTreeSet<Place>,
        is_known: impl Fn(&Self, Place) -> bool,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        // If a consumer panics, they are lost and read again.
        let mut rows = std::mem::take(&mut self.rows);
        let found = downstream(
            (&self.ops, &self.meter),
            &self.graphs_in(graph),
            &mut rows,
            seeds,
            (self.ticks(), self.state.delays.longest),
            |place| is_known(self, place),
        );
        self.rows = rows;
        found
    }
    /// Put results in doubt and return those that were not before.
    pub(super) fn mark(&mut self, places: impl IntoIterator<Item = Place>) -> Vec<Place> {
        let is_driven = self.is_driven;
        let affected = &mut self.affected;
        let places = places.into_iter().inspect(|place| {
            if is_driven {
                affected.insert(*place);
            }
        });
        let places: Vec<Place> = places.collect();
        self.window.forget(&places);
        let marked = self.state.mark(places);
        self.meter.invalidated(marked.len());
        marked
    }
    /// Follow a change from where it begins. If this fails, the trial that it
    /// is part of must be taken back.
    pub(super) fn change(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
        before: Before<'_, O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        match self.can_stop() {
            true => self.change_values(graph, seeds, before),
            false => self.change_fully(graph, seeds),
        }
    }
    /// Whether a change has to be followed only as far as it can be told.
    pub(super) fn can_stop(&self) -> bool {
        self.state.order.is_some()
            && self.evaluation() == Evaluation::Eager
            && !self.state.is_in_doubt()
            && !self.meter.bounds_logical_work()
    }
    /// Compute what a change reaches, as far as it changes values, or provenance
    /// that something depends on. All of a tick comes before the next, and within it lower operations come first,
    /// so whatever is computed has all its inputs.
    ///
    /// A result that a limit let go of is restored first as it was before the change, so
    /// that this ends where it would without a limit.
    fn change_values(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
        mut was: Before<'_, O::Value>,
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
        let mut limits = self.options.limits();
        while let Some((_, wave)) = todo.pop_first() {
            let before = self.shown_before(&lookups, &wave, &mut was)?;
            let places: Vec<Place> = wave.iter().copied().collect();
            self.mark(places.iter().copied());
            self.window.passed = Some(Fresh::new());
            trace.extend(self.evaluate_within(&lookups, wave, limits)?);
            limits.operations = limits.operations.saturating_sub(places.len());
            self.went_over(&places, &mut was);
            for (place, before) in before {
                let after = self.shown(place)?;
                // The value is compared only if the provenance cannot tell, or a reader
                // depends on the value alone.
                let has_same_value = OnceCell::new();
                let is_same =
                    || *has_same_value.get_or_init(|| after.has_same_value(&before, &self.ops));
                if after.provenance == before.provenance && is_same() {
                    continue;
                }
                let (ops, meter) = (&self.ops, &self.meter);
                listed.find(ops, meter, &lookups, &mut self.rows, place.1)?;
                for reader in listed.of(&self.rows, graph.commit(), place.1) {
                    let tick = place.0.saturating_add(reader.delay);
                    let is_told = reader.is_told || self.traces().covers(reader.id);
                    if tick < ticks && (is_told || !is_same()) {
                        let level = (tick, height(self, reader.id));
                        todo.entry(level).or_default().insert((tick, reader.id));
                    }
                }
            }
        }
        Ok(trace)
    }
    /// What readers see of a place. Nothing where the occurrence has no result yet.
    ///
    /// **One that is lost is no such place.** If it were, one that is lost before a change and
    /// after it would count as the same, and the change would end there. So that is refused.
    pub(super) fn shown(&self, place: Place) -> Result<Shown<O::Value>, Refusal<O::Error>> {
        if self.state.is_lost(place) {
            // There was no room for it, but the call has it still.
            let passed = self.window.passed.as_ref();
            let done = passed.and_then(|passed| passed.get(&place));
            let (tick, node) = place;
            let done = done.ok_or(Refusal::Stuck { node, tick })?;
            return Ok(self.shown_in(done, place));
        }
        let origin = self.state.results.origin(place);
        let kept = origin.and_then(|origin| self.state.results.find(&origin.cause));
        Ok(self.shows(place, kept.zip(origin.map(|origin| origin.provenance))))
    }
    pub(super) fn shown_in(&self, done: &Done<O::Value>, place: Place) -> Shown<O::Value> {
        self.shows(place, Some((&done.kept, done.provenance)))
    }
    fn shows(&self, (_, id): Place, result: Option<(&Kept<O::Value>, Pin)>) -> Shown<O::Value> {
        Shown {
            value: result.map(|(kept, _)| kept.clone()),
            provenance: result
                .map(|result| result.1)
                .filter(|_| self.traces().covers(id)),
        }
    }
    /// Mark everything downstream as stale, and compute it now if eager.
    pub(super) fn change_fully(
        &mut self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        let lookups = Lookups::new(*graph);
        let affected = self.downstream(&lookups, seeds)?;
        self.change_affected(&lookups, affected)
    }
    /// The same for a set that has everything downstream of it already.
    fn change_affected(
        &mut self,
        graph: &Lookups<'_>,
        affected: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.mark(affected.iter().copied());
        if self.evaluation() == Evaluation::OnDemand {
            return Ok(Trace::default());
        }
        self.evaluate_within(graph, affected, self.options.limits())
    }
    pub(super) fn evaluate(
        &mut self,
        graph: &Graph<'_>,
        wanted: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.evaluate_within(&Lookups::new(*graph), wanted, self.options.limits())
    }
    /// If an operation refuses, perhaps because it is gone, the results of a checkpoint that
    /// are [due](crate::compute::state::State::due) are taken as they are. They are paid for,
    /// one operation each, and then it is tried once more.
    fn evaluate_within(
        &mut self,
        graph: &Lookups<'_>,
        wanted: BTreeSet<Place>,
        limits: Limits,
    ) -> Result<Trace, Refusal<O::Error>> {
        #[cfg(feature = "sqlite")]
        if !self.state.due.is_empty() {
            let done = self.evaluate_once(graph, wanted.clone(), limits);
            let Err(Refusal::Operation { .. }) = done else {
                return done;
            };
            let (any, operations) = self.state.take_due();
            if !any {
                return done;
            }
            self.meter.owed(operations)?;
            let is_open = |place: &Place| self.state.stale.contains(*place);
            let wanted = wanted.into_iter().filter(is_open).collect();
            return self.evaluate_once(graph, wanted, limits);
        }
        self.evaluate_once(graph, wanted, limits)
    }
    fn evaluate_once(
        &mut self,
        graph: &Lookups<'_>,
        wanted: BTreeSet<Place>,
        limits: Limits,
    ) -> Result<Trace, Refusal<O::Error>> {
        if wanted.is_empty() {
            return Ok(Trace::default());
        }
        if self.is_windowed() {
            return self.evaluate_in_window(graph, wanted, limits, u64::MAX);
        }
        let passed = pass::run(&self.context(&self.graphs_in(graph)), limits, wanted)?;
        // Asked for again, these need not run again.
        let given_up = passed.given_up.into_iter();
        given_up.for_each(|kept| self.remember(kept));
        let fresh = passed.kept;
        // Whoever is no longer in doubt at the last tick is news at the next one
        // if it reads an earlier tick.
        let last = self.ticks().saturating_sub(1);
        let at_last = fresh.range((last, 0)..).map(|((_, id), _)| *id);
        self.state.learn(graph.graph(), at_last)?;
        if last > 0 {
            // The next tick will ask for the same again. With one tick only
            // that is not to be expected.
            for (_, id) in fresh.keys().filter(|(tick, _)| *tick == last) {
                self.rows.learn(&self.ops, graph, *id);
            }
        }
        let mut trace = Trace::default();
        for (place, done) in fresh {
            trace.record(place, &done);
            let (kept, provenance) = (done.kept, done.provenance);
            self.establish_at(place, Placed { kept, provenance });
        }
        Ok(trace)
    }
}
