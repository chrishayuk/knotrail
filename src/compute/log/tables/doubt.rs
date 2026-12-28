//! Which results were found to be wrong, kept beside the logs that say so.
//!
//! The logs are the truth. This table is optional: without it, or if it is damaged, all of
//! it is found again from them. Its list never lets go of a refutation, so one that is no
//! longer in a log still counts. See `docs/doubted-learning.md`, points E and T.
use super::{digest, sql, Failed, SessionRow};
use crate::{
    database::has_table,
    ordered2::{
        seal, sessions,
        wire::{Reader, Writer},
        Damage,
    },
    Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const TABLE: &str = "knotrail_doubt";
const DOMAIN: &[u8] = b"knotrail.doubt.1";
const REFUTED: &[u8] = b"knotrail.refuted.1";
/// The owner of the row of the repository. A session has the digest of its first entry.
const REPOSITORY: &[u8] = &[];

/// A digest over every refutation that is known, or [`NOTHING`].
pub(in crate::compute) type Refutations = Pin;
/// Nobody found a result to be wrong.
pub(in crate::compute) const NOTHING: Refutations = [0; 32];

/// How many receipts found a difference, by the digest of the first entry of each log
/// that has one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct List(BTreeMap<Pin, u64>);
impl List {
    /// Take in what another list has. The larger number of each counts.
    fn join(&mut self, other: Self) {
        for (begin, count) in other.0 {
            let known = self.0.entry(begin).or_default();
            *known = count.max(*known);
        }
    }
    fn digest(&self) -> Refutations {
        if self.0.is_empty() {
            return NOTHING;
        }
        let mut h = Sha256::new_with_prefix(REFUTED);
        for (begin, count) in &self.0 {
            h.update(begin);
            h.update(count.to_le_bytes());
        }
        h.finalize().into()
    }
}
/// The row of the repository.
struct Kept {
    /// See [`seal::pin_of`]. The list was right when the sessions were these.
    sessions: Pin,
    /// What the row of the results in `knotrail_derived` said then.
    results: Option<Pin>,
    list: List,
}
impl Kept {
    fn write(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(&self.sessions);
        w.byte(self.results.is_some().into());
        self.results.iter().for_each(|pin| w.raw(pin));
        for (begin, count) in &self.list.0 {
            w.raw(begin);
            w.u64(*count);
        }
        w.finish()
    }
    fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let sessions = r.pin()?;
        let results = match r.byte()? {
            0 => None,
            1 => Some(r.pin()?),
            _ => return Err(Error::Invalid),
        };
        let mut list = List::default();
        while !r.is_empty() {
            list.0.insert(r.pin()?, r.u64()?);
        }
        Ok(Self {
            sessions,
            results,
            list,
        })
    }
}
fn seal_of(owner: &[u8], content: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN);
    let h = h.chain_update((owner.len() as u64).to_le_bytes());
    h.chain_update(owner)
        .chain_update(content)
        .finalize()
        .into()
}
/// The row of the repository. None if it is not there or damaged, which says nothing.
fn kept(tx: &Connection) -> Result<Option<Kept>, Failed> {
    if !has_table(tx, TABLE)? {
        return Ok(None);
    }
    let mut find = tx.prepare_cached(sql::DOUBT)?;
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?));
    let found = find.query_row([REPOSITORY], columns).optional()?;
    let whole = found.filter(|(content, is)| seal_of(REPOSITORY, content)[..] == is[..]);
    Ok(whole.and_then(|(content, _)| Kept::read(&content).ok()))
}
/// What the sessions add up to. None in a database that is no repository. There nothing
/// says whether the sessions are still those of the row, so the logs are always asked.
fn sessions_now(tx: &Connection) -> Result<Option<Pin>, Failed> {
    Ok(match sessions::is_sealed(tx)? {
        true => Some(seal::pin_of(tx, Damage::Sessions)?),
        false => None,
    })
}
/// What the rows of all sessions say. None if one is damaged, or the beginning of a log
/// that has a refutation cannot be found.
fn from_logs(tx: &Connection) -> Result<Option<List>, Failed> {
    let mut statement = tx.prepare_cached(sql::SESSIONS_WITH_BEGIN)?;
    let mut rows = statement.query([])?;
    let mut list = List::default();
    while let Some(r) = rows.next()? {
        let (content, name, is): (Vec<u8>, String, Pin) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let row = SessionRow::read(&content).ok();
        let Some(row) = row.filter(|_| digest(&name, &content) == is) else {
            return Ok(None);
        };
        if row.refuted > 0 {
            let Some(begin) = r.get::<_, Option<Pin>>(3)? else {
                return Ok(None);
            };
            list.0.insert(begin, row.refuted);
        }
    }
    Ok(Some(list))
}
/// All refutations that are known. None if that cannot be found out, **which never means
/// that there is none.** This reads one row if no session was written since that was.
fn list(tx: &Connection) -> Result<Option<List>, Failed> {
    let kept = kept(tx)?;
    let now = sessions_now(tx)?;
    match kept {
        Some(kept) if Some(kept.sessions) == now => Ok(Some(kept.list)),
        kept => Ok(from_logs(tx)?.map(|mut list| {
            list.join(kept.map_or(List::default(), |kept| kept.list));
            list
        })),
    }
}
/// See [`Refutations`]. None if that is not known.
pub(in crate::compute) fn refutations(tx: &Connection) -> Result<Option<Refutations>, Failed> {
    Ok(list(tx)?.map(|list| list.digest()))
}
/// What a save finds before it writes, for the row that it leaves behind.
pub(super) struct Before(Option<List>);
impl Before {
    pub fn read(tx: &Transaction<'_>) -> Result<Self, Failed> {
        list(tx).map(Self)
    }
    pub fn refutations(&self) -> Option<Refutations> {
        self.0.as_ref().map(List::digest)
    }
    /// The log that begins with this entry has so many refutations now.
    pub fn count(&mut self, begin: Pin, refuted: u64) {
        if let Some(list) = self.0.as_mut().filter(|_| refuted > 0) {
            list.join(List(BTreeMap::from([(begin, refuted)])));
        }
    }
    /// Write the row, after everything else that the save writes about sessions and
    /// results. Nothing is written if the refutations are not known, or outside of a
    /// repository.
    pub fn keep(self, tx: &Transaction<'_>) -> Result<(), Failed> {
        let (Some(list), Some(sessions)) = (self.0, sessions_now(tx)?) else {
            return Ok(());
        };
        let mut find = tx.prepare_cached(sql::RESULTS_DIGEST)?;
        let kept = Kept {
            sessions,
            results: find.query_row([], |r| r.get(0)).optional()?,
            list,
        };
        if !has_table(tx, TABLE)? {
            tx.execute_batch(sql::DOUBT_SCHEMA)?;
        }
        let content = kept.write();
        let row = params![REPOSITORY, content, seal_of(REPOSITORY, &content)];
        tx.prepare_cached(sql::SET_DOUBT)?.execute(row)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(of: &[(u8, u64)]) -> List {
        List(of.iter().map(|(begin, n)| ([*begin; 32], *n)).collect())
    }
    #[test]
    fn joining_lets_go_of_no_refutation() {
        let mut one = list(&[(1, 2), (2, 1)]);
        one.join(list(&[(1, 1), (3, 4)]));
        assert_eq!(one, list(&[(1, 2), (2, 1), (3, 4)]));
    }
    #[test]
    fn the_digest_tells_who_was_refuted_and_how_often() {
        let all = [list(&[]), list(&[(1, 1)]), list(&[(2, 1)]), list(&[(1, 2)])];
        for (i, one) in all.iter().enumerate() {
            for (j, other) in all.iter().enumerate() {
                assert_eq!(one.digest() == other.digest(), i == j);
            }
        }
        assert_eq!(all[0].digest(), NOTHING);
    }
    #[test]
    fn a_row_that_was_cut_is_not_read() {
        let kept = Kept {
            sessions: [7; 32],
            results: Some([8; 32]),
            list: list(&[(1, 2)]),
        };
        let bytes = kept.write();
        assert_eq!(Kept::read(&bytes).unwrap().list, kept.list);
        for end in 0..bytes.len() {
            // After the results a shorter list can be read. The digest covers that.
            let cut = Kept::read(&bytes[..end]);
            assert!(cut.is_err() || end == 65);
            assert_ne!(
                seal_of(REPOSITORY, &bytes[..end]),
                seal_of(REPOSITORY, &bytes)
            );
        }
    }
}
