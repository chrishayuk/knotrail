//! Results that no current tick uses but a later revision may need again.
use super::timeline::Kept;
use crate::snapshot::Pin;
use std::collections::{HashMap, VecDeque};

/// Keeps the most recently added results, up to a fixed count.
pub(super) struct Memo<V> {
    capacity: usize,
    results: HashMap<Pin, Kept<V>>,
    oldest: VecDeque<Pin>,
}
impl<V> Memo<V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            results: HashMap::new(),
            oldest: VecDeque::new(),
        }
    }
    pub fn get(&self, cause: &Pin) -> Option<&Kept<V>> {
        self.results.get(cause)
    }
    pub fn add(&mut self, kept: Kept<V>) {
        let cause = kept.cause;
        if self.results.insert(cause, kept).is_none() {
            self.oldest.push_back(cause);
        }
        while self.oldest.len() > self.capacity {
            if let Some(cause) = self.oldest.pop_front() {
                self.results.remove(&cause);
            }
        }
    }
}
