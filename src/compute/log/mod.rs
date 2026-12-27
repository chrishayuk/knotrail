//! What a session was told, in order: the truth about it.
//!
//! Each accepted call is one entry. Results follow from the entries, the graphs
//! and the consumer's operations, so all else can be lost and made again.
//! `docs/session-format.md` lists every byte.
//!
//! | Module | Content |
//! |---|---|
//! | `entry` | One entry as bytes, and the digests that chain them |
//! | `notes` | Entries of a running session that no save has taken yet |
//! | `remake` | A session or an evolution from its log |
//! | `tables` | The log and what is derived from it in SQLite |
mod entry;
mod notes;
mod remake;
#[cfg(feature = "sqlite")]
pub mod tables;

pub use entry::{Begin, Entry, Fact, Kind, Unread};
pub use notes::Saved;
pub(super) use notes::{Note, Notes};
pub use remake::Unmade;

use super::{Codec, ExecutionContract, Operations, Session, Work};
use crate::{Error, Pin};

/// The entries of one session, whole and in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Log {
    begin: Begin,
    /// Never empty. The first one is the beginning.
    entries: Vec<Entry>,
}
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
            name: name.into(),
            contract: ExecutionContract::of(session.operations(), codec),
        };
        let first = following(&begin, session, None)?;
        let mut log = Self {
            begin,
            entries: vec![first],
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
    fn extend<O, C>(&mut self, codec: &C, session: &Session<O>) -> Saved
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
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
    /// The commit of every tick of a session, last the one for the next tick. For
    /// an evolution the log does not say it.
    #[cfg(feature = "sqlite")]
    pub(super) fn followed(&self) -> Vec<Pin> {
        let mut commits = vec![self.entries[0].commit()];
        for entry in &self.entries[1..] {
            match entry.fact() {
                Ok(Fact::Observe { .. }) => commits.push(entry.commit()),
                Ok(Fact::Revise { from, .. }) => {
                    let rest = commits.iter_mut().skip(from as usize);
                    rest.for_each(|commit| *commit = entry.commit());
                }
                _ => {}
            }
        }
        commits
    }
    /// The commit and the limit that the session began with.
    fn base(&self) -> (Pin, Option<Work>) {
        (self.entries[0].commit(), self.entries[0].limit())
    }
    pub(super) fn last(&self) -> &Entry {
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
