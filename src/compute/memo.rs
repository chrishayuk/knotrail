//! Results found by cause.
use super::timeline::Kept;
#[cfg(feature = "sqlite")]
use super::{bases::Looked, log::tables::Parents};
use crate::{ordered2::ByPin, Pin};
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        OnceLock,
    },
};

/// Somewhere outside the session that may still hold a result.
pub(super) trait Recall<V>: Send + Sync {
    /// For a session that knows of these refutations. See `docs/doubted-learning.md`.
    fn recall(&self, known: Option<Pin>, cause: &Pin) -> Recalled<V>;
    /// Whether these commits, which a session was given, can come from a wrong result, and
    /// the refutations that this is about.
    #[cfg(feature = "sqlite")]
    fn look_at(&self, bases: &[Pin], parents: Parents<'_>) -> Looked;
    /// All refutations of now. None if they are not known.
    #[cfg(feature = "sqlite")]
    fn refuted(&self) -> Option<Pin>;
}
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
pub(super) enum Recalled<V> {
    /// Boxed, since most lookups find nothing. With the [epoch](Lent::taken) of the results.
    Found(Box<Kept<V>>, i64),
    /// There is none, or it could not be read. Always safe to say.
    Nothing,
    /// Another result was found to be wrong since.
    Refuted,
}
/// What a session may look up elsewhere.
pub(super) struct Lent<'s, V> {
    pub from: &'s dyn Recall<V>,
    pub known: Option<Pin>,
    /// Set once somebody was found to have refuted a result. The session looks at the
    /// beginning of its next call.
    pub is_refuted: &'s AtomicBool,
    /// Set with the first result that is found: a number that the shared results have until
    /// all of them are dropped. If a save finds another one, what
    /// was taken before is worth no more than what was dropped.
    pub taken: &'s OnceLock<i64>,
}
impl<V> Clone for Lent<'_, V> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<V> Copy for Lent<'_, V> {}
impl<V> Lent<'_, V> {
    pub fn recall(&self, cause: &Pin) -> Option<Kept<V>> {
        if self.is_refuted.load(Relaxed) {
            return None;
        }
        match self.from.recall(self.known, cause) {
            // Whoever took some before the others were dropped must not take more now, or
            // nobody would know which are which.
            Recalled::Found(kept, epoch) => {
                (*self.taken.get_or_init(|| epoch) == epoch).then_some(*kept)
            }
            Recalled::Nothing => None,
            Recalled::Refuted => {
                self.is_refuted.store(true, Relaxed);
                None
            }
        }
    }
}
/// Superseded results that a later revision may need again. The oldest go
/// first once their total size passes a fixed number of bytes.
pub(super) struct Memo<V> {
    capacity: usize,
    held: usize,
    results: ByPin<(usize, Kept<V>)>,
    oldest: VecDeque<Pin>,
    /// Whether nothing is given up for now.
    keeps_all: bool,
    /// Results held only for that reason, being too large by themselves.
    oversized: HashSet<Pin>,
}
impl<V> Memo<V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            held: 0,
            results: ByPin::default(),
            oldest: VecDeque::new(),
            keeps_all: false,
            oversized: HashSet::new(),
        }
    }
    pub fn get(&self, cause: &Pin) -> Option<&Kept<V>> {
        self.results.get(cause).map(|(_, kept)| kept)
    }
    pub fn add(&mut self, size: usize, kept: Kept<V>) {
        if !self.keeps_all && size > self.capacity || self.results.contains_key(&kept.cause) {
            return;
        }
        if size > self.capacity {
            self.oversized.insert(kept.cause);
        }
        self.held += size;
        self.oldest.push_back(kept.cause);
        self.results.insert(kept.cause, (size, kept));
        self.shrink();
    }
    /// Give nothing up until [`Memo::trim`]. For a call that replaces results
    /// before it has looked at everything, since it may need them again.
    pub fn keep_all(&mut self) {
        self.keeps_all = true;
    }
    /// Go back to what the capacity allows.
    pub fn trim(&mut self) {
        if !std::mem::take(&mut self.keeps_all) {
            return;
        }
        // Looking through all that is held would make a small call slow.
        if !self.oversized.is_empty() {
            let oversized = std::mem::take(&mut self.oversized);
            self.oldest.retain(|cause| !oversized.contains(cause));
            for cause in &oversized {
                self.held -= self.results.remove(cause).map_or(0, |(size, _)| size);
            }
        }
        self.shrink();
    }
    /// Give up all of it.
    pub fn clear(&mut self) {
        *self = Self::new(self.capacity);
    }
    pub fn resize(&mut self, capacity: usize) {
        self.capacity = capacity;
        self.shrink();
    }
    fn shrink(&mut self) {
        while !self.keeps_all && self.held > self.capacity {
            let Some(cause) = self.oldest.pop_front() else {
                return;
            };
            self.held -= self.results.remove(&cause).map_or(0, |(size, _)| size);
        }
    }
    pub fn held(&self) -> usize {
        self.held
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::timeline::Held;
    use std::sync::Arc;

    fn kept(n: u8) -> Kept<u8> {
        Kept {
            cause: [n; 32],
            held: Held::Value {
                identity: crate::compute::timeline::Identity::known([n; 32]),
                value: Arc::new(n),
            },
            seen: None,
        }
    }
    /// Below, at and beyond what it can hold, with and without calls that keep
    /// everything for a while.
    #[test]
    fn it_holds_the_latest_that_fit_and_counts_them_right() {
        for capacity in [0, 1, 5, 20, 1000] {
            let mut memo = Memo::new(capacity);
            // What is held, oldest first.
            let mut plain: Vec<(u8, usize)> = vec![];
            let (mut x, mut keeps_all) = (7u64, false);
            for _ in 0..2000 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let (n, size) = ((x >> 40) as u8, (x >> 50) as usize % 8);
                match (x >> 60) % 8 {
                    0 => {
                        memo.keep_all();
                        keeps_all = true;
                    }
                    1 => {
                        memo.trim();
                        plain.retain(|(_, size)| *size <= capacity);
                        keeps_all = false;
                    }
                    _ => {
                        let is_new = plain.iter().all(|(other, _)| *other != n);
                        if is_new && (keeps_all || size <= capacity) {
                            plain.push((n, size));
                        }
                        memo.add(size, kept(n));
                    }
                }
                let held = |plain: &[(u8, usize)]| plain.iter().map(|p| p.1).sum::<usize>();
                while !keeps_all && held(&plain) > capacity {
                    plain.remove(0);
                }
                assert_eq!(memo.held(), held(&plain));
                assert_eq!(memo.results.len(), plain.len());
                let oldest = memo.oldest.iter().map(|cause| cause[0]);
                assert!(oldest.eq(plain.iter().map(|p| p.0)));
                assert!(plain.iter().all(|p| memo.get(&[p.0; 32]).is_some()));
            }
        }
    }
}
