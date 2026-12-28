//! Rows of checkpoints, and what receipts say against them.
use super::{digest, entry, known, sql, Failed, Known, SessionRow};
use crate::{
    compute::log::{Checkpoint, Entry, Fact, Kind, Log},
    Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};

/// Keep a checkpoint with a saved log. Its entry has to be saved already, in this
/// transaction or an earlier one.
///
/// Refused as [`Error::Missing`] if no entry names it, and as [`Failed::Checkpoint`]
/// if it cannot be found after the write.
pub fn keep(
    tx: &Transaction<'_>,
    lineage: &Pin,
    name: &str,
    checkpoint: &Checkpoint,
) -> Result<(), Failed> {
    let (known, row) = known(tx, lineage, name)?.ok_or(Error::Missing)?;
    // It stands on the entry before the one that names it.
    let number = checkpoint.on.0 + 1;
    if number >= row.entries {
        return Err(Error::Missing.into());
    }
    let entry = entry(tx, known.id, &row, number)?;
    match entry.fact()? {
        Fact::Checkpoint { checkpoint: is, .. } if is == checkpoint.digest() => {}
        _ => return Err(Error::Missing.into()),
    }
    let columns = params![known.id, number as i64, checkpoint.as_bytes()];
    tx.prepare_cached(sql::ADD_CHECKPOINT)?.execute(columns)?;
    // In a damaged table a row can be added where no search comes past, and SQLite
    // counts it as written all the same. So this searches as every reader does.
    let written = find(tx, &known, number)?;
    match written.as_deref() == Some(checkpoint.as_bytes()) {
        true => Ok(()),
        false => Err(Failed::Checkpoint(number)),
    }
}
fn find(tx: &Connection, known: &Known, number: u64) -> Result<Option<Vec<u8>>, Failed> {
    let mut statement = tx.prepare_cached(sql::CHECKPOINT)?;
    let found = statement.query_row(params![known.id, number as i64], |r| r.get(0));
    Ok(found.optional()?)
}
/// Put every whole row of a checkpoint with its log.
pub(super) fn attach_all(tx: &Transaction<'_>, known: &Known, log: &mut Log) -> Result<(), Failed> {
    let named = |entry: &Entry| match entry.fact() {
        Ok(Fact::Checkpoint { checkpoint, .. }) => Some((entry.number(), checkpoint)),
        _ => None,
    };
    let entries = log.entries.iter();
    let marks = entries.filter(|entry| entry.kind() == Kind::Checkpoint);
    let marks: Vec<(u64, Pin)> = marks.filter_map(named).collect();
    for (number, checkpoint) in marks {
        let found = find(tx, known, number)?;
        if let Some(Ok(checkpoint)) = found.map(|bytes| Checkpoint::read(bytes, checkpoint)) {
            // One that does not belong here is as good as lost.
            _ = log.attach(checkpoint);
        }
    }
    Ok(())
}
/// How many receipts in all logs found a difference. None if the row of a session
/// is damaged, so that this is not known.
pub(super) fn refuted(tx: &Connection) -> Result<Option<u64>, Failed> {
    let mut statement = tx.prepare_cached(sql::ALL_SESSIONS)?;
    let mut rows = statement.query([])?;
    let mut sum = 0;
    while let Some(r) = rows.next()? {
        let (content, name, is): (Vec<u8>, String, Pin) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let row = SessionRow::read(&content);
        match row.ok().filter(|_| digest(&name, &content) == is) {
            Some(row) => sum += row.refuted,
            None => return Ok(None),
        }
    }
    Ok(Some(sum))
}
