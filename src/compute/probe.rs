//! Finding out what a change would do, without doing it.
use super::{
    budget::Spent,
    session::{Session, Status},
    timeline::{Held, Kept},
    unwind::concluded,
    Operations, Refusal, Trace,
};
use crate::{
    ordered2::Graph,
    snapshot::{Id, Pin},
};
use std::convert::Infallible;

/// A session in which everything is taken back at the end. See
/// [`Session::probe`].
///
/// Each call does what the one of the same name does in a [`Session`]. One that
/// is refused changes nothing, and the probe can go on.
pub struct Probe<'s, O: Operations>(&'s mut Session<O>);

/// An operation that stands differently since the probe began.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Effect<'s, V> {
    /// The tick.
    pub tick: u64,
    /// The occurrence.
    pub node: Id,
    /// What [`Session::status`] said before.
    pub before: Option<Status<'s, V>>,
    /// What [`Probe::status`] says now.
    pub after: Option<Status<'s, V>>,
}

impl<O: Operations> Session<O> {
    /// Try any changes, look at what they do and take all of them back, also
    /// if this panics. Afterwards every result, tick, observation and revision
    /// is as before.
    ///
    /// Results that the probe computed are [remembered](super::Limits::remembered),
    /// as far as there is room, so doing the same for good need not run them
    /// again. [`Session::spent`] then tells what its last call spent, together
    /// with the changes taken back.
    pub fn probe<T>(&mut self, run: impl FnOnce(&mut Probe<'_, O>) -> T) -> T {
        self.begin_probe();
        let run = |session: &mut Self| Ok::<_, Infallible>(run(&mut Probe(session)));
        let Ok(out) = concluded(self, run, |session, _| session.end_probe());
        out
    }
}
impl<O: Operations> Probe<'_, O> {
    /// See [`Session::observe`].
    pub fn observe(
        &mut self,
        graph: &Graph<'_>,
        values: impl IntoIterator<Item = (Id, O::Value)>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.0.observe(graph, values)
    }
    /// See [`Session::revise`].
    pub fn revise(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.0.revise(graph)
    }
    /// See [`Session::intervene`].
    pub fn intervene(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
        value: Option<O::Value>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.0.intervene(graph, tick, node, value)
    }
    /// See [`Session::withdraw`].
    pub fn withdraw(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.0.withdraw(graph, tick, node)
    }
    /// See [`Session::reinstate`].
    pub fn reinstate(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.0.reinstate(graph, tick, node)
    }
    /// See [`Session::demand`].
    pub fn demand(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.0.demand(graph, tick, nodes)
    }
    /// See [`Session::settle`].
    pub fn settle(&mut self, graph: &Graph<'_>) -> Result<Trace, Refusal<O::Error>> {
        self.0.settle(graph)
    }
    /// See [`Session::ticks`].
    pub fn ticks(&self) -> u64 {
        self.0.ticks()
    }
    /// See [`Session::revision`].
    pub fn revision(&self) -> Pin {
        self.0.revision()
    }
    /// See [`Session::value`].
    pub fn value(&self, tick: u64, node: Id) -> Option<&O::Value> {
        self.0.value(tick, node)
    }
    /// See [`Session::status`].
    pub fn status(&self, tick: u64, node: Id) -> Option<Status<'_, O::Value>> {
        self.0.status(tick, node)
    }
    /// See [`Session::cause`].
    pub fn cause(&self, tick: u64, node: Id) -> Option<Pin> {
        self.0.cause(tick, node)
    }
    /// See [`Session::provenance`].
    pub fn provenance(&self, tick: u64, node: Id) -> Option<Pin> {
        self.0.provenance(tick, node)
    }
    /// See [`Session::spent`].
    pub fn spent(&self) -> Spent {
        self.0.spent()
    }
    /// Operations whose value or waiting differs from before the probe, by tick
    /// and occurrence. This looks only at what the probe touched.
    ///
    /// Values are compared by [identity](Operations::identity). A result that
    /// came about differently but is the same is not listed. The [`Trace`] of
    /// a call shows it as [`NewProvenance`](super::Outcome::NewProvenance) or
    /// as having run. At a tick that the probe added, operations that it did
    /// not look at are missing. They stood as at the tick before when it was
    /// added.
    pub fn effects(&self) -> Vec<Effect<'_, O::Value>> {
        effects(self.0)
    }
}
pub(super) fn effects<O: Operations>(session: &Session<O>) -> Vec<Effect<'_, O::Value>> {
    let state = session.state();
    let before = state.before_probe().into_iter();
    let effects = before.filter_map(|(place, before)| {
        let after = state.current(place);
        (!is_same(before, after)).then(|| Effect {
            tick: place.0,
            node: place.1,
            before: before.map(Kept::status),
            after: after.map(Kept::status),
        })
    });
    effects.collect()
}
fn is_same<V>(before: Option<&Kept<V>>, after: Option<&Kept<V>>) -> bool {
    match (before.map(|kept| &kept.held), after.map(|kept| &kept.held)) {
        (None, None) => true,
        (Some(Held::Value { identity: a, .. }), Some(Held::Value { identity: b, .. })) => a == b,
        (Some(Held::Pending(a)), Some(Held::Pending(b))) => a == b,
        _ => false,
    }
}
