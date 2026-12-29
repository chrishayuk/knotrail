//! Whether saved sessions are whole, for a recovery and an audit. Only a program that has
//! sessions can read them.
use super::{advised, files::found, recover::UnfitCheckpoint, sessions, Repository};
use crate::{
    compute::tables::{self, Failed},
    ordered2::{history::ancestry, Damage, Failure, Store, Verify},
    read_only, Error, Pin,
};
use rusqlite::{Connection, Transaction};
use std::{cell::RefCell, collections::BTreeSet, io, path::Path};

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
            let what = format!("the saved session {name:?} is damaged: {why}");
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
/// Whether the logs of the sessions and their ticks are all there, and otherwise what is
/// missing. This does not ask for the commits.
pub(super) fn lacking(tx: &Transaction<'_>, lineage: &Pin) -> Result<Option<String>, Failure> {
    if !sessions::are_kept(tx)? {
        return Ok(None);
    }
    let checked = tables::check_all(tx, lineage, &|_| Ok(true)).map_err(refused);
    Ok(checked.err().map(|why| why.to_string()))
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
            // It or something before it is not in the repository.
            Err(Error::Missing | Error::Incomplete) => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        Ok(true)
    };
    tables::check_all(&db.unchecked_transaction()?, lineage, &has).map_err(refused)
}
impl Repository {
    /// Check every saved session: that its log is whole, that what it keeps for each tick is
    /// what the log says, that every commit it names is there with its history, and that its
    /// checkpoints and saved results are those that were saved. Results that were left out
    /// or forgotten are no damage. The first that does not hold is refused, with the name of
    /// its session.
    ///
    /// This opens the file like [`Self::look`], reads the whole history into memory and runs
    /// nothing. It cannot tell whether an operation would give the same result again.
    pub fn check_sessions(file: &Path) -> Result<(), Failure> {
        found(file)?;
        let looked = read_only::look(file, |db| {
            // Without sessions nothing more is read.
            if !sessions::are_kept(&db)? {
                return Ok(());
            }
            let repository = Self::with(db, file)?;
            let (db, lineage) = (&repository.db, &repository.lineage);
            check(db, lineage, &repository.load(Verify::Now)?)?;
            if let Some(UnfitCheckpoint { entry, session, .. }) = unfit(db, lineage)?.first() {
                let what = format!(
                    "the saved session {session:?} is damaged: the checkpoint of entry {entry} \
                     is not what its log says. Without it the session still opens, and may \
                     compute more"
                );
                return Err(io::Error::new(io::ErrorKind::InvalidData, what).into());
            }
            let tx = db.unchecked_transaction()?;
            tables::check_results(&tx, lineage).map_err(refused)
        });
        looked.map_err(|e| advised(file, e))
    }
}
