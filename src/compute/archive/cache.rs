//! Which results stay when not all of them fit.
//!
//! Results that a session replaced go first, then the ones used longest ago.
//! Every step costs what it adds, marks or drops, however much is held.
use super::{digest, layout, sql, Codec, Failure, Held, Kept, Quota};
use crate::snapshot::Pin;
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::BTreeSet;

/// Marks what a session replaced. Everything else is used later than that.
const REPLACED: i64 = 0;
/// How many results that have no room are tried before giving up on the rest.
const MISFITS: usize = 16;

/// The results in the file during one save.
pub(super) struct Cache<'t, C> {
    tx: &'t Transaction<'t>,
    codec: &'t C,
    capacity: u64,
    /// When this save uses results.
    now: i64,
    /// Bytes that this save wrote or found in use. It never writes what would
    /// have to go again to make room for the rest.
    taken: u64,
}
impl<'t, C: Codec> Cache<'t, C> {
    pub fn new(tx: &'t Transaction<'t>, codec: &'t C, capacity: u64) -> Result<Self, Failure> {
        let last: i64 = tx.query_row(sql::LAST_USE, [], |r| r.get(0))?;
        let now = match last.checked_add(1) {
            Some(now) => now,
            None => {
                // Only a damaged file gets there. The order starts anew.
                tx.execute(sql::FORGET_USE, [])?;
                2
            }
        };
        Ok(Self {
            tx,
            codec,
            capacity,
            now,
            taken: 0,
        })
    }
    /// How many results the file ever lost, whoever dropped them.
    pub fn lost(&self) -> Result<i64, Failure> {
        Ok(self.tx.query_row(sql::LOST, [], |r| r.get(0))?)
    }
    fn held(&self) -> Result<u64, Failure> {
        let held: i64 = self.tx.query_row(sql::HELD, [], |r| r.get(0))?;
        Ok(held as u64)
    }
    pub fn drop(&self, cause: &Pin) -> Result<(), Failure> {
        self.tx.prepare_cached(sql::DROP)?.execute([cause])?;
        Ok(())
    }
    /// Let results go before all others.
    pub fn replaced<'k>(&self, causes: impl IntoIterator<Item = &'k Pin>) -> Result<(), Failure> {
        let mut mark = self.tx.prepare_cached(sql::TOUCH)?;
        for cause in causes {
            mark.query_row(params![cause, REPLACED], |_| Ok(()))
                .optional()?;
        }
        Ok(())
    }
    /// Note that a result is in use. Returns whether it is there.
    fn touch(&mut self, cause: &Pin) -> Result<bool, Failure> {
        let mut touch = self.tx.prepare_cached(sql::TOUCH)?;
        let row = |r: &rusqlite::Row<'_>| r.get::<_, i64>(0);
        let len = touch.query_row(params![cause, self.now], row).optional()?;
        self.taken += len.unwrap_or(0) as u64;
        Ok(len.is_some())
    }
    /// Add what holds, in place of what was used longest ago. Returns what
    /// found no room.
    pub fn add<'k>(
        &mut self,
        quota: &mut Quota,
        results: impl Iterator<Item = &'k Kept<C::Value>>,
    ) -> Result<BTreeSet<Pin>, Failure>
    where
        C::Value: 'k,
    {
        let mut absent = vec![];
        for kept in results {
            // What an operation waits for is found out again for free.
            if matches!(kept.held, Held::Value { .. }) && !self.touch(&kept.cause)? {
                absent.push(kept);
            }
        }
        let mut left = BTreeSet::new();
        for kept in absent {
            let Some((identity, bytes)) = self.encoded(kept) else {
                continue;
            };
            let len = bytes.len() as u64;
            if len > self.capacity {
                // It never fits.
            } else if self.taken + len > self.capacity {
                left.insert(kept.cause);
            } else {
                self.insert(quota, &kept.cause, identity, &bytes, self.now)?;
                self.taken += len;
            }
        }
        while self.held()? > self.capacity {
            let Some(cause) = self.drop_oldest(i64::MAX)? else {
                break;
            };
            left.insert(cause);
        }
        Ok(left)
    }
    /// Add what holds where there is room, or where something replaced can go.
    /// Returns what found none.
    pub fn fill<'k>(
        &mut self,
        quota: &mut Quota,
        results: impl Iterator<Item = &'k Kept<C::Value>>,
    ) -> Result<BTreeSet<Pin>, Failure>
    where
        C::Value: 'k,
    {
        let mut left = BTreeSet::new();
        for kept in results {
            if left.len() >= MISFITS {
                left.insert(kept.cause);
                continue;
            }
            if self.touch(&kept.cause)? {
                continue;
            }
            let Some((identity, bytes)) = self.encoded(kept) else {
                continue;
            };
            let len = bytes.len() as u64;
            if len > self.capacity {
                continue;
            }
            while self.held()? + len > self.capacity && self.drop_oldest(REPLACED)?.is_some() {}
            match self.held()? + len > self.capacity {
                true => _ = left.insert(kept.cause),
                false => self.insert(quota, &kept.cause, identity, &bytes, self.now)?,
            }
        }
        Ok(left)
    }
    /// Keep what was replaced as well, as long as there is room.
    pub fn keep_replaced<'k>(
        &mut self,
        quota: &mut Quota,
        results: impl Iterator<Item = &'k Kept<C::Value>>,
    ) -> Result<(), Failure>
    where
        C::Value: 'k,
    {
        for kept in results {
            let Some((identity, bytes)) = self.encoded(kept) else {
                continue;
            };
            if self.held()? + bytes.len() as u64 > self.capacity {
                break;
            }
            self.insert(quota, &kept.cause, identity, &bytes, REPLACED)?;
        }
        Ok(())
    }
    fn encoded<'k>(&self, kept: &'k Kept<C::Value>) -> Option<(&'k Pin, Vec<u8>)> {
        match &kept.held {
            Held::Value { identity, value } => Some((identity, self.codec.encode(value))),
            Held::Pending(_) => None,
        }
    }
    fn insert(
        &self,
        quota: &mut Quota,
        cause: &Pin,
        identity: &Pin,
        bytes: &[u8],
        used: i64,
    ) -> Result<(), Failure> {
        let id = digest(layout::RESULT, [cause, identity, bytes]);
        let mut add = self.tx.prepare_cached(sql::ADD)?;
        if add.execute(params![cause, id, identity, used, bytes])? > 0 {
            quota.result(bytes)?;
        }
        Ok(())
    }
    /// Drop the result used longest ago, if that was not after some use.
    fn drop_oldest(&self, until: i64) -> Result<Option<Pin>, Failure> {
        let mut drop = self.tx.prepare_cached(sql::DROP_OLDEST)?;
        Ok(drop.query_row([until], |r| r.get(0)).optional()?)
    }
}
