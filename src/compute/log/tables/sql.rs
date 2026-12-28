//! Statements and tables.
/// An entry of a log is only ever added. A row of a tick is written again when
/// the tick changes.
///
/// The column that can be long is the last one of its table. A long value goes on in
/// other pages, and SQLite walks through all of them to reach a column behind it.
pub const SCHEMA: &str = "CREATE TABLE knotrail_session(
      id INTEGER PRIMARY KEY,
      name TEXT NOT NULL UNIQUE,
      format INTEGER NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32),
      content BLOB NOT NULL) STRICT;
    CREATE TABLE knotrail_log(
      session INTEGER NOT NULL,
      number INTEGER NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32),
      entry BLOB NOT NULL,
      PRIMARY KEY(session,number)) STRICT, WITHOUT ROWID;
    CREATE TABLE knotrail_tick(
      session INTEGER NOT NULL,
      tick INTEGER NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32),
      content BLOB NOT NULL,
      PRIMARY KEY(session,tick)) STRICT, WITHOUT ROWID;
    CREATE TABLE knotrail_placed(
      session INTEGER NOT NULL,
      node INTEGER NOT NULL,
      first INTEGER NOT NULL,
      until INTEGER NOT NULL,
      provenance BLOB CHECK(length(provenance)=32),
      digest BLOB NOT NULL CHECK(length(digest)=32),
      result INTEGER NOT NULL,
      PRIMARY KEY(session,node,first)) STRICT, WITHOUT ROWID;
    CREATE INDEX knotrail_placed_until ON knotrail_placed(until);
    CREATE TABLE knotrail_result(
      number INTEGER PRIMARY KEY AUTOINCREMENT,
      cause BLOB NOT NULL CHECK(length(cause)=32),
      codec INTEGER NOT NULL,
      kind INTEGER NOT NULL,
      identity BLOB NOT NULL CHECK(length(identity)=32),
      digest BLOB NOT NULL CHECK(length(digest)=32),
      holders INTEGER NOT NULL,
      value BLOB NOT NULL,
      UNIQUE(cause,codec)) STRICT;
    CREATE INDEX knotrail_result_free ON knotrail_result(number) WHERE holders<=0;
    CREATE TABLE knotrail_derived(
      session INTEGER PRIMARY KEY,
      turn INTEGER NOT NULL,
      rows INTEGER NOT NULL,
      sum BLOB NOT NULL CHECK(length(sum)=32),
      bytes INTEGER NOT NULL,
      gaps INTEGER NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32)) STRICT;";
/// One of the tables.
pub const TABLE: &str = "knotrail_session";

pub const SESSION: &str = "SELECT id,format,content,digest FROM knotrail_session WHERE name=?1";
pub const ADD_SESSION: &str =
    "INSERT INTO knotrail_session(name,format,content,digest) VALUES(?1,?2,?3,?4)";
pub const SET_SESSION: &str = "UPDATE knotrail_session SET content=?2,digest=?3 WHERE id=?1";

pub const ADD_ENTRY: &str = "INSERT INTO knotrail_log(session,number,entry,digest)
     VALUES(?1,?2,?3,?4)";
pub const ENTRY: &str = "SELECT entry,digest FROM knotrail_log WHERE session=?1 AND number=?2";
/// Entries from this one on, as whoever reads the whole log finds them.
pub const DIGESTS: &str =
    "SELECT number,digest FROM knotrail_log WHERE session=?1 AND number>=?2 ORDER BY number";
pub const ENTRIES: &str =
    "SELECT number,entry,digest FROM knotrail_log WHERE session=?1 ORDER BY number";

pub const SET_TICK: &str = "INSERT INTO knotrail_tick(session,tick,content,digest)
     VALUES(?1,?2,?3,?4) ON CONFLICT(session,tick)
     DO UPDATE SET content=excluded.content,digest=excluded.digest";
pub const TICK: &str = "SELECT content,digest FROM knotrail_tick WHERE session=?1 AND tick=?2";
/// Rows of ticks that there are not.
pub const DROP_TICKS: &str = "DELETE FROM knotrail_tick WHERE session=?1 AND (tick<0 OR tick>=?2)";
/// The rows of others, as they stand in the table.
pub const TICKS_OF_OTHERS: &str =
    "SELECT session,tick,content,digest FROM knotrail_tick NOT INDEXED WHERE session<>?1";
pub const FORGET_TICKS: &str = "DELETE FROM knotrail_tick";
pub const KEEP_TICK: &str = "INSERT INTO knotrail_tick(session,tick,content,digest)
     VALUES(?1,?2,?3,?4) ON CONFLICT DO NOTHING";
/// The rows of a session, wherever they stand.
pub const ALL_TICKS: &str = "SELECT count(*) FROM knotrail_tick NOT INDEXED WHERE +session=?1";
/// Rows from this one on, as whoever reads all of them in order finds them.
pub const COUNT_TICKS: &str = "SELECT count(*) FROM knotrail_tick WHERE session=?1 AND tick>=?2";

/// The columns of a row and the cause of its result.
macro_rules! placed {
    ($rest:literal) => {
        concat!(
            "SELECT p.first,p.until,p.provenance,p.digest,p.result,r.cause,p.node,p.session
             FROM knotrail_placed p LEFT JOIN knotrail_result r ON r.number=p.result ",
            $rest
        )
    };
}
pub const PLACED_OF: &str = placed!("WHERE p.session=?1 ORDER BY p.node,p.first");
pub const PLACED_BEFORE: &str =
    placed!("WHERE p.session=?1 AND p.node=?2 AND p.first<?3 ORDER BY p.first DESC LIMIT 1");
