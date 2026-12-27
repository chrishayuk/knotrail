//! Statements and tables.
/// Ask the device to empty its cache with each sync, also while a file is created.
pub const FLUSH_DEVICE: &str = "PRAGMA fullfsync=1;";
/// The cache is in KiB and takes only what is touched. Results are found by a
/// digest, so a save of very many goes all over the index. Once that outgrows the
/// cache, SQLite writes pages out and reads them again for nearly every row.
pub const CACHE: &str = "PRAGMA cache_size=-65536;";
/// Every archive has it since version 0.4.2.
pub const SIZE: &str = "compute_size";
/// Every archive has it, also one of an earlier version.
pub const SESSIONS: &str = "compute_session";
pub const SCHEMA: &str = "CREATE TABLE compute_session(
      name TEXT PRIMARY KEY,
      digest BLOB NOT NULL CHECK(length(digest)=32),
      evidence BLOB NOT NULL) STRICT;
    CREATE TABLE compute_result(
      sequence INTEGER PRIMARY KEY,
      cause BLOB NOT NULL UNIQUE CHECK(length(cause)=32),
      digest BLOB NOT NULL CHECK(length(digest)=32),
      identity BLOB NOT NULL CHECK(length(identity)=32),
      used INTEGER NOT NULL,
      value BLOB NOT NULL) STRICT;
    CREATE INDEX compute_result_used ON compute_result(used);
    CREATE TABLE compute_tick(
      name TEXT NOT NULL,
      tick INTEGER NOT NULL,
      observations BLOB NOT NULL,
      PRIMARY KEY(name,tick)) STRICT;
    CREATE TABLE compute_size(
      one INTEGER PRIMARY KEY CHECK(one=1),
      bytes INTEGER NOT NULL,
      lost INTEGER NOT NULL) STRICT;
    INSERT INTO compute_size VALUES(1,0,0);
    CREATE TRIGGER compute_result_added AFTER INSERT ON compute_result
      BEGIN UPDATE compute_size SET bytes=bytes+length(new.value); END;
    CREATE TRIGGER compute_result_dropped AFTER DELETE ON compute_result
      BEGIN UPDATE compute_size SET bytes=bytes-length(old.value),lost=lost+1; END;";

pub const SAVE_SESSION: &str = "INSERT INTO compute_session(name,digest,evidence) VALUES(?1,?2,?3)
     ON CONFLICT(name) DO UPDATE SET digest=excluded.digest,evidence=excluded.evidence";
pub const SESSION: &str = "SELECT digest,evidence FROM compute_session WHERE name=?1";
pub const HEAD: &str = "SELECT digest FROM compute_session WHERE name=?1";

pub const ADD_TICK: &str = "INSERT INTO compute_tick(name,tick,observations) VALUES(?1,?2,?3)";
pub const DROP_TICKS: &str = "DELETE FROM compute_tick WHERE name=?1";
/// Changes when another connection commits something, and never otherwise.
pub const VERSION: &str = "PRAGMA data_version";
/// Ticks are numbered from zero, so with that many none is missing or extra.
/// This goes through all of them.
pub const HAS_TICKS: &str = "SELECT count(*)=?2 AND coalesce(min(tick)=0 AND max(tick)=?2-1,1)
     FROM compute_tick WHERE name=?1";
pub const TICKS: &str = "SELECT tick,observations FROM compute_tick WHERE name=?1 ORDER BY tick";

pub const LAST_USE: &str = "SELECT coalesce(max(used),0) FROM compute_result";
pub const FORGET_USE: &str = "UPDATE compute_result SET used=1";
pub const TOUCH: &str = "UPDATE compute_result SET used=?2 WHERE cause=?1 RETURNING length(value)";
/// For a result that is in use although another session replaced it.
pub const RESTORE: &str = "UPDATE compute_result SET used=?2 WHERE cause=?1 AND used=0";
/// Some of the results that were replaced.
pub const SOME_REPLACED: &str = "SELECT cause FROM compute_result WHERE used=0 LIMIT ?1";
/// Note an earlier use, unless there was a later one or it was replaced.
pub const USED_AT: &str = "UPDATE compute_result SET used=?2 WHERE cause=?1 AND used>0 AND used<?2";
/// Not `ON CONFLICT DO NOTHING`, with which SQLite keeps a journal for each row
/// to take back what the trigger did. It is written to a file once it was large.
pub const ADD: &str = "INSERT OR IGNORE INTO compute_result(cause,digest,identity,used,value)
     VALUES(?1,?2,?3,?4,?5)";
pub const RESULT: &str = "SELECT digest,identity,value,used FROM compute_result WHERE cause=?1";
pub const DROP: &str = "DELETE FROM compute_result WHERE cause=?1";
pub const DROP_OLDEST: &str = "DELETE FROM compute_result WHERE sequence=(
    SELECT sequence FROM compute_result WHERE used<=?1 ORDER BY used,sequence LIMIT 1)
    RETURNING cause";
pub const HELD: &str = "SELECT bytes FROM compute_size";
/// Counts every deletion, whoever did it.
pub const LOST: &str = "SELECT lost FROM compute_size";
