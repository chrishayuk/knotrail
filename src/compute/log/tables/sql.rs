//! Statements and tables.
/// An entry of a log is only ever added. A row of a tick is written again when
/// the tick changes.
pub const SCHEMA: &str = "CREATE TABLE knotrail_session(
      id INTEGER PRIMARY KEY,
      name TEXT NOT NULL UNIQUE,
      format INTEGER NOT NULL,
      content BLOB NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32)) STRICT;
    CREATE TABLE knotrail_log(
      session INTEGER NOT NULL,
      number INTEGER NOT NULL,
      entry BLOB NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32),
      PRIMARY KEY(session,number)) STRICT, WITHOUT ROWID;
    CREATE TABLE knotrail_tick(
      session INTEGER NOT NULL,
      tick INTEGER NOT NULL,
      content BLOB NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32),
      PRIMARY KEY(session,tick)) STRICT, WITHOUT ROWID;
    CREATE TABLE knotrail_checkpoint(
      session INTEGER NOT NULL,
      number INTEGER NOT NULL,
      content BLOB NOT NULL,
      PRIMARY KEY(session,number)) STRICT;";

pub const SESSION: &str = "SELECT id,format,content,digest FROM knotrail_session WHERE name=?1";
pub const ADD_SESSION: &str =
    "INSERT INTO knotrail_session(name,format,content,digest) VALUES(?1,?2,?3,?4)";
pub const SET_SESSION: &str = "UPDATE knotrail_session SET content=?2,digest=?3 WHERE id=?1";

pub const ADD_ENTRY: &str = "INSERT INTO knotrail_log(session,number,entry,digest)
     VALUES(?1,?2,?3,?4)";
pub const ENTRY: &str = "SELECT entry,digest FROM knotrail_log WHERE session=?1 AND number=?2";
pub const ENTRIES: &str =
    "SELECT number,entry,digest FROM knotrail_log WHERE session=?1 ORDER BY number";

pub const SET_TICK: &str = "INSERT INTO knotrail_tick(session,tick,content,digest)
     VALUES(?1,?2,?3,?4) ON CONFLICT(session,tick)
     DO UPDATE SET content=excluded.content,digest=excluded.digest";
pub const TICK: &str = "SELECT content,digest FROM knotrail_tick WHERE session=?1 AND tick=?2";
/// Rows of ticks that there are not.
pub const DROP_TICKS: &str = "DELETE FROM knotrail_tick WHERE session=?1 AND (tick<0 OR tick>=?2)";
pub const COUNT_TICKS: &str = "SELECT count(*) FROM knotrail_tick WHERE session=?1";

pub const TICKS: &str = "SELECT tick,content,digest FROM knotrail_tick WHERE session=?1";

pub const ADD_CHECKPOINT: &str = "INSERT INTO knotrail_checkpoint(session,number,content)
     VALUES(?1,?2,?3) ON CONFLICT(session,number) DO UPDATE SET content=excluded.content";
pub const CHECKPOINTS: &str =
    "SELECT number,content FROM knotrail_checkpoint WHERE session=?1 ORDER BY number";
