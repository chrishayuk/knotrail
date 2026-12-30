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
    CREATE TABLE knotrail_checkpoint(
      session INTEGER NOT NULL,
      number INTEGER NOT NULL,
      content BLOB NOT NULL,
      PRIMARY KEY(session,number)) STRICT;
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
pub const CONTENT: &str = "SELECT content FROM knotrail_session WHERE id=?1";
pub const ADD_SESSION: &str =
    "INSERT INTO knotrail_session(name,format,content,digest) VALUES(?1,?2,?3,?4)";
pub const SET_SESSION: &str = "UPDATE knotrail_session SET content=?2,digest=?3 WHERE id=?1";

pub const ADD_ENTRY: &str = "INSERT INTO knotrail_log(session,number,entry,digest)
     VALUES(?1,?2,?3,?4)";
pub const ENTRY: &str = "SELECT entry,digest FROM knotrail_log WHERE session=?1 AND number=?2";
pub const ENTRY_DIGEST: &str = "SELECT digest FROM knotrail_log WHERE session=?1 AND number=?2";
pub const ENTRIES: &str =
    "SELECT number,entry,digest FROM knotrail_log WHERE session=?1 ORDER BY number";
pub const ENTRIES_FROM: &str = "SELECT number,entry,digest FROM knotrail_log
     WHERE session=?1 AND number>=?2 ORDER BY number";

pub const SET_TICK: &str = "INSERT INTO knotrail_tick(session,tick,content,digest)
     VALUES(?1,?2,?3,?4) ON CONFLICT(session,tick)
     DO UPDATE SET content=excluded.content,digest=excluded.digest";
pub const TICK: &str = "SELECT content,digest FROM knotrail_tick WHERE session=?1 AND tick=?2";
/// The rows of a session, wherever they stand.
pub const ALL_TICKS: &str = "SELECT count(*) FROM knotrail_tick NOT INDEXED WHERE +session=?1";
/// Rows from this one on, as whoever reads all of them in order finds them.
pub const COUNT_TICKS: &str = "SELECT count(*) FROM knotrail_tick WHERE session=?1 AND tick>=?2";

pub const ADD_CHECKPOINT: &str = "INSERT INTO knotrail_checkpoint(session,number,content)
     VALUES(?1,?2,?3) ON CONFLICT(session,number) DO UPDATE SET content=excluded.content";
pub const CHECKPOINT: &str =
    "SELECT content FROM knotrail_checkpoint WHERE session=?1 AND number=?2";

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
pub const PLACED_ALL: &str = placed!("");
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
/// The digest of each result and the length of its value.
pub const RESULT_DIGESTS: &str = "SELECT digest,length(value) FROM knotrail_result NOT INDEXED";
/// Whether there is any result.
pub const HAS_RESULTS: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_result NOT INDEXED)";
pub const HAS_DERIVED: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_result NOT INDEXED)
     OR EXISTS(SELECT 1 FROM knotrail_placed NOT INDEXED)";
pub const HAS_PLACED: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_placed WHERE session=?1)";
pub const ADD_RESULT: &str =
    "INSERT INTO knotrail_result(cause,codec,kind,identity,value,digest,holders)
     VALUES(?1,?2,?3,?4,?5,?6,0)";
pub const DROP_RESULT: &str = "DELETE FROM knotrail_result WHERE number=?1";
pub const HOLD: &str = "UPDATE knotrail_result SET holders=holders+?2 WHERE number=?1";
/// For which places without a row a call pays. v0.9.0 leaves it alone.
pub const DROPPED_SCHEMA: &str = "CREATE TABLE knotrail_dropped(
      owner BLOB NOT NULL,
      part INTEGER NOT NULL,
      content BLOB NOT NULL,
      digest BLOB NOT NULL,
      PRIMARY KEY(owner,part)) STRICT, WITHOUT ROWID;";
/// The first entry of every log.
pub const OWNERS: &str = "SELECT digest FROM knotrail_log WHERE number=0";
pub const HAS_DROPPED: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_dropped WHERE owner=
    (SELECT digest FROM knotrail_log WHERE session=?1 AND number=0))";
pub const DROPPED: &str = "SELECT part,content,digest FROM knotrail_dropped WHERE owner=?1";
pub const DROPPED_PART: &str =
    "SELECT content,digest FROM knotrail_dropped WHERE owner=?1 AND part=?2";
pub const SET_DROPPED: &str =
    "INSERT OR REPLACE INTO knotrail_dropped(owner,part,content,digest) VALUES(?1,?2,?3,?4)";
pub const DROP_DROPPED: &str = "DELETE FROM knotrail_dropped WHERE owner=?1";
pub const DROP_DROPPED_PART: &str = "DELETE FROM knotrail_dropped WHERE owner=?1 AND part=?2";
/// Numbers go up, so the lowest is the oldest.
pub const DROP_FREE: &str = "DELETE FROM knotrail_result WHERE number=(
    SELECT number FROM knotrail_result WHERE holders<=0 ORDER BY number LIMIT 1)
    RETURNING digest,length(value)";

