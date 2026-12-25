//! Named branch heads and segments published in one SQLite transaction.
use super::{segment::Verify, Commit, Store};
use crate::{
    journal::Failure,
    snapshot::{Error, Pin},
};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::path::Path;

mod sql {
    pub const SCHEMA: &str = "PRAGMA synchronous=FULL;
        CREATE TABLE IF NOT EXISTS ordered2_segment(
          sequence INTEGER PRIMARY KEY,
          pin BLOB NOT NULL UNIQUE CHECK(length(pin)=32),
          data BLOB NOT NULL) STRICT;
        CREATE TABLE IF NOT EXISTS ordered2_head(
          branch TEXT PRIMARY KEY,
          tip BLOB NOT NULL CHECK(length(tip)=32)) STRICT;";
    pub const SEGMENTS: &str = "SELECT pin,data FROM ordered2_segment ORDER BY sequence";
    pub const ADD_SEGMENT: &str =
        "INSERT INTO ordered2_segment(pin,data) VALUES(?1,?2) ON CONFLICT DO NOTHING";
    pub const HEAD: &str = "SELECT tip FROM ordered2_head WHERE branch=?1";
    pub const HEADS: &str = "SELECT branch,tip FROM ordered2_head ORDER BY branch";
    pub const CREATE_HEAD: &str =
        "INSERT INTO ordered2_head(branch,tip) VALUES(?1,?2) ON CONFLICT DO NOTHING";
    pub const MOVE_HEAD: &str = "UPDATE ordered2_head SET tip=?2 WHERE branch=?1 AND tip=?3";
}

/// Experimental reference repository in a dedicated private file.
/// Heads are discovery aids. Keep trusted commit pins elsewhere.
pub struct Repository {
    db: Connection,
}
fn tip(db: &Connection, branch: &str) -> Result<Option<Pin>, Failure> {
    Ok(db.query_row(sql::HEAD, [branch], |r| r.get(0)).optional()?)
}
/// A head write that matched no row lost a race or named a taken branch.
fn moved(rows: usize) -> Result<(), Failure> {
    match rows {
        1 => Ok(()),
        _ => Err(Error::Stale.into()),
    }
}
impl Repository {
    /// Create or open a repository.
    pub fn open(file: &Path) -> Result<Self, Failure> {
        let db = Connection::open(file)?;
        db.execute_batch(sql::SCHEMA)?;
        Ok(Self { db })
    }
    fn write(&mut self) -> Result<Transaction<'_>, Failure> {
        let mode = TransactionBehavior::Immediate;
        Ok(self.db.transaction_with_behavior(mode)?)
    }
    /// Read every segment into a store.
    pub fn load(&self, verify: Verify) -> Result<Store<'static>, Failure> {
        let mut store = Store::new();
        let mut stmt = self.db.prepare(sql::SEGMENTS)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            store.attach(row.get::<_, Vec<u8>>(1)?, row.get(0)?, verify)?;
        }
        Ok(store)
    }
    /// Current tip of a branch.
    pub fn head(&self, branch: &str) -> Result<Option<Pin>, Failure> {
        tip(&self.db, branch)
    }
    /// Branch names and tips in name order.
    pub fn branches(&self) -> Result<Vec<(String, Pin)>, Failure> {
        let mut stmt = self.db.prepare(sql::HEADS)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Start a branch at the current tip of another one.
    pub fn branch(&mut self, name: &str, from: &str) -> Result<Pin, Failure> {
        let tx = self.write()?;
        let start = tip(&tx, from)?.ok_or(Error::Missing)?;
        moved(tx.execute(sql::CREATE_HEAD, params![name, start])?)?;
        tx.commit()?;
        Ok(start)
    }
    /// Append a commit's segment and advance the branch from the commit's
    /// first parent, or create it for a parentless commit. Both or neither.
    ///
    /// Other parents of a merge are not looked up here. Prepare merges from a
    /// store loaded from this repository.
    pub fn publish(&mut self, branch: &str, commit: &Commit) -> Result<Pin, Failure> {
        let (pin, segment) = (commit.pin(), commit.segment());
        let tx = self.write()?;
        tx.execute(sql::ADD_SEGMENT, params![segment.pin(), segment.bytes()])?;
        moved(match commit.parents().first() {
            Some(parent) => tx.execute(sql::MOVE_HEAD, params![branch, pin, parent])?,
            None => tx.execute(sql::CREATE_HEAD, params![branch, pin])?,
        })?;
        tx.commit()?;
        Ok(pin)
    }
}
