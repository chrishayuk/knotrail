//! Whether what a session looks up here still counts.
//!
//! Every session of a repository uses the results of all. So before it takes one, or a
//! value of a checkpoint, it asks whether somebody found one to be wrong since it last
//! asked. **This is the one place that decides it.** See `docs/doubted-learning.md`,
//! points N1 to N4.
use super::{
    doubt::{is_vouched_here, refutations, Refutations, NOTHING},
    ledger::epoch_of,
    Failed,
};
use crate::ordered2::seen::Established;
use rusqlite::{Connection, Transaction};

/// What a lookup gives to a session that knows of these refutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::compute) enum Heard<T> {
    /// The session knows of all refutations, and this is what was read together with
    /// them. **For a shared result that is enough. A value of a checkpoint counts only if
    /// the entry of that comes after the one with which the session recovered too.**
    ///
    /// With the [epoch](crate::compute::memo::Lent::taken) of the shared results.
    Same(T, i64),
    /// Another result was found to be wrong. What was learned before is in doubt.
    Refuted,
    /// Nobody can tell, because something is damaged, or somebody wrote results who does
    /// not know of refutations. **That says nothing against what the session has,** and it
    /// computes what it needs.
    Unsure,
}
/// A connection that only reads, with what it found out last, so that it reads almost
/// nothing while nobody writes. SQLite counts the writes of others for each connection
/// apart, so the two belong together. A repository in memory has none.
pub(in crate::compute) struct Listener {
    db: Connection,
    last: Option<(i64, Said)>,
}
#[derive(Clone, Copy, Debug)]
struct Said {
    /// None if it is not known.
    refuted: Option<Refutations>,
    /// Whether whoever wrote the results last knew of the refutations.
    is_vouched: bool,
    /// See [`epoch_of`]. Zero if there is no count, and then there are no results.
    epoch: i64,
}
impl Listener {
    /// The connection may not write, since it would not hear of that.
    pub fn new(db: Connection) -> Self {
        Self { db, last: None }
    }
    /// For what no refutation can make wrong, such as an observation.
    pub fn db(&self) -> &Connection {
        &self.db
    }
    /// Read something if it still counts for a session that knows of these refutations.
    /// Both are one transaction. One that knows nothing gives None and gets nothing.
    pub fn look<T>(
        &mut self,
        known: Option<Refutations>,
        read: impl FnOnce(&Transaction<'_>) -> T,
    ) -> Result<Heard<T>, Failed> {
        let (tx, said) = self.hear()?;
        Ok(match (said.refuted, known) {
            (Some(now), Some(known)) if now != known => Heard::Refuted,
            (Some(_), Some(_)) if said.is_vouched => Heard::Same(read(&tx), said.epoch),
            _ => Heard::Unsure,
        })
    }
    /// Read something for whoever only reports, if somebody found a result to be wrong or
    /// nobody can tell. None if no result was, and then this read almost nothing.
    pub fn report<T>(
        &mut self,
        read: impl FnOnce(&Transaction<'_>) -> T,
    ) -> Result<Option<T>, Failed> {
        let (tx, said) = self.hear()?;
        Ok((said.refuted != Some(NOTHING)).then(|| read(&tx)))
    }
    /// All refutations of now. None if they are not known.
    pub fn refuted(&mut self) -> Result<Option<Refutations>, Failed> {
        Ok(self.hear()?.1.refuted)
    }
    /// Somebody just saved through another connection and says what that left. This takes it
    /// over, so that the next lookup does not compare all results again.
    ///
    /// `is_last` says whether nobody else has written since. **It is asked once this sees a
    /// fixed state.** That is the one that was saved or a later one, so if nobody wrote until
    /// then, it is the one that was saved.
    pub fn follow(
        &mut self,
        left: Established,
        is_last: impl FnOnce() -> bool,
    ) -> Result<(), Failed> {
        let tx = self.db.transaction()?;
        let version = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        if is_last() {
            let said = Said {
                refuted: Some(left.refuted),
                is_vouched: true,
                epoch: left.epoch,
            };
            self.last = Some((version, said));
        }
        Ok(())
    }
    fn hear(&mut self) -> Result<(Transaction<'_>, Said), Failed> {
        let tx = self.db.transaction()?;
        // This begins to read, so it is about what the rest of the transaction sees.
        let version = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let said = match self.last.filter(|(last, _)| *last == version) {
            Some((_, said)) => said,
            None => {
                let said = Said::now(&tx)?;
                self.last = Some((version, said));
                said
            }
        };
        Ok((tx, said))
    }
}
impl Said {
    fn now(tx: &Connection) -> Result<Self, Failed> {
        let refuted = refutations(tx)?;
        Ok(Self {
            refuted,
            is_vouched: refuted.map_or(Ok(false), |refuted| is_vouched_here(tx, refuted, None))?,
            epoch: epoch_of(tx)?.unwrap_or(0),
        })
    }
}