/// What helps to know which results were found to be wrong. v0.9.0 leaves it alone.
pub const DOUBT_SCHEMA: &str = "CREATE TABLE knotrail_doubt(
      owner BLOB PRIMARY KEY,
      content BLOB NOT NULL,
      digest BLOB NOT NULL) STRICT, WITHOUT ROWID;";
pub const DOUBT: &str = "SELECT content,digest FROM knotrail_doubt WHERE owner=?1";
pub const DOUBTS_OF_SESSIONS: &str = "SELECT owner FROM knotrail_doubt WHERE owner<>x''";
pub const SET_DOUBT: &str = "INSERT OR REPLACE INTO knotrail_doubt(owner,content,digest)
     VALUES(?1,?2,?3)";
/// The digest of a row that says what is there of a session, or of the results.
pub const DERIVED_DIGEST: &str = "SELECT digest FROM knotrail_derived WHERE session=?1";
/// Every session and the first entry of its log.
pub const SESSIONS_WITH_BEGIN: &str = "SELECT s.content,s.name,s.digest,
     (SELECT l.digest FROM knotrail_log l WHERE l.session=s.id AND l.number=0),s.id
     FROM knotrail_session s";
pub const DIGEST_AT: &str = "SELECT digest FROM knotrail_log WHERE session=?1 AND number=?2";
/// The entries of one kind, the last one first, each with the digest of the one before. The
/// kind stands behind the number, which has 8 bytes.
pub const RECEIPTS_BACKWARDS: &str = "SELECT l.number,l.entry,l.digest,
     (SELECT b.digest FROM knotrail_log b WHERE b.session=l.session AND b.number=l.number-1)
     FROM knotrail_log l WHERE l.session=?1 AND substr(l.entry,9,1)=?2 ORDER BY l.number DESC";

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
macro_rules! tallies {
    ($owners:literal) => {
        concat!(
            "SELECT o.id,t.turn,t.rows,t.sum,t.bytes,t.gaps,t.digest,(",
            last_of!("o.id"),
            ") FROM (",
            $owners,
            ") o LEFT JOIN knotrail_derived t ON t.session=o.id"
        )
    };
}
/// What is counted for every session and for the results, also where no row says it.
pub const TALLIES: &str = tallies!("SELECT 0 AS id UNION ALL SELECT id FROM knotrail_session");
/// The same for one of them.
pub const TALLY: &str = tallies!("SELECT ?1 AS id");
pub const SET_TALLY: &str =
    "INSERT OR REPLACE INTO knotrail_derived(session,turn,rows,sum,bytes,gaps,digest)
     VALUES(?1,?2,?3,?4,?5,?6,?7)";
/// Results that are held by another number of rows than they say.
pub const MISHELD: &str = "SELECT count(*) FROM knotrail_result r LEFT JOIN
    (SELECT result,count(*) AS n FROM knotrail_placed GROUP BY result) p
    ON p.result=r.number WHERE r.holders<>ifnull(p.n,0)";
pub const OTHER_TURN: &str = "SELECT 1+(random()&0x3fffffffffffffff)";
/// What can be repaired in place, and whether it is a tree of ticks.
pub const DERIVED_TREES: &str = "SELECT name,rootpage,tbl_name='knotrail_tick' FROM sqlite_schema
     WHERE rootpage>0
     AND tbl_name IN ('knotrail_placed','knotrail_result','knotrail_derived','knotrail_tick')";
/// Whether no row says anything of the results of a session.
pub const HAS_NO_RESULTS: &str =
    "SELECT NOT EXISTS(SELECT 1 FROM knotrail_placed NOT INDEXED WHERE +session=?1)
     AND NOT EXISTS(SELECT 1 FROM knotrail_derived NOT INDEXED WHERE +session=?1)";
/// Whether nothing at all is derived, so that nothing of it can be lost.
pub const IS_EMPTY: &str = "SELECT NOT EXISTS(SELECT 1 FROM knotrail_placed NOT INDEXED)
     AND NOT EXISTS(SELECT 1 FROM knotrail_result NOT INDEXED)
     AND NOT EXISTS(SELECT 1 FROM knotrail_derived NOT INDEXED)";
/// Every session, for the commits that each names.
/// Of all sessions, wherever they stand and whoever they belong to.
pub const EVERY_ENTRY: &str = "SELECT count(*) FROM knotrail_log NOT INDEXED";
pub const EVERY_CHECKPOINT: &str =
    "SELECT session,number,content FROM knotrail_checkpoint NOT INDEXED";
pub const EVERY_TICK: &str = "SELECT count(*) FROM knotrail_tick NOT INDEXED";
pub const ALL_SESSIONS: &str = "SELECT content,name,digest FROM knotrail_session";
