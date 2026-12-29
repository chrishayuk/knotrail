//! The branches: their names, their tips and how many commits these reach.
use super::{
    seal::{self, Row, Tally},
    sql,
};
use crate::{
    ordered2::{Damage, Failure},
    Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};

fn digest(branch: &str, (tip, commits): (Pin, i64)) -> Pin {
    let row = Row::of("knotrail_head").text(branch).blob(&tip);
    row.number(commits).digest()
}
/// All of them in the order of their names, compared with what there has to be.
pub(crate) fn all(db: &Connection) -> Result<Vec<(String, Pin, i64)>, Failure> {
    let mut stmt = db.prepare_cached(sql::HEADS)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    let (mut found, mut heads) = (Tally::default(), vec![]);
    for row in rows {
        let (branch, tip, commits, is): (String, Pin, i64, Pin) = row?;
        if digest(&branch, (tip, commits)) != is {
            return Err(Failure::Damaged(Damage::Branches));
        }
        found.add(&is);
        heads.push((branch, tip, commits));
    }
    let names: Vec<&str> = heads.iter().map(|head| head.0.as_str()).collect();
    seal::in_order(&names, Damage::Branches)?;
    seal::compare(db, Damage::Branches, found)?;
    Ok(heads)
}
/// One of them. This reads all, since a lost one looks as if it had never been.
pub(super) fn find(db: &Connection, branch: &str) -> Result<Option<(Pin, i64)>, Failure> {
    let found = all(db)?.into_iter().find(|(name, ..)| name == branch);
    Ok(found.map(|(_, tip, commits)| (tip, commits)))
}
/// The same for a writer, who reads the others only if this one is not there.
pub(super) fn tip(tx: &Connection, branch: &str) -> Result<Option<(Pin, i64)>, Failure> {
    let mut stmt = tx.prepare_cached(sql::HEAD)?;
    let columns = |r: &rusqlite::Row<'_>| Ok(((r.get(0)?, r.get(1)?), r.get(2)?));
    let found: Option<((Pin, i64), Pin)> = stmt.query_row([branch], columns).optional()?;
    match found {
        Some((head, is)) if digest(branch, head) == is => Ok(Some(head)),
        Some(_) => Err(Failure::Damaged(Damage::Branches)),
        None => find(tx, branch),
    }
}
/// Start a branch. Refuses a name that is taken as [`Error::Stale`].
pub(super) fn start(tx: &Transaction<'_>, branch: &str, head: (Pin, i64)) -> Result<(), Failure> {
    if tip(tx, branch)?.is_some() {
        return Err(Error::Stale.into());
    }
    fill(tx, &[(branch, head)])
}
/// Start a branch under this name, or under the first free one with a number behind it.
#[cfg(feature = "compute")]
pub(super) fn start_free(
    tx: &Transaction<'_>,
    branch: &str,
    head: (Pin, i64),
) -> Result<(), Failure> {
    let (mut name, mut number) = (branch.to_owned(), 1_u64);
    while tip(tx, &name)?.is_some() {
        number += 1;
        name = format!("{branch}/{number}");
    }
    fill(tx, &[(&name, head)])
}
/// Add branches that are known not to be there.
pub(super) fn fill(tx: &Transaction<'_>, heads: &[(&str, (Pin, i64))]) -> Result<(), Failure> {
    let mut by = Tally::default();
    let mut add = tx.prepare_cached(sql::START_HEAD)?;
    for (branch, head) in heads {
        let new = digest(branch, *head);
        let added = add.execute(params![branch, head.0, head.1, new])?;
        seal::one_row(added, Damage::Branches)?;
        by.add(&new);
    }
    seal::change(tx, Damage::Branches, by)
}
/// Move a branch from where [`tip`] found it.
pub(super) fn advance(
    tx: &Transaction<'_>,
    branch: &str,
    from: (Pin, i64),
    to: (Pin, i64),
) -> Result<(), Failure> {
    let new = digest(branch, to);
    let mut set = tx.prepare_cached(sql::MOVE_HEAD)?;
    let moved = set.execute(params![branch, to.0, to.1, new])?;
    seal::one_row(moved, Damage::Branches)?;
    let mut by = Tally::default();
    by.take(&digest(branch, from));
    by.add(&new);
    seal::change(tx, Damage::Branches, by)
}
