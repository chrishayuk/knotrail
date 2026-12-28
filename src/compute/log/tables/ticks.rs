//! One row for every tick: where it ran and which entries count there.
use super::{super::entry::Fact, sql, Failed, Known};
use crate::{
    compute::log::Entry,
    ordered2::wire::{Reader, Writer},
    Error, Id, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const DOMAIN: &[u8] = b"knotrail.tick.4";

/// What a correction does. The numbers are those in the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Counts {
    /// A value stands in place of the result.
    Replaced = 0,
    /// The observation does not count.
    Withdrawn = 1,
}
/// One tick.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TickRow {
    /// The commit it ran on.
    pub commit: Pin,
    /// The number of the entry that observed it.
    pub observed: u64,
    /// Each correction that counts now, with the number of the entry that made
    /// it.
    pub corrections: BTreeMap<(Id, Counts), u64>,
}
impl TickRow {
    pub(super) fn new(commit: Pin, observed: u64) -> Self {
        Self {
            commit,
            observed,
            corrections: BTreeMap::new(),
        }
    }
    fn write(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(&self.commit);
        w.u64(self.observed);
        w.u64(self.corrections.len() as u64);
        for ((id, counts), entry) in &self.corrections {
            w.u64(*id);
            w.byte(*counts as u8);
            w.u64(*entry);
        }
        w.finish()
    }
    pub(super) fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let mut row = Self::new(r.pin()?, r.u64()?);
        for _ in 0..r.u64()? {
            let id = r.u64()?;
            let counts = match r.byte()? {
                0 => Counts::Replaced,
                1 => Counts::Withdrawn,
                _ => return Err(Error::Invalid),
            };
            let last = row.corrections.last_key_value();
            if last.is_some_and(|(last, _)| *last >= (id, counts)) {
                return Err(Error::Invalid);
            }
            row.corrections.insert((id, counts), r.u64()?);
        }
        r.finish()?;
        Ok(row)
    }
    fn apply(&mut self, change: &Change) {
        let place = (change.node, change.counts);
        match change.entry {
            Some(entry) => _ = self.corrections.insert(place, entry),
            None => _ = self.corrections.remove(&place),
        }
    }
}
/// What an entry does to the corrections of a tick.
pub(super) struct Change {
    node: Id,
    counts: Counts,
    /// The entry that counts from now on, or None if nothing does.
    entry: Option<u64>,
}
/// Digests of rows added up, each as four words of 64 bits that wrap around.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Sum(pub [u64; 4]);
impl Sum {
    fn each(&mut self, digest: &Pin, change: fn(u64, u64) -> u64) {
        for (sum, word) in self.0.iter_mut().zip(digest.as_chunks().0) {
            *sum = change(*sum, u64::from_le_bytes(*word));
        }
    }
    /// Its words behind each other.
    pub fn write(&self) -> Pin {
        let mut bytes = [0; 32];
        for (into, word) in bytes.as_chunks_mut().0.iter_mut().zip(self.0) {
            *into = word.to_le_bytes();
        }
        bytes
    }
    pub fn read(bytes: &Pin) -> Self {
        let mut sum = Self::default();
        sum.add(bytes);
        sum
    }
    pub fn add(&mut self, digest: &Pin) {
        self.each(digest, u64::wrapping_add);
    }
    pub fn take(&mut self, digest: &Pin) {
        self.each(digest, u64::wrapping_sub);
    }
}
/// The digest covers the beginning of the log, so a row of another session does
/// not pass.
fn digest(begin: &Pin, tick: u64, content: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN);
    let h = h.chain_update(begin).chain_update(tick.to_le_bytes());
    h.chain_update(content).finalize().into()
}
/// What a row says and its digest. None if there is none or it is damaged.
pub(super) fn find(
    tx: &Connection,
    known: &Known,
    tick: u64,
) -> Result<Option<(TickRow, Pin)>, Failed> {
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    let found: Option<(Vec<u8>, Pin)> = tx
        .prepare_cached(sql::TICK)?
        .query_row(params![known.id, tick as i64], columns)
        .optional()?;
    let whole = found.filter(|(bytes, is)| digest(&known.begin, tick, bytes) == *is);
    Ok(whole.and_then(|(bytes, is)| Some((TickRow::read(&bytes).ok()?, is))))
}
/// Returns the digest, or None if nobody finds the row. SQLite says that it was written
/// also if the table is out of order and no search comes past it.
fn put(
    tx: &Transaction<'_>,
    known: &Known,
    tick: u64,
    row: &TickRow,
) -> Result<Option<Pin>, Failed> {
    let bytes = row.write();
    let digest = digest(&known.begin, tick, &bytes);
    tx.prepare_cached(sql::SET_TICK)?
        .execute(params![known.id, tick as i64, bytes, digest])?;
    let found = find(tx, known, tick)?;
    Ok(found.map(|(_, is)| is).filter(|is| *is == digest))
}
/// How many rows there are from this tick on.
fn count(tx: &Transaction<'_>, known: &Known, first: u64) -> Result<u64, Failed> {
    let mut count = tx.prepare_cached(sql::COUNT_TICKS)?;
    let count: i64 = count.query_row([known.id, first as i64], |r| r.get(0))?;
    Ok(count as u64)
}
/// Drop every row of a session, wherever it stands, and put those of others in order.
fn forget(tx: &Transaction<'_>, known: &Known) -> Result<(), Failed> {
    let others = {
        let mut find = tx.prepare(sql::TICKS_OF_OTHERS)?;
        let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
        let others = find.query_map([known.id], columns)?;
        others.collect::<rusqlite::Result<Vec<(i64, i64, Vec<u8>, Pin)>>>()?
    };
    tx.execute_batch(sql::FORGET_TICKS)?;
    let mut keep = tx.prepare(sql::KEEP_TICK)?;
    for (session, tick, content, digest) in others {
        keep.execute(params![session, tick, content, digest])?;
    }
    Ok(())
}
/// What entries change in the rows of ticks.
#[derive(Default)]
pub(super) struct Changes {
    /// New ticks, with the entry that observed each.
    pub observed: BTreeMap<u64, u64>,
    pub corrected: BTreeMap<u64, Vec<Change>>,
    /// The first tick that one of the entries can have led to another commit. None if
    /// they can move no tick that was there.
    reach: Option<u64>,
}
/// What the saved rows of ticks were before a save.
#[derive(Default)]
pub(super) struct Before {
    pub ticks: u64,
    pub sum: Sum,
    /// Whether only these rows say what the ticks ran on, because whoever saves now
    /// could have learned something else.
    pub is_needed: bool,
}
impl Changes {
    /// What an occurrence learns at a tick holds from the next one on.
    fn reach(&mut self, tick: u64) {
        self.reach = Some(self.reach.map_or(tick, |first| first.min(tick)));
    }
    /// Whether an entry can have led this tick to another commit.
    fn explains(&self, tick: u64) -> bool {
        self.reach.is_some_and(|first| first <= tick)
    }
    pub fn note(&mut self, entry: &Entry) -> Result<(), Failed> {
        let number = Some(entry.number());
        let (tick, node, counts, entry) = match entry.fact()? {
            Fact::Observe { tick, .. } => {
                self.observed.insert(tick, entry.number());
                return Ok(());
            }
            Fact::Replace { tick, node, value } => (
                tick,
                node,
                Counts::Replaced,
                number.filter(|_| value.is_some()),
            ),
            Fact::Withdraw { tick, node } => (tick, node, Counts::Withdrawn, number),
            Fact::Reinstate { tick, node } => (tick, node, Counts::Withdrawn, None),
            Fact::Revise { from, .. } => {
                self.reach(from);
                return Ok(());
            }
            Fact::Rebase { .. } => {
                self.reach(0);
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.reach(tick + 1);
        self.corrected.entry(tick).or_default().push(Change {
            node,
            counts,
            entry,
        });
        Ok(())
    }
    fn apply(&self, tick: u64, row: &mut TickRow) {
        let changes = self.corrected.get(&tick);
        changes.into_iter().flatten().for_each(|c| row.apply(c));
    }
    /// Write the rows of these ticks again and of all new ones. None if a row
    /// that this builds on is missing or damaged, or names another commit and no
    /// entry explains it. Then some may be written, and [`Changes::put_all`] has to
    /// follow.
    pub fn put(
        &self,
        tx: &Transaction<'_>,
        known: &Known,
        mut sum: Sum,
        moved: impl Iterator<Item = u64>,
        commit: impl Fn(u64) -> Option<Pin>,
    ) -> Result<Option<Sum>, Failed> {
        let mut ticks: Vec<u64> = moved.chain(self.corrected.keys().copied()).collect();
        ticks.sort_unstable();
        ticks.dedup();
        for tick in ticks {
            if self.observed.contains_key(&tick) {
                continue;
            }
            let Some((mut row, digest)) = find(tx, known, tick)? else {
                return Ok(None);
            };
            let before = row.clone();
            row.commit = commit(tick).ok_or(Error::Missing)?;
            if row.commit != before.commit && !self.explains(tick) {
                return Ok(None);
            }
            self.apply(tick, &mut row);
            if row != before {
                let Some(now) = put(tx, known, tick, &row)? else {
                    return Ok(None);
                };
                sum.take(&digest);
                sum.add(&now);
            }
        }
        for (tick, observed) in &self.observed {
            let row = self.row(*tick, *observed, &commit)?;
            let Some(now) = put(tx, known, *tick, &row)? else {
                return Ok(None);
            };
            sum.add(&now);
        }
        let first = self.observed.first_key_value();
        let before = first.map_or(0, |(first, _)| first.saturating_sub(1));
        let all = self
            .observed
            .last_key_value()
            .map_or(0, |(last, _)| last + 1);
        // A search can put a row where nobody finds it who reads all of them.
        let is_there = all == 0 || count(tx, known, before)? == all - before;
        Ok(is_there.then_some(sum))
    }
    /// The row of a tick, if these are the changes of a whole log.
    pub fn row(
        &self,
        tick: u64,
        observed: u64,
        commit: impl Fn(u64) -> Option<Pin>,
    ) -> Result<TickRow, Failed> {
        let mut row = TickRow::new(commit(tick).ok_or(Error::Missing)?, observed);
        self.apply(tick, &mut row);
        Ok(row)
    }
    /// Make every row from the changes of a whole log, of which only the given ones
    /// are new.
    ///
    /// Refused as [`Failed::Moved`] if a saved tick would run on another commit and no
    /// new entry explains it. If a row is lost, nothing can be compared. Then this is
    /// refused too if only the rows can tell, and otherwise all are made again.
    pub fn put_all(
        &self,
        tx: &Transaction<'_>,
        known: &Known,
        new: &Self,
        before: &Before,
        commit: impl Fn(u64) -> Option<Pin>,
    ) -> Result<Sum, Failed> {
        let (mut sum, mut saved) = (Sum::default(), Sum::default());
        let (mut lost, mut moved) = (None, None);
        let mut rows = vec![];
        for (tick, observed) in &self.observed {
            let row = self.row(*tick, *observed, &commit)?;
            let found = find(tx, known, *tick)?;
            if *tick < before.ticks {
                match &found {
                    None => lost = lost.or(Some(*tick)),
                    Some((is, digest)) => {
                        saved.add(digest);
                        if is.commit != row.commit && !new.explains(*tick) {
                            moved = moved.or(Some((*tick, is.commit, row.commit)));
                        }
                    }
                }
            }
            let digest = found.filter(|(is, _)| *is == row).map(|(_, digest)| digest);
            rows.push((*tick, row, digest));
        }
        let is_whole = lost.is_none() && saved == before.sum;
        match moved {
            Some((tick, saved, given)) if is_whole => {
                return Err(Failed::Moved { tick, saved, given })
            }
            _ if !is_whole && before.is_needed && !new.explains(0) => {
                return Err(lost.map_or(Failed::Ticks, Failed::Tick))
            }
            _ => {}
        }
        let mut are_found = is_whole;
        for (tick, row, digest) in &rows {
            let now = digest.map_or_else(|| put(tx, known, *tick, row), |is| Ok(Some(is)))?;
            now.iter().for_each(|now| sum.add(now));
            are_found &= now.is_some();
        }
        let ticks = self.observed.len() as u64;
        tx.execute(sql::DROP_TICKS, params![known.id, ticks as i64])?;
        if !are_found || count(tx, known, 0)? != ticks {
            // An old row can be where no search finds it, beside the new one.
            forget(tx, known)?;
            sum = Sum::default();
            for (tick, row, _) in &rows {
                sum.add(&put(tx, known, *tick, row)?.ok_or(Failed::Tick(*tick))?);
            }
        }
        Ok(sum)
    }
}
