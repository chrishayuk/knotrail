//! Which results were found to be wrong, kept beside the logs that say so.
//!
//! The logs are the truth, and nothing takes an entry out of one: learning again adds to it.
//! This table is optional: without it, or if a row is damaged, all of it is found again from
//! them. If SQLite cannot read one of its pages, whoever only reads asks the logs, and every
//! save is refused, as for a damaged page of any table. Whatever deletes a whole session one
//! day has to write the list first, since its log is what says it. See `docs/doubted-learning.md`, points E and T.
use super::{
    digest,
    ledger::{are_established, epoch_of, RESULTS},
    origin::{self, Source},
    sql,
    whole::{self, is_malformed},
    Entry, Failed, Log, SessionRow,
};
use crate::{
    compute::log::{Fact, Kind, Subject},
    database::has_table,
    ordered2::{
        seal,
        seen::Established,
        sessions,
        wire::{Reader, Writer},
        Damage, Failure,
    },
    Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) const TABLE: &str = "knotrail_doubt";
const DOMAIN: &[u8] = b"knotrail.doubt.3";
const REFUTED: &[u8] = b"knotrail.refuted.3";
/// The owner of the row of the repository. A session has the digest of its first entry.
const REPOSITORY: &[u8] = &[];

/// A digest over every refutation that is known, or [`NOTHING`].
pub(in crate::compute) type Refutations = Pin;
/// Nobody found a result to be wrong.
pub(in crate::compute) const NOTHING: Refutations = [0; 32];

