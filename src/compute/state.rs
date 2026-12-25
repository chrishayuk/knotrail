//! What a session knows at one moment.
use super::{evidence::Evidence, revisions::Revisions, stale::Stale, timeline::Timeline};
use crate::snapshot::{Id, Pin};
use std::collections::BTreeSet;

/// Copies share values, so taking one costs time per result and not per byte.
pub(super) struct State<V> {
    pub revisions: Revisions,
    pub evidence: Evidence<V>,
    pub results: Timeline<V>,
    pub stale: Stale,
    pub delays: Delays,
}
/// Uses that read an earlier tick.
#[derive(Clone, Default)]
pub(super) struct Delays {
    /// Occurrences with such a use at the next tick, which can always reach
    /// them.
    pub readers: BTreeSet<Id>,
    /// At least the longest delay of any use at any tick.
    pub longest: u64,
}
impl<V> State<V> {
    pub fn new(revision: Pin) -> Self {
        Self {
            revisions: Revisions::fixed(revision, 0),
            evidence: Evidence::default(),
            results: Timeline::default(),
            stale: Stale::default(),
            delays: Delays::default(),
        }
    }
    /// Forget every tick from this one on.
    pub fn truncate(&mut self, ticks: u64) {
        self.evidence.truncate(ticks);
        self.revisions.truncate(ticks);
        self.results.truncate(ticks);
        self.stale.truncate(ticks);
    }
}
impl<V> Clone for State<V> {
    fn clone(&self) -> Self {
        Self {
            revisions: self.revisions.clone(),
            evidence: self.evidence.clone(),
            results: self.results.clone(),
            stale: self.stale.clone(),
            delays: self.delays.clone(),
        }
    }
}
