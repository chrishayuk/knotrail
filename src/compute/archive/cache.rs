//! Which results stay when not all of them fit.
//!
//! Results that a session replaced go first, then the ones used longest ago.
//! Every step costs what it adds, marks or drops, however much is held.
use super::{layout, sql, Codec, Failure, Held, Kept, Quota};
use crate::Pin;
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// What was read back since the last save with its bytes, and what before that
/// with when it was.
type Unmarked<'t> = (&'t BTreeMap<Pin, u64>, &'t BTreeMap<Pin, i64>);

/// Marks what a session replaced. Everything else is used later than that.
pub(super) const REPLACED: i64 = 0;
/// How many results that have no room are tried before giving up on the rest.
const MISFITS: usize = 16;

/// What became of results that had no room.
#[derive(Default)]
pub(super) struct Filled {
    /// Those that need no room any more.
    pub settled: Vec<Pin>,
    /// Those that found none, and those that hold and had to go.
    pub waiting: Vec<Pin>,
}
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
    /// What this session read back since its last save, and what before that and
    /// when. None once the file knows it.
    unmarked: Option<Unmarked<'t>>,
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
            unmarked: None,
        })
    }
    /// How many results the file ever lost, whoever dropped them.
    pub fn lost(&self) -> Result<i64, Failure> {
        Ok(self.tx.query_row(sql::LOST, [], |r| r.get(0))?)
    }
    /// When this save uses results.
    pub fn now(&self) -> i64 {
        self.now
    }
    /// Keep the room of what was read back since the last save, and remember
    /// that it was used, together with what was read back before.
    pub fn found(
        &mut self,
        found: &'t BTreeMap<Pin, u64>,
        before: &'t BTreeMap<Pin, i64>,
    ) -> Result<(), Failure> {
        self.taken += found.values().sum::<u64>();
        if !found.is_empty() {
            // They were in use when they were read. A process that resumed has
            // read back many, and few or none were replaced since, so it asks
            // which. If that could be as many, it goes through its own instead.
            let most = found.len();
            let mut some = self.tx.prepare_cached(sql::SOME_REPLACED)?;
            let replaced = some.query_map([most as i64], |r| r.get(0))?;
            let mut replaced: Vec<Pin> = replaced.collect::<Result<_, _>>()?;
            match replaced.len() < most {
                true => replaced.retain(|cause| found.contains_key(cause)),
                false => replaced = found.keys().copied().collect(),
            }
            let mut restore = self.tx.prepare_cached(sql::RESTORE)?;
            for cause in replaced {
                restore.execute(params![cause, self.now])?;
            }
        }
        self.unmarked = Some((found, before));
        Ok(())
    }
    /// Whether the file knows of everything that was read back.
    pub fn is_marked(&self) -> bool {
        self.unmarked.is_none()
    }
    /// Say what was used before anything goes for not being used.
    fn mark(&mut self) -> Result<(), Failure> {
        let Some((found, before)) = self.unmarked.take() else {
            return Ok(());
        };
        let mut mark = self.tx.prepare_cached(sql::USED_AT)?;
        let found = found.keys().map(|cause| (cause, self.now));
        for (cause, at) in before.iter().map(|(cause, at)| (cause, *at)).chain(found) {
            mark.execute(params![cause, at])?;
        }
        Ok(())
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
        let (mut absent, mut seen) = (vec![], HashSet::new());
        for kept in results {
            // One result can hold at several places.
            if !seen.insert(&kept.cause) {
                continue;
            }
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
            self.mark()?;
            let Some(cause) = self.drop_oldest(i64::MAX)? else {
                break;
            };
            left.insert(cause);
        }
        Ok(left)
    }
    /// Add what holds where there is room, or where something replaced can go.
    /// It gives up after a few that have none, so what is left costs nothing.
    pub fn fill<'k>(
        &mut self,
        quota: &mut Quota,
        causes: impl IntoIterator<Item = &'k Pin>,
        find: impl Fn(&Pin) -> Option<&'k Kept<C::Value>>,
    ) -> Result<Filled, Failure>
    where
        C::Value: 'k,
    {
        let (mut filled, mut misfits) = (Filled::default(), 0);
        let (mut causes, mut again) = (causes.into_iter(), vec![]);
        while misfits < MISFITS {
            let Some(cause) = again.pop().or_else(|| causes.next().copied()) else {
                break;
            };
            let mut dropped = vec![];
            if self.put(quota, find(&cause), &mut dropped)? {
                filled.settled.push(cause);
            } else {
                filled.waiting.push(cause);
                misfits += 1;
            }
            // Another session can have replaced what still holds in this one.
            // It comes back now, in place of something else that was replaced.
            again.extend(dropped.into_iter().filter(|cause| find(cause).is_some()));
        }
        filled.waiting.extend(again);
        Ok(filled)
    }
    /// Returns false if a result has no room now but could have later.
    fn put(
        &mut self,
        quota: &mut Quota,
        kept: Option<&Kept<C::Value>>,
        dropped: &mut Vec<Pin>,
    ) -> Result<bool, Failure> {
        let Some(kept) = kept else {
            return Ok(true);
        };
        if self.touch(&kept.cause)? {
            return Ok(true);
        }
        let Some((identity, bytes)) = self.encoded(kept) else {
            return Ok(true);
        };
        let len = bytes.len() as u64;
        if len > self.capacity {
            return Ok(true);
        }
        while self.held()? + len > self.capacity {
            let Some(cause) = self.drop_oldest(REPLACED)? else {
                return Ok(false);
            };
            dropped.push(cause);
        }
        self.insert(quota, &kept.cause, identity, &bytes, self.now)?;
        Ok(true)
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
        let id = layout::result(self.codec, cause, identity, bytes);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin;
    use rusqlite::Connection;
    use std::{cell::Cell, sync::Arc};

    struct Plain;
    impl Codec for Plain {
        type Value = u64;
        fn version(&self) -> Pin {
            pin(b"u64, little endian")
        }
        fn encode(&self, value: &u64) -> Vec<u8> {
            value.to_le_bytes().to_vec()
        }
        fn decode(&self, _: &[u8]) -> Option<u64> {
            None
        }
    }
    /// However much waits, a save that has no room looks at a few of them.
    #[test]
    fn what_has_no_room_is_not_gone_through() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(sql::SCHEMA).unwrap();
        let tx = db.transaction().unwrap();
        let kept: Vec<_> = (0..1000u64)
            .map(|value| Kept {
                cause: pin(&value.to_le_bytes()),
                held: Held::Value {
                    identity: [0; 32],
                    value: Arc::new(value),
                },
                seen: None,
            })
            .collect();
        let find = |cause: &Pin| kept.iter().find(|k| k.cause == *cause);
        let mut quota = Quota::new(u64::MAX);
        let mut cache = Cache::new(&tx, &Plain, 3 * 8).unwrap();
        let looked = Cell::new(0);
        let causes = kept.iter().map(|k| &k.cause);
        let causes = causes.inspect(|_| looked.set(looked.get() + 1));
        let filled = cache.fill(&mut quota, causes, find).unwrap();
        assert_eq!((filled.settled.len(), filled.waiting.len()), (3, MISFITS));
        assert_eq!(looked.get(), 3 + MISFITS);
    }
}
