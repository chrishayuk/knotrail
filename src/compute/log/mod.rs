//! What a session was told, in order: the truth about it.
//!
//! Each accepted call is one entry. Results follow from the entries, the graphs
//! and the consumer's operations, so all else can be lost and made again.
//! `docs/session-format.md` lists every byte.
//!
//! | Module | Content |
//! |---|---|
//! | `checkpoint` | What a session was at one tick, and what came of verifying it |
//! | `entry` | One entry as bytes, and the digests that chain them |
//! | `notes` | Entries of a running session that no save has taken yet |
//! | `remake` | A session or an evolution from its log |
//! | `standing` | Which checkpoints count |
//! | `tables` | The log and what is derived from it in SQLite |
mod checkpoint;
mod entry;
mod notes;
mod remake;
mod standing;
#[cfg(feature = "sqlite")]
pub mod tables;

pub use checkpoint::{Checkpoint, Finding, Receipt};
pub(super) use checkpoint::{Content, Stored, StoredAs};
pub use entry::{Begin, Entry, Fact, Kind, Subject, Unread};
pub use notes::Saved;
pub(super) use notes::{Note, Notes};
pub use remake::Unmade;
pub(super) use standing::Standings;
pub use standing::{Standing, Unadmitted};

use super::{Codec, ExecutionContract, Operations, Session, Work};
use crate::{Error, Pin};
use checkpoint::commit_at;
use std::collections::BTreeMap;

