//! The log of an evolution in SQLite, if that is built in. Without it nothing is
//! kept and the test goes on with the log that it has.
use super::Pupil;
#[cfg(feature = "sqlite")]
use super::{Bits, LINEAGE};
use knotrail::compute::{Checkpoint, Evolution, Log};

#[cfg(not(feature = "sqlite"))]
pub struct Kept;
#[cfg(not(feature = "sqlite"))]
impl Kept {
    pub fn new() -> Self {
        Self
    }
    pub fn save(&mut self, _: &Evolution<Pupil>) {}
    pub fn keep(&mut self, _: &Checkpoint) {}
    pub fn load(&mut self, log: &Log) -> Log {
        log.clone()
    }
    pub fn load_with_older_rows(&mut self, log: &Log) -> (Log, usize) {
        (log.clone(), 0)
    }
}
/// The rows of ticks take part in what is made from it.
#[cfg(feature = "sqlite")]
pub struct Kept {
    db: rusqlite::Connection,
}
#[cfg(feature = "sqlite")]
impl Kept {
    pub fn new() -> Self {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        let tx = db.transaction().unwrap();
        knotrail::compute::tables::create(&tx).unwrap();
        // Every row that a tick ever had.
        let older = "CREATE TABLE older(tick INTEGER, content BLOB, digest BLOB);
            CREATE TRIGGER moved AFTER UPDATE ON knotrail_tick BEGIN
              INSERT INTO older VALUES(old.tick,old.content,old.digest); END;";
        tx.execute_batch(older).unwrap();
        tx.commit().unwrap();
        Self { db }
    }
    /// Before the session hands over what is in here.
    pub fn save(&mut self, e: &Evolution<Pupil>) {
        let tx = self.db.transaction().unwrap();
        let saved =
            knotrail::compute::tables::save(&tx, &LINEAGE, "pupil", &Bits, e.session(), None);
        // The caller hands over the one of the log in memory, which is the same.
        drop(saved.unwrap());
        tx.commit().unwrap();
    }
    pub fn keep(&mut self, checkpoint: &Checkpoint) {
        let tx = self.db.transaction().unwrap();
        knotrail::compute::tables::keep(&tx, &LINEAGE, "pupil", checkpoint).unwrap();
        tx.commit().unwrap();
    }
    pub fn load(&mut self, log: &Log) -> Log {
        Self::read(&self.db.transaction().unwrap(), log)
    }
    fn read(tx: &rusqlite::Transaction<'_>, log: &Log) -> Log {
        let read = knotrail::compute::tables::load(tx, &LINEAGE, "pupil").unwrap();
        let read = read.unwrap();
        assert_eq!(&read, log);
        read
    }
    /// The same after somebody has put rows of an earlier save in place of those of
    /// now, each with its right digest, and how many that were.
    pub fn load_with_older_rows(&mut self, log: &Log) -> (Log, usize) {
        let old = "UPDATE knotrail_tick SET (content,digest)=(
              SELECT content,digest FROM older WHERE older.tick=knotrail_tick.tick LIMIT 1)
            WHERE EXISTS(SELECT 1 FROM older WHERE older.tick=knotrail_tick.tick
              AND older.digest<>knotrail_tick.digest)";
        // Nothing of this is committed.
        let tx = self.db.transaction().unwrap();
        let rows = tx.execute(old, []).unwrap();
        (Self::read(&tx, log), rows)
    }
}
