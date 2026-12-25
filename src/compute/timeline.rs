//! Results of every operation at every tick, stored once per change.
use crate::snapshot::{Id, Pin};
use std::{collections::BTreeMap, sync::Arc};

/// One kept result.
#[derive(Debug)]
pub(super) struct Kept<V> {
    pub cause: Pin,
    pub identity: Pin,
    pub value: Arc<V>,
}
impl<V> Clone for Kept<V> {
    fn clone(&self) -> Self {
        Self {
            cause: self.cause,
            identity: self.identity,
            value: self.value.clone(),
        }
    }
}
/// Results with the tick from which each holds, ascending.
type Runs<V> = Vec<(u64, Kept<V>)>;

pub(super) struct Timeline<V>(BTreeMap<Id, Runs<V>>);
impl<V> Default for Timeline<V> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}
impl<V> Timeline<V> {
    pub fn at(&self, node: Id, tick: u64) -> Option<&Kept<V>> {
        let runs = self.0.get(&node)?;
        let after = runs.partition_point(|(start, _)| *start <= tick);
        after.checked_sub(1).map(|i| &runs[i].1)
    }
    /// Record a result. Ticks arrive in order for each node.
    pub fn push(&mut self, node: Id, tick: u64, kept: Kept<V>) {
        let runs = self.0.entry(node).or_default();
        if runs.last().is_none_or(|(_, last)| last.cause != kept.cause) {
            runs.push((tick, kept));
        }
    }
    /// Replace everything from a tick onwards with another timeline and
    /// return what was dropped.
    pub fn splice(&mut self, from: u64, newer: Timeline<V>) -> Vec<Kept<V>> {
        let mut dropped = vec![];
        for (node, runs) in newer.0 {
            let kept = self.0.entry(node).or_default();
            let keep = kept.partition_point(|(start, _)| *start < from);
            dropped.extend(kept.drain(keep..).map(|(_, result)| result));
            for (tick, result) in runs {
                self.push(node, tick, result);
            }
        }
        dropped
    }
    pub fn remove(&mut self, node: Id) {
        self.0.remove(&node);
    }
}
