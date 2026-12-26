//! Every value that every step wrote, and who read what.
use super::Steps;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound::{Excluded, Included, Unbounded},
};

/// What one step did.
pub(super) struct Record<S: Steps + ?Sized> {
    /// Keys that it read, unless it had written them itself.
    pub reads: BTreeSet<S::Key>,
    pub topics: BTreeSet<S::Topic>,
    /// None removes a value.
    pub writes: BTreeMap<S::Key, Option<S::Value>>,
}
impl<S: Steps + ?Sized> Default for Record<S> {
    fn default() -> Self {
        Self {
            reads: BTreeSet::new(),
            topics: BTreeSet::new(),
            writes: BTreeMap::new(),
        }
    }
}
type Readers<T> = BTreeMap<T, BTreeSet<u64>>;
pub(super) struct Cells<S: Steps + ?Sized> {
    /// By key and the step that wrote. No map is empty.
    written: BTreeMap<S::Key, BTreeMap<u64, Option<S::Value>>>,
    /// Every key in `written`, by topic.
    members: BTreeMap<S::Topic, BTreeSet<S::Key>>,
    readers: Readers<S::Key>,
    /// Steps that asked which keys of a topic have a value.
    topic_readers: Readers<S::Topic>,
}
impl<S: Steps + ?Sized> Default for Cells<S> {
    fn default() -> Self {
        Self {
            written: BTreeMap::new(),
            members: BTreeMap::new(),
            readers: BTreeMap::new(),
            topic_readers: BTreeMap::new(),
        }
    }
}
/// Remove one member of a set, and the set with its last one.
fn leave<K: Ord, V: Ord>(sets: &mut BTreeMap<K, BTreeSet<V>>, key: &K, member: &V) {
    if let Some(set) = sets.get_mut(key) {
        set.remove(member);
        if set.is_empty() {
            sets.remove(key);
        }
    }
}
fn join<K: Ord + Clone, V: Ord>(sets: &mut BTreeMap<K, BTreeSet<V>>, key: &K, member: V) {
    match sets.get_mut(key) {
        Some(set) => _ = set.insert(member),
        None => _ = sets.insert(key.clone(), BTreeSet::from([member])),
    }
}
impl<S: Steps + ?Sized> Cells<S> {
    pub fn latest(&self, key: &S::Key) -> Option<&S::Value> {
        self.written.get(key)?.values().next_back()?.as_ref()
    }
    /// The value that a step finds.
    pub fn before(&self, at: u64, key: &S::Key) -> Option<&S::Value> {
        let earlier = self.written.get(key)?.range(..at);
        earlier.last()?.1.as_ref()
    }
    /// The value that a step leaves, had it done this.
    fn after<'c>(&'c self, at: u64, done: &'c Record<S>, key: &S::Key) -> Option<&'c S::Value> {
        let written = done.writes.get(key);
        written.map_or_else(|| self.before(at, key), Option::as_ref)
    }
    /// Keys of a topic that had a value at some time.
    pub fn members(&self, topic: &S::Topic) -> impl ExactSizeIterator<Item = &S::Key> {
        // An empty set is not stored, so its iterator stands for none.
        let keys = self.members.get(topic).map(BTreeSet::iter);
        keys.unwrap_or_default()
    }
    /// The later steps that read something that would be different if one step
    /// had done `new` instead of `old`, which is still in place.
    pub fn affected(&self, at: u64, old: &Record<S>, new: &Record<S>) -> BTreeSet<u64> {
        let mut affected = BTreeSet::new();
        let only_new = new.writes.keys().filter(|k| !old.writes.contains_key(k));
        for key in old.writes.keys().chain(only_new) {
            let (before, after) = (self.after(at, old, key), self.after(at, new, key));
            if before == after {
                continue;
            }
            // The next step that writes the key may read it before.
            let later = (Excluded(at), Unbounded);
            let next = self.written.get(key).and_then(|w| w.range(later).next());
            let reach = (
                Excluded(at),
                next.map_or(Unbounded, |(next, _)| Included(*next)),
            );
            let steps = |readers: Option<&BTreeSet<u64>>| -> Vec<u64> {
                readers.map_or(vec![], |all| all.range(reach).copied().collect())
            };
            affected.extend(steps(self.readers.get(key)));
            if before.is_some() != after.is_some() {
                affected.extend(steps(self.topic_readers.get(&S::topic(key))));
            }
        }
        affected
    }
    pub fn insert(&mut self, at: u64, record: &Record<S>) {
        for (key, value) in &record.writes {
            if !self.written.contains_key(key) {
                join(&mut self.members, &S::topic(key), key.clone());
                self.written.insert(key.clone(), BTreeMap::new());
            }
            if let Some(written) = self.written.get_mut(key) {
                written.insert(at, value.clone());
            }
        }
        let reads = record.reads.iter();
        reads.for_each(|key| join(&mut self.readers, key, at));
        let topics = record.topics.iter();
        topics.for_each(|topic| join(&mut self.topic_readers, topic, at));
    }
    pub fn remove(&mut self, at: u64, record: &Record<S>) {
        record.writes.keys().for_each(|key| self.unwrite(at, key));
        self.unread(at, record);
    }
    fn unwrite(&mut self, at: u64, key: &S::Key) {
        let Some(written) = self.written.get_mut(key) else {
            return;
        };
        written.remove(&at);
        if written.is_empty() {
            self.written.remove(key);
            leave(&mut self.members, &S::topic(key), key);
        }
    }
    fn unread(&mut self, at: u64, record: &Record<S>) {
        let reads = record.reads.iter();
        reads.for_each(|key| leave(&mut self.readers, key, &at));
        let topics = record.topics.iter();
        topics.for_each(|topic| leave(&mut self.topic_readers, topic, &at));
    }
    /// Number of values held.
    #[cfg(test)]
    pub fn values(&self) -> u64 {
        self.written
            .values()
            .map(|written| written.len() as u64)
            .sum()
    }
    /// Number of reads held, by key and by topic.
    #[cfg(test)]
    pub fn reads(&self) -> usize {
        let topics = self.topic_readers.values().map(BTreeSet::len);
        self.readers.values().map(BTreeSet::len).chain(topics).sum()
    }
    /// Forget what a step read, and what it wrote unless a step from `before`
    /// on can still find it.
    pub fn settle(&mut self, at: u64, before: u64, record: &Record<S>) {
        self.unread(at, record);
        for (key, value) in &record.writes {
            let written = self.written.get(key);
            let later = (Excluded(at), Excluded(before));
            let is_replaced = written.is_some_and(|w| w.range(later).next().is_some());
            // Nothing at all reads the same as something removed.
            if is_replaced || value.is_none() {
                self.unwrite(at, key);
            }
        }
    }
}
