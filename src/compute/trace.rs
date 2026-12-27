//! Why each operation ran or did not, and what it cost.
use super::{step::Done, Place};
use crate::{Id, Pin};
use std::{collections::BTreeMap, time::Duration};

/// What happened to one operation at one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// It ran, with this new cause.
    Ran(Pin),
    /// A dependency was in reach of the change but the cause is the same.
    SameCause(Pin),
    /// The cause is the same, so the result was kept, but something further back
    /// is different. Its provenance was brought up to date.
    NewProvenance(Pin),
    /// The cause is new, but nothing changed that the operation had looked at.
    /// Its result was kept with the new cause.
    Unread(Pin),
    /// An earlier pass produced this cause and the result was still held.
    Remembered(Pin),
    /// An archive held the result of this cause.
    Recalled(Pin),
    /// A value was supplied in its place.
    Replaced(Pin),
    /// It did not run, because it waits for something. See
    /// [`super::Session::status`].
    Suspended(Pin),
    /// This pass did not need to look at it.
    NotExamined,
}
/// The complete account of one pass.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    events: BTreeMap<Place, (Outcome, Option<Duration>)>,
}
impl Trace {
    pub(super) fn record<V>(&mut self, place: Place, done: &Done<V>) {
        let outcome = (done.outcome)(done.kept.cause);
        self.events.insert(place, (outcome, done.took));
    }
    /// Add the account of a later pass.
    pub(super) fn extend(&mut self, later: Trace) {
        self.events.extend(later.events);
    }
    /// What happened to an operation at a tick.
    pub fn outcome(&self, tick: u64, node: Id) -> Outcome {
        let event = self.events.get(&(tick, node));
        event.map_or(Outcome::NotExamined, |(outcome, _)| *outcome)
    }
    /// Operations examined, by tick and then occurrence.
    pub fn events(&self) -> impl Iterator<Item = (u64, Id, Outcome)> + '_ {
        let event =
            |((tick, node), (outcome, _)): (&Place, &(Outcome, _))| (*tick, *node, *outcome);
        self.events.iter().map(event)
    }
    /// Number of operations that ran.
    pub fn ran(&self) -> usize {
        self.costs().count()
    }
    /// Number of operations whose result was found instead of computed.
    pub fn reused(&self) -> usize {
        let is_reused = |outcome: &Outcome| match outcome {
            Outcome::SameCause(_)
            | Outcome::NewProvenance(_)
            | Outcome::Unread(_)
            | Outcome::Remembered(_)
            | Outcome::Recalled(_) => true,
            Outcome::Ran(_)
            | Outcome::Replaced(_)
            | Outcome::Suspended(_)
            | Outcome::NotExamined => false,
        };
        let outcomes = self.events.values().map(|(outcome, _)| outcome);
        outcomes.filter(|outcome| is_reused(outcome)).count()
    }
    /// Time each operation that ran spent in the consumer's code, in place
    /// order. Times vary between runs. Everything else in a trace does not.
    pub fn costs(&self) -> impl Iterator<Item = (u64, Id, Duration)> + '_ {
        let events = self.events.iter();
        events.filter_map(|((tick, node), (_, took))| Some((*tick, *node, (*took)?)))
    }
}
