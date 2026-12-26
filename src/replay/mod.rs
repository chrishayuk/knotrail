//! Correct an earlier step and run again only the steps that it reaches.
//!
//! Some state is built by steps that follow each other: events, commands,
//! sentences read one at a time. When an early one turns out wrong, the simple
//! way is to run all of them again. A [`Replay`] notes which keys each step
//! read, those that held nothing included, and what it wrote. After a
//! correction it runs a later step again only if something it read is different
//! now. The outcome is the same as from running every step.
//!
//! A step sees everything that the steps before it wrote, also when it runs
//! again. **Either all of a correction is made or nothing**, also after an
//! error or a panic in a step. Comparing, cloning and dropping keys and topics
//! must not panic, as for the collections of the standard library.
//!
//! That rests on the steps. A step must be a function of what it is told and
//! what it reads through its [`View`], and two values that compare equal must
//! be equal for every later step. Leave no hidden state out.
//!
//! ```
//! use knotrail::replay::{Bounds, Refused, Replay, Steps, View};
//!
//! /// Money moved between accounts. A transfer that is not covered bounces.
//! struct Bank;
//! struct Transfer(&'static str, &'static str, i64);
//! impl Steps for Bank {
//!     type Step = Transfer;
//!     type Key = &'static str;
//!     type Topic = ();
//!     type Value = i64;
//!     type Error = Refused;
//!     fn topic(_: &&'static str) {}
//!     fn run(&self, step: &Transfer, state: &mut View<'_, Self>) -> Result<(), Refused> {
//!         let Transfer(from, to, amount) = *step;
//!         if from != "cash" {
//!             let held = state.get(&from)?.unwrap_or(0);
//!             if held < amount {
//!                 return Ok(());
//!             }
//!             state.set(from, held - amount);
//!         }
//!         let other = state.get(&to)?.unwrap_or(0);
//!         state.set(to, other + amount);
//!         Ok(())
//!     }
//! }
//!
//! let mut bank = Replay::new(Bank);
//! let day = [("cash", "ann", 50), ("cash", "cem", 9), ("ann", "bo", 40), ("bo", "di", 30)];
//! for (from, to, amount) in day {
//!     bank.push(Transfer(from, to, amount), &Bounds::default())?;
//! }
//! assert_eq!(bank.get(&"di"), Some(&30));
//!
//! // The first deposit was only 5. Both transfers bounce. Cem is not concerned.
//! let correction = [(0, Some(Transfer("cash", "ann", 5)))];
//! let report = bank.amend(correction, &Bounds::default())?;
//! assert_eq!(bank.get(&"di"), None);
//! assert_eq!(report.ran, [0, 2, 3]);
//! # Ok::<_, Refused>(())
//! ```
mod cells;
mod view;

pub use view::View;

use cells::{Cells, Record, Written};
use std::{
    collections::{BTreeMap, BTreeSet},
    error, fmt,
    sync::Arc,
};

/// What steps do. The application supplies it.
pub trait Steps {
    /// What one step is told.
    type Step;
    /// Names one value of the state. A step that makes something new should
    /// derive its name from [`View::position`], so that the name is the same
    /// when other steps run again.
    type Key: Clone + Ord;
    /// Names a group of keys. Every key is in one of them.
    type Topic: Clone + Ord;
    /// A value. Equal values must be equal for every step.
    type Value: Clone + PartialEq;
    /// Why a step refused.
    type Error: From<Refused>;
    /// The group that a key is in. This must depend on the key alone.
    fn topic(key: &Self::Key) -> Self::Topic;
    /// Do one step. This must be deterministic. If it refuses, nothing it wrote
    /// is kept.
    fn run(&self, step: &Self::Step, state: &mut View<'_, Self>) -> Result<(), Self::Error>;
}
/// Why a call ended early. It then changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// The caller asked for it.
    Stopped,
    /// More steps would have to run than [`Bounds::runs`].
    Runs,
    /// Steps would have to read more than [`Bounds::reads`].
    Reads,
    /// There is no such step, or it was [settled](Replay::settle).
    Unknown(u64),
}
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped => f.write_str("stopped by the caller"),
            Self::Runs => f.write_str("too many steps would have to run"),
            Self::Reads => f.write_str("steps would have to read too much"),
            Self::Unknown(at) => write!(f, "step {at} does not exist or was settled"),
        }
    }
}
impl error::Error for Refused {}

