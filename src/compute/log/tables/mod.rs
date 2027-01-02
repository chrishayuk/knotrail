//! The log of a session in SQLite, with one row for the session and one for
//! every tick.
//!
//! Each function works in a transaction of the caller, so that a session is
//! saved together with whatever else belongs to it. Commit it, and only then
//! call [`Session::hand_over`].
mod bases;
mod check;
mod checkpoints;
mod confirm;
mod doubt;
mod gate;
mod heard;
mod ledger;
mod origin;
mod owed;
mod placed;
mod results;
mod sql;
mod ticks;
mod walk;
mod whole;

pub(in crate::compute) use bases::REPLACED;
pub(crate) use bases::{given, is_refuted, look as look_at, Limit, Parents};
pub(crate) use check::{check_all, check_results};
pub(crate) use checkpoints::unfit;
pub(in crate::compute) use checkpoints::{again, keep_in};
pub(crate) use doubt::is_suspect;
pub(in crate::compute) use doubt::{refutations, refutations_or_why, Before as Doubt, NOTHING};
pub(in crate::compute) use gate::{guarded, Gate, Start};
pub(in crate::compute) use heard::{Heard, Listener};
#[cfg(test)]
pub(in crate::compute) use ledger::COMPARED;
pub(in crate::compute) use ledger::{held, Ledger};
pub(in crate::compute) use origin::{begun_by, origin, Source, Traced};
pub(in crate::compute) use owed::{list, Doubts, Owing};
pub(in crate::compute) use placed::{add as place, derive, vouch, Lost, Rows, Span};
pub(in crate::compute) use results::recall;
pub(crate) use whole::damage;
pub(in crate::compute) use whole::explain;

pub use checkpoints::keep;
pub use ticks::{Counts, TickRow};

use super::{
    entry::flag, following, Begin, Commits, Entry, Fact, Log, Outline, Outlining, Saved, Serving,
    Subject, Unread, Unsupplied, Verdict,
};
use crate::{
    compute::{
        evidence::{Evidence, Filed, Tick},
        grow::make_room,
        operation, Codec, ExecutionContract, Operations, Session, CAUSE_VERSION,
    },
    ordered2::{
        seal,
        seen::Seen,
        sessions::{self, Listed},
        sum::Sum,
        wire::{Reader, Writer},
        Damage, Failure,
    },
    Error, Id, Pin,
};
use checkpoints::{attach_all, outline_all};
use doubt::Refutations;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::{cell::Cell, collections::BTreeSet, error, fmt, sync::Arc};
use ticks::{Before, Changes};
use walk::{walk, Place};

/// The format of a saved session that this reads and writes.
pub const FORMAT: i64 = 4;
const DOMAIN: &[u8] = b"knotrail.session.4";

/// What helps against damaged results.
const REPAIR: &str = "No answer depends on it. `Sessions::forget_results` drops all results, \
                      and the next saves write them again";

