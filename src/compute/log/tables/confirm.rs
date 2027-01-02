//! What a save reads again before it is committed.
//!
//! SQLite says that a new entry was written also if the log is out of order and nobody
//! finds it, and an old one can have changed or be written over. Reading the whole log and
//! the whole list of sessions notices all of that. It takes longer the longer they are.
//!
//! So a save that goes on from one through the same repository reads less: what it wrote,
//! the end of the log behind which it wrote, all that stood on the pages which it wrote
//! over, and a stretch of the rest of the log. **Only together these replace the whole
//! read.** The pages show what this save has harmed, and the stretches what was harmed by
//! anything else. Whatever is not certain costs the whole read.
use super::{damage, doubt, ledger, sql, walk, Failed, Place, Put, SessionRow};
use crate::{
    compute::log::{
        entry::{digest, START},
        Entry, Unread,
    },
    ordered2::{
        pages::{Sight, Stands, Written},
        seen::{Cursor, Left},
        sessions,
    },
    Pin,
};
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::BTreeSet;

/// A log grows by at most a third until all of it was read again: it is read four times as
/// fast as it grows.
const TIMES: u64 = 4;
/// So many bytes are read each time, so a short log is read as a whole.
const AT_LEAST: u64 = 64 << 10;

/// What was read again.
pub(in crate::compute) struct Confirmed {
    /// Where the next save reads on.
    cursor: Cursor,
    /// Bytes of the log, if all of it was read.
    whole: Option<u64>,
}
impl Put {
    /// Refuse what whoever opens would refuse. This has to come after all that a save
    /// writes, because a row can go into a page that is not of its table.
    ///
    /// With a cursor only a part of the log is read. Then [`Self::is_kept`] has to follow
    /// as the last thing before the commit.
    pub fn confirm(
        &self,
        tx: &Transaction<'_>,
        cursor: Option<Cursor>,
    ) -> Result<Confirmed, Failed> {
        self.is_found(tx)?;
        let read = match (cursor, self.before) {
            (Some(cursor), Some(before)) => {
                self.new_ones(tx, before)?;
                let cursor = cursor.map(|(number, digest)| Place { number, digest });
                let cursor = self.stretch(tx, cursor)?;
                let cursor = cursor.map(|to| (to.number, to.digest));
                Confirmed {
                    cursor,
                    whole: None,
                }
            }
            _ => Confirmed {
                cursor: None,
                whole: Some(whole(tx, self.known.id, &self.row)?),
            },
        };
        self.is_whole.set(read.whole.is_some());
        // The walk goes along the leaves, and a search comes from the root. No damage is
        // known that only this finds.
        let mut one = tx.prepare_cached(sql::ENTRY_DIGEST)?;
        for (number, digest) in [(0, self.known.begin)].iter().chain(&self.new) {
            let is = one.query_row(params![self.known.id, *number as i64], |r| r.get(0));
            if is.optional()? != Some(*digest) {
                return Err(Unread::Damaged { entry: *number }.into());
            }
        }
        Ok(read)
    }
    /// The end of the log that was there, all behind it, and that nothing else follows.
    fn new_ones(&self, tx: &Transaction<'_>, before: Place) -> Result<(), Failed> {
        walk(
            tx,
            self.known.id,
            &self.row,
            Some(before),
            None,
            &|| false,
            drop,
        )
        .map(drop)
    }
    /// Read on from where the last save stopped, and begin again at the end.
    fn stretch(
        &self,
        tx: &Transaction<'_>,
        cursor: Option<Place>,
    ) -> Result<Option<Place>, Failed> {
        let most = AT_LEAST.max(TIMES * self.bytes);
        let (mut from, mut read) = (cursor, 0);
        loop {
            let left = Some(most - read);
            let walked = walk(
                tx,
                self.known.id,
                &self.row,
                from,
                left,
                &|| false,
                |entry| {
                    read += entry.as_bytes().len() as u64;
                },
            )?;
            match (walked.is_end, from) {
                (false, _) => return Ok(Some(walked.to)),
                // From the first entry to the last.
                (true, None) => return Ok(None),
                (true, Some(_)) if read >= most => return Ok(None),
                (true, Some(_)) => from = None,
            }
        }
    }
    /// The last thing before the commit: whether all is still there that stood on the pages
    /// which the transaction has written. If that is not certain, this reads what a save reads
    /// that knows nothing: the list, all counts with the end of each log, and its own log.
    /// **If something of another session can be gone, it reads every log,** and refuses if
    /// one is not whole. Returns whether the pages are what they were thought to be.
    pub fn is_kept(&self, tx: &Transaction<'_>, written: Written) -> Result<bool, Failed> {
        let is_strange = written.is_strange;
        let is_kept = self.stands_still(tx, written)?;
        // Also in a table that this save has nothing to do with.
        if is_strange {
            match damage(tx)? {
                Some((said, false)) => return Err(Failed::File(said)),
                // The next try drops the saved results before it writes anything.
                Some((_, true)) => return Err(Failed::Derived),
                None => {}
            }
        }
        Ok(is_kept)
    }
    fn stands_still(&self, tx: &Transaction<'_>, written: Written) -> Result<bool, Failed> {
        let Written {
            over,
            unread,
            mut sight,
            ..
        } = written;
        // A page of before keeps some of what it had, or it was taken for a free one.
        let is_taken = |page: &Vec<Stands>| page.iter().all(|one| self.is_new(one));
        if unread.iter().any(is_taken) || !self.stand(tx, &over)? {
            sight = Sight::Harmed;
        }
        // A save always writes over the end of its log.
        if sight == Sight::Clear && !over.is_empty() {
            return Ok(true);
        }
        let all = sessions::all(tx)?;
        if !self.is_whole.get() {
            whole(tx, self.known.id, &self.row)?;
        }
        if sight == Sight::Harmed {
            for one in all.iter().filter(|one| one.id != self.known.id) {
                whole(tx, one.id, &super::read_row(tx, one)?)?;
            }
            // What was written there can say the same as before, and has two owners all the same.
            if let Some((said, false)) = damage(tx)? {
                return Err(Failed::File(said));
            }
        }
        ledger::are_counted(tx)?;
        Ok(sight < Sight::Unsure)
    }
    /// Whether this is an entry that this save adds.
    fn is_new(&self, one: &Stands) -> bool {
        let new = self.row.entries - self.entries;
        matches!(one, Stands::Entry { session, number }
            if *session == self.known.id && *number >= new)
    }
    /// Whether each of these is found and is what it was.
    fn stand(&self, tx: &Transaction<'_>, stood: &[Stands]) -> Result<bool, Failed> {
        let mut entries = BTreeSet::new();
        for one in stood {
            match one {
                // It was read above.
                one if self.is_new(one) => {}
                Stands::Entry { session, number } => _ = entries.insert((*session, *number)),
                Stands::Row { session, .. } if *session == self.known.id => {}
                Stands::Row { session, row } => {
                    if !matches!(sessions::one(tx, *session), Ok(is) if is == *row) {
                        return Ok(false);
                    }
                }
            }
        }
        let mut find = tx.prepare_cached(sql::ENTRY)?;
        let mut before = tx.prepare_cached(sql::ENTRY_DIGEST)?;
        let mut last: Option<((i64, u64), Pin)> = None;
        for (session, number) in entries {
            let behind = match (number.checked_sub(1), last) {
                (None, _) => Some(START),
                (Some(n), Some((place, digest))) if place == (session, n) => Some(digest),
                (Some(n), _) => {
                    let place = params![session, n as i64];
                    before.query_row(place, |r| r.get(0)).optional()?
                }
            };
            let columns = |r: &rusqlite::Row<'_>| Ok((r.get::<_, Vec<u8>>(0)?, r.get(1)?));
            let found = find.query_row(params![session, number as i64], columns);
            let (Some(behind), Some((bytes, digest))) = (behind, found.optional()?) else {
                return Ok(false);
            };
            if Entry::read_behind(&behind, number, bytes, digest).is_err() {
                return Ok(false);
            }
            last = Some(((session, number), digest));
        }
        Ok(true)
    }
    /// What the next save through the same repository goes by.
    pub fn left(&self, tx: &Transaction<'_>, read: &Confirmed, held: i64) -> Result<Left, Failed> {
        Ok(Left {
            session: self.known.id,
            row: sessions::one(tx, self.known.id)?,
            cursor: read.cursor,
            held,
            entries: self.row.entries - self.entries..self.row.entries,
            read: read.whole,
            results: doubt::established(tx)?,
        })
    }
}
/// Follow the digests from the first entry to the last. Returns the bytes of all of them.
fn whole(tx: &Transaction<'_>, id: i64, row: &SessionRow) -> Result<u64, Failed> {
    let damaged = |entry| Err(Unread::Damaged { entry }.into());
    let (mut next, mut last, mut bytes) = (0, START, 0);
    let mut walk = tx.prepare_cached(sql::ENTRIES)?;
    let mut rows = walk.query([id])?;
    while let Some(row) = rows.next()? {
        let entry = row.get_ref(1)?.as_blob().unwrap_or_default();
        last = digest(&last, entry);
        if row.get::<_, i64>(0)? as u64 != next || row.get::<_, Pin>(2)? != last {
            return damaged(next);
        }
        next += 1;
        bytes += entry.len() as u64;
    }
    match (next, last) == (row.entries, row.last) {
        true => Ok(bytes),
        false => damaged(next),
    }
}
