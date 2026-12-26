//! What a session knows at one moment, and how to go back to it.
use super::{
    evidence::{Correction, Evidence},
    progress::Progress,
    revisions::Revisions,
    stale::Stale,
    timeline::{Kept, Placed, Timeline},
    Place,
};
use crate::snapshot::{Id, Pin};
use std::collections::BTreeSet;

/// Changes go through the methods, so that a trial can be taken back.
pub(super) struct State<V> {
    pub revisions: Revisions,
    pub evidence: Evidence<V>,
    pub results: Timeline<V>,
    pub stale: Stale,
    pub delays: Delays,
    pub progress: Progress,
    trial: Option<Trial<V>>,
}
/// Uses that read an earlier tick.
#[derive(Clone, Default)]
pub(super) struct Delays {
    /// Occurrences with such a use at the next tick, which can always reach
    /// them.
    pub readers: BTreeSet<Id>,
    /// At least the longest delay of any use at any tick.
    pub longest: u64,
}
impl Delays {
    /// Note the longest delay in the row of an occurrence.
    pub fn note(&mut self, id: Id, delay: u64) {
        self.longest = self.longest.max(delay);
        match delay > 0 {
            true => self.readers.insert(id),
            false => self.readers.remove(&id),
        };
    }
}
/// Everything needed to undo changes, so its size follows what changed and
/// not what the session holds.
struct Trial<V> {
    delays: Delays,
    undo: Vec<Undo<V>>,
}
/// What was there before one change.
enum Undo<V> {
    Result(Place, Option<Placed<V>>),
    Marked(Place),
    Unmarked(Place),
    Revision(u64, Pin),
    Revisions(Revisions),
    Evidence(Place, Correction<V>),
}
impl<V> State<V> {
    pub fn new(revision: Pin) -> Self {
        Self {
            revisions: Revisions::fixed(revision, 0),
            evidence: Evidence::default(),
            results: Timeline::default(),
            stale: Stale::default(),
            delays: Delays::default(),
            progress: Progress::default(),
            trial: None,
        }
    }
    pub fn is_trial(&self) -> bool {
        self.trial.is_some()
    }
    /// Remember how to undo every change until the trial ends.
    pub fn begin(&mut self) {
        let delays = self.delays.clone();
        let undo = vec![];
        self.trial = Some(Trial { delays, undo });
    }
    /// End the trial and keep its changes.
    pub fn accept(&mut self) {
        self.trial = None;
    }
    /// End the trial and take its changes back, the last one first. Returns
    /// how many there were.
    pub fn undo(&mut self) -> usize {
        let Some(trial) = self.trial.take() else {
            return 0;
        };
        let changes = trial.undo.len();
        self.delays = trial.delays;
        for change in trial.undo.into_iter().rev() {
            match change {
                Undo::Result(place, old) => _ = self.set_result(place, old),
                Undo::Marked(place) => self.unmark(place),
                Undo::Unmarked(place) => _ = self.mark([place]),
                Undo::Revision(tick, pin) => self.set_revision(tick, pin),
                Undo::Revisions(old) => self.revisions = old,
                Undo::Evidence(place, old) => _ = self.correct(place, old),
            }
        }
        changes
    }
    fn note(&mut self, change: Undo<V>) {
        if let Some(trial) = &mut self.trial {
            trial.undo.push(change);
        }
    }
    /// See [`Timeline::set`].
    pub fn set_result(&mut self, place: Place, new: Option<Placed<V>>) -> Option<Kept<V>> {
        if self.trial.is_some() {
            self.note(Undo::Result(place, self.results.placed(place)));
        }
        let cause = new.as_ref().map(|new| new.kept.cause);
        if let Some(cause) = cause.filter(|cause| self.results.find(cause).is_none()) {
            self.progress.add(cause);
        }
        let dropped = self.results.set(place, self.evidence.ticks(), new);
        if let Some(dropped) = &dropped {
            self.progress.drop(&dropped.cause);
        }
        dropped
    }
    /// Mark places as stale and return those that were not marked before.
    pub fn mark(&mut self, places: impl IntoIterator<Item = Place>) -> Vec<Place> {
        let fresh = self.stale.mark(places);
        for place in &fresh {
            self.note(Undo::Marked(*place));
        }
        fresh
    }
    pub fn unmark(&mut self, place: Place) {
        if self.stale.remove(place) {
            self.note(Undo::Unmarked(place));
        }
    }
    pub fn set_revision(&mut self, tick: u64, pin: Pin) {
        if let Some(old) = self.revisions.at(tick) {
            self.note(Undo::Revision(tick, old));
        }
        self.revisions.set(tick, pin);
    }
    /// Run every tick so far, and the next one, on the same commit.
    pub fn fix_revision(&mut self, pin: Pin) {
        let new = Revisions::fixed(pin, self.evidence.ticks());
        let old = std::mem::replace(&mut self.revisions, new);
        self.note(Undo::Revisions(old));
    }
    /// Returns the correction that undoes this one.
    pub fn correct(&mut self, place: Place, correction: Correction<V>) -> Correction<V> {
        let old = self.evidence.correct(place, correction);
        self.note(Undo::Evidence(place, old.clone()));
        old
    }
    /// Give up results that only earlier ticks use.
    pub fn release(&mut self, before: u64) {
        let ticks = self.evidence.ticks();
        for (node, start, end) in self.results.release(before, ticks) {
            self.stale.insert(node, start, end);
        }
        let results = &self.results;
        self.progress.retain(|cause| results.find(cause).is_some());
    }
    /// Forget what was supplied at the newest tick, after everything that
    /// followed from it was undone.
    pub fn drop_tick(&mut self, tick: u64) {
        self.evidence.truncate(tick);
        self.revisions.truncate(tick);
        self.progress.truncate(tick);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::timeline::{Held, Origin},
        *,
    };
    use std::sync::Arc;

