//! Edits in place that are taken back unless all of them succeed.
//!
//! [`attempt`] suits a structure that is changed where it lies, together with
//! indexes that must stay in step, and that is too large to copy first. The
//! structure says how to take back each kind of edit. This keeps those records
//! in order, bounds what they may hold, and takes the edits back after an
//! error or a panic.
//!
//! That rests on the structure. **An edit that returns an error or panics must
//! have changed nothing yet**, and taking edits back must not panic.
//!
//! ```
//! use knotrail::undo::{attempt, Edits, Full, Reversible, Work};
//!
//! /// Numbers with their sum, which must always agree.
//! #[derive(Debug, Default, PartialEq)]
//! struct Numbers(Vec<u32>, u32);
//! impl Reversible for Numbers {
//!     type Undo = u32;
//!     type Mark = ();
//!     fn mark(&self) {}
//!     fn undo(&mut self, added: u32) -> u64 {
//!         self.0.pop();
//!         self.1 -= added;
//!         1
//!     }
//!     fn reset(&mut self, _: ()) -> u64 {
//!         0
//!     }
//! }
//! fn add(edits: &mut Edits<'_, Numbers>, n: u32) -> Result<(), Full> {
//!     edits.apply(1, 1, |numbers| {
//!         numbers.0.push(n);
//!         numbers.1 += n;
//!         Ok(((), Some(n)))
//!     })
//! }
//!
//! let (mut numbers, mut work) = (Numbers::default(), Work::default());
//! // There is room to take back two edits, so the third is refused.
//! let outcome = attempt(&mut numbers, 2, &mut work, |mut edits| {
//!     (1..=3).try_for_each(|n| add(&mut edits, n))
//! });
//! assert_eq!(outcome, Err(Full));
//! assert_eq!((numbers, work.restored), (Numbers::default(), 2));
//! ```
use std::{error, fmt, ops::Deref};

/// A structure whose edits can be taken back, the latest first.
pub trait Reversible {
    /// How to take back one edit.
    type Undo;
    /// What is put back as a whole at the end, such as a length or a counter.
    type Mark;
    /// Note the state before any edit.
    fn mark(&self) -> Self::Mark;
    /// Take back the latest edit that is still in place. Returns how many
    /// changes that restored.
    fn undo(&mut self, undo: Self::Undo) -> u64;
    /// Put back the rest, after every edit was taken back. Returns how many
    /// changes that restored.
    fn reset(&mut self, mark: Self::Mark) -> u64;
}

/// There is no room left for what it takes to undo an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;
impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no room to undo another edit")
    }
}
impl error::Error for Full {}

/// What an attempt took, whether or not it succeeded. The structure decides
/// what counts as one change and as one held value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Changes made.
    pub changes: u64,
    /// Changes taken back.
    pub restored: u64,
    /// Values held to undo the edits.
    pub held: u64,
    /// The most that was held at once, [reserved](Edits::reserve) values
    /// included.
    pub peak: u64,
}

struct Log<T: Reversible> {
    undo: Vec<T::Undo>,
    limit: u64,
    reserved: u64,
    work: Work,
}
impl<T: Reversible> Log<T> {
    fn free(&self) -> u64 {
        self.limit - self.work.held - self.reserved
    }
    fn note_peak(&mut self) {
        self.work.peak = self.work.peak.max(self.work.held + self.reserved);
    }
}

/// The only way to change the structure during an [`attempt`]. Reading goes
/// straight to it and sees all edits so far.
pub struct Edits<'a, T: Reversible> {
    target: &'a mut T,
    log: &'a mut Log<T>,
}
impl<T: Reversible> Deref for Edits<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.target
    }
}
impl<T: Reversible> Edits<'_, T> {
    /// Make one edit that counts as some changes and holds some values to be
    /// undone. Without room for them nothing runs.
    ///
    /// The edit returns how to take it back, or None if there is nothing to do
    /// beyond [`Reversible::reset`]. **An edit that fails or panics must have
    /// changed nothing.** The two counts are taken as given.
    pub fn apply<R, E: From<Full>>(
        &mut self,
        held: u64,
        changes: u64,
        edit: impl FnOnce(&mut T) -> Result<(R, Option<T::Undo>), E>,
    ) -> Result<R, E> {
        if held > self.log.free() {
            return Err(Full.into());
        }
        let (outcome, undo) = edit(self.target)?;
        self.log.undo.extend(undo);
        self.log.work.held += held;
        self.log.work.changes = self.log.work.changes.saturating_add(changes);
        self.log.note_peak();
        Ok(outcome)
    }
    /// Count values that the caller holds against the same limit. This
    /// replaces what was reserved before.
    pub fn reserve(&mut self, values: u64) -> Result<(), Full> {
        if values > self.log.limit - self.log.work.held {
            return Err(Full);
        }
        self.log.reserved = values;
        self.log.note_peak();
        Ok(())
    }
    /// What is reserved now.
    pub fn reserved(&self) -> u64 {
        self.log.reserved
    }
    /// Values that can still be held.
    pub fn free(&self) -> u64 {
        self.log.free()
    }
    /// What the attempt took so far.
    pub fn work(&self) -> Work {
        self.log.work
    }
}

/// Lives outside the edits given to the caller, so that a panic or an early
/// drop there cannot leave some of them in place.
struct Guard<'a, T: Reversible> {
    target: &'a mut T,
    log: Log<T>,
    /// Taken once the edits are to stay.
    mark: Option<T::Mark>,
    work: &'a mut Work,
}
impl<T: Reversible> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        if let Some(mark) = self.mark.take() {
            while let Some(undo) = self.log.undo.pop() {
                self.log.work.restored += self.target.undo(undo);
            }
            self.log.work.restored += self.target.reset(mark);
        }
        *self.work = self.log.work;
    }
}
/// Make some edits and keep them only if `body` succeeds. If it returns an
/// error or panics, the structure is as it was before. An edit that was refused
/// has to be passed on: if `body` succeeds in spite of it, the others stay.
///
/// At most `limit` values are held to undo them. `work` is replaced by what
/// this took in either case.
pub fn attempt<T: Reversible, R, E>(
    target: &mut T,
    limit: u64,
    work: &mut Work,
    body: impl FnOnce(Edits<'_, T>) -> Result<R, E>,
) -> Result<R, E> {
    let mut guard = Guard {
        mark: Some(target.mark()),
        target,
        log: Log {
            undo: vec![],
            limit,
            reserved: 0,
            work: Work::default(),
        },
        work,
    };
    let outcome = body(Edits {
        target: guard.target,
        log: &mut guard.log,
    });
    if outcome.is_ok() {
        guard.mark = None;
    }
    outcome
}
