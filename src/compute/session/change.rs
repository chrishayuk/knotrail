//! Following a change through all that it can affect.
use super::{Evaluation, Session};
use crate::{
    compute::{
        options::Limits,
        order::{self, Plan},
        pass,
        reach::{downstream, everything, Difference, Listed},
        timeline::{Held, Placed},
        trail, Operations, Place, Refusal, Trace,
    },
    ordered2::{Graph, Lookups},
    Id, Pin,
};
use std::collections::{BTreeMap, BTreeSet};

/// What readers can see of a place.
#[derive(PartialEq, Eq)]
struct Shown {
    /// All that a use sees which depends on the value alone: nothing, or a
    /// pending result, or the identity of a value.
    value: Option<Option<Pin>>,
    /// None if nobody may look.
    provenance: Option<Pin>,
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
        let plan = order::follow(order, &self.ops, &self.meter, before, graph, difference)?;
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
    pub(super) fn downstream(
        &self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        self.downstream_until(graph, seeds, |_| false)
    }
    /// The same without what this call of an evolution has put in doubt already
    /// and what follows from that, once the graph of a tick has changed.
    ///
    /// An evolution goes from tick to tick and computes nothing ahead of itself.
    /// So whatever reads a place that is still in doubt is still in doubt too.
    /// The only new readers are in the graph that has changed, and whoever
    /// asks this has to name them as seeds.
    pub(super) fn further_downstream(
        &self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        let is_known = |place| self.affected.contains(&place) && self.state.stale.contains(place);
        self.downstream_until(graph, seeds, is_known)
    }
    fn downstream_until(
        &self,
        graph: &Graph<'_>,
        seeds: BTreeSet<Place>,
        is_known: impl Fn(Place) -> bool,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        let longest = self.state.delays.longest;
        let graphs = self.graphs(graph);
        let ticks = self.ticks();
        let (ops, meter) = (&self.ops, &self.meter);
        downstream(ops, meter, &graphs, seeds, ticks, longest, is_known)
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
    ) -> Result<Trace, Refusal<O::Error>> {
        match self.can_stop() {
            true => self.change_values(graph, seeds),
            false => self.change_fully(graph, seeds),
        }
    }
    /// Whether a change has to be followed only as far as it can be told.
    pub(super) fn can_stop(&self) -> bool {
        self.state.order.is_some()
            && self.evaluation() == Evaluation::Eager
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
        let mut limits = self.options.limits();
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
    pub(super) fn change_fully(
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
        if self.evaluation() == Evaluation::OnDemand {
            return Ok(Trace::default());
        }
        self.evaluate(graph, affected)
    }
    pub(super) fn evaluate(
        &mut self,
        graph: &Graph<'_>,
        wanted: BTreeSet<Place>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.evaluate_within(graph, wanted, self.options.limits())
    }
    fn evaluate_within(
        &mut self,
        graph: &Graph<'_>,
        wanted: BTreeSet<Place>,
        limits: Limits,
    ) -> Result<Trace, Refusal<O::Error>> {
        let passed = pass::run(&self.context(&self.graphs(graph)), limits, wanted)?;
        // Asked for again, these need not run again.
        let given_up = passed.given_up.into_iter();
        given_up.for_each(|kept| self.remember(kept));
        let fresh = passed.kept;
        // Whoever is no longer in doubt at the last tick is news at the next one
        // if it reads an earlier tick.
        let last = self.ticks().saturating_sub(1);
        let at_last = fresh.range((last, 0)..).map(|((_, id), _)| *id);
        self.state.learn(graph, at_last)?;
        let mut trace = Trace::default();
        for (place, done) in fresh {
            trace.record(place, &done);
            self.state.unmark(place);
            let (kept, provenance) = (done.kept, done.provenance);
            let cause = kept.cause;
            self.keep(place, Some(Placed { kept, provenance }));
            if let Some(place) = done.saved_in {
                self.state.progress.found(&cause, &place);
            }
        }
        Ok(trace)
    }
}
