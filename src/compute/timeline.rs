//! Results of every operation at every tick, stored once per cause.
use super::Place;
use crate::snapshot::{Id, Pin};
use std::{
    collections::{hash_map::Entry, BTreeMap, HashMap},
    sync::Arc,
};

/// One kept result.
#[derive(Debug)]
pub(super) struct Kept<V> {
    pub cause: Pin,
    pub identity: Pin,
    pub value: Arc<V>,
}
impl<V> Clone for Kept<V> {
    fn clone(&self) -> Self {
        Self {
            cause: self.cause,
            identity: self.identity,
            value: self.value.clone(),
        }
    }
}
/// Which result holds from which tick on. A result at a stale place is only a
/// guess that its cause can confirm.
pub(super) struct Timeline<V> {
    runs: BTreeMap<Id, BTreeMap<u64, Pin>>,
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
/// Results by cause, with the number of runs that hold each.
struct Live<V>(HashMap<Pin, (usize, Kept<V>)>);
impl<V> Live<V> {
    fn hold(&mut self, kept: Kept<V>) {
        self.0.entry(kept.cause).or_insert((0, kept)).0 += 1;
    }
    /// Returns the result once nothing holds it.
    fn drop(&mut self, cause: Pin) -> Option<Kept<V>> {
        let Entry::Occupied(mut entry) = self.0.entry(cause) else {
            return None;
        };
        entry.get_mut().0 -= 1;
        (entry.get().0 == 0).then(|| entry.remove().1)
    }
}
impl<V> Timeline<V> {
    pub fn at(&self, (tick, node): Place) -> Option<&Kept<V>> {
        let (_, cause) = self.runs.get(&node)?.range(..=tick).next_back()?;
        self.find(cause)
    }
    /// A result that holds at any tick.
    pub fn find(&self, cause: &Pin) -> Option<&Kept<V>> {
        self.live.0.get(cause).map(|(_, kept)| kept)
    }
    /// Set the result at one tick only. The last tick also speaks for ticks
    /// still to come. Returns the old result once no tick holds it.
    pub fn set(&mut self, (tick, node): Place, ticks: u64, new: Kept<V>) -> Option<Kept<V>> {
        let old = self.at((tick, node)).cloned();
        if old.as_ref().is_some_and(|old| old.cause == new.cause) {
            return None;
        }
        let cause = new.cause;
        // Hold it throughout, so that joining runs cannot drop it.
        self.live.hold(new.clone());
        let runs = self.runs.entry(node).or_default();
        let next = tick + 1;
        let removed = runs.remove(&tick);
        if let Some(old) = old.filter(|_| next < ticks && !runs.contains_key(&next)) {
            runs.insert(next, old.cause);
            self.live.hold(old);
        }
        if runs.get(&next) == Some(&cause) {
            runs.remove(&next);
            self.live.drop(cause);
        }
        if runs.range(..tick).next_back().map(|(_, c)| c) != Some(&cause) {
            runs.insert(tick, cause);
            self.live.hold(new);
        }
        self.live.drop(cause);
        removed.and_then(|old| self.live.drop(old))
    }
    /// Drop results that only ticks before the given one use.
    pub fn release(&mut self, before: u64, ticks: u64) {
        for runs in self.runs.values_mut() {
            let mut rest = runs.split_off(&before);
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
    }
    pub fn forget(&mut self, node: Id) {
        for cause in self.runs.remove(&node).unwrap_or_default().into_values() {
            self.live.drop(cause);
        }
    }
    /// Every result held, in a fixed order. Repeats are possible.
    pub fn iter(&self) -> impl Iterator<Item = &Kept<V>> {
        let causes = self.runs.values().flat_map(BTreeMap::values);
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
            identity: [cause; 32],
            value: Arc::new(cause),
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
            let (tick, cause) = ((x >> 40) % TICKS, (x >> 50) as u8 % 5);
            // Ticks are first set in order, as a session does.
            if tick > 0 && plain[tick as usize - 1].is_none() {
                continue;
            }
            let old = plain[tick as usize].replace(cause);
            let returned = line.set((tick, 1), TICKS, kept(cause)).map(|k| *k.value);
            for (t, cause) in (0..).zip(plain) {
                if cause.is_some() {
                    assert_eq!(line.at((t, 1)).map(|k| *k.value), cause);
                }
            }
            let is_lost = old.is_some_and(|old| line.iter().all(|k| *k.value != old));
            assert!(!is_lost || returned == old);
        }
    }
}
