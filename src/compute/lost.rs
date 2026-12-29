//! Results that are in doubt only because they are not here, and who pays for them.
use super::{names::Names, stale::Stale, Place};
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
/// Places where a session under a limit is known to have had a result of the operation that
/// is there now, whatever holds there. What has run once may run again although nobody has
/// asked for it. **This may forget places, which costs time only, and must never name one too
/// many.** So it forgets a tick that comes to run on another commit, as that can declare
/// another operation, and what a refused call or a probe ran does not count. A session does
/// not know it of what came from a repository.
#[derive(Default)]
pub(super) struct Ran {
    places: Stale,
    /// Here somebody supplied a value at some time, so a result says nothing.
    supplied: Names,
    /// What the call under way had no room for.
    passed: Stale,
    /// Ticks that the call or the probe under way put on another commit, each as a place of
    /// the same occurrence, and the one from which on it did so with all.
    moved: Names,
    moved_from: Option<u64>,
    is_probe: bool,
}
impl Ran {
    pub fn contains(&self, place: Place) -> bool {
        let is_known = self.places.contains(place) || self.passed.contains(place);
        is_known && !self.is_moved(place.0) && !self.supplied.contains(place)
    }
    fn is_moved(&self, tick: u64) -> bool {
        self.moved_from.is_some_and(|from| from <= tick) || self.moved.contains((tick, Id::MIN))
    }
    /// Results of the operation held at these ticks until now.
    pub fn note(&mut self, node: Id, start: u64, end: u64) {
        let is_moved = |tick| self.is_moved(tick);
        if self.is_probe || (start..end).any(is_moved) {
            return;
        }
        // No tick here is the last one, which would speak for all to come.
        self.places.insert(node, start, end, u64::MAX);
    }
    /// The call under way has a result here, and no room for it.
    pub fn pass(&mut self, (tick, node): Place) {
        if !self.is_probe {
            self.passed.insert(node, tick, tick + 1, u64::MAX);
        }
    }
    pub fn supply(&mut self, place: Place) {
        if !self.is_probe {
            self.supplied.insert(place);
        }
    }
    /// A tick comes to run on another commit.
    pub fn move_tick(&mut self, tick: u64) {
        clear(&mut self.passed, tick, tick + 1);
        self.moved.insert((tick, Id::MIN));
    }
    /// The same for all from a tick on.
    pub fn move_from(&mut self, tick: u64) {
        clear(&mut self.passed, tick, u64::MAX);
        self.moved_from = Some(self.moved_from.map_or(tick, |from| from.min(tick)));
    }
    /// The call under way succeeded.
    pub fn accept(&mut self) {
        if self.is_probe {
            return;
        }
        for (_, start, end) in std::mem::take(&mut self.moved).ranges() {
            clear(&mut self.places, start, end);
        }
        if let Some(from) = self.moved_from.take() {
            clear(&mut self.places, from, u64::MAX);
        }
        for (node, start, end) in std::mem::take(&mut self.passed).ranges() {
            self.places.insert(node, start, end, u64::MAX);
        }
    }
    /// It was taken back.
    pub fn undo(&mut self) {
        if !self.is_probe {
            self.end();
        }
    }
    /// A probe begins or ends. Nothing in it counts for the session.
    pub fn probe(&mut self, is_probe: bool) {
        self.end();
        self.is_probe = is_probe;
    }
    fn end(&mut self) {
        (self.passed, self.moved) = Default::default();
        self.moved_from = None;
    }
}
/// Take these ticks out for every occurrence.
///
/// Most have nothing there. To go through all that is known of them would take longer the
/// more ticks are held.
fn clear(places: &mut Stale, start: u64, end: u64) {
    let nodes = places.nodes_in(start, end);
    nodes
        .into_iter()
        .for_each(|node| places.clear(node, start, end));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_probe_or_a_refused_call_ran_has_not_run() {
        let mut ran = Ran::default();
        ran.note(1, 0, 10);
        ran.pass((3, 2));
        assert!(ran.contains((3, 2)));
        ran.undo();
        assert!(!ran.contains((3, 2)) && ran.contains((3, 1)));
        ran.probe(true);
        ran.pass((3, 2));
        ran.note(2, 0, 5);
        ran.supply((4, 1));
        ran.move_tick(5);
        assert!(!ran.contains((5, 1)));
        // A call in it succeeds, and one is refused.
        ran.accept();
        ran.undo();
        assert!(!ran.contains((5, 1)) && !ran.contains((3, 2)));
        ran.probe(false);
        assert!((0..10).all(|tick| ran.contains((tick, 1)) && !ran.contains((tick, 2))));
        ran.pass((3, 2));
        ran.accept();
        assert!(ran.contains((3, 2)));
    }
    #[test]
    fn nothing_has_run_at_a_tick_that_has_another_commit() {
        let mut ran = Ran::default();
        ran.note(1, 0, 10);
        ran.move_tick(4);
        assert!(!ran.contains((4, 1)));
        // What still says something of the old operation.
        ran.note(1, 4, 5);
        ran.undo();
        assert!(ran.contains((4, 1)));
        ran.move_tick(4);
        // The new one runs.
        ran.pass((4, 2));
        ran.move_from(8);
        ran.accept();
        let is_left = |tick: u64| tick != 4 && tick < 8;
        assert!((0..10).all(|tick| ran.contains((tick, 1)) == is_left(tick)));
        assert!(ran.contains((4, 2)));
        ran.supply((2, 1));
        assert!(!ran.contains((2, 1)));
    }
    /// Exactly these ticks are taken out, for whoever has something there and nobody else,
    /// whether that is one tick or many, and also at the edges of what is known.
    #[test]
    fn clearing_takes_out_these_ticks_and_no_other() {
        const TICKS: u64 = 9;
        const NODES: Id = 4;
        // One long range, single ticks, one that never ends, and nothing.
        let known = |(tick, node): Place| match node {
            0 => (2..7).contains(&tick),
            1 => tick % 3 == 0,
            2 => tick >= 5,
            _ => false,
        };
        let all = || (0..TICKS).flat_map(|tick| (0..NODES).map(move |node| (tick, node)));
        for start in 0..TICKS {
            for end in (start..=TICKS).chain([u64::MAX]) {
                let mut places = Stale::default();
                for (tick, node) in all().filter(|place| known(*place) && place.1 != 2) {
                    places.insert(node, tick, tick + 1, u64::MAX);
                }
                places.insert(2, 5, u64::MAX, u64::MAX);
                clear(&mut places, start, end);
                for place in all() {
                    let is_left = known(place) && !(start..end).contains(&place.0);
                    assert_eq!(places.contains(place), is_left, "{start}..{end} {place:?}");
                }
            }
        }
    }
}
