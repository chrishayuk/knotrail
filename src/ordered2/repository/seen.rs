//! What one opened repository remembers of the sessions that were saved through it, so
//! that a save need not read again what belongs to others or what it has read before.
use super::{
    pages::{Map, Unmapped, Written},
    sessions::Listed,
    sql,
};
use crate::Pin;
#[cfg(test)]
use crate::{ordered2::Failure, Error};
use rusqlite::Connection;
use std::{collections::BTreeMap, fs::File, mem, ops::Range};

/// So many pages may be read for the first map before anything was spent.
const FEW_PAGES: u64 = 256;
const PAGE: u64 = 4096;
/// A whole read touches at least a page of the log and one of the list.
const LEAST: u64 = 2;

/// The last entry of a log that was read, and its digest.
pub(crate) type Cursor = Option<(u64, Pin)>;

/// Only memory, and never trusted alone. What is not here, or was written by somebody else
/// since, costs a read of everything.
#[derive(Debug)]
pub(crate) struct Seen {
    /// Changes when another connection writes.
    version: Option<i64>,
    sessions: BTreeMap<i64, One>,
    /// Bytes of everything derived.
    held: Option<i64>,
    /// Without it nothing notices that a save writes over what another one left.
    map: Option<Map>,
    /// Pages that were read because there is no map, since the last try to make one. A try
    /// may read as many, so all of them together cost no more than the saves without one.
    spent: u64,
    /// The next try is worth nothing with less.
    next: u64,
    /// Let the commit of the next save fail.
    #[cfg(test)]
    pub(super) is_refusing: bool,
    /// Let the next save be unsure of the pages that it wrote.
    #[cfg(test)]
    pub(super) is_unsure: bool,
}
impl Default for Seen {
    fn default() -> Self {
        Self {
            version: None,
            sessions: BTreeMap::new(),
            held: None,
            map: None,
            spent: FEW_PAGES,
            next: 0,
            #[cfg(test)]
            is_refusing: false,
            #[cfg(test)]
            is_unsure: false,
        }
    }
}
#[derive(Debug)]
struct One {
    /// What the row of the session adds to the sum.
    row: Pin,
    /// Where the log is read on. None for the first entry.
    cursor: Cursor,
}
/// What a save leaves for the next one.
pub(crate) struct Left {
    pub session: i64,
    pub row: Pin,
    pub cursor: Cursor,
    pub held: i64,
    /// The entries that it added.
    pub entries: Range<u64>,
    /// Bytes of its log, if it read all of it.
    pub read: Option<u64>,
}
impl Seen {
    /// Forget everything if somebody else wrote. Ask this in the transaction that writes,
    /// before it does. The log of SQLite is missing for a database in memory.
    pub(super) fn renew(&mut self, tx: &Connection, log: Option<&File>) -> rusqlite::Result<()> {
        let version = tx.query_row(sql::VERSION, [], |r| r.get(0))?;
        if self.version != Some(version) {
            self.forget();
            self.version = Some(version);
        }
        let map = self.map.take();
        self.map = map.filter(|map| log.is_some_and(|log| map.is_current(tx, log)));
        Ok(())
    }
    /// Know nothing any more, but what was spent.
    pub(super) fn forget(&mut self) {
        *self = Self {
            spent: self.spent,
            next: self.next,
            #[cfg(test)]
            is_refusing: self.is_refusing,
            #[cfg(test)]
            is_unsure: self.is_unsure,
            ..Self::default()
        };
    }
    /// Look at what was just committed here without a session.
    pub(super) fn look(&mut self, db: &Connection, log: Option<&File>) {
        let map = self.map.take();
        self.map = map.and_then(|mut map| map.go_on(db, log?).then_some(map));
    }
    /// Whether the last save through this repository left the row like this, and nothing
    /// was written over it.
    pub fn has(&self, row: &Listed) -> bool {
        let one = self.sessions.get(&row.id);
        self.map.is_some() && one.is_some_and(|one| one.row == row.row())
    }
    /// Ask [`Self::has`] before.
    pub fn cursor(&self, session: i64) -> Cursor {
        self.sessions.get(&session).and_then(|one| one.cursor)
    }
    #[cfg(test)]
    pub(super) fn meet_refusal(&mut self) -> Result<(), Failure> {
        match mem::take(&mut self.is_refusing) {
            true => Err(Error::Limit.into()),
            false => Ok(()),
        }
    }
    #[cfg(test)]
    pub(super) fn pass_over(&mut self, db: &Connection, log: &File) {
        if let Some(map) = &mut self.map {
            map.go_on(db, log);
        }
    }
    #[cfg(test)]
    pub(super) fn has_map(&self) -> bool {
        self.map.is_some()
    }
    /// See [`Left::held`].
    pub fn held(&self) -> Option<i64> {
        self.held
    }
    /// What the transaction writes over. None if there is no map. Then this tries to make
    /// one, if that costs no more than the saves without it have.
    pub(super) fn written(
        &mut self,
        tx: &Connection,
        log: Option<&File>,
        read: Option<u64>,
    ) -> Option<Written> {
        let log = log?;
        #[cfg(test)]
        if mem::take(&mut self.is_unsure) && self.map.is_some() {
            return Some(Written::UNSURE);
        }
        if let Some(map) = &self.map {
            return Some(map.written(tx, log));
        }
        self.spent += read.map_or(0, |bytes| LEAST + bytes / PAGE);
        if self.spent >= self.next {
            let most = mem::take(&mut self.spent);
            match Map::new(tx, log, most) {
                Ok((map, pages)) => (self.map, self.next) = (Some(map), pages),
                Err(Unmapped::TooMany) => self.next = 2 * most,
                Err(Unmapped::Never) => self.next = u64::MAX,
            }
        }
        None
    }
    pub(super) fn lose_map(&mut self) {
        self.map = None;
    }
    /// The transaction was committed.
    pub(super) fn keep(&mut self, db: &Connection, log: Option<&File>, left: Left) {
        let map = self.map.take();
        self.map = map.and_then(|mut map| {
            let is_right = map.take_over(db, log?, left.session, &left.entries);
            is_right.then_some(map)
        });
        let (row, cursor) = (left.row, left.cursor);
        self.sessions.insert(left.session, One { row, cursor });
        self.held = Some(left.held);
    }
    /// A write was refused, or it failed after it was committed. Then the rows tell by
    /// themselves whether they changed.
    pub(super) fn doubt(&mut self) {
        // It knows the pages of something that was taken back.
        self.map = self.map.take().filter(|map| !map.is_new);
        self.held = None;
    }
}
