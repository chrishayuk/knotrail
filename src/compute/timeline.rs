//! Results of every operation at every tick, stored once per cause.
use super::{Place, Wait};
use crate::snapshot::{Id, Pin};
use std::{
    collections::{hash_map::Entry, BTreeMap, HashMap},
    ops::RangeBounds,
    sync::Arc,
};

/// One kept result.
#[derive(Debug)]
pub(super) struct Kept<V> {
    pub cause: Pin,
    pub held: Held<V>,
}
#[derive(Debug)]
pub(super) enum Held<V> {
    Value { identity: Pin, value: Arc<V> },
    Pending(Arc<[Wait]>),
}
impl<V> Kept<V> {
    pub fn value(&self) -> Option<&V> {
        match &self.held {
            Held::Value { value, .. } => Some(value),
            Held::Pending(_) => None,
        }
    }
}
impl<V> Clone for Kept<V> {
    fn clone(&self) -> Self {
        let held = match &self.held {
            Held::Value { identity, value } => Held::Value {
                identity: *identity,
                value: value.clone(),
            },
            Held::Pending(waits) => Held::Pending(waits.clone()),
        };
        Self {
            cause: self.cause,
            held,
        }
    }
}
/// Which result holds from which tick on. None means that the occurrence is
/// absent. A result at a stale place is only a guess that its cause can
/// confirm.
pub(super) struct Timeline<V> {
    runs: BTreeMap<Id, BTreeMap<u64, Option<Pin>>>,
    live: Live<V>,
}
impl<V> Default for Timeline<V> {
    fn default() -> Self {
        Self {
            runs: BTreeMap::new(),
            live: Live(HashMap::new()),
        }
    }
}
impl<V> Clone for Timeline<V> {
    fn clone(&self) -> Self {
        Self {
            runs: self.runs.clone(),
            live: Live(self.live.0.clone()),
        }
    }
}
/// Results by cause, with the number of runs that hold each.
struct Live<V>(HashMap<Pin, (usize, Kept<V>)>);
impl<V> Live<V> {
    fn hold(&mut self, kept: Option<Kept<V>>) {
        if let Some(kept) = kept {
            self.0.entry(kept.cause).or_insert((0, kept)).0 += 1;
        }
    }
    /// Returns the result once nothing holds it.
    fn drop(&mut self, cause: Option<Pin>) -> Option<Kept<V>> {
        let Entry::Occupied(mut entry) = self.0.entry(cause?) else {
            return None;
        };
        entry.get_mut().0 -= 1;
        (entry.get().0 == 0).then(|| entry.remove().1)
    }
}
/// What a run that starts nowhere says: nothing is there.
fn latest(runs: &BTreeMap<u64, Option<Pin>>, before: impl RangeBounds<u64>) -> Option<Pin> {
    *runs.range(before).next_back()?.1
}
impl<V> Timeline<V> {
    pub fn at(&self, (tick, node): Place) -> Option<&Kept<V>> {
        self.find(&latest(self.runs.get(&node)?, ..=tick)?)
    }
    /// A result that holds at any tick.
    pub fn find(&self, cause: &Pin) -> Option<&Kept<V>> {
        self.live.0.get(cause).map(|(_, kept)| kept)
    }
    /// Every distinct result that holds at some tick, in no fixed order.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.live.0.values().filter_map(|(_, kept)| kept.value())
    }
    /// Set the result at one tick only, or None if the occurrence is absent.
    /// The last tick also speaks for ticks still to come. Returns the old
    /// result once no tick holds it.
    pub fn set(
        &mut self,
        (tick, node): Place,
        ticks: u64,
        new: Option<Kept<V>>,
    ) -> Option<Kept<V>> {
        let old = self.at((tick, node)).cloned();
        let cause = new.as_ref().map(|new| new.cause);
        let before = old.as_ref().map(|old| old.cause);
        if before == cause {
            return None;
        }
        // Hold it throughout, so that joining runs cannot drop it.
        self.live.hold(new.clone());
        let runs = self.runs.entry(node).or_default();
        let next = tick + 1;
        let removed = runs.remove(&tick).flatten();
        if next < ticks && !runs.contains_key(&next) {
            runs.insert(next, before);
            self.live.hold(old);
        }
        if runs.get(&next) == Some(&cause) {
            runs.remove(&next);
            self.live.drop(cause);
        }
        if latest(runs, ..tick) != cause {
            runs.insert(tick, cause);
            self.live.hold(new);
        }
        self.live.drop(cause);
        self.live.drop(removed)
    }
    /// Drop results that only ticks before the given one use. Returns every
    /// range of ticks that lost its result.
    pub fn release(&mut self, before: u64, ticks: u64) -> Vec<(Id, u64, u64)> {
        let mut lost = vec![];
        for (node, runs) in &mut self.runs {
            let mut rest = runs.split_off(&before);
            let mut end = before;
            for (start, _) in runs.iter().rev().filter(|(_, cause)| cause.is_some()) {
                let next = runs.range(start + 1..).next();
                end = next.map_or(end, |(next, _)| *next);
                lost.push((*node, *start, end));
            }
            if let Some((_, last)) = runs.pop_last() {
                match before < ticks && !rest.contains_key(&before) {
                    true => _ = rest.insert(before, last),
                    false => _ = self.live.drop(last),
                }
            }
            for cause in std::mem::replace(runs, rest).into_values() {
                self.live.drop(cause);
            }
        }
        self.runs.retain(|_, runs| !runs.is_empty());
        lost
    }
    /// Forget every tick from this one on.
    pub fn truncate(&mut self, ticks: u64) {
        for runs in self.runs.values_mut() {
            for cause in runs.split_off(&ticks).into_values() {
                self.live.drop(cause);
            }
        }
        self.runs.retain(|_, runs| !runs.is_empty());
    }
    /// What holds at a tick, by occurrence.
    pub fn during(&self, tick: u64) -> impl Iterator<Item = (Id, &Kept<V>)> {
        let runs = self.runs.iter();
        runs.filter_map(move |(id, runs)| Some((*id, self.find(&latest(runs, ..=tick)?)?)))
    }
    pub fn forget(&mut self, node: Id) {
        for cause in self.runs.remove(&node).unwrap_or_default().into_values() {
            self.live.drop(cause);
        }
    }
    /// Every result held, in a fixed order. Repeats are possible.
    #[cfg(any(test, feature = "sqlite"))]
    pub fn iter(&self) -> impl Iterator<Item = &Kept<V>> {
        let causes = self.runs.values().flat_map(BTreeMap::values).flatten();
        causes.filter_map(|cause| self.find(cause))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICKS: u64 = 6;
    fn kept(cause: u8) -> Kept<u8> {
        Kept {
            cause: [cause; 32],
            held: Held::Value {
                identity: [cause; 32],
                value: Arc::new(cause),
            },
        }
    }
    #[test]
    fn a_displaced_result_is_always_returned() {
        let (mut line, mut plain) = (Timeline::default(), [None; TICKS as usize]);
        let mut x = 1u64;
        for _ in 0..20_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (tick, cause) = ((x >> 40) % TICKS, (x >> 50) as u8 % 6);
            // Zero stands for an occurrence that is absent.
            let new = (cause > 0).then_some(cause);
            let old = std::mem::replace(&mut plain[tick as usize], new);
            let returned = line
                .set((tick, 1), TICKS, new.map(kept))
                .and_then(|k| k.value().copied());
            for (t, cause) in (0..).zip(plain) {
                assert_eq!(line.at((t, 1)).and_then(Kept::value).copied(), cause);
            }
            let is_lost = old.is_some_and(|old| line.iter().all(|k| k.value() != Some(&old)));
            assert_eq!(returned, old.filter(|_| is_lost));
            assert!(line.live.0.values().all(|(holders, _)| *holders > 0));
        }
        let held = line.live.0.len();
        assert!(held > 0);
        line.truncate(0);
        assert!(line.live.0.is_empty() && line.runs.is_empty());
    }
    #[test]
    fn a_release_reports_exactly_the_ticks_that_lost_a_result() {
        let mut line = Timeline::default();
        let plain = [Some(1), None, Some(2), Some(2), None, Some(3)];
        for (tick, cause) in (0..).zip(plain) {
            line.set((tick, 1), TICKS, cause.map(kept));
        }
        let mut lost = line.release(4, TICKS);
        lost.sort_unstable();
        assert_eq!(lost, [(1, 0, 1), (1, 2, 4)]);
        assert!(line.at((4, 1)).is_none());
        assert_eq!(line.at((5, 1)).and_then(Kept::value), Some(&3));
    }
}
