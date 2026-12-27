//! One row for every tick: where it ran and which entries count there.
use super::{super::entry::Fact, sql, Failed, Known};
use crate::{
    compute::log::Entry,
    ordered2::wire::{Reader, Writer},
    Error, Id, Pin,
};
use rusqlite::{params, OptionalExtension, Transaction};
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
    fn read(bytes: &[u8]) -> Result<Self, Error> {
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
    tx: &Transaction<'_>,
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
/// The commit of every tick, or nothing unless every row is there and all of them
/// add up to what the row of the session says. One row does not say whether it is
/// from an earlier save, so none counts by itself.
pub(super) fn ran(
    tx: &Transaction<'_>,
    known: &Known,
    (ticks, sum): (u64, Sum),
) -> Result<BTreeMap<u64, Pin>, Failed> {
    let mut statement = tx.prepare_cached(sql::TICKS)?;
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    let (mut ran, mut added) = (BTreeMap::new(), Sum::default());
    for found in statement.query_map([known.id], columns)? {
        let (tick, bytes, is): (i64, Vec<u8>, Pin) = found?;
        let tick = tick as u64;
        if digest(&known.begin, tick, &bytes) == is {
            ran.extend(TickRow::read(&bytes).ok().map(|row| (tick, row.commit)));
        }
        added.add(&is);
    }
    let is_whole = added == sum && ran.len() as u64 == ticks && ran.keys().copied().eq(0..ticks);
    Ok(if is_whole { ran } else { BTreeMap::new() })
}
fn put(tx: &Transaction<'_>, known: &Known, tick: u64, row: &TickRow) -> Result<Pin, Failed> {
    let bytes = row.write();
    let digest = digest(&known.begin, tick, &bytes);
    tx.prepare_cached(sql::SET_TICK)?
        .execute(params![known.id, tick as i64, bytes, digest])?;
    Ok(digest)
}
/// What entries change in the rows of ticks.
#[derive(Default)]
pub(super) struct Changes {
    /// New ticks, with the entry that observed each.
    pub observed: BTreeMap<u64, u64>,
    pub corrected: BTreeMap<u64, Vec<Change>>,
}
impl Changes {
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
            _ => return Ok(()),
        };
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
    /// that this builds on is missing or damaged. Then some may be written, and
    /// [`Changes::put_all`] has to follow.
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
            self.apply(tick, &mut row);
            if row != before {
                sum.take(&digest);
                sum.add(&put(tx, known, tick, &row)?);
            }
        }
        for (tick, observed) in &self.observed {
            let row = self.row(*tick, *observed, &commit)?;
            sum.add(&put(tx, known, *tick, &row)?);
        }
        Ok(Some(sum))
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
    /// Make every row from the changes of a whole log.
    pub fn put_all(
        &self,
        tx: &Transaction<'_>,
        known: &Known,
        commit: impl Fn(u64) -> Option<Pin>,
    ) -> Result<Sum, Failed> {
        let mut sum = Sum::default();
        for (tick, observed) in &self.observed {
            let row = self.row(*tick, *observed, &commit)?;
            sum.add(&match find(tx, known, *tick)? {
                Some((is, digest)) if is == row => digest,
                _ => put(tx, known, *tick, &row)?,
            });
        }
        let ticks = self.observed.len() as i64;
        tx.execute(sql::DROP_TICKS, params![known.id, ticks])?;
        Ok(sum)
    }
}