/// What one call may take. The default allows everything.
#[derive(Clone, Copy)]
pub struct Bounds<'b> {
    /// Steps that may run.
    pub runs: u64,
    /// Keys that steps may look at, those that hold nothing included.
    pub reads: u64,
    /// Asked before each step, each read, and for each step that a correction
    /// reaches. Once true, the call ends.
    pub stop: Option<&'b dyn Fn() -> bool>,
}
impl Default for Bounds<'_> {
    fn default() -> Self {
        Self {
            runs: u64::MAX,
            reads: u64::MAX,
            stop: None,
        }
    }
}
impl Bounds<'_> {
    fn proceed(&self) -> Result<(), Refused> {
        match self.stop.is_some_and(|stop| stop()) {
            true => Err(Refused::Stopped),
            false => Ok(()),
        }
    }
}
/// What a correction did.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Report<K, V> {
    /// The steps that ran again, in order. Corrected ones are among them.
    pub ran: Vec<u64>,
    /// Keys that they looked at, those that hold nothing included.
    pub reads: u64,
    /// The keys whose latest value is different now, in order.
    pub changed: Vec<Change<K, V>>,
}
/// One value before and after. None means that there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct Change<K, V> {
    pub key: K,
    pub before: Option<V>,
    pub after: Option<V>,
}
/// The steps so far and the state that they built.
pub struct Replay<S: Steps> {
    ops: S,
    entries: BTreeMap<u64, Entry<S>>,
    /// The position of the next step.
    next: u64,
    cells: Cells<S>,
}
struct Entry<S: Steps> {
    /// None if it was withdrawn.
    step: Option<Arc<S::Step>>,
    record: Record<S>,
}
/// How to take back what was done to one step. None if it did not exist.
type Undo<S> = (u64, Option<Entry<S>>);

