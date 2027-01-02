//! What a session was told, in order: the truth about it.
//!
//! Each accepted call is one entry. Results follow from the entries, the graphs
//! and the consumer's operations, so all else can be lost and made again.
//! `docs/session-format.md` lists every byte.
//!
//! | Module | Content |
//! |---|---|
//! | `checkpoint` | What a session was at one tick, and what came of verifying it |
//! | `borrowed` | Operations that somebody needs again after a session had them |
//! | `correct` | An evolution from the evidence of another one that still has a place |
//! | `entry` | One entry as bytes, and the digests that chain them |
//! | `notes` | Entries of a running session that no save has taken yet |
//! | `outline` | What opening keeps of a log |
//! | `remake` | A session or an evolution from its log |
//! | `shelf` | Values of checkpoints that are not in memory |
//! | `standing` | Which checkpoints count |
//! | `tables` | The log and what is derived from it in SQLite |
mod borrowed;
mod checkpoint;
#[cfg(feature = "sqlite")]
mod correct;
mod entry;
#[cfg(feature = "sqlite")]
mod mend;
mod notes;
#[cfg(feature = "sqlite")]
mod outline;
mod remake;
// Nobody asks it yet. The lookup of lost results will.
#[cfg(feature = "sqlite")]
#[allow(dead_code)]
mod shelf;
#[cfg(test)]
pub(super) mod short_way;
mod standing;
#[cfg(feature = "sqlite")]
pub mod tables;

