//! Results of every operation at every tick, stored once per cause.
use super::{runs::Runs, unread::Seen, Operations, Place, Wait};
use crate::{ordered2::Prefix, Id, Pin};
use std::{
    borrow::Borrow,
    collections::{BTreeMap, BTreeSet, HashSet},
    hash::{BuildHasherDefault, Hash, Hasher},
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Arc, OnceLock,
    },
};

/// One kept result.
#[derive(Debug)]
pub(super) struct Kept<V> {
    pub cause: Pin,
    pub held: Held<V>,
    /// What its operation saw, if it is known to have left something out.
    pub seen: Option<Arc<Seen>>,
}
#[derive(Debug)]
pub(super) enum Held<V> {
    Value { identity: Identity, value: Arc<V> },
    Pending(Arc<[Wait]>),
}
/// The identity of a held value, worked out the first time something asks for it: a
/// reader that depends on the value alone, a save, a checkpoint or a comparison. Most
/// results are never asked, and for large values the digest is most of the work. Every
/// copy of a result shares it, so it is worked out once.
#[derive(Clone, Debug, Default)]
pub(super) struct Identity(Arc<OnceLock<Pin>>);
impl Identity {
    /// One that is known already, as when a result is read back.
    pub fn known(identity: Pin) -> Self {
        Self(Arc::new(OnceLock::from(identity)))
    }
    /// One that is worked out only when it is asked for.
    pub fn later() -> Self {
        Self::default()
    }
    pub fn of<O: Operations>(&self, ops: &O, value: &O::Value) -> Pin {
        self.named_by(value, |value| ops.identity(value))
    }
    /// The same, for whoever has a function in place of the operations.
    pub fn named_by<V>(&self, value: &V, identity: impl FnOnce(&V) -> Pin) -> Pin {
        *self.0.get_or_init(|| identity(value))
    }
    /// Whether the value has this identity, worked out again now. One that nobody worked
    /// out cannot be checked, so it does not agree. Whatever is read back knows its own.
    pub fn agrees<O: Operations>(&self, ops: &O, value: &O::Value) -> bool {
        self.0.get().is_some_and(|is| *is == ops.identity(value))
    }
    #[cfg(test)]
    pub fn is_known(&self) -> bool {
        self.0.get().is_some()
    }
}
impl<V> Kept<V> {
    pub fn value(&self) -> Option<&V> {
        match &self.held {
            Held::Value { value, .. } => Some(value),
            Held::Pending(_) => None,
        }
    }
    /// The identity of its value, worked out now if nothing asked before. None if it
    /// is pending.
    pub fn identity<O: Operations<Value = V>>(&self, ops: &O) -> Option<Pin> {
        match &self.held {
            Held::Value { identity, value } => Some(identity.of(ops, value)),
            Held::Pending(_) => None,
        }
    }
    /// What it waits for, if it is pending.
    pub fn waits(&self) -> Option<&[Wait]> {
        match &self.held {
            Held::Value { .. } => None,
            Held::Pending(waits) => Some(waits),
        }
    }
}
impl<V> Clone for Kept<V> {
    fn clone(&self) -> Self {
        let held = match &self.held {
            Held::Value { identity, value } => Held::Value {
                identity: identity.clone(),
                value: value.clone(),
            },
            Held::Pending(waits) => Held::Pending(waits.clone()),
        };
        Self {
            cause: self.cause,
            held,
            seen: self.seen.clone(),
        }
    }
}
/// Where the result at one place came from. The cause decides whether it can be
/// reused. The provenance covers all of its history, also the part that no
/// reader depends on. They are equal if every use depends on history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Origin {
    pub cause: Pin,
    pub provenance: Pin,
}
/// A result as it holds at one place. Results are shared by cause, and the
/// same one can have a different provenance elsewhere.
#[derive(Debug)]
pub(super) struct Placed<V> {
    pub kept: Kept<V>,
    pub provenance: Pin,
}
impl<V> Placed<V> {
    fn origin(&self) -> Origin {
        Origin {
            cause: self.kept.cause,
            provenance: self.provenance,
        }
    }
}
/// Which result holds from which tick on. None means that the occurrence is
/// absent. A result at a stale place is only a guess that its cause can
/// confirm.
pub(super) struct Timeline<V> {
    runs: BTreeMap<Id, Runs>,
    live: Live<V>,
    /// Every occurrence with a pending result at some tick, and perhaps others.
    waited: BTreeSet<Id>,
    /// Where runs start, by tick, and perhaps some that are gone. A run that starts
    /// ends the one before it, so this finds what has ended without looking at
    /// anything else. Kept only for whoever asks with [`Timeline::follow_starts`].
    starts: Option<BTreeSet<Place>>,
}
impl<V> Default for Timeline<V> {
    fn default() -> Self {
        Self {
            runs: BTreeMap::new(),
            live: Live(HashSet::default()),
            waited: BTreeSet::new(),
            starts: None,
        }
    }
}
/// A result and the number of runs that hold it.
struct Shared<V> {
    kept: Kept<V>,
    /// Atomic only because a member of a set cannot be borrowed mutably.
    holders: AtomicUsize,
}
/// A member of a set that is found by its cause. A map would store every cause
/// twice, and a free slot takes only a pointer.
struct ByCause<V>(Box<Shared<V>>);
impl<V> Borrow<Pin> for ByCause<V> {
    fn borrow(&self) -> &Pin {
        &self.0.kept.cause
    }
}
impl<V> Hash for ByCause<V> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.kept.cause.hash(state);
    }
}
impl<V> PartialEq for ByCause<V> {
    fn eq(&self, other: &Self) -> bool {
        self.0.kept.cause == other.0.kept.cause
    }
}
impl<V> Eq for ByCause<V> {}

