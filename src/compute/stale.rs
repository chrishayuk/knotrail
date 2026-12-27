//! Which results are not known to hold.
use super::Place;
use crate::Id;
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

/// The end of a range that reaches the last tick. It goes on through whatever
/// ticks follow, so a new tick need not look at what was in doubt before.
const OPEN: u64 = u64::MAX;

/// Ticks as disjoint half-open ranges, start to end. Most occurrences have one,
/// which needs no tree.
enum Ranges {
    One(u64, u64),
    Many(BTreeMap<u64, u64>),
}
impl Ranges {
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
    fn insert(&mut self, start: u64, end: u64) {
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
    /// What is left of so many ticks without one that is in here, or None if
    /// nothing is.
    fn without(self, tick: u64, ticks: u64) -> Option<Self> {
        let Some((start, end)) = self.before(tick) else {
            return Some(self);
        };
        let left = (start < tick).then_some((start, tick));
        let right = (tick + 1 < end.min(ticks)).then_some((tick + 1, end));
        let mut ranges = match self {
            Self::One(..) => BTreeMap::new(),
            Self::Many(ranges) => ranges,
        };
        ranges.remove(&start);
        ranges.extend(left.into_iter().chain(right));
        match ranges.len() {
            0 => None,
            1 => ranges.pop_first().map(|(start, end)| Self::One(start, end)),
            _ => Some(Self::Many(ranges)),
        }
    }
    fn is_open(&self) -> bool {
        match self {
            Self::One(_, end) => *end == OPEN,
            Self::Many(ranges) => ranges.last_key_value().is_some_and(|(_, end)| *end == OPEN),
        }
    }
    /// Those of so many ticks that are in here.
    fn within(&self, ticks: u64) -> impl Iterator<Item = u64> + '_ {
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
            .flat_map(move |(start, end)| start..end.min(ticks))
    }
}