/// The entries of one session, whole and in order.
///
/// Two are equal if they have the same entries, whatever came with these.
#[derive(Clone, Debug)]
pub struct Log {
    begin: Begin,
    /// Never empty. The first one is the beginning.
    entries: Vec<Entry>,
    /// Those that came with it, by the entry that names each.
    checkpoints: BTreeMap<u64, Checkpoint>,
    /// The commit that rows say a tick ran on, as they were at the last entry.
    ran: BTreeMap<u64, Pin>,
}
impl PartialEq for Log {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}
impl Eq for Log {}
impl Log {
    /// Everything that a session of this lineage and name was told since it began,
    /// for example to keep it elsewhere than in a database. Then [`Session::hand_over`] frees what is
    /// in the log.
    ///
    /// Refused if an earlier save took some of it already, as [`Error::Stale`],
    /// or in a probe, as [`Error::Unsupported`].
    pub fn of<O, C>(
        lineage: Pin,
        name: &str,
        codec: &C,
        session: &Session<O>,
    ) -> Result<(Self, Saved), Error>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        let begin = Begin {
            lineage,
            subject: session.subject(),
            name: name.into(),
            contract: ExecutionContract::of(session.operations(), codec),
        };
        let first = following(&begin, session, None)?;
        let mut log = Self {
            begin,
            entries: vec![first],
            checkpoints: BTreeMap::new(),
            ran: BTreeMap::new(),
        };
        let saved = log.extend(codec, session);
        Ok((log, saved))
    }
    /// Add what the session was told since it handed over the last of these.
    /// Refused as [`Error::Stale`] if that is not where this ends, and as
    /// [`Error::Unsupported`] in a probe or with another codec.
    pub fn add<O, C>(&mut self, codec: &C, session: &Session<O>) -> Result<Saved, Error>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        if self.begin.contract != ExecutionContract::of(session.operations(), codec) {
            return Err(Error::Unsupported);
        }
        let last = self.last();
        let end = (last.number() + 1, last.digest());
        following(&self.begin, session, Some(end))?;
        Ok(self.extend(codec, session))
    }
    /// Put a checkpoint with the log, so that a session can go on from it once it
    /// is [verified](Log::verify_session). Refused as [`Error::Missing`] if no
    /// entry names it, and as [`Error::Invalid`] if it does not belong there.
    pub fn attach(&mut self, checkpoint: Checkpoint) -> Result<(), Error> {
        let names = |entry: &&Entry| {
            let fact = entry.fact();
            matches!(fact, Ok(Fact::Checkpoint { checkpoint: is, .. }) if is == checkpoint.digest())
        };
        // It is close to the end more often than not.
        let entry = self.entries.iter().rev().find(names);
        let entry = entry.ok_or(Error::Missing)?;
        let Ok(Fact::Checkpoint { ticks, .. }) = entry.fact() else {
            return Err(Error::Missing);
        };
        let on = &self.entries[entry.number() as usize - 1];
        let content = &checkpoint.content;
        let belongs = checkpoint.on == (on.number(), on.digest())
            && content.ticks == ticks
            && content.contract == self.begin.contract
            && commit_at(&content.commits, ticks) == Some(entry.commit());
        if !belongs {
            return Err(Error::Invalid);
        }
        self.checkpoints.insert(entry.number(), checkpoint);
        Ok(())
    }
    /// Every checkpoint that the entries name, the oldest first.
    pub fn standings(&self) -> Result<Vec<Standing>, Unread> {
        Ok(Standings::of(&self.entries)?.0)
    }
    fn extend<O, C>(&mut self, codec: &C, session: &Session<O>) -> Saved
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        self.ran.clear();
        for noted in session.state().notes.unsaved() {
            let next = noted.sealed(self.last(), codec, &session.state().evidence);
            self.entries.push(next);
        }
        self.saved_by(session)
    }
    fn saved_by<O: Operations>(&self, session: &Session<O>) -> Saved {
        let ends = (self.entries[0].digest(), self.last());
        session.state().notes.saved(ends, session.ticks())
    }
    /// Check bytes with their digests, the first entry first.
    pub fn read(entries: impl IntoIterator<Item = (Vec<u8>, Pin)>) -> Result<Self, Unread> {
        let mut read: Vec<Entry> = vec![];
        for (bytes, digest) in entries {
            read.push(Entry::read(read.last(), bytes, digest)?);
        }
        let first = read.first().ok_or(Unread::Damaged { entry: 0 })?;
        let Fact::Begin(begin) = first.fact()? else {
            return Err(Unread::Damaged { entry: 0 });
        };
        Ok(Self {
            begin,
            entries: read,
            checkpoints: BTreeMap::new(),
            ran: BTreeMap::new(),
        })
    }
    /// Whose log it is.
    pub fn begin(&self) -> &Begin {
        &self.begin
    }
    /// Every entry, the beginning first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    /// The commit and the limit that the session began with.
    fn base(&self) -> (Pin, Option<Work>) {
        (self.entries[0].commit(), self.entries[0].limit())
    }
    fn last(&self) -> &Entry {
        self.entries.last().expect("never empty")
    }
    /// The log as it was when the entry of this number was its last one. None if
    /// there is no such entry.
    ///
    /// What is made from it is the session as it was then. A save of that is
    /// refused, because the log has gone on.
    pub fn until(&self, number: u64) -> Option<Self> {
        let count = usize::try_from(number).ok()?.checked_add(1)?;
        Some(Self {
            begin: self.begin.clone(),
            entries: self.entries.get(..count)?.to_vec(),
            checkpoints: self
                .checkpoints
                .range(..=number)
                .map(|(n, c)| (*n, c.clone()))
                .collect(),
            // The rows are those of the end.
            ran: BTreeMap::new(),
        })
    }
}
/// The first entry of a session, if what it has not saved yet goes behind a log
/// that ends with this number of entries and this digest.
fn following<O: Operations>(
    begin: &Begin,
    session: &Session<O>,
    end: Option<(u64, Pin)>,
) -> Result<Entry, Error> {
    let state = session.state();
    if state.is_probe() {
        return Err(Error::Unsupported);
    }
    let (base, limit) = state.notes.base();
    let first = Entry::seal::<Vec<u8>>(None, base, limit, &Fact::Begin(begin.clone()));
    match state.notes.end() == end.map(|(entries, last)| (first.digest(), entries, last)) {
        true => Ok(first),
        false => Err(Error::Stale),
    }
}
