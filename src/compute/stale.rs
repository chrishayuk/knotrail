//! Which results are not known to hold.
use super::Place;
use crate::snapshot::Id;
use std::collections::BTreeMap;

/// Ticks as disjoint half-open ranges, start to end.
type Ranges = BTreeMap<u64, u64>;

/// Places whose result must be established again before use.
#[derive(Default)]
pub(super) struct Stale(BTreeMap<Id, Ranges>);
impl Stale {
    pub fn contains(&self, (tick, node): Place) -> bool {
        let ranges = self.0.get(&node);
        let before = ranges.and_then(|r| r.range(..=tick).next_back());
        before.is_some_and(|(_, end)| tick < *end)
    }
    /// The first tick from the given one on at which an occurrence is marked.
    pub fn next(&self, node: Id, tick: u64) -> Option<u64> {
        if self.contains((tick, node)) {
            return Some(tick);
        }
        let (start, _) = self.0.get(&node)?.range(tick..).next()?;
        Some(*start)
    }
    /// Mark a range of ticks, joining any it touches.
    pub fn insert(&mut self, node: Id, start: u64, end: u64) {
        if start >= end {
            return;
        }
        let ranges = self.0.entry(node).or_default();
        let (mut low, mut high) = (start, end);
        while let Some((s, e)) = ranges.range(..=high).next_back().map(|(s, e)| (*s, *e)) {
            if e < low {
                break;
            }
            ranges.remove(&s);
            (low, high) = (low.min(s), high.max(e));
        }
        ranges.insert(low, high);
    }
    /// Mark places and return those that were not marked before.
    pub fn mark(&mut self, places: impl IntoIterator<Item = Place>) -> Vec<Place> {
        let mut fresh = vec![];
        for (tick, node) in places {
            if !self.contains((tick, node)) {
                self.insert(node, tick, tick + 1);
                fresh.push((tick, node));
            }
        }
        fresh
    }
    /// Returns whether the place was marked.
    pub fn remove(&mut self, (tick, node): Place) -> bool {
        let Some(ranges) = self.0.get_mut(&node) else {
            return false;
        };
        let found = ranges.range(..=tick).next_back().map(|(s, e)| (*s, *e));
        let found = found.filter(|(_, end)| tick < *end);
        if let Some((start, end)) = found {
            ranges.remove(&start);
            if start < tick {
                ranges.insert(start, tick);
            }
            if tick + 1 < end {
                ranges.insert(tick + 1, end);
            }
        }
        if ranges.is_empty() {
            self.0.remove(&node);
        }
        found.is_some()
    }
    pub fn forget(&mut self, node: Id) {
        self.0.remove(&node);
    }
    /// Forget marks from this tick on.
    pub fn truncate(&mut self, ticks: u64) {
        self.0.retain(|_, ranges| {
            ranges.split_off(&ticks);
            if let Some(mut last) = ranges.last_entry() {
                let end = last.get_mut();
                *end = ticks.min(*end);
            }
            !ranges.is_empty()
        });
    }
    /// Occurrences marked at a tick.
    pub fn at(&self, tick: u64) -> impl Iterator<Item = Id> + '_ {
        self.0
            .keys()
            .copied()
            .filter(move |id| self.contains((tick, *id)))
    }
    pub fn places(&self) -> impl Iterator<Item = Place> + '_ {
        self.0.iter().flat_map(|(id, ranges)| {
            let ticks = ranges.iter().flat_map(|(start, end)| *start..*end);
            ticks.map(|tick| (tick, *id))
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn ranges_match_a_plain_set() {
        let (mut ranges, mut plain) = (Stale::default(), BTreeSet::new());
        let mut x = 1u64;
        for _ in 0..4000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (tick, len) = ((x >> 40) % 30, (x >> 50) % 6);
            if (x >> 57) & 63 == 0 {
                ranges.truncate(tick);
                plain.retain(|(t, _)| *t < tick);
            } else if (x >> 60) & 1 == 0 {
                ranges.insert(1, tick, tick + len);
                plain.extend((tick..tick + len).map(|t| (t, 1)));
            } else {
                assert_eq!(ranges.remove((tick, 1)), plain.remove(&(tick, 1)));
            }
            let next = plain.range((tick, 1)..).next().map(|(tick, _)| *tick);
            assert_eq!(ranges.next(1, tick), next);
            assert!(ranges.places().eq(plain.iter().copied()));
            assert!((0..40).all(|t| ranges.contains((t, 1)) == plain.contains(&(t, 1))));
        }
    }
}