/// Every result that some run holds.
struct Live<V>(HashSet<ByCause<V>, BuildHasherDefault<Prefix>>);
impl<V> Live<V> {
    fn hold(&mut self, kept: Option<Kept<V>>) {
        let Some(kept) = kept else { return };
        if !self.hold_again(&kept.cause) {
            self.0.insert(ByCause(Box::new(Shared {
                kept,
                holders: AtomicUsize::new(1),
            })));
        }
    }
    /// Returns false if nothing holds it yet.
    fn hold_again(&self, cause: &Pin) -> bool {
        let held = self.0.get(cause);
        held.map(|ByCause(shared)| shared.holders.fetch_add(1, Relaxed))
            .is_some()
    }
    /// Returns the result once nothing holds it.
    fn drop(&mut self, cause: Option<Pin>) -> Option<Kept<V>> {
        let cause = cause?;
        let before = self.0.get(&cause)?.0.holders.fetch_sub(1, Relaxed);
        let last = (before == 1).then(|| self.0.take(&cause))?;
        last.map(|ByCause(shared)| shared.kept)
    }
    fn get(&self, cause: &Pin) -> Option<&Kept<V>> {
        self.0.get(cause).map(|ByCause(shared)| &shared.kept)
    }
    fn iter(&self) -> impl Iterator<Item = &Kept<V>> {
        self.0.iter().map(|ByCause(shared)| &shared.kept)
    }
}
/// An origin in less space. Most results have a provenance that equals their
/// cause, and there can be one of these per operation and tick.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Stored {
    cause: Pin,
    /// The provenance, if it is a different one.
    apart: Option<Box<Pin>>,
}
impl From<Origin> for Stored {
    fn from(Origin { cause, provenance }: Origin) -> Self {
        let apart = (provenance != cause).then(|| Box::new(provenance));
        Self { cause, apart }
    }
}
impl Stored {
    fn origin(&self) -> Origin {
        Origin {
            cause: self.cause,
            provenance: self.apart.as_deref().copied().unwrap_or(self.cause),
        }
    }
}
/// What a run that starts nowhere says: nothing is there.
fn latest(runs: &Runs, tick: u64) -> Option<Origin> {
    runs.at(tick)?.as_ref().map(Stored::origin)
}
impl<V> Timeline<V> {
    pub fn at(&self, place: Place) -> Option<&Kept<V>> {
        self.find(&self.origin(place)?.cause)
    }
    pub fn origin(&self, (tick, node): Place) -> Option<Origin> {
        latest(self.runs.get(&node)?, tick)
    }
    /// A copy of what holds at a place.
    pub fn placed(&self, place: Place) -> Option<Placed<V>> {
        let origin = self.origin(place)?;
        Some(Placed {
            kept: self.find(&origin.cause)?.clone(),
            provenance: origin.provenance,
        })
    }
    /// A result that holds at any tick.
    pub fn find(&self, cause: &Pin) -> Option<&Kept<V>> {
        self.live.get(cause)
    }
    /// Every distinct result that holds at some tick, in no fixed order.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.live.iter().filter_map(Kept::value)
    }
    /// Set the result at one tick only, or None if the occurrence is absent.
    /// The last tick also speaks for ticks still to come. Returns the old
    /// result once no tick holds it.
    pub fn set(
        &mut self,
        (tick, node): Place,
        ticks: u64,
        new: Option<Placed<V>>,
    ) -> Option<Kept<V>> {
        let before = self.origin((tick, node));
        let origin = new.as_ref().map(Placed::origin);
        if before == origin {
            return None;
        }
        if new.as_ref().is_some_and(|new| new.kept.waits().is_some()) {
            self.waited.insert(node);
        }
        let stored = origin.map(Stored::from);
        let runs = self.runs.entry(node).or_default();
        let next = tick + 1;
        let removed = runs.remove(tick).flatten().map(|removed| removed.cause);
        let is_split = next < ticks && runs.starting(next).is_none();
        if is_split {
            runs.insert(next, before.map(Stored::from));
            self.starts
                .as_mut()
                .map(|starts| starts.insert((next, node)));
        }
        let is_joined = runs.starting(next) == Some(&stored);
        if is_joined {
            runs.remove(next);
        }
        let last = tick.checked_sub(1);
        let is_start = last.and_then(|last| latest(runs, last)) != origin;
        if is_start {
            runs.insert(tick, stored);
            self.starts
                .as_mut()
                .map(|starts| starts.insert((tick, node)));
        }
        if runs.is_empty() {
            self.runs.remove(&node);
        }
        // A run that takes the place of another one holds what that one held.
        // What is held more often comes first, so that nothing is lost between.
        if is_start && !is_joined {
            self.live.hold(new.map(|new| new.kept));
        }
        if is_split && removed.is_none() {
            before.map(|before| self.live.hold_again(&before.cause));
        }
        if is_joined && !is_start {
            self.live.drop(origin.map(|origin| origin.cause));
        }
        self.live.drop(removed.filter(|_| !is_split))
    }
    /// Drop results that only ticks before the given one use. Returns every
    /// range of ticks that lost its result.
    pub fn release(&mut self, before: u64, ticks: u64) -> Vec<(Id, u64, u64)> {
        let mut lost = vec![];
        for (node, held) in &mut self.runs {
            let mut runs = std::mem::take(held).into_map();
            let mut rest = runs.split_off(&before);
            let mut end = before;
            for (start, _) in runs.iter().rev().filter(|(_, origin)| origin.is_some()) {
                let next = runs.range(start + 1..).next();
                end = next.map_or(end, |(next, _)| *next);
                lost.push((*node, *start, end));
            }
            if let Some((_, last)) = runs.pop_last() {
                match before < ticks && !rest.contains_key(&before) {
                    true => _ = rest.insert(before, last),
                    false => _ = self.live.drop(last.map(|last| last.cause)),
                }
            }
            for origin in runs.into_values() {
                self.live.drop(origin.map(|origin| origin.cause));
            }
            *held = rest.into();
        }
        self.runs.retain(|_, runs| !runs.is_empty());
        let mut waited = std::mem::take(&mut self.waited);
        waited.retain(|node| self.has_waited(*node));
        self.waited = waited;
        lost
    }
    /// Know from now on where runs start, or no longer. The first time this looks at
    /// every run.
    pub fn follow_starts(&mut self, is_wanted: bool) {
        if is_wanted == self.starts.is_some() {
            return;
        }
        self.starts = is_wanted.then(|| {
            let runs = self.runs.iter();
            runs.flat_map(|(id, runs)| runs.starts().map(|start| (start, *id)))
                .collect()
        });
    }
    /// Whether somebody asked for that.
    pub fn follows_starts(&self) -> bool {
        self.starts.is_some()
    }
    /// Drop every run that ended at a tick or before it, and say which had a value. One that still goes on stays
    /// whole, since what it holds is needed anyway. This costs time for what has
    /// started since the last call, and needs [`Timeline::follow_starts`].
    pub fn drop_ended(&mut self, before: u64) -> Vec<((Id, u64, u64), bool)> {
        let mut dropped = vec![];
        let mut nodes = BTreeSet::new();
        while let Some(starts) = &mut self.starts {
            match starts.first() {
                Some((tick, _)) if *tick <= before => {
                    nodes.extend(starts.pop_first().map(|(_, id)| id))
                }
                _ => break,
            }
        }
        for node in nodes {
            let Some(runs) = self.runs.get_mut(&node) else {
                continue;
            };
            while let Some((start, end)) = runs.first_ends().filter(|(_, end)| *end <= before) {
                if let Some(ended) = runs.remove(start).flatten() {
                    let has_value = self
                        .live
                        .get(&ended.cause)
                        .is_some_and(|k| k.value().is_some());
                    dropped.push(((node, start, end), has_value));
                    self.live.drop(Some(ended.cause));
                }
            }
            if self.waited.contains(&node) && !self.has_waited(node) {
                self.waited.remove(&node);
            }
        }
        dropped
    }
    fn has_waited(&self, node: Id) -> bool {
        let runs = self.runs.get(&node).into_iter().flat_map(Runs::iter);
        let mut held = runs.flatten().filter_map(|run| self.find(&run.cause));
        held.any(|kept| kept.waits().is_some())
    }
    /// What is pending at a tick, and what it waits for. This looks only at
    /// occurrences that have been pending.
    pub fn pending(&self, tick: u64) -> impl Iterator<Item = (Id, &[Wait])> {
        let ids = self.waited.iter();
        ids.filter_map(move |id| Some((*id, self.at((tick, *id))?.waits()?)))
    }
    /// What holds at a tick, by occurrence.
    pub fn during(&self, tick: u64) -> impl Iterator<Item = (Id, &Kept<V>)> {
        let runs = self.runs.iter();
        runs.filter_map(move |(id, runs)| Some((*id, self.find(&latest(runs, tick)?.cause)?)))
    }
    /// Every occurrence with a run, by ID.
    #[cfg(feature = "sqlite")]
    pub fn nodes(&self) -> impl Iterator<Item = Id> + '_ {
        self.runs.keys().copied()
    }
    #[cfg(feature = "sqlite")]
    pub fn has_runs(&self, node: Id) -> bool {
        self.runs.contains_key(&node)
    }
    /// What holds from which tick up to which, within a range. The last run ends
    /// with the highest number there is.
    #[cfg(feature = "sqlite")]
    pub fn spans(&self, node: Id, start: u64, end: u64) -> Vec<(u64, u64, Origin)> {
        let Some(runs) = self.runs.get(&node) else {
            return vec![];
        };
        let mut spans: Vec<(u64, u64, Option<Origin>)> = vec![];
        for (first, held) in runs.from(start).take_while(|(first, _)| *first < end) {
            if let Some((_, until, _)) = spans.last_mut() {
                *until = first;
            }
            let origin = held.as_ref().map(Stored::origin);
            spans.push((first.max(start), end, origin));
        }
        let held = spans.into_iter();
        held.filter_map(|(first, until, origin)| Some((first, until, origin?)))
            .collect()
    }
    /// Take back what a save says of an occurrence that has no run here: ranges of
    /// ticks in ascending order, none of which overlap.
    #[cfg(feature = "sqlite")]
    pub fn restore(&mut self, node: Id, spans: Vec<(u64, u64, Placed<V>)>) {
        let mut runs = Runs::default();
        let mut end = 0;
        let mut last: Option<Origin> = None;
        for (first, until, placed) in spans {
            if end < first && last.is_some() {
                runs.insert(end, None);
                last = None;
            }
            let origin = placed.origin();
            if last != Some(origin) {
                if placed.kept.waits().is_some() {
                    self.waited.insert(node);
                }
                self.live.hold(Some(placed.kept));
                runs.insert(first, Some(origin.into()));
            }
            (end, last) = (until, Some(origin));
        }
        if last.is_some() && end < u64::MAX {
            runs.insert(end, None);
        }
        if !runs.is_empty() {
            if let Some(starts) = &mut self.starts {
                starts.extend(runs.starts().map(|start| (start, node)));
            }
            self.runs.insert(node, runs);
        }
    }
    pub fn forget(&mut self, node: Id) {
        self.waited.remove(&node);
        for origin in self
            .runs
            .remove(&node)
            .unwrap_or_default()
            .into_map()
            .into_values()
        {
            self.live.drop(origin.map(|origin| origin.cause));
        }
    }
    /// Work out the identity of every value that holds at some tick and has none yet.
    #[cfg(feature = "sqlite")]
    pub fn name_all<O: Operations<Value = V>>(&self, ops: &O) {
        for kept in self.live.iter() {
            kept.identity(ops);
        }
    }
    /// Every distinct result that holds at some tick, by cause.
    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &Kept<V>> {
        let mut all: Vec<_> = self.live.iter().collect();
        all.sort_unstable_by_key(|kept| kept.cause);
        all.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICKS: u64 = 40;
    /// Every copy shares the identity, which is worked out once, when it is first asked for.
    #[test]
    fn an_identity_is_worked_out_once_when_it_is_first_asked_for() {
        let asked = std::cell::Cell::new(0);
        let name = |value: &u8| {
            asked.set(asked.get() + 1);
            [*value; 32]
        };
        let first = Identity::later();
        let copy = first.clone();
        assert!(!first.is_known());
        assert_eq!(copy.named_by(&7, name), [7; 32]);
        assert!(first.is_known());
        assert_eq!(first.named_by(&7, name), [7; 32]);
        assert_eq!(asked.get(), 1);
        assert!(Identity::known([2; 32]).is_known());
    }
    fn kept(cause: u8) -> Kept<u8> {
        Kept {
            cause: [cause; 32],
            held: Held::Value {
                identity: Identity::known([cause; 32]),
                value: Arc::new(cause),
            },
            seen: None,
        }
    }
    fn placed((cause, provenance): (u8, u8)) -> Placed<u8> {
        Placed {
            kept: kept(cause),
            provenance: [provenance; 32],
        }
    }
    /// Against a plain list per occurrence: what ended is gone, with every result that
    /// nothing else holds, and all else stays. Following starts late finds the same.
    #[test]
    fn dropping_what_ended_leaves_everything_else() {
        const NODES: u64 = 5;
        const EMPTY: Option<u8> = None;
        for late in [false, true] {
            let mut line = Timeline::default();
            line.follow_starts(!late);
            let mut plain = [[EMPTY; TICKS as usize]; NODES as usize];
            let (mut x, mut before) = (3u64, 0);
            for step in 0..20_000 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                if step == 500 {
                    line.follow_starts(true);
                }
                let (tick, id) = ((x >> 40) % TICKS, (x >> 50) % NODES);
                let cause = (x >> 55) as u8 % 5;
                // A new history now and then, or everything would have ended soon.
                if step % 700 == 699 {
                    (0..NODES).for_each(|id| line.forget(id));
                    plain = [[EMPTY; TICKS as usize]; NODES as usize];
                    before = 0;
                }
                let new = (cause > 0).then_some(cause);
                plain[id as usize][tick as usize] = new;
                line.set((tick, id), TICKS, new.map(|cause| placed((cause, cause))));
                if step < 500 || (x >> 60) % 8 > 0 {
                    continue;
                }
                before = (before + (x >> 45) % 3).min(TICKS - 1);
                line.drop_ended(before);
                for row in &mut plain {
                    // Where the run begins that the given tick belongs to.
                    let here = row[before as usize];
                    let earlier = row[..before as usize].iter().rev();
                    let kept = before as usize - earlier.take_while(|held| **held == here).count();
                    row[..kept].fill(None);
                }
                let mut held = BTreeSet::new();
                for (id, row) in (0..).zip(&plain) {
                    for (tick, cause) in (0..).zip(row) {
                        let is = line.origin((tick, id)).map(|origin| origin.cause[0]);
                        assert_eq!(is, *cause, "step {step} tick {tick} node {id}");
                        held.extend(*cause);
                    }
                }
                assert_eq!(line.live.iter().count(), held.len(), "step {step}");
            }
        }
    }
    #[test]
    fn a_displaced_result_is_always_returned() {
        let (mut line, mut plain) = (Timeline::default(), [None; TICKS as usize]);
        let mut x = 1u64;
        for _ in 0..40_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (tick, cause) = ((x >> 40) % TICKS, (x >> 50) as u8 % 6);
            // Zero stands for an occurrence that is absent.
            let new = (cause > 0).then_some((cause, (x >> 60) as u8 % 3));
            let old = std::mem::replace(&mut plain[tick as usize], new);
            let old = old.map(|(cause, _)| cause);
            let returned = line
                .set((tick, 1), TICKS, new.map(placed))
                .and_then(|k| k.value().copied());
            for (t, expected) in (0..).zip(plain) {
                let origin = line.origin((t, 1));
                let found = origin.map(|o| (o.cause[0], o.provenance[0]));
                assert_eq!(found, expected);
                let value = line.at((t, 1)).and_then(Kept::value).copied();
                assert_eq!(value, expected.map(|(cause, _)| cause));
            }
            let is_lost = old.is_some_and(|old| line.iter().all(|k| k.value() != Some(&old)));
            assert_eq!(returned, old.filter(|_| is_lost));
            let holders = |held: &ByCause<_>| held.0.holders.load(Relaxed);
            assert!(line.live.0.iter().all(|held| holders(held) > 0));
        }
        let held = line.live.0.len();
        assert!(held > 0);
        (0..TICKS).for_each(|tick| _ = line.set((tick, 1), TICKS, None));
        assert!(line.live.0.is_empty() && line.runs.is_empty());
    }
    #[test]
    fn a_release_reports_exactly_the_ticks_that_lost_a_result() {
        let mut line = Timeline::default();
        const TICKS: u64 = 6;
        let plain = [Some(1), None, Some(2), Some(2), None, Some(3)];
        for (tick, cause) in (0..).zip(plain) {
            line.set((tick, 1), TICKS, cause.map(|cause| placed((cause, 0))));
        }
        let mut lost = line.release(4, TICKS);
        lost.sort_unstable();
        assert_eq!(lost, [(1, 0, 1), (1, 2, 4)]);
        assert!(line.at((4, 1)).is_none());
        assert_eq!(line.at((5, 1)).and_then(Kept::value), Some(&3));
    }
}
