//! What one opened repository remembers of the sessions that were saved through it, so
//! that a save need not read again what belongs to others or what it has read before.
use super::{
    pages::{schema, Map, Unmapped, Written},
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
/// So many cost nothing beside a save, which writes some of every table. Without them a
/// small file would wait long for its map, since each table has a page of its own.
const FREE_PAGES: u64 = 32;
/// To read and check a page of a log takes at least so many times as long as to ask SQLite
/// for a page.
const CHEAPER: u64 = 4;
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
    /// Of the tables when the transaction began.
    schema: Option<i64>,
    sessions: BTreeMap<i64, One>,
    /// Bytes of everything derived.
    held: Option<i64>,
    /// See [`Left::results`].
    results: Option<Established>,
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
    /// How many writes looked at their pages, and how many asked for a check of the file.
    #[cfg(test)]
    pub(super) looked: std::cell::Cell<[u32; 2]>,
}
impl Default for Seen {
    fn default() -> Self {
        Self {
            version: None,
            schema: None,
            sessions: BTreeMap::new(),
            held: None,
            results: None,
            map: None,
            spent: FEW_PAGES,
            next: 0,
            #[cfg(test)]
            is_refusing: false,
            #[cfg(test)]
            is_unsure: false,
            #[cfg(test)]
            looked: Default::default(),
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
/// Shared results that a save compared with their count, or wrote itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Established {
    /// The digest of their count.
    pub count: Pin,
    /// See `epoch_of` beside the count.
    pub epoch: i64,
    /// All refutations that it knew of.
    pub refuted: Pin,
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
    /// None if nobody vouches for the shared results, or nothing was ever refuted.
    pub results: Option<Established>,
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
        self.schema = Some(schema(tx)?);
        let map = self.map.take();
        self.map = map
            .zip(log)
            .and_then(|(mut map, log)| map.is_current(tx, log).then_some(map));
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
            #[cfg(test)]
            looked: self.looked.take().into(),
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
    /// The shared results as the last save through this repository left them, if nobody wrote
    /// since and nothing was written over what it left. **Whoever gets None compares them.**
    pub fn results(&self) -> Option<Established> {
        self.results.filter(|_| self.map.is_some())
    }
    /// The number that [`Self::renew`] saw.
    pub(super) fn version(&self) -> Option<i64> {
        self.version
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
            return Some(self.looked(map.written(tx, log)));
        }
        let is_made = self.makes_table(tx);
        self.spent += read.map_or(0, |bytes| LEAST + CHEAPER * bytes / PAGE);
        if self.spent >= self.next {
            let most = FREE_PAGES + mem::take(&mut self.spent);
            match Map::new(tx, log, most) {
                Ok((map, pages)) => {
                    (self.map, self.next) = (Some(map), pages.saturating_sub(FREE_PAGES))
                }
                Err(Unmapped::TooMany) => self.next = 2 * most,
                Err(Unmapped::Never) => self.next = u64::MAX,
                Err(Unmapped::Twice) => return Some(Written::UNSURE),
            }
        }
        is_made.then(|| self.looked(Written::TABLE))
    }
    /// Whether the transaction made a table. **Its first page can come from a list of free
    /// pages that is wrong,** and in a file of v0.9.0 the first save makes tables that
    /// v0.9.0 would not. Each is made once in a file.
    fn makes_table(&self, tx: &Connection) -> bool {
        self.schema.is_none() || schema(tx).ok() != self.schema
    }
    /// Whether a page of any table can have two owners after this transaction. If there is no
    /// map, only a new table says so.
    pub(super) fn is_strange(&self, tx: &Connection, log: Option<&File>) -> bool {
        let written = match self.map.as_ref().zip(log) {
            Some((map, log)) => map.written(tx, log),
            None if self.makes_table(tx) => Written::TABLE,
            None => return false,
        };
        self.looked(written).is_strange
    }
    fn looked(&self, written: Written) -> Written {
        #[cfg(test)]
        {
            let [all, strange] = self.looked.get();
            self.looked
                .set([all + 1, strange + u32::from(written.is_strange)]);
        }
        written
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
        self.results = left.results;
    }
    /// A write was refused, or it failed after it was committed. Then the rows tell by
    /// themselves whether they changed.
    pub(super) fn doubt(&mut self) {
        // It knows the pages of something that was taken back.
        self.map = self.map.take().filter(|map| !map.is_new);
        (self.held, self.results) = (None, None);
    }
}
