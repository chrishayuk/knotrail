//! What a step sees while it runs.
use super::{
    cells::{Cells, Record},
    Bounds, Refused, Steps,
};
use std::{collections::BTreeSet, sync::Arc};

/// The state as the steps before this one left it, with what this step has
/// written so far. Every look is noted.
pub struct View<'v, S: Steps + ?Sized> {
    cells: &'v Cells<S>,
    at: u64,
    bounds: &'v Bounds<'v>,
    spent: &'v mut u64,
    record: Record<S>,
    /// The first refusal. It holds even if the step goes on.
    refused: Option<Refused>,
}
impl<'v, S: Steps + ?Sized> View<'v, S> {
    pub(super) fn new(
        cells: &'v Cells<S>,
        at: u64,
        bounds: &'v Bounds<'v>,
        spent: &'v mut u64,
    ) -> Self {
        Self {
            cells,
            at,
            bounds,
            spent,
            record: Record::default(),
            refused: None,
        }
    }
    pub(super) fn finish(self) -> Result<Record<S>, Refused> {
        match self.refused {
            Some(refused) => Err(refused),
            None => Ok(self.record),
        }
    }
    /// The position of this step. It stays the same when the step runs again.
    pub fn position(&self) -> u64 {
        self.at
    }
    /// Count reads before they are made.
    fn charge(&mut self, reads: usize) -> Result<(), Refused> {
        let checked = || {
            self.bounds.proceed()?;
            let spent = self.spent.checked_add(reads as u64);
            spent
                .filter(|spent| *spent <= self.bounds.reads)
                .ok_or(Refused::Reads)
        };
        let outcome = self.refused.map_or_else(checked, Err);
        match outcome {
            Ok(spent) => *self.spent = spent,
            Err(refused) => self.refused = Some(refused),
        }
        outcome.map(|_| ())
    }
    /// The value of a key, or None if it has none. Then this step runs again
    /// once there is one.
    pub fn get(&mut self, key: &S::Key) -> Result<Option<S::Value>, Refused> {
        self.charge(1)?;
        if let Some(written) = self.record.writes.get(key) {
            return Ok(written.as_deref().cloned());
        }
        if !self.record.reads.contains(key) {
            self.record.reads.insert(key.clone());
        }
        let found = self.cells.before(self.at, key);
        Ok(found.map(|value| S::Value::clone(value)))
    }
    /// The keys of a topic that have a value, in order. This step runs again
    /// once there are others. For a change of their values, read them.
    ///
    /// Counts one read, one for each key of the topic that any step wrote or
    /// removed, and one for each key that this step did.
    pub fn under(&mut self, topic: &S::Topic) -> Result<Vec<S::Key>, Refused> {
        let members = self.cells.members(topic);
        let looks = members.len() + self.record.writes.len();
        self.charge(looks.saturating_add(1))?;
        if !self.record.topics.contains(topic) {
            self.record.topics.insert(topic.clone());
        }
        let members = self.cells.members(topic);
        let found = members.filter(|key| self.cells.before(self.at, key).is_some());
        let mut found: BTreeSet<S::Key> = found.cloned().collect();
        for (key, value) in &self.record.writes {
            match value {
                Some(_) if S::topic(key) == *topic => _ = found.insert(key.clone()),
                Some(_) => {}
                None => _ = found.remove(key),
            }
        }
        Ok(found.into_iter().collect())
    }
    /// Give a key a value. Later steps see it, and so does this one.
    pub fn set(&mut self, key: S::Key, value: S::Value) {
        self.record.writes.insert(key, Some(Arc::new(value)));
    }
    /// Take the value of a key away.
    pub fn remove(&mut self, key: S::Key) {
        self.record.writes.insert(key, None);
    }
}
