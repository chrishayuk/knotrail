//! The list of saved sessions. What they are is known to `compute::tables`, and a
//! program that cannot run them can still say whether one is missing.
use super::{
    meta::{recognise, Recognised, SESSIONS},
    seal::{self, Row, Tally},
    sql,
};
use crate::{
    database::has_table,
    ordered2::{Damage, Failure},
    Pin,
};
use rusqlite::Connection;

const TABLE: &str = "knotrail_session";
/// Of the feature.
#[cfg(feature = "compute")]
const VERSION: i64 = 1;

/// The digest covers the content of the session, so an older row that was whole is
/// noticed too.
pub(crate) struct Listed {
    pub id: i64,
    pub name: String,
    pub format: i64,
    pub digest: Pin,
}
impl Listed {
    fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            name: r.get(1)?,
            format: r.get(2)?,
            digest: r.get(3)?,
        })
    }
    fn row(&self) -> Pin {
        let row = Row::of(TABLE).number(self.id).text(&self.name);
        row.number(self.format).blob(&self.digest).digest()
    }
}
/// Whether something says what the table has to hold. A database that is no
/// repository has only the digests of the rows.
pub(crate) fn is_sealed(db: &Connection) -> Result<bool, Failure> {
    Ok(recognise(db)? == Recognised::Repository)
}
/// Whether sessions can be saved here. A repository says it itself, so a lost table
/// does not look as if there had never been one.
pub(crate) fn are_kept(db: &Connection) -> Result<bool, Failure> {
    Ok(match is_sealed(db)? {
        true => db.query_row(sql::HAS_FEATURE, [SESSIONS], |r| r.get(0))?,
        false => has_table(db, TABLE)?,
    })
}
/// All of them, compared with what there has to be. That one is not there is only
/// ever said of these rows.
pub(crate) fn all(db: &Connection) -> Result<Vec<Listed>, Failure> {
    let is_sealed = is_sealed(db)?;
    if is_sealed && !has_table(db, TABLE)? {
        return Err(Failure::Damaged(Damage::Sessions));
    }
    let mut stmt = db.prepare_cached(sql::SESSIONS)?;
    let all = stmt.query_map([], Listed::read)?;
    let all = all.collect::<rusqlite::Result<Vec<_>>>()?;
    if is_sealed {
        let mut found = Tally::default();
        all.iter().for_each(|one| found.add(&one.row()));
        seal::compare(db, Damage::Sessions, found)?;
    }
    Ok(all)
}
/// Refuse a damaged list, if there is one.
pub(super) fn check(db: &Connection) -> Result<(), Failure> {
    match are_kept(db)? {
        true => all(db).map(drop),
        false => Ok(()),
    }
}
/// What the row of a session adds to the sum now.
#[cfg(feature = "compute")]
pub(crate) fn one(db: &Connection, id: i64) -> rusqlite::Result<Pin> {
    let mut stmt = db.prepare_cached(sql::ONE_SESSION)?;
    Ok(stmt.query_row([id], Listed::read)?.row())
}
/// A row was added, or changed from what [`one`] said before.
#[cfg(feature = "compute")]
pub(crate) fn changed(tx: &Connection, before: Option<Pin>, id: i64) -> Result<(), Failure> {
    if !is_sealed(tx)? {
        return Ok(());
    }
    let mut by = Tally::default();
    before.iter().for_each(|digest| by.take(digest));
    by.add(&one(tx, id)?);
    seal::change(tx, Damage::Sessions, by)
}
/// The tables were made. A repository says from then on that it has them, and whoever
/// does not know them may read it and not write to it.
#[cfg(feature = "compute")]
pub(crate) fn begin(tx: &Connection) -> Result<(), Failure> {
    if !is_sealed(tx)? {
        return Ok(());
    }
    tx.execute(
        sql::ADD_FEATURE,
        rusqlite::params![SESSIONS, VERSION, "write"],
    )?;
    seal::begin(tx, Damage::Sessions)
}