/// Places whose result must be established again before use.
///
/// Whatever is marked at the last tick is marked at the next one too, once
/// there is one: it reads what it read before, so it is in doubt as before. To
/// tell the last tick, changes are told how many ticks there are.
#[derive(Default)]
pub(super) struct Stale {
    ranges: BTreeMap<Id, Ranges>,
    /// Occurrences marked at the last tick.
    open: BTreeSet<Id>,
}
impl Stale {
    /// All ticks of these occurrences, which are named in ascending order.
    #[cfg(feature = "sqlite")]
    pub fn everywhere(nodes: impl Iterator<Item = Id>) -> Self {
        let ranges: BTreeMap<_, _> = nodes.map(|id| (id, Ranges::One(0, OPEN))).collect();
        let open = ranges.keys().copied().collect();
        Self { ranges, open }
    }
    pub fn contains(&self, (tick, node): Place) -> bool {
        let before = self
            .ranges
            .get(&node)
            .and_then(|ranges| ranges.before(tick));
        before.is_some_and(|(_, end)| tick < end)
    }
    /// The first tick from the given one on at which an occurrence is marked.
    pub fn next(&self, node: Id, tick: u64) -> Option<u64> {
        if self.contains((tick, node)) {
            return Some(tick);
        }
        self.ranges.get(&node)?.after(tick)
    }
    /// Mark a range of ticks, joining any it touches.
    pub fn insert(&mut self, node: Id, start: u64, end: u64, ticks: u64) {
        if start >= end {
            return;
        }
        let end = if end < ticks { end } else { OPEN };
        if end == OPEN {
            self.open.insert(node);
        }
        let ranges = self.ranges.entry(node).or_insert(Ranges::One(start, end));
        ranges.insert(start, end);
    }
    /// Mark places and return those that were not marked before.
    pub fn mark(&mut self, places: impl IntoIterator<Item = Place>, ticks: u64) -> Vec<Place> {
        let mut fresh = vec![];
        for (tick, node) in places {
            if !self.contains((tick, node)) {
                self.insert(node, tick, tick + 1, ticks);
                fresh.push((tick, node));
            }
        }
        fresh
    }
    /// Returns whether the place was marked.
    pub fn remove(&mut self, (tick, node): Place, ticks: u64) -> bool {
        let was_marked = self.contains((tick, node));
        if let Entry::Occupied(mut entry) = self.ranges.entry(node) {
            if was_marked {
                let ranges = std::mem::replace(entry.get_mut(), Ranges::One(tick, tick));
                match ranges.without(tick, ticks) {
                    Some(left) => {
                        if !left.is_open() {
                            self.open.remove(&node);
                        }
                        entry.insert(left);
                    }
                    None => {
                        self.open.remove(&node);
                        entry.remove();
                    }
                }
            }
        }
        was_marked
    }
    /// Unmark an occurrence from one tick on.
    #[cfg(any(feature = "sqlite", test))]
    pub fn cut(&mut self, node: Id, tick: u64) {
        let Some(ranges) = self.ranges.remove(&node) else {
            return;
        };
        self.open.remove(&node);
        let all = match ranges {
            Ranges::One(start, end) => BTreeMap::from([(start, end)]),
            Ranges::Many(ranges) => ranges,
        };
        for (start, end) in all.range(..tick) {
            // It ends before a later tick, so it does not reach the last one.
            self.insert(node, *start, tick.min(*end), OPEN);
        }
    }
    pub fn forget(&mut self, node: Id) {
        self.ranges.remove(&node);
        self.open.remove(&node);
    }
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
    /// Whether an occurrence is marked at the last tick.
    pub fn is_at_last(&self, node: Id) -> bool {
        self.open.contains(&node)
    }
    /// Occurrences marked at the last tick.
    pub fn at_last(&self) -> impl Iterator<Item = Id> + '_ {
        self.open.iter().copied()
    }
    /// All that is marked in so many ticks.
    pub fn places(&self, ticks: u64) -> impl Iterator<Item = Place> + '_ {
        self.ranges
            .iter()
            .flat_map(move |(id, ranges)| ranges.within(ticks).map(|tick| (tick, *id)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Marks, and a plain set of the same places, over a growing and shrinking
    /// number of ticks.
    #[test]
    fn ranges_match_a_plain_set() {
        const NODES: u64 = 3;
        let (mut ranges, mut plain) = (Stale::default(), BTreeSet::new());
        let (mut ticks, mut x) = (1u64, 1u64);
        for _ in 0..20_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (tick, len) = ((x >> 40) % ticks, (x >> 50) % 6);
            let id = (x >> 45) % NODES;
            match (x >> 57) & 31 {
                0 => {
                    ranges.forget(id);
                    plain.retain(|(_, other)| *other != id);
                }
                // What is in doubt at the last tick is so at the next one.
                1..=3 if ticks < 40 => {
                    let last = (0..NODES).filter(|id| plain.contains(&(ticks - 1, *id)));
                    let next: Vec<Place> = last.map(|id| (ticks, id)).collect();
                    plain.extend(next);
                    ticks += 1;
                }
                // A tick is dropped as it began.
                4..=5 if ticks > 1 => {
                    ticks -= 1;
                    for id in 0..NODES {
                        match plain.contains(&(ticks - 1, id)) {
                            true => _ = ranges.mark([(ticks, id)], ticks + 1),
                            false => _ = ranges.remove((ticks, id), ticks + 1),
                        }
                        plain.remove(&(ticks, id));
                    }
                }
                6 => {
                    ranges.cut(id, tick);
                    plain.retain(|(at, other)| *other != id || *at < tick);
                }
                7..=17 => {
                    let end = (tick + len).min(ticks);
                    ranges.insert(id, tick, end, ticks);
                    plain.extend((tick..end).map(|tick| (tick, id)));
                }
                _ => {
                    let was_marked = plain.remove(&(tick, id));
                    assert_eq!(ranges.remove((tick, id), ticks), was_marked);
                }
            }
            let mut listed: Vec<Place> = ranges.places(ticks).collect();
            listed.sort();
            assert!(listed.iter().eq(&plain));
            let last = (0..NODES).filter(|id| plain.contains(&(ticks - 1, *id)));
            assert!(ranges.at_last().eq(last));
            assert_eq!(ranges.is_empty(), plain.is_empty());
            for id in 0..NODES {
                let next = (tick..ticks).find(|tick| plain.contains(&(*tick, id)));
                assert_eq!(ranges.next(id, tick).filter(|tick| *tick < ticks), next);
                let is_marked = |tick| plain.contains(&(tick, id));
                assert!((0..ticks).all(|t| ranges.contains((t, id)) == is_marked(t)));
            }
        }
    }
}