/// Why a saved session cannot be read or added to.
#[derive(Debug)]
#[non_exhaustive]
pub enum Failed {
    /// The database failed or the call is refused. [`Error::Stale`] means that
    /// somebody else saved since, or that the last save was not handed over.
    Store(Failure),
    /// An entry of the log cannot be read.
    Unread(Unread),
    /// The session is saved in another format than [`FORMAT`].
    Format(i64),
    /// The row of the session is damaged.
    Session,
    /// The session is saved under another contract than that of the operations and
    /// the codec given.
    Contract {
        /// The one it is saved under.
        saved: Box<ExecutionContract>,
        /// The one that the caller has.
        given: Box<ExecutionContract>,
    },
    /// The session belongs to another lineage, which this names.
    Lineage(Pin),
    /// The row of this tick is missing, damaged or not what the log says.
    Tick(u64),
    /// Every row of a tick is whole, but together they are not those that were
    /// saved last.
    Ticks,
    /// This tick was saved with one commit and would be saved with another, and
    /// nothing that the session was told since explains it. So the operations learned
    /// something else than those that saved it, for example under other
    /// [methods](Operations::methods). Nothing was written. Go on with the methods that
    /// it was saved with, or begin a new evolution and save that under another name.
    Moved {
        /// The first such tick.
        tick: u64,
        /// The commit that is saved.
        saved: Pin,
        /// The one that it ran on now.
        given: Pin,
    },
    /// This row says nothing: it or its result is damaged or gone. Only the audit
    /// refuses it. Whoever opens the session computes it again.
    Placed {
        /// The occurrence.
        node: Id,
        /// The first tick that it spoke for.
        first: u64,
    },
    /// The result of this cause is damaged. Only the audit refuses it.
    Result(Pin),
    /// Rows or results are not those that were saved last, or their tables contradict
    /// themselves. The audit says so, and so does [`save`] if that is in its way. A save
    /// by [`Sessions`](super::super::Sessions) drops them and goes on instead. It is refused as
    /// [`Self::Suspect`] if something was found to be wrong before and the count of the results
    /// is lost or does not match them any more.
    Derived,
    /// The checkpoint of this entry was written and is not found, so the table of
    /// checkpoints is damaged. Nothing was saved. The session can be saved without it.
    Checkpoint(u64),
    /// SQLite finds damage that does not end with the saved results, for example a page
    /// that two tables name, and this is the first that it says. Dropping results could
    /// destroy what else is in the file, so nothing was written.
    File(String),
    /// The caller stopped it while it was read.
    Stopped,
    /// The session follows or followed this commit, and it is not in the repository.
    /// So the log would name what nobody can find. Nothing was written, and the
    /// session goes on. Publish the commit there and save again.
    Unpublished(Pin),
    /// Another result was found to be wrong while an evolution learned everything again,
    /// or it cannot be told whether one was. Nothing was written, and what was learned
    /// again is given up. [Learn again](super::super::Evolution::learn_again) once more. If
    /// this comes back each time, the file has lost what was found to be wrong. Then nothing
    /// learned in it can count again, and a new repository is the way out.
    Refuted,
    /// The file has saved results that nobody vouches for, and a save would have to drop them.
    /// Something was found to be wrong, and then a version wrote some that did not know of it,
    /// or that shared those of an evolution in doubt. **They can be the only copy there is,** if
    /// their operation is gone. So nothing was written, and the session or the evolution is as it
    /// was, with everything that is not saved yet. Do not end the program. Copy the file and its
    /// packs, call [`forget_results`](super::super::Sessions::forget_results), and save again.
    /// What was learned from them stays wrong, so then take the steps of "If you do not trust
    /// the saved results" in `docs/compute.md`.
    ///
    /// [`Repository::has_suspect_results`](crate::ordered2::Repository::has_suspect_results)
    /// says so before a long run begins. A file in which nothing was found to be wrong is never
    /// refused for this.
    Suspect,
    /// The evidence, the results and the branch were saved, and **what was learned again
    /// does not count,** since another result was found to be wrong meanwhile. The evolution
    /// is still doubtful. [Learn again](super::super::Evolution::learn_again) once more.
    Superseded,
}
impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(failure) => failure.fmt(f),
            Self::Unread(unread) => unread.fmt(f),
            Self::Format(format) => write!(
                f,
                "the session is saved in format {format}, and this version reads {FORMAT}"
            ),
            Self::Session => f.write_str("the row of the session is damaged"),
            Self::Contract { saved, given } => {
                f.write_str("the session is saved under another contract:")?;
                saved
                    .parts_unlike(given)
                    .try_for_each(|part| write!(f, " {part}"))
            }
            Self::Lineage(lineage) => write!(
                f,
                "the session belongs to another lineage, {:?}",
                crate::Hex(lineage)
            ),
            Self::Tick(tick) => write!(
                f,
                "the row of tick {tick} is missing or damaged. Opening the session and saving it \
                 makes it again"
            ),
            Self::Ticks => f.write_str(
                "the rows of the ticks are not those that were saved last. Opening the session \
                 and saving it makes them again",
            ),
            Self::Moved { tick, saved, given } => write!(
                f,
                "nothing was saved, because tick {tick} was saved with the commit {:?} and ran \
                 on {:?} now, and no entry of the log explains it",
                crate::Hex(saved),
                crate::Hex(given)
            ),
            Self::Placed { node, first } => write!(
                f,
                "the row of occurrence {node} from tick {first} on is damaged. {REPAIR}"
            ),
            Self::Result(cause) => {
                let cause = crate::Hex(cause);
                write!(f, "the result of {cause:?} is damaged. {REPAIR}")
            }
            Self::Checkpoint(entry) => write!(
                f,
                "nothing was saved, because the checkpoint of entry {entry} is not found after \
                 it was written. The table of checkpoints is damaged"
            ),
            Self::File(said) => write!(
                f,
                "nothing was written, because the file is damaged beyond the saved results: \
                 {said}. Do not write to it any more, and go on from a backup. Without one, \
                 `Repository::recover` makes a new repository if only the order of rows, an \
                 index or the table of refutations is wrong"
            ),
            Self::Stopped => f.write_str("the caller stopped the call"),
            Self::Refuted => f.write_str(
                "nothing was saved, because another result was found to be wrong while the \
                 graphs were learned again, or because the row of a session is damaged and \
                 nobody can tell. Learn them again. If that is refused each time, go on in a \
                 new repository",
            ),
            Self::Suspect => f.write_str(
                "no session is saved into this file until its old results are dropped. After a \
                 result was found to be wrong, an older version wrote some that can be wrong \
                 too, and they can be the only copy. Copy the file and its packs. Then drop the \
                 results with `Sessions::forget_results` or `knotrail forget-results`. A program \
                 that is running can save after that. Graphs that were learned from them stay \
                 wrong, so then take the steps of \"If you do not trust the saved results\" in \
                 docs/compute.md",
            ),
            Self::Superseded => f.write_str(
                "the evolution was saved, but what was learned again does not count, because \
                 another result was found to be wrong meanwhile. Learn it again",
            ),
            Self::Unpublished(commit) => write!(
                f,
                "nothing was saved, because the session names the commit {:?}, which is not in \
                 the repository. Publish it there and save again",
                crate::Hex(commit)
            ),
            Self::Derived => write!(
                f,
                "results or their count are not those that were saved last. {REPAIR}"
            ),
        }
    }
}
impl error::Error for Failed {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Store(failure) => failure.source(),
            _ => None,
        }
    }
}
impl From<Unread> for Failed {
    fn from(unread: Unread) -> Self {
        Self::Unread(unread)
    }
}
impl<F: Into<Failure>> From<F> for Failed {
    fn from(failure: F) -> Self {
        match failure.into() {
            Failure::File(said) => Self::File(said),
            failure => Self::Store(failure),
        }
    }
}
/// Which rows belong to a session.
pub(in crate::compute) struct Known {
    pub id: i64,
    /// Digest of the first entry.
    begin: Pin,
}
/// What is known about a saved session without reading its log.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SessionRow {
    /// The version of the rules that its causes follow. If it is not
    /// [`CAUSE_VERSION`], no saved result of it will be found.
    pub causes: u64,
    /// The contract that holds now.
    pub contract: ExecutionContract,
    /// The [name of all methods](crate::compute::Methods::name) that its results were
    /// made under. Under another one no saved row of a result is used.
    pub methods: Option<Pin>,
    /// Number of entries, the beginning included.
    pub entries: u64,
    /// Digest of the last one.
    pub last: Pin,
    /// Number of ticks. There is one row for each.
    pub ticks: u64,
    /// At least the longest delay of any use at any tick.
    pub delay: u64,
    /// The branch it follows, if any.
    pub branch: Option<String>,
    /// The commit for the next tick.
    pub commit: Pin,
    /// How many receipts in its log found a difference in a checkpoint. If that
    /// changes for any session, no result from before is shared any more.
    pub refuted: u64,
    /// An [index](super::super::DeclaredIndex) to open with. It can be lost, and it
    /// can describe another commit. Then it is not used.
    pub index: Option<Pin>,
    /// Of the rows of all ticks.
    sum: Sum,
}
impl SessionRow {
    fn write(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u64(self.causes);
        w.blob(&self.contract.encode());
        w.byte(self.methods.is_some().into());
        self.methods.iter().for_each(|pin| w.raw(pin));
        w.u64(self.entries);
        w.raw(&self.last);
        w.u64(self.ticks);
        w.u64(self.delay);
        w.byte(self.branch.is_some().into());
        self.branch.iter().for_each(|b| w.blob(b.as_bytes()));
        w.raw(&self.commit);
        w.u64(self.refuted);
        w.byte(self.index.is_some().into());
        self.index.iter().for_each(|pin| w.raw(pin));
        self.sum.0.iter().for_each(|word| w.u64(*word));
        w.finish()
    }
    fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let row = Self {
            causes: r.u64()?,
            contract: ExecutionContract::decode(r.blob()?)?,
            methods: flag(&mut r)?.then(|| r.pin()).transpose()?,
            entries: r.u64()?,
            last: r.pin()?,
            ticks: r.u64()?,
            delay: r.u64()?,
            branch: match flag(&mut r)? {
                true => Some(String::from_utf8(r.blob()?.into()).map_err(|_| Error::Invalid)?),
                false => None,
            },
            commit: r.pin()?,
            refuted: r.u64()?,
            index: flag(&mut r)?.then(|| r.pin()).transpose()?,
            sum: Sum([r.u64()?, r.u64()?, r.u64()?, r.u64()?]),
        };
        r.finish()?;
        Ok(row)
    }
}
fn digest(name: &str, content: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN);
    let h = h.chain_update((name.len() as u64).to_le_bytes());
    let h = h.chain_update(name).chain_update(content);
    h.finalize().into()
}
/// Make the tables in a database that has none of them. A repository says from
/// then on that it has them.
pub fn create(tx: &Transaction<'_>) -> Result<(), Failed> {
    sealing(tx, || {
        tx.execute_batch(sql::SCHEMA)?;
        Ok(sessions::begin(tx)?)
    })
}
/// Compare the seal before a write and renew it afterwards, if there is one.
fn sealing<T>(
    tx: &Transaction<'_>,
    write: impl FnOnce() -> Result<T, Failed>,
) -> Result<T, Failed> {
    let is_sealed = sessions::is_sealed(tx)?;
    if is_sealed {
        seal::check(tx)?;
    }
    let out = write()?;
    if is_sealed {
        seal::renew(tx)?;
    }
    Ok(out)
}
/// Reads the whole list, since only that shows whether a row is missing or an older one.
fn find(tx: &Connection, name: &str) -> Result<Option<(i64, SessionRow)>, Failed> {
    let one = sessions::all(tx)?.into_iter().find(|one| one.name == name);
    one.map(|one| Ok((one.id, read_row(tx, &one)?))).transpose()
}
/// The number of a session if its row is as the last save through this repository left it.
/// Then nothing else of the list has to be read to save it again. **If the search fails, it
/// was not seen,** and whoever reads the whole list says what is wrong.
pub(in crate::compute) fn seen(tx: &Connection, seen: &Seen, name: &str) -> Option<i64> {
    let one = sessions::named(tx, name).ok().flatten();
    one.filter(|one| seen.has(one)).map(|one| one.id)
}
/// The same as [`find`] in a save. If its session was not seen, the whole list is read.
fn find_in(
    tx: &Connection,
    is_seen: bool,
    name: &str,
) -> Result<Option<(i64, SessionRow)>, Failed> {
    match is_seen {
        true => {
            let one = sessions::named(tx, name)?.ok_or(Failure::Damaged(Damage::Sessions))?;
            Ok(Some((one.id, read_row(tx, &one)?)))
        }
        false => find(tx, name),
    }
}
fn read_row(tx: &Connection, one: &Listed) -> Result<SessionRow, Failed> {
    if one.format != FORMAT {
        return Err(Failed::Format(one.format));
    }
    let content: Vec<u8> = tx.query_row(sql::CONTENT, [one.id], |r| r.get(0))?;
    let row = SessionRow::read(&content).ok();
    let row = row.filter(|_| digest(&one.name, &content) == one.digest);
    row.ok_or(Failed::Session)
}
/// Save what a session was told since its last save, and what follows for its
/// row and those of its ticks. For an evolution give [`super::super::Evolution::session`].
///
/// This reads the row of the session, its whole log and the rows of ticks that change. So
/// it refuses a log that is damaged, out of order or lacks an entry. If it meets a lost row
/// of a tick, it makes all of them again. It does not look for one that it does not need.
///
/// The branch is the one that the session follows, if any. Nothing is written
/// about it beyond its name.
///
/// Refused as [`Error::Stale`] if the saved log does not end where this session
/// was saved last, or if it was saved for another lineage, as
/// [`Failed::Contract`] if it was saved with another codec or other operations, and
/// as [`Error::Unsupported`] in a probe. It is refused as [`Failed::Moved`] if a saved
/// tick ran on another commit now and no new entry reaches it, and as [`Failed::Tick`]
/// or [`Failed::Ticks`] if the methods differ and a row that would tell is lost.
///
/// **After any refusal, roll the transaction back.** This works in yours, so it cannot
/// begin again by itself. After [`Failed::Derived`] call
/// [`forget_results`](super::super::Sessions::forget_results) and save again in a new
/// transaction. No answer changes.
///
/// Saved results of places that changed since are given up here. New ones are
/// only written by [`super::super::Sessions`].
pub fn save<O, C>(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
    codec: &C,
    session: &Session<O>,
    branch: Option<&str>,
) -> Result<Saved, Failed>
where
    O: Operations,
    C: Codec<Value = O::Value>,
{
    sealing(tx, || {
        guarded(tx, Start::Healthy, |gate| {
            let doubt = Doubt::of_save(gate.tx(), None)?;
            let mut ledger = Ledger::open(gate)?;
            let to = Some(branch);
            let mut put = put((gate, doubt), (lineage, name, false), codec, session, to)?;
            let lacks = derive(&mut ledger, &put, session, |ledger| {
                let changed = session.state().dirty.since(ledger.turn(put.known.id));
                // Nothing new gets a row here.
                Ok(changed.is_none_or(|changed| !changed.is_empty()))
            })?;
            let before = ledger.turn(put.known.id);
            let mut written = placed::vouch(&mut ledger, &put.known, session, lacks)?;
            ledger.close()?;
            written.is_listed = list(tx, &put.known, session, (before, written.turn))?;
            put.saved.with(written, put.verdict);
            put.keep_doubt(tx)?;
            put.confirm(tx, None)?;
            Ok(put.saved)
        })
    })
}
/// What the first part of a save did.
pub(in crate::compute) struct Put {
    pub saved: Saved,
    pub known: Known,
    /// Bytes of the entries and of the row of the session.
    pub bytes: u64,
    /// Entries that were added.
    pub entries: u64,
    /// What the session has to know once this is certain.
    pub verdict: Verdict,
    doubt: Option<doubt::Before>,
    trusted: Option<doubt::Trusted>,
    /// Where a corrected evolution comes from, if this process began it.
    source: Option<Arc<Source>>,
    /// Whether results of this session may be shared.
    pub is_shared: bool,
    /// The ticks that were new, each with its entry and the bytes of that.
    pub filed: Vec<(u64, Filed, usize)>,
    /// Whether every shared result goes, because one was found to be wrong now, or because
    /// there are none and this begins anew.
    drops_results: bool,
    /// The number and the digest of each.
    new: Vec<(u64, Pin)>,
    /// The last entry before this save.
    before: Option<Place>,
    /// Whether the whole log was read again.
    is_whole: Cell<bool>,
    name: String,
    /// See [`find_in`].
    is_seen: bool,
    row: SessionRow,
}
impl Put {
    /// Say in the table of doubt which refutations there are. This has to come after all
    /// that is written about results.
    pub fn keep_doubt(&mut self, tx: &Transaction<'_>) -> Result<(), Failed> {
        let trusted = self.trusted.take();
        let doubt = self.doubt.take();
        let source = self.source.as_deref().map(|s| (&self.known.begin, s));
        doubt.map_or(Ok(()), |doubt| doubt.keep(tx, trusted, source))
    }
    fn is_found(&self, tx: &Transaction<'_>) -> Result<(), Failed> {
        // Whoever opens searches by name too. No damage is known that only this finds.
        let found = find_in(tx, self.is_seen, &self.name)?;
        match found.is_some_and(|(id, row)| id == self.known.id && row == self.row) {
            true => Ok(()),
            false => Err(Failed::Session),
        }
    }
}
/// Write the truth. Then [`derive`] has to close every row that it puts in doubt. Without
/// a branch the session goes on following the one that its row names. Beside the name
/// stands whether [`seen`] knows it, and beside the gate the count of the shared results
/// that they are known to have.
pub(in crate::compute) fn put<O, C>(
    (gate, mut doubt): (&Gate<'_>, doubt::Before),
    (lineage, name, is_seen): (&Pin, &str, bool),
    codec: &C,
    session: &Session<O>,
    branch: Option<Option<&str>>,
) -> Result<Put, Failed>
where
    O: Operations,
    C: Codec<Value = O::Value>,
{
    let tx = gate.tx();
    let begin = Begin {
        lineage: *lineage,
        subject: session.subject(),
        name: name.into(),
        contract: ExecutionContract::of(session.operations(), codec),
    };
    let found = find_in(tx, is_seen, name)?;
    let before = doubt.refutations();
    let sound = session.state().sound;
    // One that took nothing from here yet has nothing to doubt.
    let completing = session.completing();
    // One that was made from a checkpoint of its log took results from there.
    let took = session.went_on_from() > 0 && completing.is_none() && before != Some(NOTHING);
    let is_questioned = sound.map_or(took, |sound| Some(sound) != before);
    if completing.is_some() && (is_questioned || before.is_none()) {
        return Err(Failed::Refuted);
    }
    let is_first = found.is_none();
    if let Some((_, row)) = found
        .as_ref()
        .filter(|(_, row)| row.contract != begin.contract)
    {
        return Err(Failed::Contract {
            saved: Box::new(row.contract),
            given: Box::new(begin.contract),
        });
    }
    let end = found.as_ref().map(|(_, row)| (row.entries, row.last));
    let before_new = end.and_then(|(entries, digest)| {
        let number = entries.checked_sub(1)?;
        Some(Place { number, digest })
    });
    let first = following(&begin, session, end)?;
    let state = session.state();
    let mut row = SessionRow {
        causes: CAUSE_VERSION,
        contract: begin.contract,
        methods: operation::named(session.operations()),
        entries: 1,
        last: first.digest(),
        ticks: session.ticks(),
        delay: state.delays.longest,
        branch: match branch {
            Some(branch) => branch.map(Into::into),
            None => found.as_ref().and_then(|(_, row)| row.branch.clone()),
        },
        commit: session.revision(),
        refuted: found.as_ref().map_or(0, |(_, row)| row.refuted),
        index: found.as_ref().and_then(|(_, row)| row.index),
        sum: Sum::default(),
    };
    let refuted_before = row.refuted;
    let ticks_before = found.as_ref().map(|(_, found)| Before {
        ticks: found.ticks,
        sum: found.sum,
        is_needed: begin.subject == Subject::Evolution && found.methods != row.methods,
    });
    let (mut written, mut new) = ((0, 0), vec![]);
    let mut write = |id, entry: &Entry| {
        written.0 += entry.as_bytes().len() as u64;
        written.1 += 1;
        new.push((entry.number(), entry.digest()));
        add(tx, id, entry)
    };
    let (id, sum, mut last) = match found {
        Some((id, found)) => {
            let last = entry(tx, id, &found, found.entries - 1)?;
            (id, found.sum, last)
        }
        None => {
            let columns = params![name, FORMAT, [0u8; 0], [0u8; 32]];
            seal::one_row(tx.execute(sql::ADD_SESSION, columns)?, Damage::Sessions)?;
            let id = tx.last_insert_rowid();
            sessions::changed(tx, None, id)?;
            write(id, &first)?;
            (id, Sum::default(), first.clone())
        }
    };
    let known = Known {
        id,
        begin: first.digest(),
    };
    let (mut changes, mut filed) = (Changes::default(), vec![]);
    for noted in state.notes.unsaved() {
        last = noted.sealed(&last, codec, &state.evidence);
        filed.extend(noted.observed().map(|tick| last.filed(tick)));
        write(id, &last)?;
        changes.note(&last)?;
        if last.is_refuting()? {
            row.refuted += 1;
            doubt.count(tx, id, known.begin, row.refuted)?;
        }
    }
    (row.entries, row.last) = (last.number() + 1, last.digest());

    let commit = |tick| session.revision_at(tick);
    let moves = state.notes.moves();
    let saved = state.notes.saved_ticks();
    // New ticks get their rows from their entries.
    let moved = moves.ticks.keys().copied().filter(|tick| *tick < saved);
    let changed = match moves.all {
        Some(_) => None,
        None => changes.put(tx, &known, sum, moved, commit)?,
    };
    row.sum = match changed {
        Some(sum) => sum,
        // A row is lost or from an earlier time, and with it which corrections
        // count there. The log knows.
        None => {
            let (_, all) = whole(tx, id, &row, &|| false)?;
            let before = ticks_before.unwrap_or_default();
            all.put_all(gate, &known, &changes, &before, commit)?
        }
    };
    let bytes = set(tx, id, name, &row)?;
    // What a session holds from before somebody else found a difference is not
    // shared. One that finds it here has given up everything.
    let is_refuting = row.refuted > refuted_before;
    let is_sound = is_refuting || !is_questioned;
    let recovered = match session.subject() {
        // It has nothing to learn again. All that it holds was computed since it gave up
        // what it held, or taken from others who had.
        Subject::Session => {
            // One that finds a wrong result itself gave up everything when it did.
            let now = doubt.refutations().filter(|now| *now != NOTHING);
            match now.filter(|_| !is_questioned) {
                None => None,
                Some(_) if session.recovered().is_some() => session.recovered(),
                Some(_) => {
                    // Nobody told one that was made anew, such as from its log, what was
                    // found before. So no checkpoint in its log counts, not even one that
                    // this save writes.
                    let since = match sound {
                        Some(_) => session.doubted_through(),
                        None => row.entries - 1,
                    };
                    Some((since, entry(tx, id, &row, since)?.digest()))
                }
            }
        }
        _ if completing.is_some() => Some((row.entries - 1, row.last)),
        _ if session.is_doubtful() || is_refuting || is_questioned || before.is_none() => None,
        // It was told of every refutation before its first tick, and of no other since.
        _ if is_first => (session.begun() == before).then_some((0, first.digest())),
        _ => session.recovered(),
    };
    let trusted = recovered.map(|at| doubt::Trusted {
        id,
        begin: known.begin,
        at,
        last: (row.entries - 1, row.last),
        old: completing,
    });
    // This decides from what the save itself found, since the session hears of it only when all
    // is written. The next evolution would learn from what is shared until then.
    let now = doubt.refutations();
    let is_trusted = match session.subject() {
        Subject::Session => now.is_some(),
        _ => now == Some(NOTHING) || recovered.is_some(),
    };
    Ok(Put {
        saved: state.notes.saved((first.digest(), &last), row.ticks),
        known,
        bytes: written.0 + bytes,
        entries: written.1,
        verdict: Verdict {
            refuted: doubt.refutations(),
            is_sound,
            is_questioned,
            had_others: false,
            recovered,
        },
        drops_results: is_refuting || !doubt.is_vouched(),
        doubt: Some(doubt),
        trusted,
        source: session.source().cloned(),
        is_shared: is_sound && is_trusted,
        filed,
        new,
        before: before_new,
        is_whole: Cell::new(false),
        name: name.into(),
        is_seen,
        row,
    })
}
/// Returns how many bytes that is.
fn set(tx: &Transaction<'_>, id: i64, name: &str, row: &SessionRow) -> Result<u64, Failed> {
    let content = row.write();
    let digest = digest(name, &content);
    let before = sessions::one(tx, id)?;
    let written = tx.execute(sql::SET_SESSION, params![id, content, digest])?;
    seal::one_row(written, Damage::Sessions)?;
    sessions::changed(tx, Some(before), id)?;
    Ok(content.len() as u64)
}
/// Let a session open with this index from now on.
pub(in crate::compute) fn set_index(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
    index: Pin,
) -> Result<(), Failed> {
    let (known, mut row) = known(tx, lineage, name)?.ok_or(Error::Missing)?;
    row.index = Some(index);
    set(tx, known.id, name, &row).map(|_| ())
}
/// The indexes that sessions open with. One in a damaged row is lost.
pub(crate) fn indexes(db: &Connection) -> Result<Vec<Pin>, Failure> {
    if !sessions::are_kept(db)? {
        return Ok(vec![]);
    }
    let mut statement = db.prepare(sql::ALL_SESSIONS)?;
    let contents = statement.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
    let contents = contents.collect::<rusqlite::Result<Vec<_>>>()?;
    let rows = contents.iter().filter_map(|c| SessionRow::read(c).ok());
    Ok(rows.filter_map(|row| row.index).collect())
}
fn add(tx: &Transaction<'_>, id: i64, entry: &Entry) -> Result<(), Failed> {
    let number = entry.number() as i64;
    let columns = params![id, number, entry.as_bytes(), entry.digest()];
    tx.prepare_cached(sql::ADD_ENTRY)?.execute(columns)?;
    Ok(())
}
/// One entry, checked with the digest of the one before it.
fn entry(tx: &Connection, id: i64, row: &SessionRow, number: u64) -> Result<Entry, Failed> {
    let find = |number: u64| -> Result<(Vec<u8>, Pin), Failed> {
        let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        let found = tx
            .prepare_cached(sql::ENTRY)?
            .query_row(params![id, number as i64], columns);
        let missing = Unread::Damaged { entry: number };
        Ok(found.optional()?.ok_or(missing)?)
    };
    let (bytes, digest) = find(number)?;
    let before = number.checked_sub(1).map(find).transpose()?;
    let before = before.map_or([0; 32], |(_, digest)| digest);
    let entry = Entry::read_behind(&before, number, bytes, digest)?;
    match number + 1 == row.entries && digest != row.last {
        true => Err(Unread::Damaged { entry: number }.into()),
        false => Ok(entry),
    }
}
/// What an entry observed at this tick, for a session that runs and gave it up, and how
/// many bytes the entry has.
///
/// The session knows the digest of the entry. An entry that is lost, changed or of another
/// session is damaged for it, and so is one behind an entry whose digest changed, since
/// that takes part in its own. One that cannot be read now is unread. None of this says
/// that nothing was observed.
pub(in crate::compute) fn observed<C: Codec>(
    db: &Connection,
    session: i64,
    tick: u64,
    filed: &Filed,
    codec: &C,
) -> Result<(Tick<C::Value>, usize), Error> {
    let find = |number: u64| -> Result<(Vec<u8>, Pin), Error> {
        let mut one = db.prepare_cached(sql::ENTRY).map_err(|_| Error::Unread)?;
        let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        let found = one.query_row(params![session, number as i64], columns);
        let found = found.optional().map_err(|_| Error::Unread)?;
        found.ok_or(Error::Damaged)
    };
    let before = filed.number.checked_sub(1).ok_or(Error::Damaged)?;
    let (_, before) = find(before)?;
    let (bytes, _) = find(filed.number)?;
    let entry = Entry::read_behind(&before, filed.number, bytes, filed.digest);
    let entry = entry.map_err(|_| Error::Damaged)?;
    let fact = entry.fact().map_err(|_| Error::Damaged)?;
    let Fact::Observe { tick: is, values } = fact else {
        return Err(Error::Damaged);
    };
    if is != tick {
        return Err(Error::Damaged);
    }
    let decoded = values
        .into_iter()
        .map(|(id, value)| Some((id, codec.decode(value)?)));
    let values: Option<Tick<C::Value>> = decoded.collect();
    Ok((values.ok_or(Error::Damaged)?, entry.as_bytes().len()))
}
/// Every entry up to the last one that the row names, and what they change.
fn whole(
    tx: &Connection,
    id: i64,
    row: &SessionRow,
    stop: Stop<'_>,
) -> Result<(Log, Changes), Failed> {
    let mut entries = vec![];
    walk(tx, id, row, None, None, stop, |entry| entries.push(entry))?;
    let log = Log::of_whole(entries)?;
    let mut changes = Changes::default();
    log.entries().iter().try_for_each(|e| changes.note(e))?;
    Ok((log, changes))
}
/// The row of a session and whose it is, or None if there is no session of that
/// name. This reads the first entry and the last two, however many there are.
fn known(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
) -> Result<Option<(Known, SessionRow)>, Failed> {
    let found = find(tx, name)?;
    found
        .map(|row| known_as(tx, lineage, name, row))
        .transpose()
}
fn known_as(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
    (id, row): (i64, SessionRow),
) -> Result<(Known, SessionRow), Failed> {
    let first = entry(tx, id, &row, 0)?;
    let Fact::Begin(begin) = first.fact()? else {
        return Err(Unread::Damaged { entry: 0 }.into());
    };
    if begin.lineage != *lineage {
        return Err(Failed::Lineage(begin.lineage));
    }
    if begin.name != name {
        return Err(Unread::Damaged { entry: 0 }.into());
    }
    let last = entry(tx, id, &row, row.entries.saturating_sub(1))?;
    if last.commit() != row.commit {
        return Err(Failed::Session);
    }
    let begin = first.digest();
    Ok((Known { id, begin }, row))
}
/// What there is to know about a saved session without reading its whole log.
/// None if there is no session of that name.
pub fn look(tx: &Transaction<'_>, lineage: &Pin, name: &str) -> Result<Option<SessionRow>, Failed> {
    Ok(known(tx, lineage, name)?.map(|(_, row)| row))
}
/// The whole log of a session with its checkpoints, or None if there is no
/// session of that name.
///
/// A checkpoint that is lost or damaged is left out, since a session can go on
/// from an earlier one. [`Log::serving`] says which are missing. What is made from
/// this log is compared with the commits in the rows of ticks, if all of them are there and are those of the last save. If
/// not, nothing is compared: rows that are derived never refuse a session.
pub fn load(tx: &Transaction<'_>, lineage: &Pin, name: &str) -> Result<Option<Log>, Failed> {
    let Some((known, row)) = known(tx, lineage, name)? else {
        return Ok(None);
    };
    let commits = match commits(tx, &known, &row, &|| false) {
        // Rows that are derived never refuse a session.
        Err(Failed::Tick(_) | Failed::Ticks) => vec![],
        commits => commits?,
    };
    let mut log = whole(tx, known.id, &row, &|| false)?.0;
    log.ran = (0..).zip(commits).collect();
    attach_all(tx, &known, &mut log)?;
    judge(tx, known.id, &mut log)?;
    Ok(Some(log))
}
/// Find out which refutations there are, and which checkpoints of a log count in spite of
/// them. Returns what [`doubt::recovered`] does.
fn judge(tx: &Connection, id: i64, log: &mut Log) -> Result<Judged, Failed> {
    let refuted = doubt::refutations(tx)?;
    if refuted == Some(NOTHING) {
        return Ok((refuted, None));
    }
    let found = refuted.map(|now| doubt::recovered(tx, id, log, now));
    let found = found.transpose()?.flatten();
    log.doubted = found.map_or(u64::MAX, |((entry, _), _)| entry);
    Ok((refuted, found))
}
type Judged = (Option<Refutations>, Option<((u64, Pin), bool)>);
/// All that opening a session reads.
pub(in crate::compute) struct Opened<V> {
    pub known: Known,
    pub row: SessionRow,
    pub outline: Outline,
    /// The first tick of each run and the commit that the rows of these ticks name. Refused if a row of a tick is damaged or missing, or
    /// if together they are not those that were saved last.
    pub commits: Result<Commits, Failed>,
    pub rows: Rows<V>,
    /// The [epoch](crate::compute::memo::Lent::taken) of the shared results.
    pub epoch: Option<i64>,
    /// What the last save wrote down about places without a row.
    pub owing: Owing,
    /// See [`Refutations`]. None if that is not known.
    pub refuted: Option<Refutations>,
    /// The entry with which an evolution had learned everything after the last of
    /// them, and its digest. None if nothing says so.
    pub recovered: Option<(u64, Pin)>,
}
impl<V> Opened<V> {
    /// Whether the graphs that it learned can come from a wrong result.
    pub fn is_doubtful(&self) -> bool {
        let is_evolution = self.outline.log.begin.subject == Subject::Evolution;
        is_evolution && self.refuted != Some(NOTHING) && self.recovered.is_none()
    }
}
/// Whether to stop. Asked before anything is read and again before every row.
pub(in crate::compute) type Stop<'s> = &'s dyn Fn() -> bool;
fn go_on(stop: Stop<'_>) -> Result<(), Failed> {
    match stop() {
        true => Err(Failed::Stopped),
        false => Ok(()),
    }
}
/// How a session is opened.
pub(in crate::compute) struct Opening<'a, C: Codec> {
    pub codec: &'a C,
    pub contract: &'a ExecutionContract,
    pub methods: Option<Pin>,
    /// How many of the last ticks are held.
    pub held_ticks: u64,
    /// The evidence of the session with this number, with nothing in it yet.
    pub evidence: &'a dyn Fn(i64) -> Evidence<C::Value>,
    pub stop: Stop<'a>,
}
/// What a log supplied, or why it cannot be used. This is refused only after whatever
/// else there is to refuse.
pub(in crate::compute) type Found<V> = (Opened<V>, Result<Evidence<V>, Unsupplied>);
/// Read a session, or None if there is none of that name. No value is decoded under
/// another contract, and no row of a result is used then.
///
/// Of the results only those are read that hold in the last ticks that are held, or in as
/// many as a use can read back if that is more. The log is read one entry at a time, and
/// what there is no room for is let go at once.
pub(in crate::compute) fn open<C: Codec>(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
    how: &Opening<'_, C>,
) -> Result<Option<Found<C::Value>>, Failed> {
    let (codec, stop) = (how.codec, how.stop);
    go_on(stop)?;
    let Some((known, row)) = known(tx, lineage, name)? else {
        return Ok(None);
    };
    let mut runs: Commits = vec![];
    let read = each_commit(tx, &known, &row, stop, |tick, commit| {
        if runs.last().map(|(_, pin)| *pin) != Some(commit) {
            let length = runs.len() + 1;
            make_room(&mut runs, length);
            runs.push((tick, commit));
        }
    });
    let commits = match read {
        Err(lost @ (Failed::Tick(_) | Failed::Ticks)) => Err(lost),
        Err(failed) if whole::is_malformed(&failed) => Err(Failed::Ticks),
        read => read.map(|()| Ok(runs))?,
    };
    // A result of another method can still be found by its cause, which names the
    // method. Where it held says nothing any more, and neither does a row above
    // it. Results of other rules for causes would never be found again.
    let is_ours =
        row.contract == *how.contract && row.methods == how.methods && row.causes == CAUSE_VERSION;
    let mut owing = Owing::Unknown;
    let mut rows = match is_ours {
        true => {
            let held = how.held_ticks.max(row.delay.saturating_add(1));
            let from = row.ticks.saturating_sub(held);
            owing = owed::found(tx, &known, &row)?.1;
            let read = match placed::read(tx, &known, codec, from, &owing, stop) {
                Ok(None) => {
                    owing = Owing::Unknown;
                    placed::read(tx, &known, codec, from, &owing, stop)
                }
                read => read,
            };
            match read {
                // Then nothing is known of what holds. The log is read by itself.
                Err(failed) if whole::is_malformed(&failed) => {
                    owing = Owing::Unknown;
                    Rows::default()
                }
                read => read?.unwrap_or_default(),
            }
        }
        false => Rows::default(),
    };
    let marked = doubt::marked(tx, &known.begin)?;
    let evidence = (how.evidence)(known.id);
    let mut outlining = Outlining::new(codec, how.contract, evidence, marked);
    walk(tx, known.id, &row, None, None, stop, |entry| {
        outlining.take(entry)
    })?;
    let (mut outline, evidence) = outlining.finish()?;
    outline_all(tx, &known, &mut outline.log)?;
    let (refuted, found) = judge(tx, known.id, &mut outline.log)?;
    let recovered = found.map(|(at, _)| at);
    // Somebody who knows nothing of a refutation may have written them.
    let are_its_own = refuted == Some(NOTHING) || found.is_some_and(|(_, own)| own);
    // v0.9.0 puts a result in the place of another one of the same cause, and the rows of
    // every session that shares it stay as they are. And if the count of the results is
    // lost, nobody says of any of them that it was computed.
    let is_vouched = refuted.map_or(Ok(false), |now| doubt::is_vouched_here(tx, now, None))?;
    if !are_its_own || !is_vouched {
        // One that never stopped gave up everything then, and pays for all of it again.
        (rows, owing) = (Rows::default(), Owing::Unknown);
    }
    if let Some(written) = &mut rows.written {
        written.is_listed = matches!(owing, Owing::Listed(_));
    }
    let opened = Opened {
        known,
        outline,
        refuted,
        recovered,
        commits,
        rows,
        epoch: ledger::epoch_of(tx)?,
        owing,
        row,
    };
    Ok(Some((opened, evidence)))
}
/// Make the table of refutations again from the logs, in a copy that was made without it
/// from this damaged file.
pub(crate) fn doubt_again(tx: &Transaction<'_>, damaged: &Connection) -> Result<(), Failure> {
    doubt::again(tx, damaged).map_err(failure)
}
/// Say that nothing is known of the places without a row, in a copy whose results were left
/// out.
pub(crate) fn unlist(tx: &Transaction<'_>) -> Result<(), Failure> {
    owed::unlist(tx).map_err(failure)
}
fn failure(failed: Failed) -> Failure {
    match failed {
        Failed::Store(failure) => failure,
        _ => Failure::Damaged(Damage::Sessions),
    }
}
/// Every commit that some session cannot do without: where it began, what it was
/// told to follow, and what its ticks ran on.
///
/// The log says all of it for a session. What the ticks of an evolution ran on is
/// only in their rows, so all of these have to be those that were saved last.
/// Whatever cannot be trusted is refused as [`Failure::Unnamed`].
pub(crate) fn named(db: &Connection) -> Result<Vec<Pin>, Failure> {
    if !sessions::are_kept(db)? {
        return Ok(vec![]);
    }
    let mut named = BTreeSet::new();
    for Listed { name, .. } in sessions::all(db)? {
        match named_by(db, &name) {
            Ok(pins) => named.extend(pins),
            Err(Failed::Store(failure)) => return Err(failure),
            Err(why) => {
                return Err(Failure::Unnamed {
                    session: name,
                    why: why.into(),
                })
            }
        }
    }
    Ok(named.into_iter().collect())
}
fn named_by(db: &Connection, name: &str) -> Result<Vec<Pin>, Failed> {
    let (id, row) = find(db, name)?.ok_or(Failed::Session)?;
    let (log, _) = whole(db, id, &row, &|| false)?;
    let mut named = named_in(&log)?;
    if log.begin().subject == Subject::Evolution {
        let begin = log.entries()[0].digest();
        named.extend(commits(db, &Known { id, begin }, &row, &|| false)?);
    }
    Ok(named)
}
/// The commits that a log says are needed. What the ticks of an evolution ran on it does
/// not say.
fn named_in(log: &Log) -> Result<Vec<Pin>, Failed> {
    // What an evolution had learned after an earlier entry can be learned otherwise
    // since. Then nobody needs that, and it can be gone.
    let is_evolution = log.begin().subject == Subject::Evolution;
    let mut named = match is_evolution {
        true => vec![],
        false => log.followed(),
    };
    for entry in log.entries() {
        match entry.fact()? {
            Fact::Begin(_) | Fact::Revise { .. } => named.push(entry.commit()),
            Fact::Rebase { base } => named.push(base),
            _ => {}
        }
    }
    named.push(log.last().commit());
    Ok(named)
}
/// The commit of each tick. Refused unless the rows are all there and those that
/// were saved last.
fn commits(
    db: &Connection,
    known: &Known,
    row: &SessionRow,
    stop: Stop<'_>,
) -> Result<Vec<Pin>, Failed> {
    let mut commits = vec![];
    each_commit(db, known, row, stop, |_, commit| commits.push(commit))?;
    Ok(commits)
}
/// The same, handed on one by one. **They count only if this does not fail.**
fn each_commit(
    db: &Connection,
    known: &Known,
    row: &SessionRow,
    stop: Stop<'_>,
    mut visit: impl FnMut(u64, Pin),
) -> Result<(), Failed> {
    let mut sum = Sum::default();
    for number in 0..row.ticks {
        go_on(stop)?;
        let (tick, digest) = ticks::find(db, known, number)?.ok_or(Failed::Tick(number))?;
        sum.add(&digest);
        visit(number, tick.commit);
    }
    match sum == row.sum {
        true => Ok(()),
        false => Err(Failed::Ticks),
    }
}
/// The row of one tick. None if there is no such session or tick. One that is whole
/// and from an earlier save is not noticed here, but by [`audit`]. A row that
/// is missing or damaged is refused as [`Failed::Tick`], and the next save of a
/// session that was made again from the log writes it anew.
pub fn tick(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
    tick: u64,
) -> Result<Option<TickRow>, Failed> {
    let found = known(tx, lineage, name)?;
    let Some((known, _)) = found.filter(|(_, row)| tick < row.ticks) else {
        return Ok(None);
    };
    let row = ticks::find(tx, &known, tick)?;
    Ok(Some(row.ok_or(Failed::Tick(tick))?.0))
}
/// Compare the rows of all ticks with the log, and with what the row of the
/// session says of them together. Then compare every saved result with its digest
/// and with what was counted. This reads all of both and runs nothing, so it
/// cannot tell whether an evolution learned the commit that a row names.
///
/// Returns which checkpoints serve. One that counts and whose row is lost is no
/// error, since a session can be made without it, but that can cost the whole past:
/// look at [`Serving::lost`] and [`Serving::stranded`].
pub fn audit(tx: &Transaction<'_>, lineage: &Pin, name: &str) -> Result<Serving, Failed> {
    let Some((known, row)) = known(tx, lineage, name)? else {
        return Ok(Serving::default());
    };
    let (mut log, _) = check::evidence(tx, &known, &row)?;
    placed::audit(tx, &known, &row.contract.codec)?;
    attach_all(tx, &known, &mut log)?;
    judge(tx, known.id, &mut log)?;
    Ok(Serving {
        charges_unknown: owed::is_unknown(tx, &known, &row)?,
        ..log.serving(row.methods)?
    })
}
