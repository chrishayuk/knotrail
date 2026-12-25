//! Everything that came from outside the graph.
use super::Place;
use crate::snapshot::Id;
use std::{collections::BTreeMap, sync::Arc};

pub(super) type ByOccurrence<V> = BTreeMap<Id, Arc<V>>;

/// Observations, one map per tick, and results supplied in place of running.
pub(super) struct Evidence<V> {
    pub observations: Vec<ByOccurrence<V>>,
    pub replacements: BTreeMap<Place, Arc<V>>,
}
impl<V> Default for Evidence<V> {
    fn default() -> Self {
        Self {
            observations: vec![],
            replacements: BTreeMap::new(),
        }
    }
}
impl<V> Clone for Evidence<V> {
    fn clone(&self) -> Self {
        Self {
            observations: self.observations.clone(),
            replacements: self.replacements.clone(),
        }
    }
}
impl<V> Evidence<V> {
    pub fn ticks(&self) -> u64 {
        self.observations.len() as u64
    }
    pub fn observation(&self, (tick, node): Place) -> Option<&Arc<V>> {
        let tick = usize::try_from(tick).ok()?;
        self.observations.get(tick)?.get(&node)
    }
    pub fn replacement(&self, place: Place) -> Option<&Arc<V>> {
        self.replacements.get(&place)
    }
    /// Replace a result, or restore it with None. Returns what was there.
    pub fn replace(&mut self, place: Place, value: Option<Arc<V>>) -> Option<Arc<V>> {
        match value {
            Some(value) => self.replacements.insert(place, value),
            None => self.replacements.remove(&place),
        }
    }
    /// Forget what was supplied from this tick on.
    pub fn truncate(&mut self, ticks: u64) {
        self.observations.truncate(ticks as usize);
        self.replacements.split_off(&(ticks, Id::MIN));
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
