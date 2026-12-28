//! Results that are in doubt only because they are not here, and who pays for them.
use super::{stale::Stale, Place};
use crate::{Id, Pin};
use std::ops::Deref;

/// Places that are lost. To read it is to ask which these are.
///
/// Two more things are known of some of them. **Who pays:** computing one again is free,
/// because it only restores a result that there was, unless it is owed. It is owed if
/// nobody can tell whether there was one. **Whether a row speaks for it.** See
/// [`Lost::is_rowless`].
///
/// A place gets in here in two ways only: a limit drops a result that holds, or a session is
/// opened or made. Whatever takes a place out also ends that it is free, and so nobody has
/// to think of that.
#[derive(Default)]
pub(super) struct Lost {
    places: Stale,
    /// Part of the places.
    owed: Stale,
    /// Those that had no row at the last save or opening. Some of them are not lost any
    /// more, which only the next save forgets.
    rowless: Stale,
}
impl Deref for Lost {
    type Target = Stale;
    fn deref(&self) -> &Stale {
        &self.places
    }
}
impl Lost {
    /// No row speaks for any of these.
    pub fn of(places: Stale, owed: Stale) -> Self {
        Self {
            rowless: places.clone(),
            places,
            owed,
        }
    }
    /// Whether to compute this again is no work that a call pays for.
    pub fn is_free(&self, place: Place) -> bool {
        self.places.contains(place) && !self.owed.contains(place)
    }
    pub fn owed(&self) -> &Stale {
        &self.owed
    }
    /// Whether a row says what holds here.
    pub fn has_row(&self, place: Place) -> bool {
        self.places.contains(place) && !self.rowless.contains(place)
    }
    /// A limit leaves no room for results that hold at these ticks.
    pub fn drop_range(&mut self, node: Id, start: u64, end: u64, ticks: u64) {
        self.places.insert(node, start, end, ticks);
    }
    /// A place is not lost any more. Says whether it was owed, or None if it was not lost.
    pub fn remove(&mut self, place: Place, ticks: u64) -> Option<bool> {
        if !self.places.contains(place) {
            return None;
        }
        self.places.remove(place, ticks);
        Some(self.owed.contains(place) && self.owed.remove(place, ticks))
    }
    /// Take that back.
    pub fn put_back(&mut self, place: Place, was_owed: bool, ticks: u64) {
        self.places.mark([place], ticks);
        if was_owed {
            self.owed.mark([place], ticks);
        }
    }
    pub fn announce(&mut self, node: Id) {
        self.each(|places| places.announce(node));
    }
    pub fn list_in(&mut self, commit: Pin) {
        self.each(|places| places.list_in(commit));
    }
    pub fn forget(&mut self, node: Id) {
        self.each(|places| places.forget(node));
    }
    /// See [`Stale::clear_before`].
    pub fn clear_before(&mut self, tick: u64, whole: &[Id]) {
        for places in [&mut self.places, &mut self.owed] {
            let whole = whole.iter().copied().filter(|id| places.is_everywhere(*id));
            let whole = whole.collect();
            places.clear_before(tick, whole);
        }
    }
    fn each(&mut self, change: impl FnMut(&mut Stale)) {
        [&mut self.places, &mut self.owed, &mut self.rowless]
            .into_iter()
            .for_each(change);
    }
    /// Nothing is lost, so nothing has to be known of it.
    pub fn tidy(&mut self) {
        if self.places.is_empty() {
            *self = Self::default();
        }
    }
    /// Whether something that had no row at the last save is still lost.
    #[cfg(feature = "sqlite")]
    pub fn is_rowless(&self) -> bool {
        if self.rowless.listed_in().is_some() {
            return !self.places.is_empty();
        }
        let mut ranges = self.rowless.ranges();
        ranges.any(|(node, start, end)| self.places.meets(node, start, end))
    }
    /// A save took these changes, or everything anew. Of what changed, whatever is lost has
    /// no row.
    #[cfg(feature = "sqlite")]
    pub fn saved(&mut self, changed: Option<Vec<(Id, u64, u64)>>, ticks: u64) {
        let Some(changed) = changed.filter(|_| self.places.listed_in().is_none()) else {
            self.rowless = self.places.clone();
            return;
        };
        for (node, start, end) in changed {
            self.rowless.clear(node, start, end);
            for (from, to) in self.places.parts(node, start, end) {
                self.rowless.insert(node, from, to, ticks);
            }
        }
    }
}
