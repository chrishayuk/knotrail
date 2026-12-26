//! Which results are not known to hold.
use super::Place;
use crate::snapshot::Id;
use std::collections::{btree_map::Entry, BTreeMap};

/// Ticks as disjoint half-open ranges, start to end. Most occurrences have one,
/// which needs no tree.
#[derive(Clone)]
pub(super) enum Ranges {
    One(u64, u64),
    Many(BTreeMap<u64, u64>),
}
impl Ranges {
    pub fn contains(&self, tick: u64) -> bool {
        self.before(tick).is_some_and(|(_, end)| tick < end)
    }
    /// The last range that starts at a tick or before it.
    fn before(&self, tick: u64) -> Option<(u64, u64)> {
        match self {
            Self::One(start, end) => (*start <= tick).then_some((*start, *end)),
            Self::Many(ranges) => {
                let range = ranges.range(..=tick).next_back();
                range.map(|(start, end)| (*start, *end))
            }
        }
    }
    /// The first range that starts at a tick or after it.
    fn after(&self, tick: u64) -> Option<u64> {
        match self {
            Self::One(start, _) => (*start >= tick).then_some(*start),
            Self::Many(ranges) => ranges.range(tick..).next().map(|(start, _)| *start),
        }
    }
    /// Add ticks, joining any range they touch.
    pub fn insert(&mut self, start: u64, end: u64) {
        match self {
            Self::One(s, e) if *s <= end && start <= *e => {
                (*s, *e) = (start.min(*s), end.max(*e));
            }
            Self::One(s, e) => *self = Self::Many(BTreeMap::from([(*s, *e), (start, end)])),
            Self::Many(ranges) => {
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
        }
    }
    /// What is left without some ticks, or None if nothing is.
    pub fn without(self, from: u64, to: u64) -> Option<Self> {
        let mut ranges = match self {
            Self::One(start, end) if from <= start && end <= to => return None,
            Self::One(start, end) => BTreeMap::from([(start, end)]),
            Self::Many(ranges) => ranges,
        };
        while let Some((start, end)) = ranges.range(..to).next_back().map(|(s, e)| (*s, *e)) {
            if end <= from {
                break;
            }
            ranges.remove(&start);
            let left = (start < from).then_some((start, from));
            let right = (to < end).then_some((to, end));
            ranges.extend(left.into_iter().chain(right));
        }
        match ranges.len() {
            0 => None,
            1 => ranges.pop_first().map(|(start, end)| Self::One(start, end)),
            _ => Some(Self::Many(ranges)),
        }
    }
    fn ticks(&self) -> impl Iterator<Item = u64> + '_ {
        let (one, many) = match self {
            Self::One(start, end) => (Some((*start, *end)), None),
            Self::Many(ranges) => (None, Some(ranges)),
        };
        let many = many
            .into_iter()
            .flatten()
            .map(|(start, end)| (*start, *end));
        one.into_iter()
            .chain(many)
            .flat_map(|(start, end)| start..end)
    }
}

/// Places whose result must be established again before use.
#[derive(Default)]
pub(super) struct Stale(BTreeMap<Id, Ranges>);
impl Stale {
    pub fn contains(&self, (tick, node): Place) -> bool {
        self.0
            .get(&node)
            .is_some_and(|ranges| ranges.contains(tick))
    }
    /// The first tick from the given one on at which an occurrence is marked.
    pub fn next(&self, node: Id, tick: u64) -> Option<u64> {
        if self.contains((tick, node)) {
            return Some(tick);
        }
        self.0.get(&node)?.after(tick)
    }
    /// Mark a range of ticks, joining any it touches.
    pub fn insert(&mut self, node: Id, start: u64, end: u64) {
        if start >= end {
            return;
        }
        let ranges = self.0.entry(node).or_insert(Ranges::One(start, end));
        ranges.insert(start, end);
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
        let was_marked = self.contains((tick, node));
        if let Entry::Occupied(mut entry) = self.0.entry(node) {
            if was_marked {
                let ranges = std::mem::replace(entry.get_mut(), Ranges::One(tick, tick));
                match ranges.without(tick, tick + 1) {
                    Some(left) => _ = entry.insert(left),
                    None => _ = entry.remove(),
                }
            }
        }
        was_marked
    }
    pub fn forget(&mut self, node: Id) {
        self.0.remove(&node);
    }
    /// Occurrences marked at a tick.
    pub fn at(&self, tick: u64) -> impl Iterator<Item = Id> + '_ {
        self.0
            .keys()
            .copied()
            .filter(move |id| self.contains((tick, *id)))
    }
    pub fn places(&self) -> impl Iterator<Item = Place> + '_ {
        self.0
            .iter()
            .flat_map(|(id, ranges)| ranges.ticks().map(|tick| (tick, *id)))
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
                ranges.forget(1);
                plain.clear();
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
