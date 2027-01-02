//! Which results stay after a call, and settling in steps that each keep something.
use super::Session;
use crate::{
    compute::{window::Window, Measure, Operations, Place, Refusal, Trace},
    ordered2::{Graph, Lookups},
    Id,
};
use std::collections::{BTreeMap, BTreeSet};

/// How far a refused [`Session::settle`] came. The next one goes on there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Settling {
    /// Nothing before this tick is needed any more, unless an operation turns out to read
    /// something that nobody could foresee.
    pub next: u64,
    /// The number of ticks there are.
    pub ticks: u64,
    /// How much the calls have done since the last one that was not refused: results that
    /// they restored, and those of which they found out what they need. Each counts once.
    ///
    /// This stays while a call goes over ticks again, because an operation chose a result
    /// from before those that are held. For lost results that happens once.
    pub done: u64,
}
/// What one call has got done.
#[derive(Default)]
struct Gained {
    /// Whatever the next call need not do any more.
    moved: u64,
    /// That without what was done before. See [`Settling::done`].
    done: u64,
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
        if self.state.is_trial() || self.state.is_probe() {
            return;
        }
        let is_limited = self.options.held_ticks < u64::MAX;
        self.state.results.follow_starts(is_limited);
        let before = self.held_from();
        if before > 0 {
            self.state.drop_before(before);
        }
    }
    /// Let whoever asked for these read them, although they do not stay.
    pub(super) fn hand_out(&mut self, tick: u64, nodes: Vec<Id>) {
        self.state.forget_asked();
        if tick >= self.held_from() {
            return;
        }
        for place in nodes.into_iter().map(|id| (tick, id)) {
            let is_held = !self.state.stale.contains(place);
            let held = || self.state.results.placed(place).filter(|_| is_held);
            let placed = self.window.placed(place).or_else(held);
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
        let (lost, in_doubt) = self.unsettled(graph)?;
        let before = self.settling.map_or(0, |settling| settling.done);
        let (mut trace, mut gained) = (Trace::default(), Gained::default());
        let restoring = match self.is_windowed() {
            true => self.restore_window(graph, lost, &mut trace, &mut gained),
            false => self.restore_all(graph, lost, &mut trace, &mut gained),
        };
        let done = match restoring {
            Ok(()) => self
                .attempt(|session| session.evaluate(graph, in_doubt))
                .map_err(|refusal| (None, refusal)),
            Err((tick, refusal)) => Err((Some(tick), refusal)),
        };
        match done {
            Ok(more) => {
                trace.extend(more);
                self.settling = None;
                self.drop_old();
                Ok(trace)
            }
            Err((tick, refusal)) => {
                let ticks = self.ticks();
                self.settling = Some(Settling {
                    next: tick.unwrap_or(ticks),
                    ticks,
                    done: before.saturating_add(gained.done),
                });
                self.drop_old();
                Err(self.without_progress(tick, gained.moved > 0, refusal))
            }
        }
    }
    /// Establish what is lost, one tick after another. All of it stays.
    fn restore_all(
        &mut self,
        graph: &Graph<'_>,
        lost: BTreeMap<u64, BTreeSet<Place>>,
        trace: &mut Trace,
        gained: &mut Gained,
    ) -> Result<(), (u64, Refusal<O::Error>)> {
        for (tick, places) in lost {
            let count = places.len() as u64;
            trace.extend(self.evaluate(graph, places).map_err(|why| (tick, why))?);
            gained.moved += count;
            gained.done += count;
        }
        Ok(())
    }
    /// Establish what is lost and stays, one tick after another, with what that needs.
    fn restore_window(
        &mut self,
        graph: &Graph<'_>,
        lost: BTreeMap<u64, BTreeSet<Place>>,
        trace: &mut Trace,
        gained: &mut Gained,
    ) -> Result<(), (u64, Refusal<O::Error>)> {
        let wanted: BTreeSet<Place> = lost.into_values().flatten().collect();
        let front = self.front.take();
        if wanted.is_empty() {
            return Ok(());
        }
        // A change before the tick that it had reached can mean that this no longer holds.
        let reached = |window: &Window<_>| window.rest.first_tick().unwrap_or(0);
        let front = front.filter(|window| self.state.doubted_from >= reached(window));
        self.window = front.unwrap_or_default();
        self.window.moved = 0;
        self.window.is_stepped = true;
        let before = self.window.done();
        self.window.fresh.split_off(&(self.state.doubted_from, 0));
        let lookups = Lookups::new(*graph);
        let done = self.evaluate_in_window(&lookups, wanted, self.options.limits(), 1);
        let window = std::mem::take(&mut self.window);
        let tick = reached(&window);
        *gained = Gained {
            moved: window.moved,
            done: window.done() - before,
        };
        match done {
            Ok(more) => trace.extend(more),
            Err(refusal) => {
                self.state.doubted_from = u64::MAX;
                self.front = Some(window);
                return Err((tick, refusal));
            }
        }
        Ok(())
    }
    fn unsettled(&mut self, graph: &Graph<'_>) -> Result<Unsettled, Refusal<O::Error>> {
        let (mut lost, mut in_doubt) = Unsettled::default();
        let whole = self.in_doubt_everywhere(graph)?;
        let from = self.held_from().max(self.went_on_from);
        for place in self.state.stale.places(self.ticks(), &whole) {
            match self.state.is_lost(place) {
                true if place.0 < from => {}
                true => _ = lost.entry(place.0).or_default().insert(place),
                false => _ = in_doubt.insert(place),
            }
        }
        Ok((lost, in_doubt))
    }
    /// Say so if calling this again would do the same for nothing.
    fn without_progress(
        &self,
        tick: Option<u64>,
        has_kept: bool,
        refusal: Refusal<O::Error>,
    ) -> Refusal<O::Error> {
        let (measure, resource) = match refusal {
            Refusal::Budget(Measure::Restoring, resource) => (Measure::Restoring, resource),
            Refusal::Budget(Measure::Physical, resource) => (Measure::Physical, resource),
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
            tick,
            measure,
            resource,
            needs: self.meter.lacked(),
            allowed,
        }
    }
}
