//! Whether what a session took from here still counts.
//!
//! Every session of a repository uses the results of all. So before it takes one, or a
//! value of a checkpoint, it asks whether somebody found one to be wrong since it last
//! asked. **This is the one place that decides it.** See `docs/doubted-learning.md`,
//! points N1 to N4.
use super::{
    doubt::{derived_digest, kept, list, Refutations, NOTHING},
    ledger::RESULTS,
    Failed,
};
use rusqlite::{Connection, Transaction};

/// What the file says to somebody who knows of these refutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))] // Until the first lookup asks.
pub(in crate::compute) enum Heard {
    /// The same. What is read in this transaction counts.
    Same,
    /// Another result was found to be wrong. What was learned before is in doubt, and
    /// nothing that is read here counts.
    Refuted,
    /// Nobody can tell, because a row is damaged, or somebody wrote results who does not
    /// know of refutations. Nothing that is read here counts. **That says nothing against
    /// what the session has,** and it computes what it needs.
    Unsure,
}
/// What one connection found out last, so that it reads almost nothing while nobody writes.
///
/// It belongs to one connection for as long as that is open, and **that one may not write
/// sessions itself:** SQLite tells a connection only of what others wrote. Whoever writes
/// too takes a new one each time.
#[derive(Debug, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::compute) struct Ear {
    last: Option<(i64, Said)>,
}
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
struct Said {
    /// None if it is not known.
    refuted: Option<Refutations>,
    /// Whether whoever wrote the results last knew of the refutations.
    is_vouched: bool,
}
#[cfg_attr(not(test), allow(dead_code))]
impl Ear {
    /// Compare what a session knows with the file. Ask in the transaction that reads what
    /// is wanted, before that is used. A session that knows nothing gives None, and
    /// nothing counts for it.
    pub fn hear(
        &mut self,
        tx: &Transaction<'_>,
        known: Option<Refutations>,
    ) -> Result<Heard, Failed> {
        // This begins to read, so it is about what the rest of the transaction sees.
        let version = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let said = match self.last.filter(|(last, _)| *last == version) {
            Some((_, said)) => said,
            None => {
                let said = Said::now(tx)?;
                self.last = Some((version, said));
                said
            }
        };
        Ok(match (said.refuted, known) {
            (Some(now), Some(known)) if now != known => Heard::Refuted,
            (Some(_), Some(_)) if said.is_vouched => Heard::Same,
            _ => Heard::Unsure,
        })
    }
}
#[cfg_attr(not(test), allow(dead_code))]
impl Said {
    fn now(tx: &Connection) -> Result<Self, Failed> {
        let refuted = list(tx)?.map(|list| list.digest());
        let is_vouched = match refuted {
            None => false,
            Some(NOTHING) => true,
            Some(_) => match kept(tx)? {
                Some(kept) => kept.results == derived_digest(tx, RESULTS)?,
                None => false,
            },
        };
        Ok(Self {
            refuted,
            is_vouched,
        })
    }
}
