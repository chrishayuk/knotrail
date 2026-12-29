//! What a session holds, asked by tick and occurrence.
use super::{Session, Status};
use crate::{
    compute::{evidence::Observed, Operations, Wait},
    ordered2::{Graph, Maps},
    Error, Id, Pin,
};
use std::collections::BTreeSet;

impl<O: Operations> Session<O> {
    /// The result of an operation at a tick, or None if it is pending or not
    /// computed. **With [`Options::held_ticks`](crate::compute::Options::held_ticks), or after
    /// an opening, None can also mean that it is [lost](Status::Lost).** Ask
    /// [`Session::status`], which tells that apart.
    pub fn value(&self, tick: u64, node: Id) -> Option<&O::Value> {
        self.current(tick, node)?.value()
    }
    /// The result of an operation or what it waits for, or None if neither is
    /// computed. If it was computed before this session was made again from its log
    /// and is not here yet, this says [so](Status::Lost).
    pub fn status(&self, tick: u64, node: Id) -> Option<Status<'_, O::Value>> {
        let is_lost = tick < self.ticks() && self.state.is_lost((tick, node));
        match self.current(tick, node) {
            Some(kept) => Some(kept.status()),
            None => is_lost.then_some(Status::Lost),
        }
    }
    /// When an occurrence was observed, and what. Withdrawn observations are
    /// listed too, as they can be reinstated. This looks at every tick once.
    ///
    /// Past evidence need not be in memory. Where it cannot be read there is an error
    /// in its place, which does not mean that nothing was observed.
    pub fn observed(
        &self,
        node: Id,
    ) -> impl Iterator<Item = Result<Observed<O::Value>, Error>> + '_ {
        self.state.evidence.observed(node)
    }
    /// Every operation known to be pending at a tick, with what it waits for.
    /// This looks at every occurrence that has been pending at any tick held.
    ///
    /// **What is [lost](Status::Lost) is left out,** so with
    /// [`Options::held_ticks`](crate::compute::Options::held_ticks) one that is not here can
    /// wait all the same. Ask [`Session::status`].
    pub fn pending(&self, tick: u64) -> impl Iterator<Item = (Id, &[Wait])> {
        let is_known = tick < self.ticks();
        let pending = self.state.results.pending(tick);
        pending.filter(move |(id, _)| is_known && !self.state.stale.contains((tick, *id)))
    }
    /// Where the waiting of a pending operation starts, as tick and occurrence:
    /// operations that wait for an observation or an edit, and candidates that
    /// were not selected. Empty unless the operation is known to be pending.
    ///
    /// Refused as [`Error::Lost`] if something on the way there is not known,
    /// because it was [released](Session::release) or is [lost](Status::Lost).
    /// Demand it first.
    pub fn blockers(
        &self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<BTreeSet<(u64, Id)>, Error> {
        if !self.follows(graph) {
            return Err(Error::Stale);
        }
        let (mut todo, mut seen) = (vec![(tick, node)], BTreeSet::new());
        let mut blockers = BTreeSet::new();
        while let Some(place) = todo.pop() {
            let waits = match self.status(place.0, place.1) {
                Some(Status::Pending(waits)) => waits,
                Some(Status::Lost) => return Err(Error::Lost),
                // Something waits for this although it is not pending.
                Some(Status::Value(_)) if place != (tick, node) => {
                    blockers.insert(place);
                    continue;
                }
                None if place != (tick, node) => return Err(Error::Lost),
                _ => continue,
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
    /// results do not imply equal causes. None as for [`Session::value`], but not
    /// for one that is pending. So None can mean that it is [lost](Status::Lost), which
    /// [`Session::status`] tells apart.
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
    /// None as for [`Session::cause`], also for one that is [lost](Status::Lost), which
    /// [`Session::status`] tells apart, and where [it is skipped](Session::skip_provenance).
    pub fn provenance(&self, tick: u64, node: Id) -> Option<Pin> {
        self.current(tick, node)
            .filter(|_| self.traces().covers(node))?;
        if let Some(placed) = self.state.asked((tick, node)) {
            return Some(placed.provenance);
        }
        let origin = self.state.results.origin((tick, node));
        origin.map(|origin| origin.provenance)
    }
}
