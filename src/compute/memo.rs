//! Results found by cause.
use super::timeline::Kept;
use crate::snapshot::Pin;
use std::collections::{HashMap, VecDeque};

/// Somewhere outside the session that may still hold a result. Returning
/// None is always safe.
pub(super) trait Recall<V>: Send + Sync {
    fn recall(&self, cause: &Pin) -> Option<Kept<V>>;
}
/// Superseded results that a later revision may need again. The oldest go
/// first once their total size passes a fixed number of bytes.
pub(super) struct Memo<V> {
    capacity: usize,
    held: usize,
    results: HashMap<Pin, (usize, Kept<V>)>,
    oldest: VecDeque<Pin>,
    /// Whether nothing is given up for now.
    keeps_all: bool,
}
impl<V> Memo<V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            held: 0,
            results: HashMap::new(),
            oldest: VecDeque::new(),
            keeps_all: false,
        }
    }
    pub fn get(&self, cause: &Pin) -> Option<&Kept<V>> {
        self.results.get(cause).map(|(_, kept)| kept)
    }
    pub fn add(&mut self, size: usize, kept: Kept<V>) {
        if !self.keeps_all && size > self.capacity || self.results.contains_key(&kept.cause) {
            return;
        }
        self.held += size;
        self.oldest.push_back(kept.cause);
        self.results.insert(kept.cause, (size, kept));
        self.shrink();
    }
    /// Give nothing up until [`Memo::trim`]. For a call that replaces results
    /// before it has looked at everything, since it may need them again.
    pub fn keep_all(&mut self) {
        self.keeps_all = true;
    }
    /// Go back to what the capacity allows.
    pub fn trim(&mut self) {
        if std::mem::take(&mut self.keeps_all) {
            let is_small = |size: usize| size <= self.capacity;
            self.results.retain(|_, (size, _)| is_small(*size));
            self.oldest.retain(|cause| self.results.contains_key(cause));
            self.held = self.results.values().map(|(size, _)| size).sum();
            self.shrink();
        }
    }
    pub fn resize(&mut self, capacity: usize) {
        self.capacity = capacity;
        self.shrink();
    }
    fn shrink(&mut self) {
        while !self.keeps_all && self.held > self.capacity {
            let Some(cause) = self.oldest.pop_front() else {
                return;
            };
            self.held -= self.results.remove(&cause).map_or(0, |(size, _)| size);
        }
    }
    pub fn held(&self) -> usize {
        self.held
    }
    /// Every result held, oldest first.
    #[cfg(feature = "sqlite")]
    pub fn iter(&self) -> impl Iterator<Item = &Kept<V>> {
        self.oldest.iter().filter_map(|cause| self.get(cause))
    }
}
