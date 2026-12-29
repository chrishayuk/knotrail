//! What was derived from the logs, and how much of it there may be.
//!
//! Everything here can be lost, and that costs time. So each row has a digest,
//! and one that does not match says nothing.
//!
//! No digest shows that rows are out of order in their tree. SQLite then misses some of
//! them and says nothing. So a save knows by another way which rows it has to find, and
//! each statement has to change as many as it should. If the tables contradict
//! themselves, this is refused as [`Failed::Derived`].
use super::{
    doubt,
    gate::{Gate, Sound},
    owed::{has_list, LISTED},
    results, sql,
    whole::as_derived,
    Failed, Known, SessionRow, Sum,
};
use crate::{
    compute::{
        timeline::{Kept, Origin},
        Codec,
    },
    ordered2::{Damage, Failure},
    Id, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const PLACED: &[u8] = b"knotrail.placed.4";
const DERIVED: &[u8] = b"knotrail.derived.4";
/// The end of a row that goes on through every tick to come.
const OPEN: i64 = i64::MAX;
/// Under this number the results are counted. No session has it.
pub(super) const RESULTS: i64 = 0;
/// What a row takes: five numbers and a digest, and a provenance of its own.
const ROW: u64 = 5 * 8 + 32;
const APART: u64 = 32;

pub(super) fn column(tick: u64) -> i64 {
    i64::try_from(tick).unwrap_or(OPEN)
}
pub(super) fn tick(column: i64) -> u64 {
    match column {
        OPEN => u64::MAX,
        tick => tick as u64,
    }
}
/// The digest covers the beginning of the log and the cause, so that neither a
/// row of another session passes nor one that names another whole result.
fn digest_of(begin: &Pin, node: Id, (first, until): (i64, i64), origin: &Origin) -> Pin {
    let h = Sha256::new_with_prefix(PLACED).chain_update(begin);
    let h = h.chain_update(node.to_le_bytes());
    let h = h.chain_update(first.to_le_bytes());
    let h = h.chain_update(until.to_le_bytes());
    let h = h.chain_update(origin.cause);
    h.chain_update(origin.provenance).finalize().into()
}
/// One row of a place.
pub(super) struct Row {
    pub first: i64,
    pub until: i64,
    provenance: Option<Pin>,
    pub digest: Pin,
    pub result: i64,
    /// None if the result is gone.
    pub cause: Option<Pin>,
}
impl Row {
    pub fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            first: r.get(0)?,
            until: r.get(1)?,
            provenance: r.get(2)?,
            digest: r.get(3)?,
            result: r.get(4)?,
            cause: r.get(5)?,
        })
    }
    pub fn size(&self) -> u64 {
        size(self.provenance.is_some())
    }
    /// Where the result came from, if the row is whole.
    pub fn origin(&self, begin: &Pin, node: Id) -> Option<Origin> {
        let cause = self.cause?;
        let provenance = self.provenance.unwrap_or(cause);
        let origin = Origin { cause, provenance };
        let is = digest_of(begin, node, (self.first, self.until), &origin);
        (is == self.digest).then_some(origin)
    }
}
fn size(is_apart: bool) -> u64 {
    ROW + if is_apart { APART } else { 0 }
}
/// How many rows somebody has, what their digests add up to and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Tally {
    /// Another number after every save of the session. v0.9.0 adds one to it.
    pub turn: i64,
    pub rows: i64,
    pub sum: Sum,
    pub bytes: i64,
    /// Zero only if everything that held when the session was saved has a row, and
    /// nothing was lost. Then what has none was in doubt. Goes up with each row that
    /// is dropped for room.
    pub gaps: i64,
}
impl Tally {
    pub fn add(&mut self, digest: &Pin, bytes: u64) {
        self.rows += 1;
        self.sum.add(digest);
        self.bytes += bytes as i64;
    }
    /// Whether both count the same rows.
    fn has_what(&self, other: &Self) -> bool {
        (self.rows, self.sum, self.bytes) == (other.rows, other.sum, other.bytes)
    }
    fn take(&mut self, digest: &Pin, bytes: u64) {
        self.rows -= 1;
        self.sum.take(digest);
        self.bytes -= bytes as i64;
    }
}
/// The digest covers the last entry of the log. So the count of an earlier time does
/// not pass, also if every row of that time came back with it.
fn seal(owner: i64, last: &Pin, tally: &Tally) -> Pin {
    let h = Sha256::new_with_prefix(DERIVED).chain_update(owner.to_le_bytes());
    let h = h.chain_update(last).chain_update(tally.turn.to_le_bytes());
    let h = h.chain_update(tally.rows.to_le_bytes());
    let h = h.chain_update(tally.sum.write());
    let h = h.chain_update(tally.bytes.to_le_bytes());
    h.chain_update(tally.gaps.to_le_bytes()).finalize().into()
}
/// What was counted for the results and for every session. None if no row says it, or
/// one that is damaged or from an earlier time. **Then nothing is known of what
/// else is there.** Rows can be missing, and one can speak for a tick for which it
/// was closed since.
pub(super) fn tallies(tx: &Transaction<'_>) -> Result<BTreeMap<i64, Option<Tally>>, Failed> {
    let mut all = tx.prepare_cached(sql::TALLIES)?;
    let mut rows = all.query([])?;
    let mut out = BTreeMap::new();
    while let Some(r) = rows.next()? {
        out.insert(r.get(0)?, counted(r)?);
    }
    Ok(out)
}
/// The same for one of them.
fn tally_of(tx: &Connection, owner: i64) -> Result<Option<Tally>, Failed> {
    let mut one = tx.prepare_cached(sql::TALLY)?;
    Ok(one.query_row([owner], counted)?)
}
fn counted(r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Tally>> {
    let Some(digest) = r.get::<_, Option<Pin>>(6)? else {
        return Ok(None);
    };
    let tally = Tally {
        turn: r.get(1)?,
        rows: r.get(2)?,
        sum: Sum::read(&r.get(3)?),
        bytes: r.get(4)?,
        gaps: r.get(5)?,
    };
    let last = r.get::<_, Option<Pin>>(7)?.unwrap_or_default();
    Ok((seal(r.get(0)?, &last, &tally) == digest).then_some(tally))
}
/// A statement that has to change one row. If it finds none, its tree is out of order.
fn one(changed: usize) -> Result<(), Failed> {
    match changed {
        1 => Ok(()),
        _ => Err(Failed::Derived),
    }
}
/// Whether the results that are there may be used and kept. **Being there and whole says
/// nothing of a result:** one that is wrong, or that was found to be wrong and came back with
/// an older table, has a digest too. Only the count was made by somebody who had computed
/// what it covers. So without it nothing counts, and nobody counts anew what he finds.
///
/// If something was found to be wrong, all results are compared with the count. That reads
/// the digest of each and no value.
pub(super) fn are_established(tx: &Connection, was_refuted: bool) -> Result<bool, Failed> {
    match tally_of(tx, RESULTS)? {
        None => Ok(!tx.query_row(sql::HAS_RESULTS, [], |r| r.get(0))?),
        Some(tally) => Ok(!was_refuted || are_those(tx, &tally)?),
    }
}
/// A number that the shared results have until all of them are dropped: because nothing
/// established them, because their tables were damaged, because one was found to be wrong, or
/// because somebody asked for it. It is in the place of the turn, which only a session has
/// otherwise. Zero in a file where that never happened. None if there is no count.
pub(super) fn epoch_of(tx: &Connection) -> Result<Option<i64>, Failed> {
    Ok(tally_of(tx, RESULTS)?.map(|tally| tally.turn))
}
#[cfg(test)]
std::thread_local! {
    /// How often this thread read the digests of all results.
    pub(in crate::compute) static COMPARED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
/// Whether the results are those that were counted.
fn are_those(tx: &Connection, tally: &Tally) -> Result<bool, Failed> {
    #[cfg(test)]
    COMPARED.set(COMPARED.get() + 1);
    let mut now = Tally::default();
    let mut find = tx.prepare_cached(sql::RESULT_DIGESTS)?;
    let mut rows = find.query([])?;
    while let Some(r) = rows.next()? {
        now.add(&r.get(0)?, results::size_of(r.get(1)?));
    }
    Ok(now.has_what(tally))
}
/// Count the results.
fn count_results(tx: &Transaction<'_>) -> Result<Tally, Failed> {
    let mut now = Tally::default();
    results::each(tx, |_, _, _, bytes| {
        now.add(&bytes.digest, bytes.size());
        Ok(())
    })?;
    Ok(now)
}
/// Bytes of everything derived.
pub(in crate::compute) fn held(tx: &Transaction<'_>) -> Result<u64, Failed> {
    let mut held = 0;
    for (owner, tally) in tallies(tx)? {
        held += match (tally, owner) {
            (Some(tally), _) => tally.bytes,
            (None, RESULTS) => count_results(tx)?.bytes,
            (None, session) => {
                let rows = rows(tx, session)?;
                rows.iter().map(|(_, row)| row.size() as i64).sum()
            }
        };
    }
    Ok(held.max(0) as u64)
}
/// Every row of a session, with its occurrence.
fn rows(tx: &Transaction<'_>, session: i64) -> Result<Vec<(Id, Row)>, Failed> {
    let mut find = tx.prepare_cached(sql::PLACED_OF)?;
    let mut found = find.query([session])?;
    let mut rows = vec![];
    while let Some(r) = found.next()? {
        rows.push((r.get::<_, i64>(6)? as Id, Row::read(r)?));
    }
    Ok(rows)
}
/// The number of a save that nobody made. v0.9.0 adds one to it with each save, for which
/// there is room.
fn other_turn(tx: &Transaction<'_>) -> Result<i64, Failed> {
    Ok(tx.query_row(sql::OTHER_TURN, [], |r| r.get(0))?)
}
/// Whether the log ends where the row of the session says. The count is sealed with that
/// end, so without it nobody can tell whether the count is right.
fn has_its_log(tx: &Transaction<'_>, session: i64) -> Result<bool, Failed> {
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get::<_, Vec<u8>>(0)?, r.get(1)?));
    let mut find = tx.prepare_cached(sql::END_OF)?;
    // SQLite takes the numbers from the index of the names, which can be damaged alone.
    let found = find.query_row([session], columns).optional()?;
    let (content, last): (_, Option<Pin>) = found.ok_or(Failure::Damaged(Damage::Sessions))?;
    Ok(SessionRow::read(&content).is_ok_and(|row| Some(row.last) == last))
}
/// Refuse as [`Failed::Derived`] if a count says nothing although its log ends where it has
/// to. Whoever begins to save and reads all of them finds the same.
pub(super) fn are_counted(tx: &Transaction<'_>) -> Result<(), Failed> {
    let all = || -> Result<bool, Failed> {
        for (owner, tally) in tallies(tx)? {
            if tally.is_none() && (owner == RESULTS || has_its_log(tx, owner)?) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    match all().map_err(|failed| as_derived(tx, failed))? {
        true => Ok(()),
        false => Err(Failed::Derived),
    }
}
/// What is there of a session whose count says nothing.
fn uncounted(tx: &Transaction<'_>, session: i64) -> Result<Tally, Failed> {
    let mut tally = Tally {
        turn: other_turn(tx)?,
        gaps: 1 | LISTED,
        ..Tally::default()
    };
    for (_, row) in rows(tx, session)? {
        tally.add(&row.digest, row.size());
    }
    Ok(tally)
}
type Own = BTreeMap<(i64, i64), i64>;
/// Whether these are the rows that were counted, and in order.
fn fits(rows: &[(Id, Row)], tally: &Tally) -> bool {
    let key = |(node, row): &(Id, Row)| (*node as i64, row.first);
    let mut now = Tally::default();
    rows.iter()
        .for_each(|(_, row)| now.add(&row.digest, row.size()));
    let is_ordered = rows.windows(2).all(|two| key(&two[0]) < key(&two[1]));
    is_ordered && now.has_what(tally)
}
/// Changes what is derived, and keeps count.
pub(in crate::compute) struct Ledger<'t> {
    tx: &'t Transaction<'t>,
    gate: &'t Gate<'t>,
    tallies: BTreeMap<i64, Tally>,
    before: BTreeMap<i64, Option<Tally>>,
    /// Whether the count of somebody was lost. Then each is written again.
    is_lost: bool,
    /// Whether a damaged or missing result was met, so that their count says nothing.
    is_miscounted: bool,
    /// Whether the count of a session can be left out here. Each of these fitted when
    /// all were read last, and nobody else has written since.
    is_part: bool,
    /// Every row of the session that is saved, by occurrence and first tick, and where
    /// each ends. None unless that was read.
    own: Option<(i64, Own)>,
    /// Whole results of which this save has another value, with what counts them.
    contradicted: BTreeMap<i64, (Pin, u64)>,
    /// Sessions that lost rows for want of room, and whether what says that they recovered
    /// was right about their rows until then.
    short: BTreeMap<i64, bool>,
    /// Bytes of all of it.
    held: i64,
    /// Bytes written, rows added and results added.
    pub written: (u64, u64, u64),
}
impl<'t> Ledger<'t> {
    /// To write. If the count of a session cannot be trusted, neither can its rows,
    /// so they go. Whoever saves that session writes them again. If it is the log or the
    /// row of the session that is damaged, they stay.
    ///
    /// This and all else here is refused as [`Failed::Derived`] if the tables contradict
    /// themselves. Then SQLite can refuse every other write of the transaction. So
    /// whoever saves begins again and drops all of them first.
    pub fn open(gate: &'t Gate<'t>) -> Result<Self, Failed> {
        Self::read(gate).map_err(|failed| as_derived(gate.tx(), failed))
    }
    /// The same with the counts of the results and of one session alone, if everything
    /// derived is known to have so many bytes. The count of another session is read if a row
    /// of it has to go.
    pub fn open_for(
        gate: &'t Gate<'t>,
        session: Option<i64>,
        held: Option<i64>,
    ) -> Result<Self, Failed> {
        let (Some(session), Some(held)) = (session, held) else {
            return Self::open(gate);
        };
        let part = || -> Result<_, Failed> {
            let tx = gate.tx();
            Ok((tally_of(tx, RESULTS)?, tally_of(tx, session)?))
        };
        let part = part().map_err(|failed| as_derived(gate.tx(), failed))?;
        let (Some(results), Some(own)) = part else {
            return Self::open(gate);
        };
        let tallies = BTreeMap::from([(RESULTS, results), (session, own)]);
        Ok(Self {
            tx: gate.tx(),
            gate,
            held,
            before: tallies
                .iter()
                .map(|(id, tally)| (*id, Some(*tally)))
                .collect(),
            tallies,
            is_lost: false,
            is_miscounted: false,
            is_part: true,
            own: None,
            contradicted: BTreeMap::new(),
            short: BTreeMap::new(),
            written: (0, 0, 0),
        })
    }
    /// Read the count of a session that was left out. If it says nothing, whoever saves
    /// begins again and reads all of them.
    fn ask(&mut self, session: i64) -> Result<(), Failed> {
        if self.is_part && !self.tallies.contains_key(&session) {
            let tally = tally_of(self.tx, session)?.ok_or(Failed::Derived)?;
            self.tallies.insert(session, tally);
            self.before.insert(session, Some(tally));
        }
        Ok(())
    }
    fn read(gate: &'t Gate<'t>) -> Result<Self, Failed> {
        let tx = gate.tx();
        let mut before = tallies(tx)?;
        for (session, tally) in &mut before {
            if tally.is_none() && *session != RESULTS && !has_its_log(tx, *session)? {
                // This says nothing against the rows. They stay, and nobody relies on them.
                *tally = Some(uncounted(tx, *session)?);
            }
        }
        let known = before
            .iter()
            .filter_map(|(id, tally)| Some((*id, (*tally)?)));
        let tallies: BTreeMap<i64, Tally> = known.collect();
        let mut ledger = Self {
            tx,
            gate,
            held: tallies.values().map(|tally| tally.bytes).sum(),
            tallies,
            is_lost: before.values().any(Option::is_none),
            is_miscounted: false,
            is_part: false,
            own: None,
            contradicted: BTreeMap::new(),
            short: BTreeMap::new(),
            before,
            written: (0, 0, 0),
        };
        // Nothing was counted yet, or all of it was forgotten.
        let is_new = ledger.is_lost && tx.query_row(sql::IS_EMPTY, [], |r| r.get(0))?;
        if ledger.is_lost && !is_new {
            // It can be there where no search finds it.
            gate.open()?.forget_tallies()?;
        }
        let is_established = match ledger.tallies.get(&RESULTS) {
            // Somebody found that the tables contradict themselves, and began again.
            Some(tally) if gate.is_open() => are_those(tx, tally)?,
            Some(_) => true,
            None => is_new,
        };
        if !ledger.tallies.contains_key(&RESULTS) {
            // A session can still hold what it took of results that were counted once. If there
            // was no session yet, nobody can.
            let turn = match ledger.before.keys().any(|id| *id != RESULTS) {
                true => other_turn(tx)?,
                false => 0,
            };
            let none = Tally {
                turn,
                ..Tally::default()
            };
            ledger.tallies.insert(RESULTS, none);
        }
        if !is_established {
            ledger.forget()?;
        }
        let lost = ledger.before.iter().filter(|(_, tally)| tally.is_none());
        for session in Vec::from_iter(lost.map(|(id, _)| *id)) {
            if session != RESULTS {
                if !is_new {
                    ledger.clear_all(session)?;
                }
                // Nobody knows any more what had a result.
                ledger.set_gaps(session, 1 | LISTED);
                ledger.doubt(session)?;
            }
        }
        Ok(ledger)
    }
    /// Count the rows of each result again, and compare the results with their count. If they
    /// are others, whoever saves begins again and drops them: see [`are_established`].
    fn recount(&mut self, sound: &Sound<'_>) -> Result<(), Failed> {
        sound.hold_again()?;
        match are_those(self.tx, &self.tally(RESULTS))? {
            true => Ok(()),
            false => Err(Failed::Derived),
        }
    }
    /// Drop every result and every row, because a result was found to be wrong. It
    /// can be under any row, and others can rest on it. This reads the whole file, since
    /// dropping the rows of a damaged tree can give back pages of another one.
    pub fn forget(&mut self) -> Result<(), Failed> {
        if self.is_part {
            for session in Vec::from_iter(tallies(self.tx)?.into_keys()) {
                self.ask(session)?;
            }
            self.is_part = false;
        }
        self.gate.open()?.forget_results()?;
        for (owner, tally) in &mut self.tallies {
            *tally = Tally::default();
            // No save has this turn, so whoever saves next starts anew. For the results it
            // tells whoever still holds what he took of them that they are gone.
            tally.turn = other_turn(self.tx)?;
            if *owner != RESULTS {
                tally.gaps = 1 | LISTED;
            }
        }
        (self.held, self.own) = (0, None);
        (self.is_lost, self.is_miscounted) = (true, false);
        Ok(())
    }
    /// Write down the count. Without this the audit finds another one. Returns the bytes
    /// of everything derived.
    pub fn close(mut self) -> Result<i64, Failed> {
        let written = self.write();
        written.map_err(|failed| as_derived(self.tx, failed))?;
        Ok(self.held)
    }
    fn write(&mut self) -> Result<(), Failed> {
        if self.is_miscounted {
            self.recount(&self.gate.open()?)?;
        }
        let mut set = self.tx.prepare_cached(sql::SET_TALLY)?;
        let mut last = self.tx.prepare_cached(sql::LAST_OF)?;
        for (owner, tally) in &self.tallies {
            if self.is_lost || self.before.get(owner) != Some(&Some(*tally)) {
                let last: Option<Pin> = last.query_row([owner], |r| r.get(0)).optional()?;
                let digest = seal(*owner, &last.unwrap_or_default(), tally);
                let sum = tally.sum.write();
                let Tally {
                    turn, rows, bytes, ..
                } = *tally;
                set.execute(params![owner, turn, rows, sum, bytes, tally.gaps, digest])?;
                // Whoever saved this session itself says anew whether it is trusted.
                let is_other = self.before.get(owner).copied().flatten();
                let is_other = is_other.is_some_and(|before| before.turn == turn);
                if is_other && self.short.get(owner) == Some(&true) {
                    doubt::carry(self.tx, *owner, digest)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn tx(&self) -> &'t Transaction<'t> {
        self.tx
    }
    /// Rely on no row of a session. It gets the number of a save that nobody made, also
    /// not before all of this was forgotten.
    pub fn doubt(&mut self, session: i64) -> Result<(), Failed> {
        self.tallies.entry(session).or_default().turn = other_turn(self.tx)?;
        Ok(())
    }
    pub(super) fn tally(&self, session: i64) -> Tally {
        self.tallies.get(&session).copied().unwrap_or_default()
    }
    /// Which shared results these are. See [`epoch_of`].
    pub fn epoch(&self) -> i64 {
        self.turn(RESULTS)
    }
    pub fn turn(&self, session: i64) -> i64 {
        self.tally(session).turn
    }
    /// See [`Tally::gaps`].
    pub fn gaps(&self, session: i64) -> i64 {
        self.tally(session).gaps
    }
    /// The same before this transaction. Not zero if nothing could be trusted then.
    pub fn gaps_before(&self, session: i64) -> i64 {
        match self.before.get(&session) {
            Some(tally) => tally.map_or(1, |tally| tally.gaps),
            None => 0,
        }
    }
    pub fn set_gaps(&mut self, session: i64, gaps: i64) {
        self.tallies.entry(session).or_default().gaps = gaps;
    }
    /// The number of this save. It is taken at random, since two copies of a file count on
    /// from the same number, and each would take a save of the other for its own.
    pub fn next_turn(&mut self, session: i64) -> Result<i64, Failed> {
        let turn = other_turn(self.tx)?;
        self.tallies.entry(session).or_default().turn = turn;
        Ok(turn)
    }
    fn count(&mut self, owner: i64, digest: &Pin, bytes: u64) {
        self.held += bytes as i64;
        self.tallies.entry(owner).or_default().add(digest, bytes);
    }
    fn discount(&mut self, owner: i64, digest: &Pin, bytes: u64) {
        self.held -= bytes as i64;
        self.tallies.entry(owner).or_default().take(digest, bytes);
    }
    /// Returns how many results have that number.
    fn hold(&self, result: i64, more: i64) -> Result<usize, Failed> {
        let mut hold = self.tx.prepare_cached(sql::HOLD)?;
        Ok(hold.execute(params![result, more])?)
    }
    fn insert(
        &mut self,
        known: &Known,
        node: Id,
        span: (i64, i64),
        (result, origin): (i64, &Origin),
    ) -> Result<(), Failed> {
        let provenance = (origin.provenance != origin.cause).then_some(origin.provenance);
        let digest = digest_of(&known.begin, node, span, origin);
        self.tx.prepare_cached(sql::ADD_PLACED)?.execute(params![
            known.id,
            node as i64,
            span.0,
            span.1,
            provenance,
            digest,
            result
        ])?;
        self.keep(known.id, node, span.0, Some(span.1));
        let bytes = size(provenance.is_some());
        self.count(known.id, &digest, bytes);
        self.written.0 += bytes;
        self.written.1 += 1;
        one(self.hold(result, 1)?)
    }
    fn drop_row(&mut self, session: i64, node: Id, row: &Row) -> Result<(), Failed> {
        let place = params![session, node as i64, row.first];
        one(self.tx.prepare_cached(sql::DROP_PLACED)?.execute(place)?)?;
        self.keep(session, node, row.first, None);
        self.discount(session, &row.digest, row.size());
        // Its result can be gone already.
        self.hold(row.result, -1)?;
        Ok(())
    }
    /// The same for one that is damaged or whose result is gone.
    fn drop_damaged(
        &mut self,
        _: &Sound<'_>,
        session: i64,
        node: Id,
        row: &Row,
    ) -> Result<(), Failed> {
        self.is_miscounted = true;
        self.drop_row(session, node, row)
    }
    /// Let a row end at another tick.
    fn end(
        &mut self,
        known: &Known,
        node: Id,
        row: &Row,
        origin: &Origin,
        until: i64,
    ) -> Result<(), Failed> {
        let digest = digest_of(&known.begin, node, (row.first, until), origin);
        let columns = params![known.id, node as i64, row.first, until, digest];
        one(self.tx.prepare_cached(sql::END_PLACED)?.execute(columns)?)?;
        self.keep(known.id, node, row.first, Some(until));
        self.discount(known.id, &row.digest, row.size());
        self.count(known.id, &digest, row.size());
        self.written.0 += row.size();
        Ok(())
    }
    /// The last row that begins before a tick.
    fn before(&self, known: &Known, node: Id, tick: i64) -> Result<Option<Row>, Failed> {
        let mut find = self.tx.prepare_cached(sql::PLACED_BEFORE)?;
        let place = params![known.id, node as i64, tick];
        Ok(find.query_row(place, Row::read).optional()?)
    }
    /// Let no row speak at these ranges of ticks, of which there are so many ticks.
    pub fn clear(
        &mut self,
        known: &Known,
        spans: Vec<(Id, u64, u64)>,
        ticks: u64,
    ) -> Result<(), Failed> {
        let searches = spans.iter().map(|(_, start, _)| ticks - start + 1);
        let tally = self.tally(known.id);
        if searches.sum::<u64>() > tally.rows as u64 {
            let rows = rows(self.tx, known.id)?;
            if !fits(&rows, &tally) {
                return Err(Failed::Derived);
            }
            let rows = rows.iter();
            let own = rows.map(|(node, row)| ((*node as i64, row.first), row.until));
            self.own = Some((known.id, own.collect()));
        }
        spans
            .into_iter()
            .try_for_each(|(node, start, end)| self.clear_span(known, node, (start, end), ticks))
    }
    /// Where the rows begin that speak for an occurrence at these ticks. This does not
    /// search in the tree of the rows, which can miss one: it asks what was read in order,
    /// or the index by the last tick.
    fn speaking(
        &self,
        known: &Known,
        node: Id,
        (start, end): (i64, i64),
        ticks: u64,
    ) -> Result<BTreeSet<i64>, Failed> {
        let node = node as i64;
        if let Some((_, own)) = &self.own {
            let rows = own.range((node, i64::MIN)..(node, end));
            let rows = rows.filter(|(_, until)| **until > start);
            return Ok(rows.map(|((_, first), _)| *first).collect());
        }
        let mut find = self.tx.prepare_cached(sql::PLACED_UNTIL)?;
        let mut firsts = BTreeSet::new();
        for until in (start + 1..=column(ticks)).chain([OPEN]) {
            let place = params![until, known.id, node, end];
            for first in find.query_map(place, |r| r.get(0))? {
                firsts.insert(first?);
            }
        }
        Ok(firsts)
    }
    /// Note where a row of the session ends that is saved. None if it is gone.
    fn keep(&mut self, session: i64, node: Id, first: i64, until: Option<i64>) {
        let own = self.own.as_mut().filter(|(owner, _)| *owner == session);
        if let Some((_, own)) = own {
            match until {
                Some(until) => _ = own.insert((node as i64, first), until),
                None => _ = own.remove(&(node as i64, first)),
            }
        }
    }
    /// Let no row speak for an occurrence at these ticks. What it says of others
    /// stays. This looks only at the rows that reach into them.
    fn clear_span(
        &mut self,
        known: &Known,
        node: Id,
        span: (u64, u64),
        ticks: u64,
    ) -> Result<(), Failed> {
        let (start, end) = (column(span.0), column(span.1));
        let mut rows = Vec::from_iter(self.before(known, node, start)?);
        rows.retain(|row| row.until > start);
        {
            let mut find = self.tx.prepare_cached(sql::PLACED_FROM)?;
            let found = find.query_map(params![known.id, node as i64, start, end], Row::read)?;
            for row in found {
                rows.push(row?);
            }
        }
        let found = BTreeSet::from_iter(rows.iter().map(|row| row.first));
        if found != self.speaking(known, node, (start, end), ticks)? {
            return Err(Failed::Derived);
        }
        for row in rows {
            let Some(origin) = row.origin(&known.begin, node) else {
                self.drop_damaged(&self.gate.open()?, known.id, node, &row)?;
                continue;
            };
            match row.first < start {
                true => self.end(known, node, &row, &origin, start)?,
                false => self.drop_row(known.id, node, &row)?,
            }
            if row.until > end {
                self.insert(known, node, (end, row.until), (row.result, &origin))?;
            }
        }
        Ok(())
    }
    /// The same for every occurrence and tick of a session. Afterwards the count is
    /// right again, whatever was removed or changed by others.
    pub fn clear_all(&mut self, session: i64) -> Result<(), Failed> {
        let rows = rows(self.tx, session)?;
        let is_as_counted = match self.tallies.get(&session) {
            // A row without a cause names a result that is gone.
            Some(tally) => fits(&rows, tally) && rows.iter().all(|(_, row)| row.cause.is_some()),
            None => rows.is_empty(),
        };
        if !is_as_counted {
            // Some may be where no search finds them.
            self.gate.open()?;
        }
        for (node, row) in &rows {
            self.drop_row(session, *node, row)?;
        }
        let tally = self.tallies.entry(session).or_default();
        self.held -= tally.bytes;
        (tally.rows, tally.sum, tally.bytes) = Default::default();
        // A row can have named another result than the one that counts it.
        let is_held = |tx: &Transaction<'_>| {
            let misheld: i64 = tx.query_row(sql::MISHELD, [], |r| r.get(0))?;
            Ok::<_, Failed>(misheld == 0)
        };
        match is_as_counted && (rows.is_empty() || is_held(self.tx)?) {
            true => Ok(()),
            false => self.recount(&self.gate.open()?),
        }
    }
    /// Let no row of a session speak from this tick on, whatever it speaks for. If the rows are
    /// not those that were counted, all of them go.
    pub fn end_from(&mut self, known: &Known, start: u64) -> Result<(), Failed> {
        let rows = rows(self.tx, known.id)?;
        let origins = rows
            .iter()
            .map(|(node, row)| row.origin(&known.begin, *node));
        let origins: Option<Vec<Origin>> = origins.collect();
        let Some(origins) = origins.filter(|_| fits(&rows, &self.tally(known.id))) else {
            return self.clear_all(known.id);
        };
        let start = column(start);
        for ((node, row), origin) in rows.iter().zip(&origins) {
            if row.first >= start {
                self.drop_row(known.id, *node, row)?;
            } else if row.until > start {
                self.end(known, *node, row, origin, start)?;
            }
        }
        Ok(())
    }
    /// Say that a result holds at these ticks, of which no row speaks now. A row
    /// beside them that says the same goes on instead.
    pub fn place(
        &mut self,
        known: &Known,
        node: Id,
        span: (u64, u64),
        origin: &Origin,
        result: i64,
    ) -> Result<(), Failed> {
        let (start, mut end) = (column(span.0), column(span.1));
        let same =
            |row: &Row| row.result == result && row.origin(&known.begin, node) == Some(*origin);
        let after = {
            let mut find = self.tx.prepare_cached(sql::PLACED_FROM)?;
            let place = params![known.id, node as i64, end, end.saturating_add(1)];
            find.query_row(place, Row::read).optional()?
        };
        if let Some(row) = after.filter(same) {
            self.drop_row(known.id, node, &row)?;
            end = row.until;
        }
        let before = self.before(known, node, start)?;
        match before.filter(|row| row.until == start).filter(same) {
            Some(row) => self.end(known, node, &row, origin, end),
            None => self.insert(known, node, (start, end), (result, origin)),
        }
    }
    /// The number of a result, which is written if it is not there or damaged.
    /// None if that would take more bytes than this, or if there is another whole result of
    /// that cause. Then one of the two is wrong and nobody can say which, so neither stays:
    /// [`Ledger::drop_contradicted`] has to follow.
    pub fn result<C: Codec>(
        &mut self,
        codec: &C,
        kept: &Kept<C::Value>,
        room: u64,
    ) -> Result<Option<i64>, Failed> {
        let new = results::Bytes::of(codec, kept);
        let version = codec.version();
        let found = results::find(self.tx, &version, &kept.cause)?;
        if let Some((number, bytes)) = found {
            if bytes != new {
                let is_whole = bytes.is_whole(&version, &kept.cause);
                if is_whole && bytes.says_what(&new) {
                    if bytes.is_read_by(codec) {
                        return Ok(Some(number));
                    }
                } else if is_whole {
                    let counted = (bytes.digest, bytes.size());
                    self.contradicted.insert(number, counted);
                    return Ok(None);
                }
                if new.size() > room {
                    return Ok(None);
                }
                one(results::replace(&self.gate.open()?, number, &new)?)?;
                self.is_miscounted = true;
                self.discount(RESULTS, &bytes.digest, bytes.size());
                self.count(RESULTS, &new.digest, new.size());
                self.written.0 += new.size();
            }
            return Ok(Some(number));
        }
        if new.size() > room {
            return Ok(None);
        }
        let number = results::add(self.tx, &version, &kept.cause, &new)?;
        self.count(RESULTS, &new.digest, new.size());
        self.written.0 += new.size();
        self.written.2 += 1;
        Ok(Some(number))
    }
    /// Drop each result that was contradicted, with every row that names it in any session.
    /// Whoever opens one of them computes it again. This reads all rows once, and only then.
    pub fn drop_contradicted(&mut self) -> Result<(), Failed> {
        let contradicted = std::mem::take(&mut self.contradicted);
        if contradicted.is_empty() {
            return Ok(());
        }
        let mut holding = vec![];
        {
            let mut find = self.tx.prepare(sql::PLACED_ALL)?;
            let mut rows = find.query([])?;
            while let Some(r) = rows.next()? {
                let row = Row::read(r)?;
                if contradicted.contains_key(&row.result) {
                    holding.push((r.get::<_, i64>(6)?, r.get::<_, i64>(7)?, row));
                }
            }
        }
        for (node, session, row) in holding {
            self.ask(session)?;
            self.drop_row(session, node as Id, &row)?;
            self.add_gap(session)?;
        }
        for (number, (digest, bytes)) in contradicted {
            one(self.tx.execute(sql::DROP_RESULT, [number])?)?;
            self.discount(RESULTS, &digest, bytes);
        }
        Ok(())
    }
    /// A row of this session was dropped. Until its first gap whatever had no row was in doubt.
    /// From here on only a list can say so.
    fn add_gap(&mut self, session: i64) -> Result<(), Failed> {
        let gaps = self.gaps(session);
        let needs_list = gaps == 0 || (gaps & LISTED == 0 && has_list(self.tx, session)?);
        let listed = if needs_list { LISTED } else { 0 };
        self.set_gaps(session, (gaps + 1) | listed);
        Ok(())
    }
    /// How many results were contradicted so far.
    pub fn contradictions(&self) -> usize {
        self.contradicted.len()
    }
    /// Drop until all of it fits: first results that hold at no tick, then the
    /// rows of the oldest ticks with what only they held.
    pub fn shrink(&mut self, room: u64) -> Result<(), Failed> {
        while self.held > 0 && self.held as u64 > room {
            if let Some((digest, bytes)) = results::drop_free(self.tx)? {
                self.discount(RESULTS, &digest, bytes);
                continue;
            }
            let oldest = {
                let mut find = self.tx.prepare_cached(sql::OLDEST_PLACED)?;
                let read = |r: &rusqlite::Row<'_>| {
                    Ok((r.get::<_, i64>(6)?, r.get::<_, i64>(7)?, Row::read(r)?))
                };
                find.query_row([], read).optional()?
            };
            let Some((node, session, row)) = oldest else {
                // What only counts is there no more, so somebody removed it.
                break;
            };
            self.ask(session)?;
            if !self.short.contains_key(&session) {
                let is_right = self.is_recovery_right(session)?;
                self.short.insert(session, is_right);
            }
            self.drop_row(session, node as Id, &row)?;
            self.add_gap(session)?;
        }
        Ok(())
    }
    /// Whether the recovery of a session speaks for the rows that are counted now. If this save
    /// did anything else to them, such as drop one whose result was contradicted, the file has
    /// another count and it does not.
    fn is_recovery_right(&self, session: i64) -> Result<bool, Failed> {
        let mut last = self.tx.prepare_cached(sql::LAST_OF)?;
        let last: Option<Pin> = last.query_row([session], |r| r.get(0)).optional()?;
        last.map_or(Ok(false), |last| {
            let counted = seal(session, &last, &self.tally(session));
            doubt::speaks_for(self.tx, session, last, counted)
        })
    }
}
