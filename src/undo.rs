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
//! use knotrail::undo::{attempt, Edits, Full, Reversal, Work};
//!
//! /// Numbers with their sum, which must always agree.
//! #[derive(Debug, Default, PartialEq)]
//! struct Numbers(Vec<u32>, u32);
//! /// How to take back what is done to them.
//! struct Popping;
//! impl Reversal for Popping {
//!     type Target = Numbers;
//!     type Undo = u32;
//!     type Mark = ();
//!     fn mark(_: &Numbers) {}
//!     fn undo(numbers: &mut Numbers, added: u32) -> u64 {
//!         numbers.0.pop();
//!         numbers.1 -= added;
//!         1
//!     }
//!     fn reset(_: &mut Numbers, _: ()) -> u64 {
//!         0
//!     }
//! }
//! fn add(edits: &mut Edits<'_, Popping>, n: u32) -> Result<(), Full> {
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

/// How to take back edits of a structure, the latest first.
///
/// This is not implemented by the structure itself but by a type of its own.
/// Keep that type private, and nobody else can take edits back.
pub trait Reversal {
    /// The structure.
    type Target;
    /// How to take back one edit.
    type Undo;
    /// What is put back as a whole at the end, such as a length or a counter.
    type Mark;
    /// Note the state before any edit.
    fn mark(target: &Self::Target) -> Self::Mark;
    /// Take back the latest edit that is still in place. Returns how many
    /// changes that restored.
    fn undo(target: &mut Self::Target, undo: Self::Undo) -> u64;
    /// Put back the rest, after every edit was taken back. Returns how many
    /// changes that restored.
    fn reset(target: &mut Self::Target, mark: Self::Mark) -> u64;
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

struct Log<R: Reversal> {
    undo: Vec<R::Undo>,
    limit: u64,
    reserved: u64,
    work: Work,
}
impl<R: Reversal> Log<R> {
    fn free(&self) -> u64 {
        self.limit - self.work.held - self.reserved
    }
    fn note_peak(&mut self) {
        self.work.peak = self.work.peak.max(self.work.held + self.reserved);
    }
}

/// The only way to change the structure during an [`attempt`]. Reading goes
/// straight to it and sees all edits so far.
pub struct Edits<'a, R: Reversal> {
    target: &'a mut R::Target,
    log: &'a mut Log<R>,
}
impl<R: Reversal> Deref for Edits<'_, R> {
    type Target = R::Target;
    fn deref(&self) -> &R::Target {
        self.target
    }
}
impl<R: Reversal> Edits<'_, R> {
    /// Make one edit that counts as some changes and holds some values to be
    /// undone. Without room for them nothing runs.
    ///
    /// The edit returns how to take it back, or None if there is nothing to do
    /// beyond [`Reversal::reset`]. **An edit that fails or panics must have
    /// changed nothing.** The two counts are taken as given.
    pub fn apply<T, E: From<Full>>(
        &mut self,
        held: u64,
        changes: u64,
        edit: impl FnOnce(&mut R::Target) -> Result<(T, Option<R::Undo>), E>,
    ) -> Result<T, E> {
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
struct Guard<'a, R: Reversal> {
    target: &'a mut R::Target,
    log: Log<R>,
    /// Taken once the edits are to stay.
    mark: Option<R::Mark>,
    work: &'a mut Work,
}
impl<R: Reversal> Drop for Guard<'_, R> {
    fn drop(&mut self) {
        if let Some(mark) = self.mark.take() {
            let mut restored = 0u64;
            while let Some(undo) = self.log.undo.pop() {
                restored = restored.saturating_add(R::undo(self.target, undo));
            }
            restored = restored.saturating_add(R::reset(self.target, mark));
            self.log.work.restored = restored;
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
pub fn attempt<R: Reversal, T, E>(
    target: &mut R::Target,
    limit: u64,
    work: &mut Work,
    body: impl FnOnce(Edits<'_, R>) -> Result<T, E>,
) -> Result<T, E> {
    let mut guard: Guard<'_, R> = Guard {
        mark: Some(R::mark(target)),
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