    const TICKS: u64 = 5;
    const NODES: u64 = 4;
    fn placed(cause: u8, provenance: u8) -> Placed<u8> {
        let held = Held::Value {
            identity: [cause; 32],
            value: Arc::new(cause),
        };
        Placed {
            kept: Kept {
                cause: [cause; 32],
                held,
            },
            provenance: [provenance; 32],
        }
    }
    type Seen = Vec<(Option<(u8, Origin)>, bool, Option<u8>, bool)>;
    fn seen(state: &State<u8>) -> (Seen, Vec<Option<Pin>>, BTreeSet<Id>, u64) {
        let places = (0..TICKS).flat_map(|t| (0..NODES).map(move |id| (t, id)));
        let at = |place| {
            let value = state.results.at(place).and_then(Kept::value).copied();
            let result = value.zip(state.results.origin(place));
            let replaced = state.evidence.replacement(place).map(|v| **v);
            let is_withdrawn = state.evidence.withdrawn.contains(&place);
            (result, state.stale.contains(place), replaced, is_withdrawn)
        };
        let revisions = (0..=TICKS).map(|t| state.revisions.at(t)).collect();
        let Delays { readers, longest } = state.delays.clone();
        (places.map(at).collect(), revisions, readers, longest)
    }
    #[test]
    fn undoing_any_changes_gives_back_the_state_before_them() {
        let mut state = State::new([0; 32]);
        state.evidence.observations = (0..TICKS).map(|_| Default::default()).collect();
        state.revisions = Revisions::fixed([0; 32], TICKS);
        let mut x = 1u64;
        for _ in 0..400 {
            let before = seen(&state);
            state.begin();
            for _ in 0..30 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let place = ((x >> 40) % TICKS, (x >> 45) % NODES);
                let value = (x >> 50) as u8 % 5;
                match (x >> 58) % 8 {
                    0 => {
                        _ = state.set_result(
                            place,
                            (value > 0).then(|| placed(value, (x >> 61) as u8 % 3)),
                        )
                    }
                    1 => _ = state.mark([place]),
                    2 => state.unmark(place),
                    3 => state.set_revision(place.0, [value; 32]),
                    4 => {
                        state.delays.readers.insert(place.1);
                        state.delays.longest = place.0;
                    }
                    5 => _ = state.correct(place, Correction::Withdraw(value > 2)),
                    6 => state.fix_revision([value; 32]),
                    _ => {
                        let value = (value > 0).then(|| Arc::new(value));
                        state.correct(place, Correction::Replace(value));
                    }
                }
            }
            match (x >> 33) & 1 {
                0 => state.accept(),
                _ => {
                    state.undo();
                    assert_eq!(seen(&state), before);
                }
            }
        }
    }
}