pub use checkpoint::{Checkpoint, Finding, Receipt};
pub(super) use checkpoint::{Content, Stored, StoredAs};
#[cfg(feature = "sqlite")]
pub(super) use correct::first_entry;
pub use entry::{Begin, Entry, Fact, Kind, Subject, Unread};
pub use notes::Saved;
#[cfg(feature = "sqlite")]
pub(super) use notes::Verdict;
pub(super) use notes::{Before, Note, Notes};
#[cfg(feature = "sqlite")]
pub(super) use outline::{Outline, Outlining};
pub use remake::Unmade;
#[cfg(feature = "sqlite")]
pub(super) use remake::{Commits, Start, Unsupplied};
pub(super) use standing::Standings;
pub use standing::{Serving, Standing, Unadmitted};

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
    /// No checkpoint counts that an entry up to this one names, because a result was found
    /// to be wrong in the repository that this comes from. Zero if none was.
    doubted: u64,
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
            doubted: 0,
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
        let digest = checkpoint.digest();
        // It is close to the end more often than not.
        let at = self.entries.iter().rposition(|entry| entry.names(&digest));
        self.attach_at(at.ok_or(Error::Missing)?, checkpoint)
    }
    /// The same for whoever has gone through the entries already, by the number of the
    /// **last one that names it.** To search for each checkpoint of a long log takes most
    /// of the time that reading it takes. Refused as [`Error::Missing`] if that entry does
    /// not name it.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    pub(in crate::compute) fn attach_to(
        &mut self,
        number: u64,
        checkpoint: Checkpoint,
    ) -> Result<(), Error> {
        // Its place is another one where opening has left entries out.
        let at = self.entries.binary_search_by_key(&number, Entry::number);
        let at = at
            .ok()
            .filter(|at| self.entries[*at].names(&checkpoint.digest()));
        self.attach_at(at.ok_or(Error::Missing)?, checkpoint)
    }
    fn attach_at(&mut self, at: usize, checkpoint: Checkpoint) -> Result<(), Error> {
        let (earlier, entry) = (&self.entries[..at], &self.entries[at]);
        let Ok(Fact::Checkpoint { ticks, .. }) = entry.fact() else {
            return Err(Error::Missing);
        };
        let on = earlier.last().ok_or(Error::Missing)?;
        let content = &checkpoint.content;
        // The commits begin where those of the one that it builds on end.
        let start = checkpoint.before.map_or(Some(0), |before| {
            let mut marks = earlier
                .iter()
                .rev()
                .filter(|e| e.kind() == Kind::Checkpoint);
            marks.find_map(|entry| match entry.fact() {
                Ok(Fact::Checkpoint { checkpoint, ticks }) if checkpoint == before => Some(ticks),
                _ => None,
            })
        });
        let belongs = checkpoint.on == (on.number(), on.digest())
            && start.is_some()
            && content.commits.first().map(|(tick, _)| *tick) == start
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
        let mut all = Standings::of(&self.entries)?;
        all.doubt_through(self.doubted);
        Ok(all.all)
    }
    /// Which checkpoints that count can be gone on from, and which are lost. Ask
    /// this after loading a log: a session that goes on from an earlier entry than it
    /// could says nothing about that. If the latest one is lost or stranded, make a
    /// [whole one](Session::whole_checkpoint).
    ///
    /// One that was made under other methods does not serve either. Give the
    /// [name](super::Methods::name) of those that the session will have.
    pub fn serving(&self, methods: Option<Pin>) -> Result<Serving, Unread> {
        Ok(self.known(methods)?.serving())
    }
    /// The same as [`Log::standings`], and which of them came with the log and were
    /// made under these methods.
    pub(in crate::compute) fn known(&self, methods: Option<Pin>) -> Result<Standings, Unread> {
        let mut known = Standings::of(&self.entries)?;
        known.doubt_through(self.doubted);
        for (entry, checkpoint) in &self.checkpoints {
            if checkpoint.content.methods != methods {
                known.others.insert(*entry);
                continue;
            }
            let is_it = |s: &&Standing| Some(s.checkpoint) == checkpoint.before;
            let before = known.all.iter().find(is_it).map(|s| s.entry);
            // Attaching it has found the one that it names.
            if before.is_some() == checkpoint.before.is_some() {
                known.held.insert(*entry, before);
            }
        }
        Ok(known)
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
        Self::of_whole(read)
    }
    /// Entries that were found whole, each behind the one before it.
    fn of_whole(read: Vec<Entry>) -> Result<Self, Unread> {
        let first = read.first().ok_or(Unread::Damaged { entry: 0 })?;
        let Fact::Begin(begin) = first.fact()? else {
            return Err(Unread::Damaged { entry: 0 });
        };
        Ok(Self {
            begin,
            entries: read,
            checkpoints: BTreeMap::new(),
            ran: BTreeMap::new(),
            doubted: 0,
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
    /// How many receipts found a difference in a checkpoint.
    #[cfg(feature = "sqlite")]
    fn refuted(&self) -> Result<u64, Unread> {
        let mut entries = self.entries.iter();
        entries.try_fold(0, |sum, entry| Ok(sum + u64::from(entry.is_refuting()?)))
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
            checkpoints: self
                .checkpoints
                .range(..=number)
                .map(|(n, c)| (*n, c.clone()))
                .collect(),
            // The rows are those of the end.
            ran: BTreeMap::new(),
            doubted: 0,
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
#[cfg(test)]
mod tests {
    use super::*;

    const CONTRACT: ExecutionContract = ExecutionContract {
        operations: [1; 32],
        codec: [2; 32],
        numerics: None,
    };
    fn add(log: &mut Log, commit: u8, fact: &Fact<Vec<u8>>) -> (u64, Pin) {
        let next = Entry::seal(log.entries.last(), [commit; 32], None, fact);
        log.entries.push(next);
        (log.last().number(), log.last().digest())
    }
    /// Its entry names it whatever it says, as in a log that somebody made up. So
    /// only what it says shows that it does not belong there.
    #[test]
    fn a_checkpoint_that_does_not_fit_its_entry_is_refused() {
        let begin = Begin {
            lineage: [7; 32],
            subject: Subject::Evolution,
            name: "s".into(),
            contract: CONTRACT,
        };
        let mut log = Log {
            begin: begin.clone(),
            entries: vec![],
            checkpoints: BTreeMap::new(),
            ran: BTreeMap::new(),
            doubted: 0,
        };
        add(&mut log, 1, &Fact::Begin(begin));
        let observe = |tick| Fact::Observe {
            tick,
            values: vec![],
        };
        let content = |ticks, commits: &[(u64, u8)]| Content {
            contract: CONTRACT,
            methods: None,
            ticks,
            commits: commits.iter().map(|(t, pin)| (*t, [*pin; 32])).collect(),
            results: BTreeMap::new(),
        };
        let on = add(&mut log, 2, &observe(0));
        let first = Checkpoint::new(on, None, content(1, &[(0, 1), (1, 2)]));
        let names = |checkpoint: &Checkpoint, ticks| Fact::Checkpoint {
            checkpoint: checkpoint.digest(),
            ticks,
        };
        add(&mut log, 2, &names(&first, 1));
        log.attach(first.clone()).unwrap();
        let on = add(&mut log, 3, &observe(1));

        let before = Some(first.digest());
        let mut other = content(2, &[(1, 2), (2, 3)]);
        other.contract.operations = [9; 32];
        let all = [
            (
                true,
                Checkpoint::new(on, before, content(2, &[(1, 2), (2, 3)])),
            ),
            (
                true,
                Checkpoint::new(on, None, content(2, &[(0, 1), (1, 2), (2, 3)])),
            ),
            // Another entry, digest there, contract, number of ticks or commit.
            (
                false,
                Checkpoint::new((1, on.1), before, content(2, &[(1, 2), (2, 3)])),
            ),
            (
                false,
                Checkpoint::new((on.0, [0; 32]), before, content(2, &[(1, 2), (2, 3)])),
            ),
            (false, Checkpoint::new(on, before, other)),
            (
                false,
                Checkpoint::new(on, before, content(3, &[(1, 2), (2, 3)])),
            ),
            (
                false,
                Checkpoint::new(on, before, content(2, &[(1, 2), (2, 4)])),
            ),
            // Commits that begin too late or too early, or behind one that no entry
            // names.
            (
                false,
                Checkpoint::new(on, None, content(2, &[(1, 2), (2, 3)])),
            ),
            (
                false,
                Checkpoint::new(on, before, content(2, &[(0, 1), (2, 3)])),
            ),
            (
                false,
                Checkpoint::new(on, Some([8; 32]), content(2, &[(1, 2), (2, 3)])),
            ),
        ];
        for (number, (belongs, checkpoint)) in all.into_iter().enumerate() {
            let mut log = log.clone();
            add(&mut log, 3, &names(&checkpoint, 2));
            let expected = if belongs { Ok(()) } else { Err(Error::Invalid) };
            assert_eq!(log.attach(checkpoint), expected, "{number}");
        }
    }
}
