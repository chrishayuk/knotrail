//! What held before a change that stops where values stay as they were.
//!
//! To tell where it stops needs the results of before. Without a limit they are all there.
//! One that a limit let go of is computed again from what was there before the change, in a
//! window of its own. That is restoring, and nothing of it becomes part of the session.
use super::{change::Shown, Session};
use crate::{
    compute::{
        evidence::Correction,
        index::Base,
        revisions::Revisions,
        step::{Done, Fresh},
        topics::Topics,
        unwind::concluded,
        window::Window,
        Operations, Place, Refusal,
    },
    ordered2::{Graph, Lookups},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::swap,
};

/// What there was before a change.
pub(in crate::compute) struct Before<'g, V> {
    change: Change<'g, V>,
    /// The results of places that the change has reached and that have other ones by now.
    /// These are no more than the session holds.
    replaced: Fresh<V>,
    /// Those of other places, as far as somebody can still read them.
    window: Window<V>,
}
impl<'g, V> Before<'g, V> {
    fn of(change: Change<'g, V>) -> Self {
        Self {
            change,
            replaced: Fresh::new(),
            window: Window::default(),
        }
    }
    /// Before a new tick.
    pub fn tick() -> Self {
        Self::of(Change::Tick)
    }
}
/// What a change replaced.
enum Change<'g, V> {
    /// Nothing, as it is a new tick. Everything there stood as at the tick before.
    Tick,
    /// What was supplied at one place.
    Place(Place, Correction<V>),
    /// The graph of all ticks. None if every result is there.
    Graph(Option<Box<World<'g>>>),
}
/// Everything about a graph that results are computed from.
pub(in crate::compute) struct World<'g> {
    graph: Graph<'g>,
    revisions: Revisions,
    topics: Topics,
    base: Option<Base>,
}
/// What readers saw of each place.
type Shows<O> = BTreeMap<Place, Shown<<O as Operations>::Value>>;
impl<O: Operations> Session<O> {
    /// To be asked before a session moves to another graph.
    pub(super) fn before_revision<'g>(&self, graph: Graph<'g>) -> Before<'g, O::Value> {
        let is_needed = self.state.order.is_some() && !self.state.lost.is_empty();
        let world = || World {
            revisions: Revisions::fixed(graph.commit(), self.ticks()),
            graph,
            topics: self.state.topics.clone(),
            base: self.state.base.clone(),
        };
        Before::of(Change::Graph(is_needed.then(|| Box::new(world()))))
    }
    /// The same before something else is supplied at a place.
    pub(super) fn before_correction(
        &self,
        place: Place,
        correction: &Correction<O::Value>,
    ) -> Before<'static, O::Value> {
        let evidence = &self.state.evidence;
        let old = match correction {
            Correction::Replace(_) => Correction::Replace(evidence.replacement(place).cloned()),
            Correction::Withdraw(_) => Correction::Withdraw(evidence.withdrawn.contains(&place)),
        };
        Before::of(Change::Place(place, old))
    }
    /// Put what was there before a change in the place of what is there now, or the other
    /// way round.
    fn switch(&mut self, before: &mut Before<'_, O::Value>) {
        swap(&mut self.state.replaced, &mut before.replaced);
        match &mut before.change {
            Change::Tick | Change::Graph(None) => {}
            Change::Place(place, correction) => {
                *correction = self.state.evidence.correct(*place, correction.clone());
            }
            Change::Graph(Some(world)) => {
                swap(&mut self.state.revisions, &mut world.revisions);
                swap(&mut self.state.topics, &mut world.topics);
                swap(&mut self.state.base, &mut world.base);
            }
        }
    }
    /// What readers saw of some places before the change reached them. This has to be asked
    /// of all that it reaches, one level after the other.
    pub(super) fn shown_before(
        &mut self,
        graph: &Lookups<'_>,
        places: &BTreeSet<Place>,
        before: &mut Before<'_, O::Value>,
    ) -> Result<Shows<O>, Refusal<O::Error>> {
        let is_new = matches!(before.change, Change::Tick);
        let lost = places.iter().copied().filter(|p| self.state.is_lost(*p));
        let lost: BTreeSet<Place> = lost.collect();
        // Without a limit these were not in doubt either.
        self.meter.invalidated(lost.len());
        if !lost.is_empty() {
            let at = |(tick, id): &Place| (tick - u64::from(is_new), *id);
            self.restore_before(graph, lost.iter().map(at).collect(), before)?;
        }
        let shown = places.iter().map(|place| {
            let at = (place.0 - u64::from(is_new && lost.contains(place)), place.1);
            let shown = match before.window.fresh.get(&at) {
                Some(done) if self.state.is_lost(at) => self.shown_in(done, at),
                _ => self.shown(at)?,
            };
            Ok((*place, shown))
        });
        let shown = shown.collect::<Result<_, Refusal<O::Error>>>()?;
        if !is_new && !self.state.lost.is_empty() {
            for place in places {
                let old = self.state.results.placed(*place).map(Done::known);
                let old = old.filter(|_| !lost.contains(place)).map(Box::new);
                let restored = || before.window.fresh.get(place).cloned();
                if let Some(old) = old.or_else(restored) {
                    before.replaced.insert(*place, old);
                }
            }
        }
        Ok(shown)
    }
    /// The change has gone over these. What there is still no room for is restored whenever
    /// somebody needs it, so what it was need not be kept.
    pub(super) fn went_over(&self, places: &[Place], before: &mut Before<'_, O::Value>) {
        for place in places.iter().filter(|place| self.state.is_lost(**place)) {
            before.replaced.remove(place);
        }
    }
    /// Compute lost results again from what there was before the change.
    fn restore_before(
        &mut self,
        graph: &Lookups<'_>,
        wanted: BTreeSet<Place>,
        before: &mut Before<'_, O::Value>,
    ) -> Result<(), Refusal<O::Error>> {
        let earlier = match &before.change {
            Change::Graph(Some(world)) => Some(Lookups::new(world.graph)),
            _ => None,
        };
        let mut window = std::mem::take(&mut before.window);
        self.switch(before);
        let run = |session: &mut Self| match &earlier {
            Some(earlier) => session.restore_beside(earlier, wanted, &mut window),
            None => session.restore_beside(graph, wanted, &mut window),
        };
        // Also if a consumer panics, as the trial takes back only what is there now.
        let done = concluded(self, run, |session, _| session.switch(before));
        before.window = window;
        done
    }
}
