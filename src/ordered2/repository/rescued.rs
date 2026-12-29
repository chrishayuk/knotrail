//! Whether saved sessions are whole, for a recovery and an audit. Only a program that has
//! sessions can read them.
use super::{advised, files::found, recover::UnfitCheckpoint, sessions, Repository};
use crate::{
    compute::{
        tables::{self, Failed, Limit},
        BaseTrust, Unsure,
    },
    ordered2::{header::Header, history::ancestry, Damage, Failure, Store, Verify},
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
    /// Whether the graphs that saved sessions were given can come from a result that was found
    /// to be wrong, with the name of each session. See [`BaseTrust`]. **It is empty while no
    /// result was.** This is no damage, and nothing is repaired or written.
    ///
    /// It follows at most this many commits of all histories together, and as many that were
    /// replaced, and reads at most 25 times as many entries. If that is not enough,
    /// the answer is [`BaseTrust::NotKnown`]. It opens the file like [`Self::look`].
    pub fn check_bases(file: &Path, commits: usize) -> Result<Vec<(String, BaseTrust)>, Failure> {
        Self::look(file, |repository| {
            let db = &repository.db;
            if !sessions::are_kept(db)? || !tables::is_refuted(db) {
                return Ok(vec![]);
            }
            let store = repository.load(Verify::OnRead)?;
            let parents = |pin: &Pin| Ok(Header::load(&store, pin)?.parents);
            let given = tables::given(db).map_err(|why| refused((None, why)))?;
            let bases: BTreeSet<Pin> = given
                .iter()
                .flat_map(|(_, b)| b)
                .flatten()
                .copied()
                .collect();
            let Some(look) = tables::look_at(db, bases, &parents, Limit::of(commits)) else {
                return Ok(vec![]);
            };
            let unread = BaseTrust::NotKnown(Unsure::Unread);
            let says = given.into_iter().map(|(name, bases)| {
                (
                    name,
                    bases.map_or(unread.clone(), |bases| look.says(&bases)),
                )
            });
            Ok(says.collect())
        })
    }
    /// Whether the file has saved results that no session uses. v0.10.0 and v0.10.1 left them
    /// after a result was found to be wrong, and could share some there that were wrong too.
    ///
    /// **While this is true no session shares a result,** so each computes its own, and more
    /// at each opening. `Sessions::forget_results` drops them and ends it. They can be the only
    /// ones there are of an operation that is gone. **Then copy the file and its packs before
    /// anything is saved into it:** a save ends what a new tick or a correction can reach. This
    /// is no damage, and nothing is written. It opens the file like [`Self::look`].
    pub fn has_unused_results(file: &Path) -> Result<bool, Failure> {
        Self::look(file, |repository| {
            let db = &repository.db;
            Ok(sessions::are_kept(db)?
                && tables::has_left(db).map_err(|why| refused((None, why)))?)
        })
    }
}