/// Takes everything back when dropped, unless it was kept.
struct Attempt<'r, S: Steps> {
    replay: &'r mut Replay<S>,
    next: u64,
    undo: Vec<Undo<S>>,
    /// The latest value of each key touched, before it was.
    before: BTreeMap<S::Key, Written<S::Value>>,
}
impl<S: Steps> Drop for Attempt<'_, S> {
    fn drop(&mut self) {
        while let Some((at, before)) = self.undo.pop() {
            let replay = &mut *self.replay;
            if let Some(entry) = replay.entries.remove(&at) {
                replay.cells.remove(at, &entry.record);
            }
            if let Some(entry) = before {
                replay.cells.insert(at, &entry.record);
                replay.entries.insert(at, entry);
            }
        }
        self.replay.next = self.next;
    }
}
impl<S: Steps> Attempt<'_, S> {
    /// Put a step in its place, and add the later ones that read something that
    /// is different now to `affected`. See [`Cells::affected`].
    fn place(
        &mut self,
        at: u64,
        (step, record): (Option<Arc<S::Step>>, Record<S>),
        affected: &mut BTreeSet<u64>,
        found: impl Fn(usize) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let replay = &mut *self.replay;
        let none = Record::default();
        let old = replay.entries.get(&at).map_or(&none, |old| &old.record);
        let change = (old, &record);
        replay.cells.affected(at, change, affected, found)?;
        for key in old.writes.keys().chain(record.writes.keys()) {
            if !self.before.contains_key(key) {
                let latest = replay.cells.latest(key).cloned();
                self.before.insert(key.clone(), latest);
            }
        }
        // The way back is there before anything changes.
        self.undo.push((at, replay.entries.remove(&at)));
        if let Some((_, Some(old))) = self.undo.last() {
            replay.cells.remove(at, &old.record);
        }
        let new = Entry { step, record };
        let new = replay.entries.entry(at).or_insert(new);
        replay.cells.insert(at, &new.record);
        Ok(())
    }
    fn correct(
        &mut self,
        mut corrections: BTreeMap<u64, Option<S::Step>>,
        bounds: &Bounds<'_>,
    ) -> Result<Report<S::Key, S::Value>, S::Error> {
        let mut todo: BTreeSet<u64> = corrections.keys().copied().collect();
        let (mut ran, mut reads) = (vec![], 0);
        while let Some(at) = todo.pop_first() {
            bounds.proceed()?;
            let step = match corrections.remove(&at) {
                Some(step) => step.map(Arc::new),
                None => self.replay.entries.get(&at).and_then(|e| e.step.clone()),
            };
            let record = match &step {
                Some(step) => {
                    if ran.len() as u64 >= bounds.runs {
                        return Err(Refused::Runs.into());
                    }
                    ran.push(at);
                    self.replay.run(at, step, bounds, &mut reads)?
                }
                None => Record::default(),
            };
            // All of these will run, except for some that are to be corrected.
            let room = bounds.runs - ran.len() as u64;
            let room = room.saturating_add(corrections.len() as u64);
            self.place(at, (step, record), &mut todo, |waiting| {
                bounds.proceed()?;
                match waiting as u64 > room {
                    true => Err(Refused::Runs),
                    false => Ok(()),
                }
            })?;
        }
        let changed = self.changed();
        Ok(Report {
            ran,
            reads,
            changed,
        })
    }
    fn changed(&self) -> Vec<Change<S::Key, S::Value>> {
        let mut changed = vec![];
        for (key, before) in &self.before {
            let after = self.replay.cells.latest(key);
            if before.as_deref() != after.map(|value| &**value) {
                changed.push(Change {
                    key: key.clone(),
                    before: before.as_deref().cloned(),
                    after: after.map(|value| S::Value::clone(value)),
                });
            }
        }
        changed
    }
    fn keep(mut self) {
        self.undo.clear();
        self.next = self.replay.next;
    }
}
impl<S: Steps> Replay<S> {
    /// Nothing has happened yet.
    pub fn new(ops: S) -> Self {
        Self {
            ops,
            entries: BTreeMap::new(),
            next: 0,
            cells: Cells::default(),
        }
    }
    /// The application's steps.
    pub fn operations(&self) -> &S {
        &self.ops
    }
    fn attempt(&mut self) -> Attempt<'_, S> {
        Attempt {
            next: self.next,
            undo: vec![],
            before: BTreeMap::new(),
            replay: self,
        }
    }
    fn run(
        &self,
        at: u64,
        step: &S::Step,
        bounds: &Bounds<'_>,
        reads: &mut u64,
    ) -> Result<Record<S>, S::Error> {
        let mut view = View::new(&self.cells, at, bounds, reads);
        self.ops.run(step, &mut view)?;
        Ok(view.finish()?)
    }
    /// Do the next step and return its position. Positions count from zero.
    pub fn push(&mut self, step: S::Step, bounds: &Bounds<'_>) -> Result<u64, S::Error> {
        bounds.proceed()?;
        if bounds.runs == 0 {
            return Err(Refused::Runs.into());
        }
        let at = self.next;
        let record = self.run(at, &step, bounds, &mut 0)?;
        let mut attempt = self.attempt();
        // Nothing comes after it that could have read anything.
        let new = (Some(Arc::new(step)), record);
        attempt.place(at, new, &mut BTreeSet::new(), |_| Ok(()))?;
        attempt.replay.next += 1;
        attempt.keep();
        Ok(at)
    }
    /// Correct steps by position, all at once. None withdraws a step. Its
    /// position stays, so it can be put back in the same way.
    ///
    /// If a position is given twice, the last one counts.
    pub fn amend(
        &mut self,
        corrections: impl IntoIterator<Item = (u64, Option<S::Step>)>,
        bounds: &Bounds<'_>,
    ) -> Result<Report<S::Key, S::Value>, S::Error> {
        let corrections = self.known(corrections)?;
        let mut attempt = self.attempt();
        let report = attempt.correct(corrections, bounds)?;
        attempt.keep();
        Ok(report)
    }
    /// Correct steps, look at what that does, and take it back.
    pub fn trial<T>(
        &mut self,
        corrections: impl IntoIterator<Item = (u64, Option<S::Step>)>,
        bounds: &Bounds<'_>,
        look: impl FnOnce(&Self, &Report<S::Key, S::Value>) -> T,
    ) -> Result<T, S::Error> {
        let corrections = self.known(corrections)?;
        let mut attempt = self.attempt();
        let report = attempt.correct(corrections, bounds)?;
        Ok(look(attempt.replay, &report))
    }
    fn known(
        &self,
        corrections: impl IntoIterator<Item = (u64, Option<S::Step>)>,
    ) -> Result<BTreeMap<u64, Option<S::Step>>, Refused> {
        let corrections: BTreeMap<_, _> = corrections.into_iter().collect();
        let unknown = corrections.keys().find(|at| !self.entries.contains_key(at));
        match unknown {
            Some(at) => Err(Refused::Unknown(*at)),
            None => Ok(corrections),
        }
    }
    /// Give up the way back to steps before a position, and the memory that it
    /// takes. The state stays as it is. Those steps can no longer be corrected,
    /// and earlier states are gone.
    pub fn settle(&mut self, before: u64) {
        let rest = self.entries.split_off(&before);
        for (at, entry) in std::mem::replace(&mut self.entries, rest) {
            self.cells.settle(at, before, &entry.record);
        }
    }
    /// Number of steps so far, withdrawn ones included.
    pub fn len(&self) -> u64 {
        self.next
    }
    /// Whether there was no step yet.
    pub fn is_empty(&self) -> bool {
        self.next == 0
    }
    /// What a step was told, or None if it was withdrawn, settled or never was.
    pub fn step(&self, at: u64) -> Option<&S::Step> {
        self.entries.get(&at)?.step.as_deref()
    }
    /// The latest value of a key.
    pub fn get(&self, key: &S::Key) -> Option<&S::Value> {
        self.cells.latest(key).map(|value| &**value)
    }
    /// The value of a key just before a step, as that step read it. Nothing is
    /// known about states before the oldest step that is not settled.
    pub fn get_before(&self, at: u64, key: &S::Key) -> Option<&S::Value> {
        self.cells.before(at, key).map(|value| &**value)
    }
    /// The keys of a topic that have a value now, in order.
    pub fn under(&self, topic: &S::Topic) -> impl Iterator<Item = &S::Key> {
        let keys = self.cells.members(topic);
        keys.filter(|key| self.get(key).is_some())
    }
    /// The keys that a step read, those without a value included. None if it was
    /// settled or never was.
    pub fn keys_read(&self, at: u64) -> Option<&BTreeSet<S::Key>> {
        Some(&self.entries.get(&at)?.record.reads)
    }
    /// The topics that a step looked under, empty ones included. None if it was
    /// settled or never was.
    pub fn topics_read(&self, at: u64) -> Option<&BTreeSet<S::Topic>> {
        Some(&self.entries.get(&at)?.record.topics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counter;
    impl Steps for Counter {
        type Step = u64;
        type Key = u64;
        type Topic = ();
        type Value = u64;
        type Error = Refused;
        fn topic(_: &u64) {}
        fn run(&self, key: &u64, state: &mut View<'_, Self>) -> Result<(), Refused> {
            let _ = state.under(&())?;
            match state.get(key)? {
                Some(2) => state.remove(*key),
                held => state.set(*key, held.unwrap_or(0) + 1),
            }
            Ok(())
        }
    }
    #[test]
    fn settling_again_and_again_frees_as_much_as_once() {
        let mut replay = Replay::new(Counter);
        for at in 0..1000 {
            replay.push(at % 2, &Bounds::default()).unwrap();
            replay.settle(at);
            // One for each key, and one that the last step replaced.
            assert!(replay.cells.values() <= 3);
        }
    }
    #[test]
    fn settled_steps_leave_one_value_for_each_key_and_no_reads() {
        const KEYS: u64 = 5;
        let mut replay = Replay::new(Counter);
        // The first key was removed last, the others have a value.
        for at in 0..KEYS * 3 - 4 {
            replay.push(at % KEYS, &Bounds::default()).unwrap();
        }
        replay.settle(replay.len());
        let cells = &replay.cells;
        assert_eq!(cells.values(), KEYS - 1);
        assert_eq!(cells.reads(), 0);
        assert_eq!(replay.under(&()).count() as u64, KEYS - 1);
    }
}
