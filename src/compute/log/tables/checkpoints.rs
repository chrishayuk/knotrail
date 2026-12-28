//! Rows of checkpoints, and what receipts say against them.
use super::{digest, entry, known, sql, Failed, Known, SessionRow};
use crate::{
    compute::log::{Checkpoint, Entry, Fact, Log},
    Error, Pin,
};
use rusqlite::{params, Connection, Transaction};

/// Keep a checkpoint with a saved log. Its entry has to be saved already, in this
/// transaction or an earlier one.
///
/// Refused as [`Error::Missing`] if no entry names it.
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
    Ok(())
}
/// Put every whole row of a checkpoint with its log.
pub(super) fn attach_all(tx: &Transaction<'_>, known: &Known, log: &mut Log) -> Result<(), Failed> {
    let mut statement = tx.prepare_cached(sql::CHECKPOINTS)?;
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    for found in statement.query_map([known.id], columns)? {
        let (number, bytes): (i64, Vec<u8>) = found?;
        let entry = usize::try_from(number).ok();
        let entry = entry.and_then(|number| log.entries.get(number));
        let Some(Ok(Fact::Checkpoint { checkpoint, .. })) = entry.map(Entry::fact) else {
            continue;
        };
        if let Ok(checkpoint) = Checkpoint::read(bytes, checkpoint) {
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
