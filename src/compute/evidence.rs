//! Everything that came from outside the graph.
use super::Place;
use crate::snapshot::Id;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) type ByOccurrence<V> = BTreeMap<Id, Arc<V>>;

/// Observations, one map per tick, and results supplied in place of running.
pub(super) struct Evidence<V> {
    pub observations: Vec<ByOccurrence<V>>,
    pub replacements: BTreeMap<Place, Arc<V>>,
    /// Observations that are kept but no longer count.
    pub withdrawn: BTreeSet<Place>,
}
/// One observation of an occurrence.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Observed<'a, V> {
    /// When it was observed.
    pub tick: u64,
    /// What was observed.
    pub value: &'a V,
    /// Whether it still counts, so has not been withdrawn.
    pub counts: bool,
}
/// A change to what was supplied at one place.
pub(super) enum Correction<V> {
    /// Put this in place of the result, or restore it with None.
    Replace(Option<Arc<V>>),
    /// Whether the observation there stops counting.
    Withdraw(bool),
}
impl<V> Clone for Correction<V> {
    fn clone(&self) -> Self {
        match self {
            Self::Replace(value) => Self::Replace(value.clone()),
            Self::Withdraw(is_withdrawn) => Self::Withdraw(*is_withdrawn),
        }
    }
}
impl<V> Default for Evidence<V> {
    fn default() -> Self {
        Self {
            observations: vec![],
            replacements: BTreeMap::new(),
            withdrawn: BTreeSet::new(),
        }
    }
}
impl<V> Evidence<V> {
    pub fn ticks(&self) -> u64 {
        self.observations.len() as u64
    }
    pub fn observation(&self, place: Place) -> Option<&Arc<V>> {
        self.recorded(place)
            .filter(|_| !self.withdrawn.contains(&place))
    }
    /// What was observed, even if it no longer counts.
    pub fn recorded(&self, (tick, node): Place) -> Option<&Arc<V>> {
        let tick = usize::try_from(tick).ok()?;
        self.observations.get(tick)?.get(&node)
    }
    /// Every observation of an occurrence, in order of ticks.
    pub fn observed(&self, node: Id) -> impl Iterator<Item = Observed<'_, V>> {
        let ticks = (0u64..).zip(&self.observations);
        ticks.filter_map(move |(tick, observed)| {
            Some(Observed {
                tick,
                value: observed.get(&node)?.as_ref(),
                counts: !self.withdrawn.contains(&(tick, node)),
            })
        })
    }
    pub fn replacement(&self, place: Place) -> Option<&Arc<V>> {
        self.replacements.get(&place)
    }
    /// Returns the correction that undoes this one.
    pub fn correct(&mut self, place: Place, correction: Correction<V>) -> Correction<V> {
        match correction {
            Correction::Replace(value) => Correction::Replace(match value {
                Some(value) => self.replacements.insert(place, value),
                None => self.replacements.remove(&place),
            }),
            Correction::Withdraw(true) => Correction::Withdraw(!self.withdrawn.insert(place)),
            Correction::Withdraw(false) => Correction::Withdraw(self.withdrawn.remove(&place)),
        }
    }
    /// Forget what was supplied from this tick on.
    pub fn truncate(&mut self, ticks: u64) {
        self.observations.truncate(ticks as usize);
        self.replacements.split_off(&(ticks, Id::MIN));
        self.withdrawn.split_off(&(ticks, Id::MIN));
    }
    /// Occurrences with a value supplied at a tick.
    pub fn at(&self, tick: u64) -> impl Iterator<Item = Id> + '_ {
        let index = usize::try_from(tick).ok();
        let observed = index.and_then(|t| self.observations.get(t));
        let replaced = self.replacements.range((tick, Id::MIN)..=(tick, Id::MAX));
        let observed = observed.into_iter().flat_map(|m| m.keys().copied());
        observed.chain(replaced.map(|((_, id), _)| *id))
    }
    /// Every occurrence that evidence names.
    pub fn occurrences(&self) -> impl Iterator<Item = Id> + '_ {
        let observed = self.observations.iter().flat_map(|m| m.keys());
        observed
            .chain(self.replacements.keys().map(|(_, id)| id))
            .copied()
    }
}
