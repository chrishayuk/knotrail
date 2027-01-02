//! Finding out what a change would do, without doing it.
use super::{
    session::{Session, Status},
    timeline::{Held, Kept},
    unwind::concluded,
    Operations, Refusal, Trace,
};
use crate::{ordered2::Graph, Id};
use std::{convert::Infallible, ops::Deref};

/// A session in which everything is taken back at the end. See
/// [`Session::probe`].
///
/// Each call does what the one of the same name does in a [`Session`]. One that
/// is refused changes nothing, and the probe can go on. Whatever reads a session
/// can be called on the probe too, and answers for the state it has reached.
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
    /// What [`Session::status`] says in the probe.
    pub after: Option<Status<'s, V>>,
}

impl<O: Operations> Session<O> {
    /// Try any changes, look at what they do and take all of them back, also
    /// if this panics. Afterwards every result, tick, observation and revision
    /// is as before.
    ///
    /// Results that the probe computed are [remembered](super::Options::remembered),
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
impl<O: Operations> Deref for Probe<'_, O> {
    type Target = Session<O>;
    fn deref(&self) -> &Session<O> {
        self.0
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
    /// See [`Session::revise_from`]. Nothing is logged, so there is no reason to
    /// give.
    pub fn revise_from(
        &mut self,
        graph: &Graph<'_>,
        from: u64,
    ) -> Result<Trace, Refusal<O::Error>> {
        self.0.revise_from(graph, from, None)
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
    /// Operations whose value or waiting differs from before the probe, by tick
    /// and occurrence. This looks only at what the probe touched.
    ///
    /// Values are compared by [identity](Operations::identity). A result that
    /// came about differently but is the same is not listed. The [`Trace`] of
    /// a call shows it as [`NewProvenance`](super::Outcome::NewProvenance) or
    /// as having run. At a tick that the probe added, operations that it did
    /// not look at are missing. They stood as at the tick before when it was
    /// added.
    ///
    /// **This is complete from [`Session::held_from`] on and says nothing of earlier
    /// ticks,** whose results are not held. Before the probe a result can also have been
    /// [lost](Status::Lost). Then nobody can say whether it is another one now, and it is
    /// listed.
    pub fn effects(&self) -> Vec<Effect<'_, O::Value>> {
        effects(self.0)
    }
}
pub(super) fn effects<O: Operations>(session: &Session<O>) -> Vec<Effect<'_, O::Value>> {
    let state = session.state();
    let before = state.before_probe().into_iter();
    let held_from = session.held_from();
    let before = before.filter(|(place, _)| place.0 >= held_from);
    let effects = before.filter_map(|(place, before)| {
        let after = state.current(place);
        let is_unknown = before.is_none() && state.was_lost(place);
        let lost = || is_unknown.then_some(Status::Lost);
        (is_unknown || !is_same(session.operations(), before, after)).then(|| Effect {
            tick: place.0,
            node: place.1,
            before: before.map(Kept::status).or_else(lost),
            after: session.status(place.0, place.1),
        })
    });
    let effects = effects.filter(|effect| !matches!(effect.after, Some(Status::Lost)));
    effects.collect()
}
fn is_same<O: Operations>(
    ops: &O,
    before: Option<&Kept<O::Value>>,
    after: Option<&Kept<O::Value>>,
) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(before), Some(after)) => match (&before.held, &after.held) {
            (Held::Value { .. }, Held::Value { .. }) => before.identity(ops) == after.identity(ops),
            (Held::Pending(a), Held::Pending(b)) => a == b,
            _ => false,
        },
        _ => false,
    }
}