/// The last entry of a log that says that a checkpoint was wrong. Its digest covers every one
/// before it. Two copies of a file can go on apart and have as many, for other reasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Refuted {
    /// How many there are up to this one.
    pub count: u64,
    /// The number of the entry.
    pub at: u64,
}
/// Those that are known, by the digest of the first entry of the log and their own. **A log
/// has one of its own here. Any other one with the same beginning is not in that log,** for
/// example because the log is from an older copy. It stays, since nobody can say what rests
/// on it, and beside it the one of the log is noticed as well.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct List(BTreeMap<(Pin, Pin), Refuted>);
impl List {
    /// This log has so many refutations now. False if the last one cannot be found.
    fn note(
        &mut self,
        tx: &Connection,
        session: i64,
        begin: Pin,
        count: u64,
    ) -> Result<bool, Failed> {
        let mut own = vec![];
        for (key, known) in self.0.range((begin, [0; 32])..=(begin, [0xff; 32])) {
            if digest_at(tx, session, known.at)? == Some(key.1) {
                own.push((*key, known.count));
            }
        }
        // Nothing takes an entry out of a log. So with as many it is still the last one.
        if matches!(own[..], [(_, known)] if known == count) {
            return Ok(true);
        }
        let Some((at, last)) = last_refuting(tx, session)? else {
            return Ok(false);
        };
        own.iter().for_each(|(key, _)| _ = self.0.remove(key));
        self.0.insert((begin, last), Refuted { count, at });
        Ok(true)
    }
    pub fn digest(&self) -> Refutations {
        if self.0.is_empty() {
            return NOTHING;
        }
        let mut h = Sha256::new_with_prefix(REFUTED);
        for ((begin, last), refuted) in &self.0 {
            h.update(begin);
            h.update(refuted.count.to_le_bytes());
            h.update(refuted.at.to_le_bytes());
            h.update(last);
        }
        h.finalize().into()
    }
}
/// The row of the repository.
pub(super) struct Kept {
    /// See [`seal::pin_of`]. The list was right when the sessions were these.
    sessions: Pin,
    /// What the row of the results in `knotrail_derived` said then.
    pub results: Option<Pin>,
    list: List,
}
impl Kept {
    fn write(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(&self.sessions);
        w.byte(self.results.is_some().into());
        self.results.iter().for_each(|pin| w.raw(pin));
        for ((begin, last), refuted) in &self.list.0 {
            w.raw(begin);
            w.u64(refuted.count);
            w.u64(refuted.at);
            w.raw(last);
        }
        w.finish()
    }
    fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let sessions = r.pin()?;
        let results = match r.byte()? {
            0 => None,
            1 => Some(r.pin()?),
            _ => return Err(Error::Invalid),
        };
        let mut list = List::default();
        while !r.is_empty() {
            let begin = r.pin()?;
            let (count, at) = (r.u64()?, r.u64()?);
            list.0.insert((begin, r.pin()?), Refuted { count, at });
        }
        Ok(Self {
            sessions,
            results,
            list,
        })
    }
}
fn seal_of(owner: &[u8], content: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN);
    let h = h.chain_update((owner.len() as u64).to_le_bytes());
    h.chain_update(owner)
        .chain_update(content)
        .finalize()
        .into()
}
/// The row of the repository. None if it is not there or damaged, which says nothing.
pub(super) fn kept(tx: &Connection) -> Result<Option<Kept>, Failed> {
    Ok(row_of(tx, REPOSITORY)?.and_then(|content| Kept::read(&content).ok()))
}
/// What the sessions add up to. None in a database that is no repository. There nothing
/// says whether the sessions are still those of the row, so the logs are always asked.
fn sessions_now(tx: &Connection) -> Result<Option<Pin>, Failed> {
    Ok(match sessions::is_sealed(tx)? {
        true => Some(seal::pin_of(tx, Damage::Sessions)?),
        false => None,
    })
}
/// Take in what the rows and the logs of all sessions say. None if a row is damaged, or the
/// beginning or the last refutation of a log that has one cannot be found.
fn with_logs(tx: &Connection, mut list: List) -> Result<Option<List>, Failed> {
    let mut statement = tx.prepare_cached(sql::SESSIONS_WITH_BEGIN)?;
    let mut rows = statement.query([])?;
    while let Some(r) = rows.next()? {
        let Some(row) = read_session(r)? else {
            return Ok(None);
        };
        if row.refuted > 0 {
            let Some(begin) = r.get::<_, Option<Pin>>(3)? else {
                return Ok(None);
            };
            if !list.note(tx, r.get(4)?, begin, row.refuted)? {
                return Ok(None);
            }
        }
    }
    Ok(Some(list))
}
/// The digest of the entry with this number, if the log has one.
fn digest_at(tx: &Connection, session: i64, number: u64) -> Result<Option<Pin>, Failed> {
    let mut find = tx.prepare_cached(sql::DIGEST_AT)?;
    let found = find.query_row(params![session, number as i64], |r| r.get(0));
    Ok(found.optional()?)
}
/// The last entry of a log that says that a checkpoint was wrong, and its digest. None if
/// there is none, or one of its receipts that is read on the way is damaged.
fn last_refuting(tx: &Connection, session: i64) -> Result<Option<Marked>, Failed> {
    let mut find = tx.prepare_cached(sql::RECEIPTS_BACKWARDS)?;
    let mut rows = find.query(params![session, [Kind::Verified as u8]])?;
    while let Some(r) = rows.next()? {
        let Some(before) = r.get::<_, Option<Pin>>(3)? else {
            return Ok(None);
        };
        let number = r.get::<_, i64>(0)? as u64;
        let read = Entry::read_behind(&before, number, r.get(1)?, r.get(2)?);
        match read.and_then(|entry| Ok((entry.is_refuting()?, entry.digest()))) {
            Ok((true, digest)) => return Ok(Some((number, digest))),
            Ok((false, _)) => (),
            Err(_) => return Ok(None),
        }
    }
    Ok(None)
}
/// All refutations that are known. None if that cannot be found out, **which never means
/// that there is none.** This reads one row if no session was written since that was.
pub(super) fn list(tx: &Connection) -> Result<Option<List>, Failed> {
    let kept = kept(tx)?;
    let now = sessions_now(tx)?;
    match kept {
        Some(kept) if Some(kept.sessions) == now => Ok(Some(kept.list)),
        Some(kept) => with_logs(tx, kept.list),
        // The row of a session is only written after a refutation, so there was one.
        None => {
            let list = with_logs(tx, List::default())?;
            let is_contradicted = list.as_ref().is_some_and(|list| list.0.is_empty());
            match is_contradicted && names_one(tx)? {
                true => Ok(None),
                false => Ok(list),
            }
        }
    }
}
/// Whether a row of any session is there, damaged or not. One that is whole and holds only
/// where a session comes from tells of no refutation: it is written without one too, such as
/// in a copy from before it.
fn names_one(tx: &Connection) -> Result<bool, Failed> {
    if !has_table(tx, TABLE)? {
        return Ok(false);
    }
    let mut find = tx.prepare_cached(sql::DOUBTS_OF_SESSIONS)?;
    let mut rows = find.query([])?;
    while let Some(r) = rows.next()? {
        let owner: Vec<u8> = match r.get(0) {
            // It is there, whatever it is.
            Err(rusqlite::Error::InvalidColumnType(..)) => return Ok(true),
            owner => owner?,
        };
        let content = row_of(tx, &owner)?;
        let vouched = content.map(|content| Recovery::read(&mut Reader::new(&content)));
        if !matches!(vouched, Some(Ok(None))) {
            return Ok(true);
        }
    }
    Ok(false)
}
/// See [`Refutations`]. None if that is not known. For whoever only reads: if a page of
/// the table cannot be read, the logs say it.
pub(in crate::compute) fn refutations(tx: &Connection) -> Result<Option<Refutations>, Failed> {
    let list = match if_readable(list(tx))? {
        Some(list) => list,
        None => with_logs(tx, List::default())?,
    };
    Ok(list.map(|list| list.digest()))
}
/// The same for whoever cannot go on without it. **A row of a session that cannot be read is
/// damage, and says nothing about a refutation.** Otherwise the file has lost which there are.
pub(in crate::compute) fn refutations_or_why(tx: &Connection) -> Result<Refutations, Failed> {
    if let Some(refuted) = refutations(tx)? {
        return Ok(refuted);
    }
    sessions::all(tx)?;
    let mut statement = tx.prepare_cached(sql::SESSIONS_WITH_BEGIN)?;
    let mut rows = statement.query([])?;
    while let Some(r) = rows.next()? {
        if read_session(r)?.is_none() {
            return Err(Failure::Damaged(Damage::Sessions).into());
        }
    }
    Err(Failed::Refuted)
}
/// The row of a session that [`sql::SESSIONS_WITH_BEGIN`] gives. None if it is damaged.
fn read_session(r: &rusqlite::Row<'_>) -> Result<Option<SessionRow>, Failed> {
    let (content, name, is): (Vec<u8>, String, Pin) = (r.get(0)?, r.get(1)?, r.get(2)?);
    let row = SessionRow::read(&content).ok();
    Ok(row.filter(|_| digest(&name, &content) == is))
}
/// The number of an entry, and its digest.
type Marked = (u64, Pin);
/// In place of the number of an entry: nothing vouches for the session. No entry has it, and
/// no refutations are named with it that could ever be those of now.
const NEVER: u64 = u64::MAX;
/// What says that a session holds nothing from before the last refutation.
pub(super) struct Recovery {
    /// The entry with which an evolution had learned everything again, or the last one
    /// when another session had given up what it held, and its digest.
    pub at: (u64, Pin),
    /// The last entry that this speaks for.
    pub last: (u64, Pin),
    pub refuted: Refutations,
    /// What the row of the session in `knotrail_derived` said.
    derived: Option<Pin>,
    /// The commit that it followed before that, if there was one.
    old: Option<Pin>,
}
impl Recovery {
    fn write(&self) -> Vec<u8> {
        let mut w = Writer::new();
        for (number, digest) in [self.at, self.last] {
            w.u64(number);
            w.raw(&digest);
        }
        w.raw(&self.refuted);
        for pin in [self.derived, self.old] {
            w.byte(pin.is_some().into());
            pin.iter().for_each(|pin| w.raw(pin));
        }
        w.finish()
    }
    /// This part of a row if nothing vouches for the session.
    pub fn none() -> Vec<u8> {
        NEVER.to_le_bytes().into()
    }
    /// None if the row says that nothing does. What follows is the [origin].
    pub fn read(r: &mut Reader<'_>) -> Result<Option<Self>, Error> {
        let number = r.u64()?;
        if number == NEVER {
            return Ok(None);
        }
        Ok(Some(Self {
            at: (number, r.pin()?),
            last: (r.u64()?, r.pin()?),
            refuted: r.pin()?,
            derived: optional(r)?,
            old: optional(r)?,
        }))
    }
    fn of(content: &[u8]) -> Option<Self> {
        Self::read(&mut Reader::new(content)).ok().flatten()
    }
}
fn optional(r: &mut Reader<'_>) -> Result<Option<Pin>, Error> {
    match r.byte()? {
        0 => Ok(None),
        1 => r.pin().map(Some),
        _ => Err(Error::Invalid),
    }
}
/// The row of the session whose log begins with this entry. None if it is not there or
/// cannot be read, which says nothing.
pub(super) fn saved(tx: &Connection, begin: &Pin) -> Result<Option<Recovery>, Failed> {
    let found = if_readable(row_of(tx, begin))?.flatten();
    Ok(found.and_then(|content| Recovery::of(&content)))
}
/// The entry with which the session of this log recovered, if its row fits all that is
/// there now, and whether its results are still those that were saved with it. **None
/// means that it has to learn again, or to give up what is saved,** whatever the reason.
pub(super) fn recovered(
    tx: &Connection,
    id: i64,
    log: &Log,
    refuted: Refutations,
) -> Result<Option<(Marked, bool)>, Failed> {
    let begin = log.entries()[0].digest();
    let found = saved(tx, &begin)?;
    let last = (log.last().number(), log.last().digest());
    let Some(row) = found.filter(|row| row.last == last && row.refuted == refuted) else {
        return Ok(None);
    };
    // Not by its index, since an outline leaves entries out.
    let entries = log.entries();
    let entry = entries.binary_search_by_key(&row.at.0, Entry::number);
    let entry = entry.ok().map(|at| &entries[at]);
    let is_one = |entry: &&Entry| {
        let has_begun = matches!(entry.kind(), Kind::Rebase | Kind::Begin);
        entry.digest() == row.at.1 && (has_begun || log.begin().subject == Subject::Session)
    };
    Ok(match entry.filter(is_one) {
        Some(_) => Some((row.at, derived_digest(tx, id)? == row.derived)),
        None => None,
    })
}
/// Whether the recovery of a session names this count of its rows and this end of its log, and
/// the shared results are still those of the refutations that it knows. Asked before anything
/// is written about either.
pub(super) fn speaks_for(
    tx: &Connection,
    id: i64,
    last: Pin,
    derived: Pin,
) -> Result<bool, Failed> {
    let begin = digest_at(tx, id, 0)?;
    let found = begin.map(|begin| saved(tx, &begin)).transpose()?.flatten();
    let is_named = |row: &Recovery| row.last.1 == last && row.derived == Some(derived);
    match found.filter(is_named) {
        // The count can be made up here, for one whose log is damaged.
        Some(row) => Ok(derived_digest(tx, id)? == Some(derived) && is_vouched(tx, row.refuted)?),
        None => Ok(false),
    }
}
/// Some rows of a session were dropped for want of room, and are counted. Only after
/// [`speaks_for`] was true in this transaction: **nothing becomes trusted here, it only stays
/// so.** The rest of the row is as it was.
pub(super) fn carry(tx: &Connection, id: i64, derived: Pin) -> Result<(), Failed> {
    let begin = digest_at(tx, id, 0)?.ok_or(Failed::Session)?;
    let content = row_of(tx, &begin)?.ok_or(Failed::Session)?;
    let mut row = Recovery::of(&content).ok_or(Failed::Session)?;
    let origin = &content[row.write().len()..];
    row.derived = Some(derived);
    set_row(tx, &begin, &[&row.write(), origin].concat())
}
/// The entry that [`recovered`] is going to look for, for whoever reads a log and keeps only
/// some entries. This decides nothing.
pub(super) fn marked(tx: &Connection, begin: &Pin) -> Result<Option<u64>, Failed> {
    let found = if_readable(row_of(tx, begin))?.flatten();
    let found = found.and_then(|content| Recovery::of(&content));
    Ok(found.map(|row| row.at.0))
}
pub(super) fn derived_digest(tx: &Connection, id: i64) -> Result<Option<Pin>, Failed> {
    let mut find = tx.prepare_cached(sql::DERIVED_DIGEST)?;
    Ok(find.query_row([id], |r| r.get(0)).optional()?)
}
/// The content of a row, or None if it is not there or damaged, which says nothing.
fn row_of(tx: &Connection, owner: &[u8]) -> Result<Option<Vec<u8>>, Failed> {
    let whole = any_row(tx, owner)?.filter(|(_, is_whole)| *is_whole);
    Ok(whole.map(|(content, _)| content))
}
/// The content of a row and whether it is whole, or None if it is not there.
pub(super) fn any_row(tx: &Connection, owner: &[u8]) -> Result<Option<(Vec<u8>, bool)>, Failed> {
    if !has_table(tx, TABLE)? {
        return Ok(None);
    }
    let mut find = tx.prepare_cached(sql::DOUBT)?;
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?));
    let found = match find.query_row([owner], columns).optional() {
        // No page is damaged, and what is in the row is of another kind.
        Err(rusqlite::Error::InvalidColumnType(..)) => return Ok(Some((vec![], false))),
        found => found?,
    };
    Ok(found.map(|(content, is)| {
        let is_whole = seal_of(owner, &content)[..] == is[..];
        (content, is_whole)
    }))
}
pub(super) fn set_row(tx: &Connection, owner: &[u8], content: &[u8]) -> Result<(), Failed> {
    if !has_table(tx, TABLE)? {
        tx.execute_batch(sql::DOUBT_SCHEMA)?;
    }
    let row = params![owner, content, seal_of(owner, content)];
    tx.prepare_cached(sql::SET_DOUBT)?.execute(row)?;
    Ok(())
}
/// The same for whoever only reads: None if SQLite cannot read a page of the table. A save
/// is refused then, as for a page of any other table.
pub(super) fn if_readable<T>(read: Result<T, Failed>) -> Result<Option<T>, Failed> {
    match read {
        Err(failed) if is_malformed(&failed) => Ok(None),
        read => read.map(Some),
    }
}
/// Make the table in a copy that lacks it, from the logs. Of the damaged one it takes only
/// where a session comes from, which no log says and which has a digest of its own.
pub(super) fn again(tx: &Transaction<'_>, damaged: &Connection) -> Result<(), Failed> {
    // Nobody compared the results that are there, if any are.
    let before = Before {
        vouches: false,
        ..Before::read(tx, None)?
    };
    origin::rescue(tx, damaged)?;
    before.keep(tx, None, None)
}
/// See [`may_stay`]. Nobody vouches for them if the tables cannot be read.
pub(super) fn is_vouched_here(
    tx: &Connection,
    refuted: Refutations,
    established: Option<Pin>,
) -> Result<bool, Failed> {
    Ok(if_readable(may_stay(tx, refuted, established))?.unwrap_or(false))
}
/// Whether there is a saved result, or a row that says where one holds. If that cannot be read
/// there is one.
fn has_derived(tx: &Connection) -> Result<bool, Failed> {
    let found = tx.query_row(sql::HAS_DERIVED, [], |r| r.get(0));
    Ok(if_readable(found.map_err(Failed::from))?.unwrap_or(true))
}
/// Why a save that would have to drop suspect results is refused. If something else is damaged,
/// to drop them would not help, so it names that. This checks the whole file.
pub(super) fn refusal(tx: &Transaction<'_>) -> Result<Failed, Failed> {
    match refutations_or_why(tx) {
        Ok(_) | Err(Failed::Refuted) => (),
        Err(why) => return Ok(why),
    }
    Ok(match whole::check(tx)?.beyond() {
        Some(said) => Failed::File(said.clone()),
        None => Failed::Suspect,
    })
}
/// Whether an evolution in doubt has rows of results. A session without learning can have some:
/// if it took them from before, its save writes them anew.
fn has_rows_in_doubt(
    tx: &Connection,
    (id, row): (i64, &SessionRow),
    now: Refutations,
) -> Result<bool, Failed> {
    if !tx.query_row(sql::HAS_PLACED, [id], |r| r.get(0))? {
        return Ok(false);
    }
    let first = super::entry(tx, id, row, 0)?;
    let is_evolution =
        matches!(first.fact()?, Fact::Begin(begin) if begin.subject == Subject::Evolution);
    let is_known =
        |found: &Recovery| found.last == (row.entries - 1, row.last) && found.refuted == now;
    Ok(is_evolution && !saved(tx, &first.digest())?.is_some_and(|found| is_known(&found)))
}
/// **Whether the file has saved results that a save would have to drop because nobody vouches
/// for them:** something was found to be wrong, and then somebody wrote some who did not know
/// of it, or who shared those of an evolution in doubt. They can be the only copy there is, so
/// a save is refused instead, see [`Before::of_save`], which asks the same. If nobody can tell whether something was found to be wrong, it is true. If
/// nothing was, it is false, whoever wrote.
pub(crate) fn is_suspect(tx: &Connection) -> Result<bool, Failed> {
    let now = refutations(tx)?;
    Ok(now != Some(NOTHING)
        && has_derived(tx)?
        && !now.map_or(Ok(false), |now| is_vouched_here(tx, now, None))?)
}
/// Whether any evolution in doubt has rows of results. This version gives it none, so somebody
/// wrote them who shares its results as well, and a count that is right does not say so. This
/// goes over all sessions, as comparing the results goes over all of these.
fn have_rows_in_doubt(tx: &Connection, now: Refutations) -> Result<bool, Failed> {
    let mut statement = tx.prepare_cached(sql::SESSIONS_WITH_BEGIN)?;
    let mut rows = statement.query([])?;
    while let Some(r) = rows.next()? {
        // A damaged row is for the audit.
        let Some(row) = read_session(r)? else {
            continue;
        };
        if has_rows_in_doubt(tx, (r.get(4)?, &row), now)? {
            return Ok(true);
        }
    }
    Ok(false)
}
/// Whether the shared results may be used: they are those that were counted, and whoever did
/// that knew of these refutations. To compare them again reads all, so it is left out if
/// they still have the count that the save before this one established.
fn may_stay(
    tx: &Connection,
    refuted: Refutations,
    established: Option<Pin>,
) -> Result<bool, Failed> {
    if !is_vouched(tx, refuted)? {
        return Ok(false);
    }
    // v0.10.0 and v0.10.1 dropped all results after a refutation and left a zero here. They
    // could share those of an evolution in doubt afterwards, and nothing tells which.
    if refuted != NOTHING && epoch_of(tx)? == Some(0) {
        return Ok(false);
    }
    let is_known = established.is_some() && established == derived_digest(tx, RESULTS)?;
    let was_refuted = refuted != NOTHING && !is_known;
    Ok(are_established(tx, was_refuted)? && !(was_refuted && have_rows_in_doubt(tx, refuted)?))
}
/// What a save leaves of the shared results, after its last write. None if nobody vouches for
/// them. If nothing was refuted nobody compares them, so nobody needs this.
pub(super) fn established(tx: &Connection) -> Result<Option<Established>, Failed> {
    let Some(kept) = kept(tx)? else {
        return Ok(None);
    };
    let (refuted, epoch) = (kept.list.digest(), epoch_of(tx)?);
    let count = kept.results.filter(|_| refuted != NOTHING);
    let is_now = count.is_some() && count == derived_digest(tx, RESULTS)?;
    let found = count.zip(epoch).filter(|_| is_now);
    Ok(found.map(|(count, epoch)| Established {
        count,
        epoch,
        refuted,
    }))
}
/// Whether whoever wrote the shared results last knew of these refutations. **Results
/// that somebody else wrote never count again,** since nobody compared them.
pub(super) fn is_vouched(tx: &Connection, refuted: Refutations) -> Result<bool, Failed> {
    if refuted == NOTHING {
        return Ok(true);
    }
    // A tally says only that the results are those of then. Whoever wrote it may not have
    // known of a refutation that came since, and the same results can come back.
    let kept = kept(tx)?.filter(|kept| kept.list.digest() == refuted);
    // A tally that is not there is like no other.
    let results = kept.and_then(|kept| kept.results);
    Ok(results.is_some() && results == derived_digest(tx, RESULTS)?)
}
/// A session that holds nothing from before the last refutation, for its row.
pub(in crate::compute) struct Trusted {
    pub id: i64,
    pub begin: Pin,
    pub at: (u64, Pin),
    pub last: (u64, Pin),
    /// The commit that is replaced, if this save completes learning again.
    pub old: Option<Pin>,
}
/// What a save finds before it writes, for the row that it leaves behind.
pub(in crate::compute) struct Before {
    list: Option<List>,
    is_vouched: bool,
    /// Whether the row may speak for the results that are there when it is written. A save
    /// has dropped them if nobody did before.
    vouches: bool,
}
impl Before {
    /// With the count of the shared results that is known to be theirs, if there is one.
    pub fn read(tx: &Transaction<'_>, established: Option<Pin>) -> Result<Self, Failed> {
        let list = list(tx)?;
        let refuted = list.as_ref().map(List::digest);
        Ok(Self {
            is_vouched: refuted.map_or(Ok(false), |now| is_vouched_here(tx, now, established))?,
            list,
            vouches: true,
        })
    }
    /// The same for a save, which is refused as [`Failed::Suspect`] if it would have to drop
    /// what nobody vouches for. This comes before anything is written or repaired.
    pub(in crate::compute) fn of_save(
        tx: &Transaction<'_>,
        established: Option<Pin>,
    ) -> Result<Self, Failed> {
        let before = Self::read(tx, established)?;
        let now = before.refutations();
        match !before.is_vouched && now != Some(NOTHING) && has_derived(tx)? {
            true => Err(refusal(tx)?),
            false => Ok(before),
        }
    }
    pub fn refutations(&self) -> Option<Refutations> {
        self.list.as_ref().map(List::digest)
    }
    /// Whether the shared results may stay. If not, the save drops all of them, or the
    /// row that it writes would vouch for what nobody compared.
    pub fn is_vouched(&self) -> bool {
        self.is_vouched
    }
    /// The log that begins with this entry has so many refutations now, and all are written.
    pub fn count(
        &mut self,
        tx: &Connection,
        session: i64,
        begin: Pin,
        count: u64,
    ) -> Result<(), Failed> {
        if let Some(list) = &mut self.list {
            if !list.note(tx, session, begin, count)? {
                self.list = None;
            }
        }
        Ok(())
    }
    /// Write the row, after everything else that the save writes about sessions and
    /// results. Outside of a repository nothing is written, and if the refutations are not
    /// known only where a session comes from, by the first entry of its log.
    pub fn keep(
        self,
        tx: &Transaction<'_>,
        trusted: Option<Trusted>,
        source: Option<(&Pin, &Source)>,
    ) -> Result<(), Failed> {
        let Some(sessions) = sessions_now(tx)? else {
            return Ok(());
        };
        let refuted = self.list.as_ref().map(List::digest);
        let trusted = trusted.filter(|_| refuted != Some(NOTHING));
        if let Some((trusted, refuted)) = trusted.zip(refuted) {
            let before = row_of(tx, &trusted.begin)?;
            let before = before.and_then(|content| Recovery::of(&content));
            let row = Recovery {
                at: trusted.at,
                last: trusted.last,
                refuted,
                derived: derived_digest(tx, trusted.id)?,
                old: trusted.old.or(before.and_then(|row| row.old)),
            };
            let origin = origin::carried(tx, &trusted.begin, source.map(|(_, own)| own))?;
            set_row(tx, &trusted.begin, &[row.write(), origin].concat())?;
        } else if let Some((begin, own)) = source {
            origin::keep(tx, begin, own)?;
        }
        let Some(list) = self.list else {
            return Ok(());
        };
        let results = match self.vouches {
            true => derived_digest(tx, RESULTS)?,
            false => None,
        };
        let kept = Kept {
            sessions,
            results,
            list,
        };
        set_row(tx, REPOSITORY, &kept.write())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(of: &[(u8, u64)]) -> List {
        let one = |(begin, count): &(u8, u64)| {
            (
                ([*begin; 32], [9; 32]),
                Refuted {
                    count: *count,
                    at: 3,
                },
            )
        };
        List(of.iter().map(one).collect())
    }
    /// Two copies of a file each found something else.
    #[test]
    fn as_many_others_are_not_the_same() {
        let (one, mut other) = (list(&[(1, 2)]), List::default());
        other
            .0
            .insert(([1; 32], [7; 32]), Refuted { count: 2, at: 3 });
        assert_ne!(one.digest(), other.digest());
    }
    #[test]
    fn the_digest_tells_who_was_refuted_and_how_often() {
        let all = [list(&[]), list(&[(1, 1)]), list(&[(2, 1)]), list(&[(1, 2)])];
        for (i, one) in all.iter().enumerate() {
            for (j, other) in all.iter().enumerate() {
                assert_eq!(one.digest() == other.digest(), i == j);
            }
        }
        assert_eq!(all[0].digest(), NOTHING);
    }
    /// It is no digest of refutations that never matches, but no recovery at all.
    #[test]
    fn a_row_that_vouches_for_nothing_is_no_recovery() {
        let none = Recovery::none();
        assert!(matches!(Recovery::read(&mut Reader::new(&none)), Ok(None)));
        assert!(Recovery::of(&none).is_none());
    }
    /// The results are the same as then in each case but the last.
    #[test]
    fn a_tally_counts_only_from_whoever_knew_of_all_refutations() {
        let db = Connection::open_in_memory().unwrap();
        let derived = "CREATE TABLE knotrail_derived(session INTEGER PRIMARY KEY, digest BLOB)";
        db.execute_batch(derived).unwrap();
        let known = list(&[(1, 1)]);
        let refuted = known.digest();
        let write = |of: &List, results| {
            let kept = Kept {
                sessions: [7; 32],
                results,
                list: List(of.0.clone()),
            };
            set_row(&db, REPOSITORY, &kept.write()).unwrap();
        };
        write(&known, None);
        assert!(!is_vouched(&db, refuted).unwrap(), "no tally at all");
        db.execute("INSERT INTO knotrail_derived VALUES(0,?1)", [[8u8; 32]])
            .unwrap();
        assert!(!is_vouched(&db, refuted).unwrap(), "none was written down");
        write(&known, Some([8; 32]));
        assert!(is_vouched(&db, refuted).unwrap());
        for other in [list(&[]), list(&[(1, 2)]), list(&[(2, 1)])] {
            write(&other, Some([8; 32]));
            assert!(!is_vouched(&db, refuted).unwrap(), "{other:?}");
        }
        write(&known, Some([9; 32]));
        assert!(!is_vouched(&db, refuted).unwrap(), "other results");
    }
    /// Whoever drops rows of another session carries its recovery along only if everything
    /// that it names was so until then. The rest of the row stays.
    #[test]
    fn a_recovery_is_carried_only_if_it_was_right() {
        let db = Connection::open_in_memory().unwrap();
        let tables = "CREATE TABLE knotrail_derived(session INTEGER PRIMARY KEY, digest BLOB);
             CREATE TABLE knotrail_log(session, number, digest);
             INSERT INTO knotrail_derived VALUES(0,zeroblob(32)),(1,zeroblob(32))";
        db.execute_batch(tables).unwrap();
        let (begin, last, counted) = ([1; 32], [2; 32], [3; 32]);
        let of = |session: i64, digest: Pin| {
            let set = "UPDATE knotrail_derived SET digest=?2 WHERE session=?1";
            db.execute(set, params![session, digest]).unwrap();
        };
        of(1, counted);
        of(RESULTS, [8; 32]);
        let known = list(&[(1, 1)]);
        let write = |results, list: &List| {
            let list = List(list.0.clone());
            let kept = Kept {
                sessions: [7; 32],
                results: Some(results),
                list,
            };
            set_row(&db, REPOSITORY, &kept.write()).unwrap();
        };
        write([8; 32], &known);
        let row = |derived| Recovery {
            at: (3, [4; 32]),
            last: (5, last),
            refuted: known.digest(),
            derived,
            old: Some([6; 32]),
        };
        let right = [&row(Some(counted)).write()[..], b"origin"].concat();
        set_row(&db, &begin, &right).unwrap();
        let is_right = || speaks_for(&db, 1, last, counted).unwrap();
        assert!(!is_right(), "a log without a first entry");
        db.execute("INSERT INTO knotrail_log VALUES(1,0,?1)", [begin])
            .unwrap();
        assert!(is_right());
        assert!(!speaks_for(&db, 1, [9; 32], counted).unwrap(), "the log");
        assert!(!speaks_for(&db, 1, last, [9; 32]).unwrap(), "the count");
        of(1, [9; 32]);
        assert!(!is_right(), "a count that was made up");
        of(1, counted);
        of(RESULTS, [9; 32]);
        assert!(!is_right(), "other results");
        of(RESULTS, [8; 32]);
        write([8; 32], &list(&[(1, 2)]));
        assert!(!is_right(), "another refutation");
        write([8; 32], &known);
        for other in [
            row(Some([9; 32])).write(),
            row(None).write(),
            Recovery::none(),
        ] {
            set_row(&db, &begin, &other).unwrap();
            assert!(!is_right());
        }
        set_row(&db, &begin, &right).unwrap();
        assert!(is_right());
        carry(&db, 1, [9; 32]).unwrap();
        let now = row_of(&db, &begin).unwrap().unwrap();
        assert_eq!(now, [&row(Some([9; 32])).write()[..], b"origin"].concat());
    }
    #[test]
    fn a_row_that_was_cut_is_not_read() {
        let kept = Kept {
            sessions: [7; 32],
            results: Some([8; 32]),
            list: list(&[(1, 2)]),
        };
        let bytes = kept.write();
        assert_eq!(Kept::read(&bytes).unwrap().list, kept.list);
        for end in 0..bytes.len() {
            // After the results a shorter list can be read. The digest covers that.
            let cut = Kept::read(&bytes[..end]);
            assert!(cut.is_err() || end == 65);
            assert_ne!(
                seal_of(REPOSITORY, &bytes[..end]),
                seal_of(REPOSITORY, &bytes)
            );
        }
    }
}
