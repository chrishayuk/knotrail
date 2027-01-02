//! Names of places, as ranges of ticks.
use super::Place;
use crate::Id;
use std::collections::{BTreeMap, BTreeSet};

/// Places without anything that belongs to them. A change far back reaches long runs of
/// ticks, and each of these takes no more room than one place.
#[derive(Default)]
pub(super) struct Names {
    /// The end of each range, by its occurrence and first tick. No two of them touch.
    ends: BTreeMap<(Id, u64), u64>,
    /// The first ticks of all, in order.
    starts: BTreeSet<Place>,
    count: u64,
}
impl Names {
    pub fn count(&self) -> u64 {
        self.count
    }
    /// The range that a place is in.
    fn range_of(&self, (tick, id): Place) -> Option<(u64, u64)> {
        let ((other, start), end) = self.ends.range(..=(id, tick)).next_back()?;
        (*other == id && tick < *end).then_some((*start, *end))
    }
    pub fn contains(&self, place: Place) -> bool {
        self.range_of(place).is_some()
    }
    fn put(&mut self, id: Id, start: u64, end: u64) {
        if start < end {
            self.ends.insert((id, start), end);
            self.starts.insert((start, id));
        }
    }
    fn take(&mut self, id: Id, start: u64) -> Option<u64> {
        self.starts.remove(&(start, id));
        self.ends.remove(&(id, start))
    }
    /// Returns whether it is new.
    pub fn insert(&mut self, place: Place) -> bool {
        let (tick, id) = place;
        if self.contains(place) {
            return false;
        }
        self.count += 1;
        let before = tick
            .checked_sub(1)
            .and_then(|last| self.range_of((last, id)));
        let start = before.map_or(tick, |(start, _)| start);
        self.take(id, start);
        let end = self.take(id, tick + 1).unwrap_or(tick + 1);
        self.put(id, start, end);
        true
    }
    pub fn remove(&mut self, place: Place) {
        let (tick, id) = place;
        if let Some((start, end)) = self.range_of(place) {
            self.count -= 1;
            self.take(id, start);
            self.put(id, start, tick);
            self.put(id, tick + 1, end);
        }
    }
    /// The lowest tick that is named here.
    pub fn first_tick(&self) -> Option<u64> {
        self.starts.first().map(|(tick, _)| *tick)
    }
    /// Take out the lowest one.
    pub fn pop_first(&mut self) -> Option<Place> {
        let place = self.starts.first().copied()?;
        self.remove(place);
        Some(place)
    }
    /// Those from one tick to before another, in order.
    pub fn within(&self, first: u64, end: u64) -> BTreeSet<Place> {
        let mut places = BTreeSet::new();
        for (start, id) in self.starts.range(..(end, 0)) {
            let last = self.ends[&(*id, *start)].min(end);
            places.extend((first.max(*start)..last).map(|tick| (tick, *id)));
        }
        places
    }
    /// Forget all before a tick.
    pub fn cut(&mut self, tick: u64) {
        while let Some((start, id)) = self.starts.first().copied().filter(|(t, _)| *t < tick) {
            if let Some(end) = self.take(id, start) {
                self.count -= end.min(tick) - start;
                self.put(id, tick, end);
            }
        }
    }
    pub fn ranges(&self) -> impl Iterator<Item = (Id, u64, u64)> + '_ {
        self.ends
            .iter()
            .map(|((id, start), end)| (*id, *start, *end))
    }
    pub fn iter(&self) -> impl Iterator<Item = Place> + '_ {
        let ranges = self.ends.iter();
        ranges.flat_map(|((id, start), end)| (*start..*end).map(move |tick| (tick, *id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_name_what_a_plain_set_does() {
        let (mut names, mut plain) = (Names::default(), BTreeSet::new());
        let mut x = 1u64;
        let mut next = |most: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 20) % most
        };
        for _ in 0..50_000 {
            let place = (next(30), next(4));
            match next(40) {
                0..=20 => assert_eq!(names.insert(place), plain.insert(place)),
                21..=37 => {
                    names.remove(place);
                    plain.remove(&place);
                }
                38 => assert_eq!(names.pop_first(), plain.pop_first()),
                _ => {
                    names.cut(place.0 / 3);
                    plain = plain.split_off(&(place.0 / 3, 0));
                }
            }
            assert_eq!(names.contains(place), plain.contains(&place));
            assert_eq!(names.count(), plain.len() as u64);
            assert_eq!(names.first_tick(), plain.first().map(|(tick, _)| *tick));
            assert!(names.iter().collect::<BTreeSet<_>>() == plain);
            let some: BTreeSet<Place> = plain.range((5, 0)..(5 + place.0, 0)).copied().collect();
            assert!(names.within(5, 5 + place.0) == some);
            // Two that touch are one.
            let is_first = |(tick, id): &&Place| {
                tick.checked_sub(1)
                    .is_none_or(|last| !plain.contains(&(last, *id)))
            };
            assert_eq!(names.ends.len(), plain.iter().filter(is_first).count());
            assert_eq!(names.starts.len(), names.ends.len());
        }
    }
}
