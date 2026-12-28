//! The list of saved sessions. What they are is known to `compute::tables`, and a
//! program that cannot run them can still say whether one is missing.
use super::{
    meta::{recognise, Recognised, SESSIONS},
    seal::{self, Row, Tally, META},
    sql,
};
use crate::{
    database::has_table,
    ordered2::{Damage, Failure},
    Pin,
};
use rusqlite::Connection;
#[cfg(feature = "compute")]
use rusqlite::OptionalExtension;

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
    /// What it adds to the sum.
    pub fn row(&self) -> Pin {
        let row = Row::of(TABLE).number(self.id).text(&self.name);
        row.number(self.format).blob(&self.digest).digest()
    }
}
/// Whether something says what the table has to hold. A database that is no
/// repository has only the digests of the rows. One that has lost its mark is still
/// a repository, and [`seal::check`] refuses it.
pub(crate) fn is_sealed(db: &Connection) -> Result<bool, Failure> {
    Ok(recognise(db)? == Recognised::Repository || has_table(db, META)?)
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
        let numbers: Vec<i64> = all.iter().map(|one| one.id).collect();
        seal::in_order(&numbers, Damage::Sessions)?;
        let mut found = Tally::default();
        all.iter().for_each(|one| found.add(&one.row()));
        seal::compare(db, Damage::Sessions, found)?;
    }
    Ok(all)
}
/// The row of this name, compared with nothing. If a search finds none, only [`all`] can
/// say that there is none.
#[cfg(feature = "compute")]
pub(crate) fn named(db: &Connection, name: &str) -> Result<Option<Listed>, Failure> {
    let mut stmt = db.prepare_cached(sql::NAMED_SESSION)?;
    let found = stmt.query_row([name], Listed::read).optional()?;
    Ok(found.filter(|one| one.name == name))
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
pub(crate) fn one(db: &Connection, id: i64) -> Result<Pin, Failure> {
    let mut stmt = db.prepare_cached(sql::ONE_SESSION)?;
    let found = stmt.query_row([id], Listed::read).optional()?;
    found
        .map(|one| one.row())
        .ok_or(Failure::Damaged(Damage::Sessions))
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
    let row = rusqlite::params![SESSIONS, VERSION, "write"];
    // One that is there already has lost its table.
    seal::one_row(tx.execute(sql::ADD_FEATURE, row)?, Damage::Sessions)?;
    seal::begin(tx, Damage::Sessions)
}
