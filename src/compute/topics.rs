//! Who is found under a topic, and who depends on that, at each tick.
use super::{stale::Ranges, Topic};
use crate::{ordered2::Occurrence, snapshot::Id};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// Every tick from some tick on, the ones still to come included.
pub(super) const FOREVER: u64 = u64::MAX;
/// What an operation found under each topic that it watches, by ID.
pub(super) type Found<'c> = BTreeMap<Topic, Vec<Occurrence<'c>>>;
/// The topics of one occurrence and the ticks at which it has them.
type Named = BTreeMap<Topic, Ranges>;

/// Pairs of occurrences and topics, found from either side.
#[derive(Default)]
struct Index {
    topics: BTreeMap<Id, Named>,
    /// Everyone who has the topic at some tick.
    ids: BTreeMap<Topic, BTreeSet<Id>>,
}
impl Index {
    fn of(&self, id: Id, tick: u64) -> impl Iterator<Item = Topic> + '_ {
        let named = self.topics.get(&id).into_iter().flatten();
        let now = named.filter(move |(_, ticks)| ticks.contains(tick));
        now.map(|(topic, _)| *topic)
    }
    fn under(&self, topic: Topic, tick: u64) -> impl Iterator<Item = Id> + '_ {
        let ids = self.ids.get(&topic).into_iter().flatten().copied();
        ids.filter(move |id| self.topics[id][&topic].contains(tick))
    }
    /// Give an occurrence exactly these topics during some ticks. Returns what
    /// it had at all ticks, for [`Index::restore`], if it has or had any.
    fn set(&mut self, id: Id, ticks: &Range<u64>, topics: &BTreeSet<Topic>) -> Option<Named> {
        if topics.is_empty() && !self.topics.contains_key(&id) {
            return None;
        }
        let old = self.topics.get(&id).cloned().unwrap_or_default();
        let mut named = Named::new();
        for (topic, had) in &old {
            if let Some(left) = had.clone().without(ticks.start, ticks.end) {
                named.insert(*topic, left);
            }
        }
        for topic in topics {
            let range = Ranges::One(ticks.start, ticks.end);
            let has = named.entry(*topic).or_insert(range);
            has.insert(ticks.start, ticks.end);
        }
        self.restore(id, named);
        Some(old)
    }
    fn restore(&mut self, id: Id, named: Named) {
        for topic in self.topics.remove(&id).unwrap_or_default().keys() {
            if let Some(ids) = self.ids.get_mut(topic) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.ids.remove(topic);
                }
            }
        }
        for topic in named.keys() {
            self.ids.entry(*topic).or_default().insert(id);
        }
        if !named.is_empty() {
            self.topics.insert(id, named);
        }
    }
}
/// What one occurrence declares.
#[derive(Default)]
pub(super) struct Declared {
    /// Where it is found.
    pub topics: BTreeSet<Topic>,
    /// What it depends on.
    pub watches: BTreeSet<Topic>,
}
/// How to undo one [`Topics::set`].
pub(super) struct Before {
    id: Id,
    topics: Option<Named>,
    watches: Option<Named>,
}
/// Agrees at every tick with the commit that the tick runs on.
#[derive(Default)]
pub(super) struct Topics {
    found: Index,
    watchers: Index,
}
impl Topics {
    /// Returns None if there was nothing to change.
    pub fn set(&mut self, id: Id, ticks: &Range<u64>, declared: &Declared) -> Option<Before> {
        let topics = self.found.set(id, ticks, &declared.topics);
        let watches = self.watchers.set(id, ticks, &declared.watches);
        let is_changed = topics.is_some() || watches.is_some();
        is_changed.then_some(Before {
            id,
            topics,
            watches,
        })
    }
    pub fn restore(&mut self, before: Before) {
        if let Some(topics) = before.topics {
            self.found.restore(before.id, topics);
        }
        if let Some(watches) = before.watches {
            self.watchers.restore(before.id, watches);
        }
    }
    /// The topics under which an occurrence is found.
    pub fn of(&self, id: Id, tick: u64) -> impl Iterator<Item = Topic> + '_ {
        self.found.of(id, tick)
    }
    pub fn watched_by(&self, id: Id, tick: u64) -> impl Iterator<Item = Topic> + '_ {
        self.watchers.of(id, tick)
    }
    /// Everyone found under a topic, in ascending order.
    pub fn under(&self, topic: Topic, tick: u64) -> impl Iterator<Item = Id> + '_ {
        self.found.under(topic, tick)
    }
    /// Everyone who depends on what is under any of these.
    pub fn watchers(&self, topics: &BTreeSet<Topic>, tick: u64) -> BTreeSet<Id> {
        let watchers = |topic: &Topic| self.watchers.under(*topic, tick);
        topics.iter().flat_map(watchers).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_matches_a_plain_set_and_can_be_put_back() {
        const TICKS: u64 = 8;
        const IDS: u64 = 5;
        let all: Vec<Topic> = (0..4u8).map(|t| Topic::new("test", &[t])).collect();
        let (mut index, mut plain) = (Index::default(), BTreeSet::new());
        let mut x = 1u64;
        for _ in 0..3000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (id, start) = ((x >> 40) % IDS, (x >> 45) % TICKS);
            let ticks = match (x >> 50) % 3 {
                0 => start..FOREVER,
                _ => start..start + 1,
            };
            let chosen = all
                .iter()
                .enumerate()
                .filter(|(i, _)| x >> (52 + i) & 1 == 1);
            let topics: BTreeSet<Topic> = chosen.map(|(_, t)| *t).collect();
            let old = index.set(id, &ticks, &topics);
            if (x >> 60).is_multiple_of(4) {
                if let Some(old) = old {
                    index.restore(id, old);
                }
            } else {
                for tick in ticks.start..ticks.end.min(TICKS) {
                    plain.retain(|(t, i, _)| (*t, *i) != (tick, id));
                    plain.extend(topics.iter().map(|topic| (tick, id, *topic)));
                }
            }
            for tick in 0..TICKS {
                for topic in &all {
                    let ids = plain.iter().filter(|(t, _, o)| (t, o) == (&tick, topic));
                    assert!(index.under(*topic, tick).eq(ids.map(|(_, id, _)| *id)));
                }
                for id in 0..IDS {
                    let topics = plain.iter().filter(|(t, i, _)| (*t, *i) == (tick, id));
                    assert!(index.of(id, tick).eq(topics.map(|(.., topic)| *topic)));
                }
            }
        }
    }
}
