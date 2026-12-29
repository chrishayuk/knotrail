//! Which results are not known to hold.
use super::Place;
use crate::{Id, Pin};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

/// The end of a range that reaches the last tick. It goes on through whatever
/// ticks follow, so a new tick need not look at what was in doubt before.
const OPEN: u64 = u64::MAX;

/// Ticks as disjoint half-open ranges, start to end. Most occurrences have one,
/// which needs no tree.
#[derive(Clone)]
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
    fn insert(&mut self, start: u64, end: u64, count: &mut Count) {
        match self {
            Self::One(s, e) if *s <= end && start <= *e => {
                count.take(*s, *e);
                (*s, *e) = (start.min(*s), end.max(*e));
                count.add(*s, *e);
            }
            Self::One(s, e) => {
                count.add(start, end);
                *self = Self::Many(BTreeMap::from([(*s, *e), (start, end)]));
            }
            Self::Many(ranges) => {
                let (mut low, mut high) = (start, end);
                while let Some((s, e)) = ranges.range(..=high).next_back().map(|(s, e)| (*s, *e)) {
                    if e < low {
                        break;
                    }
                    ranges.remove(&s);
                    count.take(s, e);
                    (low, high) = (low.min(s), high.max(e));
                }
                ranges.insert(low, high);
                count.add(low, high);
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
    fn list(&self) -> Vec<(u64, u64)> {
        match self {
            Self::One(start, end) => vec![(*start, *end)],
            Self::Many(ranges) => ranges.iter().map(|(start, end)| (*start, *end)).collect(),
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

/// How many places there are, kept with every change and never counted from the ranges.
/// What a save writes down is compared with it.
#[derive(Clone, Copy, Default)]
struct Count {
    /// Ticks of ranges that have an end.
    closed: u64,
    /// Ranges without one, and the ticks before each of them.
    open: u64,
    before: u64,
}
impl Count {
    fn add(&mut self, start: u64, end: u64) {
        match end == OPEN {
            true => (self.open, self.before) = (self.open + 1, self.before + start),
            false => self.closed += end - start,
        }
    }
    fn take(&mut self, start: u64, end: u64) {
        match end == OPEN {
            true => (self.open, self.before) = (self.open - 1, self.before - start),
            false => self.closed -= end - start,
        }
    }
}

/// Places whose result must be established again before use.
///
/// Whatever is marked at the last tick is marked at the next one too, once
/// there is one: it reads what it read before, so it is in doubt as before. To
/// tell the last tick, changes are told how many ticks there are.
#[derive(Clone, Default)]
pub(super) struct Stale {
    whole: Whole,
    /// Marks of all others.
    ranges: BTreeMap<Id, Ranges>,
    /// Those of them that are marked at the last tick.
    open: BTreeSet<Id>,
    /// Of the ranges.
    count: Count,
    /// Nobody has gone over the ticks before this one. All of every occurrence is in doubt
    /// there, whoever that is, but for these places.
    since: u64,
    established: BTreeSet<Place>,
}
/// Occurrences that are marked at every tick. After resuming that is all of
/// them, and most are never asked for, so nothing here lists them.
#[derive(Clone, Default)]
struct Whole {
    /// The commit whose occurrences these are, or None if there are none. The
    /// graph lists them when somebody has to go through all.
    commit: Option<Pin>,
    /// How many of them are still marked everywhere.
    rest: u64,
    /// Everything else: those that are no longer marked everywhere, and those
    /// that came later.
    left: BTreeSet<Id>,
}
impl Whole {
    fn contains(&self, node: Id) -> bool {
        self.commit.is_some() && !self.left.contains(&node)
    }
    /// Returns whether it was there.
    fn remove(&mut self, node: Id) -> bool {
        let was_there = self.contains(node);
        if was_there {
            self.left.insert(node);
            self.rest -= 1;
            if self.rest == 0 {
                *self = Self::default();
            }
        }
        was_there
    }
}
impl Stale {
    /// All ticks of every occurrence in a commit, which has so many.
    pub fn everywhere(commit: Pin, count: u64) -> Self {
        let whole = Whole {
            commit: (count > 0).then_some(commit),
            rest: count,
            left: BTreeSet::new(),
        };
        Self {
            whole,
            ..Self::default()
        }
    }
    /// The commit to list, if some of its occurrences are marked everywhere.
    /// Those are the ones for which [`Stale::is_everywhere`] holds.
    pub fn listed_in(&self) -> Option<Pin> {
        self.whole.commit
    }
    /// Asked only about occurrences of that commit and those that were
    /// [announced](Stale::announce).
    pub fn is_everywhere(&self, node: Id) -> bool {
        self.whole.contains(node)
    }
    /// An occurrence that the listed commit does not have. It is marked only
    /// where somebody marks it. Call this before anything else about it.
    pub fn announce(&mut self, node: Id) {
        if self.whole.commit.is_some() {
            self.whole.left.insert(node);
        }
    }
    /// List them from another commit, which has every one that is still marked
    /// everywhere. All others in it were announced or are no longer whole.
    pub fn list_in(&mut self, commit: Pin) {
        if let Some(listed) = &mut self.whole.commit {
            *listed = commit;
        }
    }
    /// Keep the marks of an occurrence one by one, before some of them change.
    fn single_out(&mut self, node: Id) {
        if self.whole.remove(node) {
            self.ranges.insert(node, Ranges::One(0, OPEN));
            self.count.add(0, OPEN);
            self.open.insert(node);
        }
    }
    /// Whether nothing is known of some earlier ticks.
    #[cfg(test)]
    pub fn is_since_later(&self) -> bool {
        self.since > 0
    }
    /// Whatever is not known of a tick before this one counts as in doubt from now on. An
    /// occurrence that only an earlier graph has is not named here, and must not pass for one
    /// that needs nothing.
    pub fn known_since(&mut self, tick: u64) {
        self.since = tick;
    }
    pub fn contains(&self, (tick, node): Place) -> bool {
        if tick < self.since {
            return !self.established.contains(&(tick, node));
        }
        let before = self
            .ranges
            .get(&node)
            .and_then(|ranges| ranges.before(tick));
        before.is_some_and(|(_, end)| tick < end) || self.whole.contains(node)
    }
    /// The first tick from the given one on at which an occurrence is marked.
    pub fn next(&self, node: Id, tick: u64) -> Option<u64> {
        if let Some(tick) = (tick..self.since).find(|tick| self.contains((*tick, node))) {
            return Some(tick);
        }
        let tick = tick.max(self.since);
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
        if start < self.since {
            let is_in = |tick: &u64| (start..end).contains(tick);
            self.established
                .retain(|(tick, id)| *id != node || !is_in(tick));
        }
        if self.whole.contains(node) {
            return;
        }
        let end = if end < ticks { end } else { OPEN };
        if end == OPEN {
            self.open.insert(node);
        }
        match self.ranges.entry(node) {
            Entry::Occupied(mut entry) => entry.get_mut().insert(start, end, &mut self.count),
            Entry::Vacant(entry) => {
                self.count.add(start, end);
                entry.insert(Ranges::One(start, end));
            }
        }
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
        if tick < self.since {
            return self.established.insert((tick, node));
        }
        self.single_out(node);
        let was_marked = self.contains((tick, node));
        if let Entry::Occupied(mut entry) = self.ranges.entry(node) {
            if was_marked {
                let ranges = std::mem::replace(entry.get_mut(), Ranges::One(tick, tick));
                if let Some((start, end)) = ranges.before(tick) {
                    self.count.take(start, end);
                    if start < tick {
                        self.count.add(start, tick);
                    }
                    if tick + 1 < end.min(ticks) {
                        self.count.add(tick + 1, end);
                    }
                }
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
    pub fn cut(&mut self, node: Id, tick: u64) {
        self.clear(node, tick, OPEN);
    }
    /// Unmark a range of ticks. One that goes on through whatever ticks follow
    /// ends with the highest number there is.
    pub fn clear(&mut self, node: Id, start: u64, end: u64) {
        self.single_out(node);
        let Some(ranges) = self.ranges.remove(&node) else {
            return;
        };
        self.open.remove(&node);
        for (from, to) in ranges.list() {
            self.count.take(from, to);
            // What ends before the last tick keeps its end, and an open one goes on.
            self.insert(node, from, start.min(to), OPEN);
            self.insert(node, end.max(from), to, OPEN);
        }
    }
    /// Unmark every occurrence before a tick, given those marked everywhere.
    pub fn clear_before(&mut self, tick: u64, whole: Vec<Id>) {
        let nodes = whole.into_iter().chain(self.ranges.keys().copied());
        for node in Vec::from_iter(nodes) {
            self.clear(node, 0, tick);
        }
    }
    /// All marks as ranges of ticks, where nothing is marked everywhere at once. One
    /// that reaches the last tick ends with the highest number there is.
    pub fn ranges(&self) -> impl Iterator<Item = (Id, u64, u64)> + '_ {
        debug_assert!(self.whole.commit.is_none());
        self.ranges.iter().flat_map(|(id, ranges)| {
            let ranges = ranges.list().into_iter();
            ranges.map(|(start, end)| (*id, start, end))
        })
    }
    /// The occurrences that are marked anywhere in a range of ticks, where nothing is
    /// marked everywhere at once.
    pub fn nodes_in(&self, start: u64, end: u64) -> Vec<Id> {
        debug_assert!(self.whole.commit.is_none());
        let is_there = |ranges: &Ranges| {
            let goes_on = ranges.before(start).is_some_and(|(_, to)| start < to);
            start < end && (goes_on || ranges.after(start).is_some_and(|tick| tick < end))
        };
        let nodes = self.ranges.iter().filter(|(_, ranges)| is_there(ranges));
        nodes.map(|(node, _)| *node).collect()
    }
    /// Whether an occurrence is marked anywhere in a range of ticks.
    #[cfg(feature = "sqlite")]
    pub fn meets(&self, node: Id, start: u64, end: u64) -> bool {
        self.next(node, start).is_some_and(|tick| tick < end)
    }
    /// The parts of a range of ticks at which an occurrence is marked.
    #[cfg(feature = "sqlite")]
    pub fn parts(&self, node: Id, start: u64, end: u64) -> Vec<(u64, u64)> {
        if self.whole.contains(node) {
            return vec![(start, end)];
        }
        let marked = self.ranges.get(&node).map_or(vec![], Ranges::list);
        let cut = marked
            .into_iter()
            .map(|(low, high)| (low.max(start), high.min(end)));
        cut.filter(|(from, to)| from < to).collect()
    }
    /// The parts of a range of ticks at which an occurrence is not marked.
    pub fn gaps(&self, node: Id, start: u64, end: u64) -> Vec<(u64, u64)> {
        // Of the ticks that nobody has gone over, only what was established since is known.
        let unseen = start..end.min(self.since);
        let known = unseen.filter(|tick| self.established.contains(&(*tick, node)));
        let mut gaps: Vec<(u64, u64)> = known.map(|tick| (tick, tick + 1)).collect();
        let start = start.max(self.since);
        if self.whole.contains(node) || start >= end {
            return gaps;
        }
        let marked = self.ranges.get(&node).map_or(vec![], Ranges::list);
        let mut from = start;
        for (low, high) in marked {
            if from < low.min(end) {
                gaps.push((from, low.min(end)));
            }
            from = from.max(high);
        }
        if from < end {
            gaps.push((from, end));
        }
        gaps
    }
    pub fn forget(&mut self, node: Id) {
        self.whole.remove(node);
        let ranges = self.ranges.remove(&node);
        for (start, end) in ranges.iter().flat_map(Ranges::list) {
            self.count.take(start, end);
        }
        self.open.remove(&node);
    }
    /// How many places this marks in so many ticks.
    pub fn count(&self, ticks: u64) -> u64 {
        let Count {
            closed,
            open,
            before,
        } = self.count;
        (closed + (open + self.whole.rest) * ticks).saturating_sub(before)
    }
    /// The commit of those that are marked everywhere, how many they are, and which are not
    /// among them.
    #[cfg(feature = "sqlite")]
    pub fn whole(&self) -> Option<(Pin, u64, impl Iterator<Item = Id> + '_)> {
        let Whole { commit, rest, left } = &self.whole;
        commit.map(|commit| (commit, *rest, left.iter().copied()))
    }
    /// Ranges of single occurrences beside those that are marked everywhere.
    #[cfg(feature = "sqlite")]
    pub fn single(&self) -> impl Iterator<Item = (Id, u64, u64)> + '_ {
        self.ranges.iter().flat_map(|(id, ranges)| {
            let ranges = ranges.list().into_iter();
            ranges.map(|(start, end)| (*id, start, end))
        })
    }
    /// What [`Self::whole`] and [`Self::single`] said.
    #[cfg(feature = "sqlite")]
    pub fn of(whole: Option<(Pin, u64, BTreeSet<Id>)>, single: Vec<(Id, u64, u64)>) -> Self {
        let mut stale = Self::default();
        if let Some((commit, rest, left)) = whole {
            stale = Self::everywhere(commit, rest);
            stale.whole.left = left;
        }
        for (node, start, end) in single {
            stale.insert(node, start, end, OPEN);
        }
        stale
    }
    /// The same with a range for each of those that are marked everywhere, which are these.
    #[cfg(feature = "sqlite")]
    pub fn spelled_out(mut self, whole: impl IntoIterator<Item = Id>) -> Self {
        self.whole = Whole::default();
        for node in whole {
            self.insert(node, 0, OPEN, OPEN);
        }
        self
    }
    /// What this marks and the other one does not. If both have occurrences that are marked
    /// everywhere, those are of one commit.
    ///
    /// **Whatever either of them names and that commit does not have has to be
    /// [announced](Stale::announce) to both before.** Whoever is marked everywhere is only
    /// known by not being named, so it would count as marked otherwise.
    #[cfg(feature = "sqlite")]
    pub fn without(&self, other: &Self) -> Self {
        debug_assert!(
            other.whole.commit.is_none()
                || self.whole.commit.is_none()
                || self.whole.commit == other.whole.commit
        );
        let mut left = Self::default();
        // Of those that are marked everywhere here, the other one knows some singly.
        let mut single = vec![];
        if self.whole.commit.is_some() {
            match other.whole.commit {
                None => {
                    left.whole = self.whole.clone();
                    single.extend(other.ranges.keys().copied());
                }
                Some(_) => single.extend(other.whole.left.iter().copied()),
            }
            single.retain(|node| self.whole.contains(*node));
        }
        for node in single {
            left.whole.remove(node);
            for (from, to) in other.gaps(node, 0, OPEN) {
                left.insert(node, from, to, OPEN);
            }
        }
        for (node, start, end) in self.single() {
            for (from, to) in other.gaps(node, start, end) {
                left.insert(node, from, to, OPEN);
            }
        }
        left
    }
    /// Every occurrence that is named here, marked or not.
    #[cfg(feature = "sqlite")]
    pub fn named(&self) -> impl Iterator<Item = Id> + '_ {
        let left = self.whole.left.iter().copied();
        left.chain(self.ranges.keys().copied())
    }
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty() && self.whole.commit.is_none()
    }
    /// Whether an occurrence is marked at the last tick.
    pub fn is_at_last(&self, node: Id) -> bool {
        self.open.contains(&node) || self.whole.contains(node)
    }
    /// How much is held for single occurrences.
    #[cfg(all(test, feature = "sqlite"))]
    pub fn entries(&self) -> usize {
        self.whole.left.len() + self.ranges.len() + self.open.len()
    }
    /// Occurrences marked at the last tick, except for those marked everywhere.
    pub fn at_last(&self) -> impl Iterator<Item = Id> + '_ {
        self.open.iter().copied()
    }
    /// All that is marked in so many ticks, given those marked everywhere.
    pub fn places<'s>(&'s self, ticks: u64, whole: &'s [Id]) -> impl Iterator<Item = Place> + 's {
        let whole = whole.iter().copied();
        let whole = whole.flat_map(move |id| (0..ticks).map(move |tick| (tick, id)));
        let ranges = self.ranges.iter();
        whole.chain(ranges.flat_map(move |(id, r)| r.within(ticks).map(|tick| (tick, *id))))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Marks, and a plain set of the same places, over a growing and shrinking
    /// number of ticks.
    #[test]
    fn ranges_match_a_plain_set() {
        compare(Stale::default(), BTreeSet::new(), 1);
    }
    /// The same from where resuming begins.
    #[test]
    fn marks_everywhere_match_a_plain_set() {
        for ticks in 1..200 {
            let plain = (0..ticks % 9 + 1).flat_map(|tick| (0..NODES).map(move |id| (tick, id)));
            compare(Stale::everywhere([1; 32], NODES), plain.collect(), ticks);
        }
    }
    /// Whoever is marked anywhere in a range of ticks is named, also by a range that began
    /// before it or goes on behind it. Whoever is left out would keep marks that have to go.
    #[test]
    fn whoever_is_marked_in_a_range_of_ticks_is_named() {
        const TICKS: u64 = 12;
        let mut random = 7u64;
        let mut next = |most: u64| {
            random = random
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (random >> 33) % most
        };
        let (mut some, mut open) = (0, 0);
        for _ in 0..2000 {
            let (mut stale, mut plain) = (Stale::default(), BTreeSet::new());
            for _ in 0..next(6) {
                let (node, start) = (next(NODES), next(TICKS));
                let end = if next(4) == 0 {
                    OPEN
                } else {
                    start + 1 + next(4)
                };
                stale.insert(node, start, end, OPEN);
                plain.extend((start..end.min(TICKS * 2)).map(|tick| (node, tick)));
                open += u64::from(end == OPEN);
            }
            for start in 0..TICKS + 2 {
                for end in (start..TICKS + 5).chain([OPEN]) {
                    let is_in = |(_, tick): &&(Id, u64)| (start..end).contains(tick);
                    let mut there: Vec<Id> = plain.iter().filter(is_in).map(|p| p.0).collect();
                    there.dedup();
                    assert_eq!(stale.nodes_in(start, end), there, "{start}..{end}");
                    some += there.len();
                }
            }
        }
        assert!(some > 1000 && open > 1000);
    }
    const NODES: u64 = 3;
    /// Before a tick that nobody went over, whoever is not established is in doubt, also one
    /// that nobody ever named.
    #[test]
    fn what_nobody_went_over_is_in_doubt() {
        const TICKS: u64 = 12;
        const SINCE: u64 = 5;
        let mut x = 5u64;
        let mut next = |most: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 20) % most
        };
        for _ in 0..500 {
            let mut stale = Stale::default();
            stale.known_since(SINCE);
            let all = (0..SINCE).flat_map(|tick| (0..NODES).map(move |id| (tick, id)));
            let mut plain: BTreeSet<Place> = all.collect();
            for _ in 0..30 {
                let place = (next(TICKS), next(NODES));
                match next(2) {
                    0 => assert_eq!(stale.remove(place, TICKS), plain.remove(&place)),
                    _ => {
                        let is_new = plain.insert(place);
                        assert_eq!(stale.mark([place], TICKS).len(), usize::from(is_new));
                    }
                }
                for tick in 0..TICKS {
                    for id in 0..NODES {
                        assert_eq!(stale.contains((tick, id)), plain.contains(&(tick, id)));
                        let next = (tick..TICKS).find(|tick| plain.contains(&(*tick, id)));
                        let found = stale.next(id, tick).filter(|tick| *tick < TICKS);
                        assert_eq!(found, next, "{id} from {tick}");
                    }
                    assert_eq!(stale.contains((tick, 99)), tick < SINCE);
                }
            }
        }
    }
    /// Taking marks away, against plain sets. Some occurrences are not in the commit whose
    /// occurrences are marked everywhere, and each was told of the others.
    #[cfg(feature = "sqlite")]
    #[test]
    fn what_is_left_matches_a_plain_set() {
        const ALL: u64 = NODES + 2;
        const TICKS: u64 = 6;
        let mut x = 1u64;
        let mut next = |most: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 20) % most
        };
        for _ in 0..4000 {
            let mut any = || {
                let (mut stale, mut plain) = (Stale::default(), BTreeSet::new());
                if next(2) == 0 {
                    stale = Stale::everywhere([1; 32], NODES);
                    plain.extend((0..TICKS).flat_map(|tick| (0..NODES).map(move |id| (tick, id))));
                }
                (NODES..ALL).for_each(|id| stale.announce(id));
                for _ in 0..next(9) {
                    let place = (next(TICKS), next(ALL));
                    match next(2) {
                        0 => {
                            stale.mark([place], TICKS);
                            plain.insert(place);
                        }
                        _ => {
                            stale.remove(place, TICKS);
                            plain.remove(&place);
                        }
                    }
                }
                (stale, plain)
            };
            let ((one, all), (other, less)) = (any(), any());
            let left = one.without(&other);
            let right: BTreeSet<Place> = &all - &less;
            for place in (0..TICKS).flat_map(|tick| (0..ALL).map(move |id| (tick, id))) {
                assert_eq!(left.contains(place), right.contains(&place), "{place:?}");
            }
            assert_eq!(left.count(TICKS), right.len() as u64);
        }
    }
    fn compare(mut ranges: Stale, mut plain: BTreeSet<Place>, seed: u64) {
        let (mut ticks, mut x) = (plain.last().map_or(1, |(tick, _)| tick + 1), seed);
        let steps = if plain.is_empty() { 20_000 } else { 300 };
        for _ in 0..steps {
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
                18..=19 => {
                    let end = tick + len;
                    ranges.clear(id, tick, if end < ticks { end } else { OPEN });
                    plain.retain(|(at, other)| *other != id || *at < tick || *at >= end);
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
            let whole: Vec<Id> = (0..NODES).filter(|id| ranges.is_everywhere(*id)).collect();
            let mut listed: Vec<Place> = ranges.places(ticks, &whole).collect();
            listed.sort();
            assert!(listed.iter().eq(&plain));
            assert_eq!(ranges.count(ticks), plain.len() as u64);
            let last = (0..NODES).filter(|id| plain.contains(&(ticks - 1, *id)));
            let mut listed: Vec<Id> = ranges.at_last().chain(whole).collect();
            listed.sort();
            assert!(listed.into_iter().eq(last));
            assert_eq!(ranges.is_empty(), plain.is_empty());
            let is_last = |id: u64| plain.contains(&(ticks - 1, id));
            assert!((0..NODES).all(|id| ranges.is_at_last(id) == is_last(id)));
            for id in 0..NODES {
                let next = (tick..ticks).find(|tick| plain.contains(&(*tick, id)));
                assert_eq!(ranges.next(id, tick).filter(|tick| *tick < ticks), next);
                let is_marked = |tick| plain.contains(&(tick, id));
                assert!((0..ticks).all(|t| ranges.contains((t, id)) == is_marked(t)));
                let gaps = ranges.gaps(id, tick, OPEN).into_iter();
                let free = gaps.flat_map(|(start, end)| start..end.min(ticks));
                assert!(free.eq((tick..ticks).filter(|t| !is_marked(*t))));
                #[cfg(feature = "sqlite")]
                {
                    let end = tick + len;
                    let parts = ranges.parts(id, tick, end).into_iter();
                    let taken = parts.flat_map(|(start, end)| start..end.min(ticks));
                    assert!(taken.eq((tick..end.min(ticks)).filter(|t| is_marked(*t))));
                }
            }
        }
    }
    /// Nobody has gone over the first ticks. What is established there and let go of again is
    /// in doubt again.
    #[test]
    fn what_is_established_before_all_that_is_known_can_go_again() {
        for mut stale in [Stale::default(), Stale::everywhere([1; 32], 1)] {
            let is_whole = stale.is_everywhere(7);
            stale.known_since(5);
            assert_eq!(stale.gaps(7, 0, 5), vec![]);
            stale.remove((2, 7), 8);
            let later = (!is_whole).then_some((5, 8));
            let all: Vec<_> = [(2, 3)].into_iter().chain(later).collect();
            assert_eq!(stale.gaps(7, 0, 8), all);
            assert_eq!(stale.gaps(7, 3, 5), vec![]);
            assert_eq!(stale.gaps(8, 2, 3), vec![]);
            for (from, to) in stale.gaps(7, 0, 5) {
                stale.insert(7, from, to, 8);
            }
            assert!(stale.contains((2, 7)));
            assert_eq!(stale.gaps(7, 0, 5), vec![]);
        }
    }
}
