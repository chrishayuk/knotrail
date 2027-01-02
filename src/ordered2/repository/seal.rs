//! What a repository has to hold in the tables that name things.
//!
//! `knotrail_sum` has the number of their rows and the sum of the digests of these.
//! The digest in `knotrail_meta` covers that, the features and the packs. Whoever
//! changes any of it renews the digest in the same transaction, and compares it
//! before. Nothing is ever added up again from the rows to put a difference right,
//! because that would hide the damage.
#[cfg(feature = "compute")]
use super::{heads, notes, sessions};
use super::{
    meta::{recognise, Recognised},
    sql,
};
use crate::{
    ordered2::{sum::Sum, Damage, Failure},
    pin, Pin,
};
use rusqlite::{params, Connection, OptionalExtension};

pub(super) const META: &str = "knotrail_meta";

/// The digest of a row. The name of its table comes first, and every text and blob
/// has its length in front.
#[derive(Default)]
pub(crate) struct Row(Vec<u8>);
impl Row {
    pub fn of(table: &str) -> Self {
        Self::default().text(table)
    }
    pub fn number(mut self, number: i64) -> Self {
        self.0.extend(number.to_le_bytes());
        self
    }
    pub fn blob(self, bytes: &[u8]) -> Self {
        let mut row = self.number(bytes.len() as i64);
        row.0.extend(bytes);
        row
    }
    pub fn text(self, text: &str) -> Self {
        self.blob(text.as_bytes())
    }
    pub fn digest(self) -> Pin {
        pin(&self.0)
    }
}
/// How many rows, and the sum of their digests. Of a change it is the difference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    rows: i64,
    sum: Sum,
}
impl Tally {
    pub fn add(&mut self, digest: &Pin) {
        self.rows = self.rows.wrapping_add(1);
        self.sum.add(digest);
    }
    pub fn take(&mut self, digest: &Pin) {
        self.rows = self.rows.wrapping_sub(1);
        self.sum.take(digest);
    }
}
pub(super) fn name(part: Damage) -> &'static str {
    match part {
        Damage::Repository => META,
        Damage::Branches => "heads",
        Damage::Notes => "notes",
        Damage::Sessions => "sessions",
        // It has no sum, since every object has its digest.
        Damage::Segments => "segments",
    }
}
fn kept(db: &Connection, part: Damage) -> Result<Tally, Failure> {
    let columns = |r: &rusqlite::Row<'_>| {
        let (rows, sum) = (r.get(0)?, Sum::read(&r.get(1)?));
        Ok(Tally { rows, sum })
    };
    let mut stmt = db.prepare_cached(sql::SUM)?;
    let found = stmt.query_row([name(part)], columns).optional()?;
    found.ok_or(Failure::Damaged(Damage::Repository))
}
/// How many rows a table has to have.
pub(super) fn rows(db: &Connection, part: Damage) -> Result<i64, Failure> {
    Ok(kept(db, part)?.rows)
}
/// What a part has to hold, as one digest. Two that are equal had the same rows.
#[cfg(feature = "compute")]
pub(crate) fn pin_of(db: &Connection, part: Damage) -> Result<Pin, Failure> {
    let Tally { rows, sum } = kept(db, part)?;
    Ok(Row::of(name(part)).number(rows).blob(&sum.write()).digest())
}
/// Refuse a table if this is not what it has to hold. Until then, nothing that was
/// read in it says anything, also not that something is missing.
pub(crate) fn compare(db: &Connection, part: Damage, found: Tally) -> Result<(), Failure> {
    match kept(db, part)? == found {
        true => Ok(()),
        false => Err(Failure::Damaged(part)),
    }
}
/// Give a write up that did not change the one row that it is about. SQLite searches
/// for it, and in a damaged table a search can miss a row that a read of everything
/// has found. Without this the write would be acknowledged and not be there.
pub(crate) fn one_row(changed: usize, part: Damage) -> Result<(), Failure> {
    match changed {
        1 => Ok(()),
        _ => Err(Failure::Damaged(part)),
    }
}
/// The rows come in the order of what tells them apart, which the sum does not show.
/// Out of order they would be read in another one than they were written.
pub(crate) fn in_order<T: PartialOrd>(rows: &[T], part: Damage) -> Result<(), Failure> {
    match rows.windows(2).all(|two| two[0] < two[1]) {
        true => Ok(()),
        false => Err(Failure::Damaged(part)),
    }
}
/// Keep the sum of a part from now on. It has no rows yet.
pub(crate) fn begin(tx: &Connection, part: Damage) -> Result<(), Failure> {
    let added = tx.execute(sql::ADD_SUM, params![name(part), 0, [0u8; 32]])?;
    one_row(added, Damage::Repository)
}
/// Rows were added to a table or taken out of it, or changed, which is both.
pub(crate) fn change(tx: &Connection, part: Damage, by: Tally) -> Result<(), Failure> {
    if by == Tally::default() {
        return Ok(());
    }
    let mut now = kept(tx, part)?;
    now.rows = now.rows.wrapping_add(by.rows);
    now.sum.add(&by.sum.write());
    let row = params![name(part), now.rows, now.sum.write()];
    let set = tx.prepare_cached(sql::SET_SUM)?.execute(row)?;
    one_row(set, Damage::Repository)
}
/// The digest that is there, and the one that fits everything else.
fn digests(db: &Connection) -> Result<(Pin, Pin), Failure> {
    digests_with(db, sql::SUMS)
}
/// The same with these of the sums.
fn digests_with(db: &Connection, sums: &str) -> Result<(Pin, Pin), Failure> {
    let mut stmt = db.prepare_cached(sql::META)?;
    let mut rows = stmt.query([])?;
    let damaged = Failure::Damaged(Damage::Repository);
    let Some(r) = rows.next()? else {
        return Err(damaged);
    };
    let all = Row::of(META).number(r.get(0)?);
    let all = all.blob(&r.get::<_, Pin>(1)?).blob(&r.get::<_, Pin>(2)?);
    let mut all = all.number(r.get(3)?);
    let is = r.get(4)?;
    if rows.next()?.is_some() {
        return Err(damaged);
    }
    type Add = fn(Row, &rusqlite::Row<'_>) -> rusqlite::Result<Row>;
    let lists: [(&str, Add); 3] = [
        (sums, |row, r| {
            let row = row.text(r.get_ref(0)?.as_str()?).number(r.get(1)?);
            Ok(row.blob(&r.get::<_, Pin>(2)?))
        }),
        (sql::FEATURES, |row, r| {
            let row = row.text(r.get_ref(0)?.as_str()?).number(r.get(1)?);
            Ok(row.text(r.get_ref(2)?.as_str()?))
        }),
        (sql::PACKS, |row, r| {
            let row = row.blob(&r.get::<_, Pin>(0)?).number(r.get(1)?);
            Ok(row.number(r.get(2)?))
        }),
    ];
    for (list, add) in lists {
        let mut stmt = db.prepare_cached(list)?;
        let mut rows = stmt.query([])?;
        let (mut count, mut each) = (0, Row::default());
        while let Some(r) = rows.next()? {
            count += 1;
            each = add(each, r)?;
        }
        all = all.number(count);
        all.0.extend(each.0);
    }
    Ok((is, all.digest()))
}
/// Compare what the repository says about itself with its digest. Ask this in the
/// transaction that goes on to read or to write. The mark in the header of the file
/// belongs to it, since without that this would look like somebody else's database.
pub(crate) fn check(db: &Connection) -> Result<(), Failure> {
    let is_marked = recognise(db)? == Recognised::Repository;
    let (is, should_be) = digests(db)?;
    match is_marked && is == should_be {
        true => Ok(()),
        false => Err(Failure::Damaged(Damage::Repository)),
    }
}
/// The digest that covers everything else here. Ask [`check`] before.
pub(super) fn digest(db: &Connection) -> Result<Pin, Failure> {
    Ok(digests(db)?.0)
}
/// Compare every list with its sum, and return a digest of all that no save of a session
/// changes once its commits are written. The digest in the file is left out, since it is
/// renewed only at the end. None if this is no repository.
#[cfg(feature = "compute")]
pub(crate) fn standing(tx: &Connection) -> Result<Option<Pin>, Failure> {
    if !sessions::is_sealed(tx)? {
        return Ok(None);
    }
    heads::all(tx)?;
    notes::check(tx)?;
    sessions::check(tx)?;
    Ok(Some(digests_with(tx, sql::OTHER_SUMS)?.1))
}
/// Seal what this transaction has changed. Only for one that began with [`check`],
/// or it would seal damage.
pub(crate) fn renew(tx: &Connection) -> Result<(), Failure> {
    let (is, should_be) = digests(tx)?;
    if is == should_be {
        return Ok(());
    }
    let mut set = tx.prepare_cached(sql::SET_DIGEST)?;
    one_row(set.execute([should_be])?, Damage::Repository)
}