pub const PLACED_FROM: &str =
    placed!("WHERE p.session=?1 AND p.node=?2 AND p.first>=?3 AND p.first<?4 ORDER BY p.first");
/// Where the rows of an occurrence begin that end there, from the index alone.
pub const PLACED_UNTIL: &str = "SELECT first FROM knotrail_placed INDEXED BY knotrail_placed_until
     WHERE until=?1 AND session=?2 AND node=?3 AND first<?4";
pub const OLDEST_PLACED: &str = placed!("ORDER BY p.until LIMIT 1");
pub const ADD_PLACED: &str =
    "INSERT INTO knotrail_placed(session,node,first,until,provenance,digest,result)
     VALUES(?1,?2,?3,?4,?5,?6,?7)";
pub const END_PLACED: &str = "UPDATE knotrail_placed SET until=?4,digest=?5
     WHERE session=?1 AND node=?2 AND first=?3";
pub const DROP_PLACED: &str =
    "DELETE FROM knotrail_placed WHERE session=?1 AND node=?2 AND first=?3";

pub const RESULT: &str =
    "SELECT cause,kind,identity,value,digest FROM knotrail_result WHERE number=?1";
pub const RESULT_OF: &str = "SELECT number,kind,identity,value,digest FROM knotrail_result
     WHERE cause=?1 AND codec=?2";
pub const RESULTS: &str =
    "SELECT number,cause,kind,identity,value,digest,codec FROM knotrail_result";
pub const ADD_RESULT: &str =
    "INSERT INTO knotrail_result(cause,codec,kind,identity,value,digest,holders)
     VALUES(?1,?2,?3,?4,?5,?6,0)";
pub const SET_RESULT: &str =
    "UPDATE knotrail_result SET kind=?2,identity=?3,value=?4,digest=?5 WHERE number=?1";
pub const HOLD: &str = "UPDATE knotrail_result SET holders=holders+?2 WHERE number=?1";
/// Numbers go up, so the lowest is the oldest.
pub const DROP_FREE: &str = "DELETE FROM knotrail_result WHERE number=(
    SELECT number FROM knotrail_result WHERE holders<=0 ORDER BY number LIMIT 1)
    RETURNING digest,length(value)";

/// The last entry of a log, by its digest.
macro_rules! last_of {
    ($session:literal) => {
        concat!(
            "SELECT digest FROM knotrail_log WHERE session=",
            $session,
            " ORDER BY number DESC LIMIT 1"
        )
    };
}
pub const LAST_OF: &str = last_of!("?1");
/// The row of a session and the end of its log.
pub const END_OF: &str = concat!(
    "SELECT s.content,(",
    last_of!("s.id"),
    ") FROM knotrail_session s WHERE s.id=?1"
);
/// What is counted for every session and for the results, also where no row says it.
pub const TALLIES: &str = concat!(
    "SELECT o.id,t.turn,t.rows,t.sum,t.bytes,t.gaps,t.digest,(",
    last_of!("o.id"),
    ") FROM (SELECT 0 AS id UNION ALL SELECT id FROM knotrail_session) o
     LEFT JOIN knotrail_derived t ON t.session=o.id"
);
pub const SET_TALLY: &str =
    "INSERT OR REPLACE INTO knotrail_derived(session,turn,rows,sum,bytes,gaps,digest)
     VALUES(?1,?2,?3,?4,?5,?6,?7)";
/// Results that are held by another number of rows than they say.
pub const MISHELD: &str = "SELECT count(*) FROM knotrail_result r LEFT JOIN
    (SELECT result,count(*) AS n FROM knotrail_placed GROUP BY result) p
    ON p.result=r.number WHERE r.holders<>ifnull(p.n,0)";
/// Count again how many rows hold each result.
pub const HOLD_AGAIN: &str = "UPDATE knotrail_result SET holders=0 WHERE holders<>0;
    UPDATE knotrail_result SET holders=p.n FROM
    (SELECT result,count(*) AS n FROM knotrail_placed GROUP BY result) p
    WHERE p.result=number;";
/// Everything that can be made again from the logs, but the rows of ticks. Without a
/// condition SQLite clears a tree without a search in it, so its order does not matter.
pub const FORGET: &str = "DELETE FROM knotrail_placed; DELETE FROM knotrail_result;
    DELETE FROM knotrail_derived;";
pub const OTHER_TURN: &str = "SELECT 1+(random()&0x3fffffffffffffff)";
pub const FORGET_TALLIES: &str = "DELETE FROM knotrail_derived";
/// All pages, the list of free ones and every tree. A limit is needed, or it stops after
/// a hundred messages. This is the largest.
pub const CHECK: &str = "PRAGMA integrity_check(2147483647)";
pub const DERIVED_TREES: &str = "SELECT name,rootpage FROM sqlite_schema WHERE rootpage>0
     AND tbl_name IN ('knotrail_placed','knotrail_result','knotrail_derived')";
/// Every session, for the commits that each names.
pub const NAMES: &str = "SELECT name FROM knotrail_session ORDER BY id";
pub const ALL_SESSIONS: &str = "SELECT content FROM knotrail_session";
