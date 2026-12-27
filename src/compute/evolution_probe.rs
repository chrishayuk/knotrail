//! Finding out what a change would teach, without learning it.
use super::{
    evolution::Evolved, probe::effects, unwind::concluded, Effect, Evolution, Evolve, Refusal,
    Trace,
};
use crate::{ordered2::Store, Id, Pin};
use std::{convert::Infallible, ops::Deref};

/// An evolution in which everything is taken back at the end. See
/// [`Evolution::probe`].
///
/// Each call does what the one of the same name does in an [`Evolution`]. One
/// that is refused changes nothing, and the probe can go on. Whatever reads an
/// evolution, such as [`Evolution::session`], answers for the state the probe has.
pub struct EvolutionProbe<'e, O: Evolve>(&'e mut Evolution<O>);

impl<O: Evolve> Evolution<O> {
    /// Try any changes, follow the graphs that would be learned from them, and
    /// take all of it back, also if this panics. Afterwards every result, tick,
    /// observation and graph is as before. See [`Session::probe`](super::Session::probe).
    ///
    /// Commits prepared in the probe stay in the store, but nothing refers to
    /// them. Do not publish them unless you make the change for good, which
    /// gives the same ones.
    pub fn probe<T>(&mut self, run: impl FnOnce(&mut EvolutionProbe<'_, O>) -> T) -> T {
        self.session_mut().begin_probe();
        let run = |evolution: &mut Self| Ok::<_, Infallible>(run(&mut EvolutionProbe(evolution)));
        let Ok(out) = concluded(self, run, |evolution, _| {
            evolution.session_mut().end_probe();
        });
        out
    }
}
impl<O: Evolve> Deref for EvolutionProbe<'_, O> {
    type Target = Evolution<O>;
    fn deref(&self) -> &Evolution<O> {
        self.0
    }
}
impl<O: Evolve> EvolutionProbe<'_, O> {
    /// See [`Evolution::observe`].
    pub fn observe(
        &mut self,
        store: &mut Store<'_>,
        values: impl IntoIterator<Item = (Id, O::Value)>,
    ) -> Result<Evolved, Refusal<O::Error>> {
        self.0.observe(store, values)
    }
    /// See [`Evolution::intervene`].
    pub fn intervene(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        node: Id,
        value: Option<O::Value>,
    ) -> Result<Evolved, Refusal<O::Error>> {
        self.0.intervene(store, tick, node, value)
    }
    /// See [`Evolution::withdraw`].
    pub fn withdraw(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Evolved, Refusal<O::Error>> {
        self.0.withdraw(store, tick, node)
    }
    /// See [`Evolution::reinstate`].
    pub fn reinstate(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Evolved, Refusal<O::Error>> {
        self.0.reinstate(store, tick, node)
    }
    /// See [`Evolution::rebase`].
    pub fn rebase(
        &mut self,
        store: &mut Store<'_>,
        base: Pin,
    ) -> Result<Evolved, Refusal<O::Error>> {
        self.0.rebase(store, base)
    }
    /// See [`Evolution::demand`].
    pub fn demand(
        &mut self,
        store: &Store<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.0.demand(store, tick, nodes)
    }
    /// See [`Evolution::settle`].
    pub fn settle(&mut self, store: &Store<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.0.settle(store)
    }
    /// See [`Probe::effects`](super::Probe::effects). Occurrences that exist
    /// only in one of the graphs of a tick are listed as well.
    pub fn effects(&self) -> Vec<Effect<'_, O::Value>> {
        effects(self.0.session())
    }
}
