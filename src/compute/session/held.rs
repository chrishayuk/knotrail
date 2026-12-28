//! Which results stay after a call, and settling in steps that each keep something.
use super::Session;
use crate::{
    compute::{timeline::Placed, Measure, Operations, Place, Refusal, Trace},
    ordered2::Graph,
    Id,
};
use std::collections::{BTreeMap, BTreeSet};

/// How far a refused [`Session::settle`] came. The next one goes on there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Settling {
    /// Lost results are back at every tick before this one, as far as they are needed or
    /// held. Those at ticks before [`Session::held_from`] went again.
    pub next: u64,
    /// The number of ticks there are.
    pub ticks: u64,
}
/// What settling holds from one call to the next while it goes through ticks whose
/// results do not stay: those that the next tick can read.
pub(super) struct Front<V> {
    next: u64,
    /// How far back uses could read then.
    longest: u64,
    results: Vec<(Place, Placed<V>)>,
}
/// Lost results by tick, and what is in doubt for another reason.
type Unsettled = (BTreeMap<u64, BTreeSet<Place>>, BTreeSet<Place>);

impl<O: Operations> Session<O> {
    /// The first tick whose results stay after a call. See
    /// [`Options::held_ticks`](crate::compute::Options::held_ticks).
    pub fn held_from(&self) -> u64 {
        if self.options.held_ticks == u64::MAX {
            return 0;
        }
        let read_back = self.state.delays.longest.saturating_add(1);
        let held = self.options.held_ticks.max(read_back);
        self.ticks().saturating_sub(held)
    }
    /// How far the last [`Session::settle`] came, if it was refused. None once it has
    /// succeeded.
    pub fn settling(&self) -> Option<Settling> {
        self.settling
    }
    /// Drop what [`Options::held_ticks`](crate::compute::Options::held_ticks) leaves no
    /// room for, between calls.
    pub(in crate::compute) fn drop_old(&mut self) {
        if !self.state.is_trial() && !self.state.is_probe() {
            self.drop_until(self.held_from());
        }
    }
    fn drop_until(&mut self, before: u64) {
        let is_limited = self.options.held_ticks < u64::MAX;
        self.state.results.follow_starts(is_limited);
        if is_limited && before > 0 {
            self.state.drop_before(before);
        }
    }
    /// Let the caller read what it asked for, although it does not stay.
    pub(super) fn keep_asked(&mut self, tick: u64, nodes: &BTreeSet<Id>) {
        if self.state.is_probe() || tick >= self.held_from() {
            return;
        }
        for place in nodes.iter().map(|id| (tick, *id)) {
            let placed = self.state.results.placed(place);
            self.state.hand_out(placed.map(|placed| (place, placed)));
        }
    }
    /// Establish every result at every tick from [`Session::held_from`] on, and what is
    /// in doubt before it. Older results that are only [lost](super::Status::Lost) stay
    /// lost, since there is no room for them. If this is refused or panics, what it
    /// established before may stay. All of that holds.
    ///
    /// The same goes for results before a [checkpoint](Session::checkpoint) that the
    /// session went on from. So this does not cost the whole past. [`Session::demand`]
    /// brings back what is needed.
    ///
    /// Lost results come first, one tick after another, and then all that is in doubt in
    /// one step. If the [limit on restoring](crate::compute::Options::restoring) or the
    /// budget for physical work ends the call, the next one goes on there, and
    /// [`Session::settling`] says how far it is. If the limit is not enough for even one
    /// step, this is refused as [`Refusal::NoProgress`], with what it needs. A change
    /// before the tick that it had reached makes the next call begin again.
    pub fn settle(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.start_call();
        self.follow(graph)?;
        if self.state.is_probe() {
            // All of it is taken back anyway, or none of it stays.
            return self.attempt(|session| {
                let (lost, in_doubt) = session.unsettled(graph)?;
                let mut trace = Trace::default();
                for places in lost.into_values().chain([in_doubt]) {
                    trace.extend(session.evaluate(graph, places)?);
                }
                Ok(trace)
            });
        }
        let (mut lost, in_doubt) = self.unsettled(graph)?;
        let first = lost.first_key_value().map(|(tick, _)| *tick);
        let begin = self.take_up(&mut lost);
        let mut next = begin.or(first).unwrap_or(self.ticks());
        let (mut trace, mut has_kept) = (Trace::default(), false);
        for (tick, places) in lost {
            next = tick;
            match self.evaluate(graph, places) {
                Ok(more) => trace.extend(more),
                Err(refusal) => return Err(self.stop_at(next, Some(tick), has_kept, refusal)),
            }
            (next, has_kept) = (tick + 1, true);
            let read = next.saturating_sub(self.state.delays.longest);
            self.drop_until(read.min(self.held_from()));
        }
        match self.evaluate(graph, in_doubt) {
            Ok(more) => trace.extend(more),
            Err(refusal) => return Err(self.stop_at(next, None, has_kept, refusal)),
        }
        self.settling = None;
        self.drop_old();
        Ok(trace)
    }
    fn unsettled(&mut self, graph: &Graph<'_>) -> Result<Unsettled, Refusal<O::Error>> {
        let (mut lost, mut in_doubt) = Unsettled::default();
        let whole = self.in_doubt_everywhere(graph)?;
        for place in self.state.stale.places(self.ticks(), &whole) {
            match self.state.is_lost(place) {
                true if place.0 < self.went_on_from => {}
                true => _ = lost.entry(place.0).or_default().insert(place),
                false => _ = in_doubt.insert(place),
            }
        }
        // Behind what stays they are needed only on the way to something that does.
        let held_from = self.held_from();
        let is_needed = lost.range(held_from..).next().is_some();
        if !is_needed || self.state.delays.longest == 0 {
            lost = lost.split_off(&held_from);
        }
        Ok((lost, in_doubt))
    }
    /// Go on from where the last call ended, if nothing there has changed since. Returns
    /// the tick.
    fn take_up(&mut self, lost: &mut BTreeMap<u64, BTreeSet<Place>>) -> Option<u64> {
        let front = self.front.take()?;
        let longest = self.state.delays.longest;
        let places: BTreeSet<Place> = front.results.iter().map(|(place, _)| *place).collect();
        // What was released is in doubt and not lost any more. Some are still held.
        let state = &self.state;
        let holds = |place: &Place| state.is_lost(*place) || !state.stale.contains(*place);
        let is_same = state.doubted_from >= front.next && places.iter().all(holds);
        let is_back = lost
            .range(self.held_from()..)
            .take_while(|(tick, _)| **tick < front.next)
            .all(|(_, lost)| lost.is_subset(&places));
        if lost.is_empty() || !is_same || !is_back || front.longest < longest {
            return None;
        }
        for (place, placed) in front.results {
            if !self.state.is_lost(place) {
                continue;
            }
            self.state.unmark(place);
            self.keep(place, Some(placed));
        }
        *lost = lost.split_off(&front.next);
        Some(front.next)
    }
    /// End a call that was refused at a tick, and keep what the next one needs.
    fn stop_at(
        &mut self,
        next: u64,
        step: Option<u64>,
        has_kept: bool,
        refusal: Refusal<O::Error>,
    ) -> Refusal<O::Error> {
        let (ticks, longest) = (self.ticks(), self.state.delays.longest);
        let from = next.saturating_sub(longest);
        let mut results = vec![];
        if from < self.held_from() {
            let nodes: Vec<Id> = self.state.results.nodes().collect();
            let places = (from..next.min(ticks)).flat_map(|t| nodes.iter().map(move |id| (t, *id)));
            for place in places.filter(|place| !self.state.stale.contains(*place)) {
                let placed = self.state.results.placed(place);
                results.extend(placed.map(|placed| (place, placed)));
            }
        }
        self.state.doubted_from = u64::MAX;
        self.front = Some(Front {
            next,
            longest,
            results,
        });
        self.settling = Some(Settling { next, ticks });
        self.drop_old();
        let (measure, resource) = match refusal {
            Refusal::Budget(Measure::Restoring, resource) => (Measure::Restoring, resource),
            Refusal::Budget(Measure::Physical, resource) if step.is_some() => {
                (Measure::Physical, resource)
            }
            refusal => return refusal,
        };
        if has_kept {
            return Refusal::Budget(measure, resource);
        }
        let allowed = match measure {
            Measure::Physical => self.options.budget.physical,
            _ => self.options.restoring,
        };
        Refusal::NoProgress {
            tick: step,
            measure,
            resource,
            needs: self.meter.lacked(),
            allowed,
        }
    }
}
