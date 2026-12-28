//! What a recovery asks of saved sessions. Only a program that has sessions can read them.
use super::{recover::UnfitCheckpoint, sessions};
use crate::{
    compute::tables::{self, Failed},
    ordered2::{history::ancestry, Damage, Failure, Store},
    Error, Pin,
};
use rusqlite::Connection;
use std::{cell::RefCell, collections::BTreeSet, io};

/// Say which session it is. What the repository itself says of its lists stays as it is.
fn refused((name, why): (Option<String>, Failed)) -> Failure {
    match (name, why) {
        (_, Failed::Store(failure)) => failure,
        (None, _) => Failure::Damaged(Damage::Sessions),
        (Some(name), why) => {
            let why = match why {
                Failed::Unpublished(commit) => {
                    format!(
                        "the commit {:?} that it needs is not there",
                        crate::Hex(&commit)
                    )
                }
                why => why.to_string(),
            };
            let what = format!("the saved session {name:?} cannot be recovered: {why}");
            io::Error::new(io::ErrorKind::InvalidData, what).into()
        }
    }
}
/// Checkpoints that are not what the logs say.
pub(super) fn unfit(db: &Connection, lineage: &Pin) -> Result<Vec<UnfitCheckpoint>, Failure> {
    if !sessions::are_kept(db)? {
        return Ok(vec![]);
    }
    let all = tables::unfit(&db.unchecked_transaction()?, lineage).map_err(refused)?;
    let unfit = all
        .into_iter()
        .map(|(id, entry, session)| UnfitCheckpoint { id, entry, session });
    Ok(unfit.collect())
}
/// The log of every session is whole, its ticks are those of the log, and every commit that
/// it names is there with all its history.
pub(super) fn check(db: &Connection, lineage: &Pin, store: &Store<'_>) -> Result<(), Failure> {
    if !sessions::are_kept(db)? {
        return Ok(());
    }
    let whole = RefCell::new(BTreeSet::new());
    let has = |commit: &Pin| {
        if whole.borrow().contains(commit) {
            return Ok(true);
        }
        match ancestry(store, &[*commit], usize::MAX) {
            Ok(found) => whole.borrow_mut().extend(found.into_keys()),
            Err(Error::Missing) => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        Ok(true)
    };
    tables::check_all(&db.unchecked_transaction()?, lineage, &has).map_err(refused)
}
