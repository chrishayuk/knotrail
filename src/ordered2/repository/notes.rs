//! What somebody wanted to remember about commits.
use super::{
    seal::{self, Row, Tally},
    sql, Note,
};
use crate::{
    ordered2::{Damage, Failure},
    pin, Error, Pin,
};
use rusqlite::{params, Connection, Transaction};

/// Kinds that begin like this are the engine's own word.
const OURS: &str = "knotrail.";
/// Where a repository comes from that was put in order.
pub(super) const RECOVERED: &str = "knotrail.recovered";

fn digest(sequence: i64, kind: &str, pin: &Pin) -> Pin {
    let row = Row::of("knotrail_note").number(sequence).text(kind);
    row.blob(pin).digest()
}
/// Refuse what only the engine may say. Ask before anything is written.
pub(super) fn may_say(notes: &[Note]) -> Result<(), Failure> {
    match notes.iter().find(|note| note.kind.starts_with(OURS)) {
        Some(note) => Err(Failure::Reserved(note.kind.clone())),
        None => Ok(()),
    }
}
/// The number of the last note. None was ever taken out, so it is how many there are. If
/// it is not, the rows are out of order or some are lost, and another one could get the
/// number of one that is there. The list could not be put in order then.
fn last(tx: &Transaction<'_>, count: i64) -> Result<i64, Failure> {
    let last = tx.prepare_cached(sql::LAST_NOTE)?;
    let last: i64 = { last }.query_row([], |r| r.get(0))?;
    seal::one_row(usize::from(last == count), Damage::Notes)?;
    Ok(last)
}
/// Keep them. An equal one is kept once, unless the index that finds it is damaged.
/// Then it can be there twice.
pub(super) fn add(tx: &Transaction<'_>, notes: &[Note]) -> Result<(), Failure> {
    if notes.is_empty() {
        return Ok(());
    }
    let (mut by, mut held) = (Tally::default(), vec![]);
    let mut count = last(tx, seal::rows(tx, Damage::Notes)?)?;
    let mut add = tx.prepare_cached(sql::ADD_NOTE)?;
    for note in notes {
        let id = pin(&note.data);
        match add.execute(params![count + 1, note.kind, id, note.data])? {
            0 => held.push((&note.kind, id)),
            _ => {
                count = last(tx, count + 1)?;
                by.add(&digest(count, &note.kind, &id));
            }
        }
    }
    seal::change(tx, Damage::Notes, by)?;
    // An index said that these are here already. The table has to say it too.
    let is_held = |all: Vec<Held>| {
        let has = |(kind, id)| all.iter().any(|held| (&held.kind, held.pin) == (kind, id));
        held.iter().copied().all(has)
    };
    match held.is_empty() || is_held(all(tx, None)?) {
        true => Ok(()),
        false => Err(Failure::Damaged(Damage::Notes)),
    }
}
struct Held {
    kind: String,
    pin: Pin,
    /// Only of the kind that was asked for.
    data: Option<Vec<u8>>,
}
/// All of them, oldest first, compared with what there has to be.
fn all(db: &Connection, kind: Option<&str>) -> Result<Vec<Held>, Failure> {
    let mut stmt = db.prepare_cached(sql::NOTES)?;
    let rows = stmt.query_map([kind], |r| {
        let (pin, data) = (r.get(2)?, r.get(3)?);
        let kind = r.get(1)?;
        Ok((r.get(0)?, Held { kind, pin, data }))
    })?;
    let (mut found, mut notes) = (Tally::default(), vec![]);
    let mut sequences = vec![];
    for row in rows {
        let (sequence, note) = row?;
        found.add(&digest(sequence, &note.kind, &note.pin));
        sequences.push(sequence);
        notes.push(note);
    }
    seal::in_order(&sequences, Damage::Notes)?;
    seal::compare(db, Damage::Notes, found)?;
    Ok(notes)
}
/// Refuse a damaged table.
pub(super) fn check(db: &Connection) -> Result<(), Failure> {
    all(db, None).map(|_| ())
}
/// Refuse a damaged table, and content that does not have its digest. The sums do not
/// cover the content.
pub(super) fn check_content(db: &Connection) -> Result<(), Failure> {
    check(db)?;
    let mut stmt = db.prepare(sql::NOTE_CONTENTS)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if pin(row.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?) != row.get::<_, Pin>(0)? {
            return Err(Failure::Damaged(Damage::Notes));
        }
    }
    Ok(())
}
/// The content of all notes of one kind, oldest first.
pub(super) fn of(db: &Connection, kind: &str) -> Result<Vec<Vec<u8>>, Failure> {
    let mut found = vec![];
    for note in all(db, Some(kind))? {
        match note.data {
            Some(data) if pin(&data) != note.pin => return Err(Error::Damaged.into()),
            data => found.extend(data),
        }
    }
    Ok(found)
}
