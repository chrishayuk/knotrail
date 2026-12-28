//! Rows of checkpoints, and what receipts say against them.
use super::{digest, entry, find_in, known, known_as, sql, whole, Failed, Known, SessionRow};
use crate::{
    compute::log::{checkpoint, Checkpoint, Entry, Fact, Kind, Log},
    ordered2::sessions::{self, Listed},
    Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::collections::BTreeMap;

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
    keep_in(tx, (lineage, name, false), checkpoint)
}
/// The same in a save, which knows whether it has [`seen`](super::seen) the session.
pub(in crate::compute) fn keep_in(
    tx: &Transaction<'_>,
    (lineage, name, is_seen): (&Pin, &str, bool),
    checkpoint: &Checkpoint,
) -> Result<(), Failed> {
    let found = find_in(tx, is_seen, name)?.ok_or(Error::Missing)?;
    let (known, row) = known_as(tx, lineage, name, found)?;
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
/// The entries of a log that name a checkpoint, and its digest.
fn marks(log: &Log) -> Vec<(u64, Pin)> {
    let named = |entry: &Entry| match entry.fact() {
        Ok(Fact::Checkpoint { checkpoint, .. }) => Some((entry.number(), checkpoint)),
        _ => None,
    };
    let entries = log.entries.iter();
    let marks = entries.filter(|entry| entry.kind() == Kind::Checkpoint);
    marks.filter_map(named).collect()
}
/// One that is not what the log says, by the row of its session, its entry and the name of
/// the session. Its row is lost, or has another content, or no entry names it.
pub(crate) type Unfit = (i64, u64, String);
/// All of these, in all sessions. A row of no session is refused, since a session was lost
/// with it.
pub(crate) fn unfit(
    tx: &Transaction<'_>,
    lineage: &Pin,
) -> Result<Vec<Unfit>, (Option<String>, Failed)> {
    let all = sessions::all(tx).map_err(|e| (None, Failed::from(e)))?;
    let (mut names, mut named) = (BTreeMap::new(), BTreeMap::new());
    for Listed { name, .. } in all {
        let read = || {
            let (known, row) = known(tx, lineage, &name)?.ok_or(Failed::Session)?;
            Ok((known.id, marks(&whole(tx, known.id, &row, &|| false)?.0)))
        };
        let (id, marks) = read().map_err(|why| (Some(name.clone()), why))?;
        named.extend(marks.into_iter().map(|(entry, pin)| ((id, entry), pin)));
        names.insert(id, name);
    }
    let mut unfit = vec![];
    let mut read = || {
        let mut statement = tx.prepare(sql::EVERY_CHECKPOINT)?;
        let mut rows = statement.query([])?;
        while let Some(r) = rows.next()? {
            let (id, entry, content): (i64, i64, Vec<u8>) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let place = (id, entry as u64);
            if !names.contains_key(&id) {
                return Err(Failed::Session);
            }
            if named.remove(&place) != Some(checkpoint::digest(&content)) {
                unfit.push(place);
            }
        }
        Ok(())
    };
    read().map_err(|why| (None, why))?;
    unfit.extend(named.into_keys());
    unfit.sort_unstable();
    let unfit = unfit.into_iter();
    Ok(unfit
        .map(|(id, entry)| (id, entry, names[&id].clone()))
        .collect())
}
/// Put every whole row of a checkpoint with its log.
pub(super) fn attach_all(tx: &Transaction<'_>, known: &Known, log: &mut Log) -> Result<(), Failed> {
    for (number, checkpoint) in marks(log) {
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
