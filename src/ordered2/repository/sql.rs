//! Every statement of a repository.

/// All of it is made in one transaction. The number that tells it from the
/// databases of other programs is set there too.
pub const SCHEMA: &str = "CREATE TABLE knotrail_meta(
      format INTEGER NOT NULL,
      lineage BLOB NOT NULL CHECK(length(lineage)=32),
      copy BLOB NOT NULL CHECK(length(copy)=32),
      state INTEGER NOT NULL) STRICT;
    CREATE TABLE knotrail_feature(
      name TEXT PRIMARY KEY,
      version INTEGER NOT NULL,
      need TEXT NOT NULL) STRICT;
    CREATE TABLE knotrail_head(
      branch TEXT PRIMARY KEY,
      tip BLOB NOT NULL CHECK(length(tip)=32),
      commits INTEGER NOT NULL) STRICT;
    CREATE TABLE knotrail_pack(
      pin BLOB PRIMARY KEY CHECK(length(pin)=32),
      length INTEGER NOT NULL,
      objects INTEGER NOT NULL) STRICT;
    CREATE TABLE knotrail_segment(
      sequence INTEGER PRIMARY KEY,
      level INTEGER NOT NULL,
      pin BLOB NOT NULL CHECK(length(pin)=32),
      length INTEGER NOT NULL,
      objects INTEGER NOT NULL,
      part INTEGER NOT NULL) STRICT;
    CREATE TABLE knotrail_part(
      part INTEGER PRIMARY KEY,
      data BLOB NOT NULL) STRICT;
    CREATE TABLE knotrail_note(
      sequence INTEGER PRIMARY KEY,
      kind TEXT NOT NULL,
      pin BLOB NOT NULL CHECK(length(pin)=32),
      data BLOB NOT NULL,
      UNIQUE(kind,pin)) STRICT;";
pub const APPLICATION: &str = "application_id";
/// SQLite takes these from the random source of the operating system.
pub const RANDOM: &str = "SELECT randomblob(32)";
pub const BEGIN_META: &str =
    "INSERT INTO knotrail_meta(format,lineage,copy,state) VALUES(?1,?2,?3,?4)";
pub const FORMAT: &str = "SELECT format FROM knotrail_meta";
pub const META: &str = "SELECT lineage,copy,state FROM knotrail_meta";
pub const NEW_COPY: &str = "UPDATE knotrail_meta SET copy=?1, state=?2";
pub const SET_STATE: &str = "UPDATE knotrail_meta SET state=?1";
pub const FEATURES: &str = "SELECT name,version,need FROM knotrail_feature ORDER BY name";

/// All later reads see the database as the first one does.
pub const ONE_MOMENT: &str = "BEGIN DEFERRED";
/// How many KiB of pages a connection may keep, as SQLite wants it: below zero. It
/// takes only what is touched. The numbers are in `docs/ordered2.md`.
pub const CACHE: (&str, i64) = ("cache_size", -32 * 1024);
pub const FLUSH_DEVICE: &str = "fullfsync";
pub const FLUSH_CHECKPOINT: &str = "checkpoint_fullfsync";
pub const ONLY_READ: &str = "query_only";
/// Another number says that another connection has written.
pub const VERSION: &str = "PRAGMA data_version";
/// For a file that nobody has seen yet and that is flushed as a whole.
pub const NO_JOURNAL: &str = "PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF;";
pub const COPY: &str = "VACUUM INTO ?1";

pub const ADD_NOTE: &str =
    "INSERT INTO knotrail_note(kind,pin,data) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
pub const NOTES: &str = "SELECT pin,data FROM knotrail_note WHERE kind=?1 ORDER BY sequence";

/// Newest first, since what is asked for is most often new.
pub const SEGMENTS: &str =
    "SELECT sequence,level,pin,length,objects,part FROM knotrail_segment ORDER BY sequence DESC";
pub const ADD_SEGMENT: &str =
    "INSERT INTO knotrail_segment(level,pin,length,objects,part) VALUES(?1,?2,?3,?4,?5)";
pub const HAS_SEGMENT: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_segment WHERE pin=?1)
    OR EXISTS(SELECT 1 FROM knotrail_pack WHERE pin=?1)";
pub const RAISE_SEGMENT: &str = "UPDATE knotrail_segment SET level=?2 WHERE sequence=?1";
pub const DROP_SEGMENT: &str = "DELETE FROM knotrail_segment WHERE sequence=?1";
pub const NEXT_PART: &str = "SELECT coalesce(max(part),0)+1 FROM knotrail_part";
pub const PART: &str = "SELECT data FROM knotrail_part WHERE part=?1";
pub const ADD_PART: &str = "INSERT INTO knotrail_part(part,data) VALUES(?1,?2)";
pub const DROP_PARTS: &str = "DELETE FROM knotrail_part WHERE part>=?1 AND part<?2";

pub const PACKS: &str = "SELECT pin,length,objects FROM knotrail_pack ORDER BY pin";
pub const ADD_PACK: &str =
    "INSERT INTO knotrail_pack(pin,length,objects) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
pub const DROP_PACK: &str = "DELETE FROM knotrail_pack WHERE pin=?1";

pub const HEAD: &str = "SELECT tip,commits FROM knotrail_head WHERE branch=?1";
pub const HEADS: &str = "SELECT branch,tip,commits FROM knotrail_head ORDER BY branch";
pub const CREATE_HEAD: &str =
    "INSERT INTO knotrail_head(branch,tip,commits) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
/// With one parent the tip reaches one commit more than before.
pub const MOVE_HEAD: &str = "UPDATE knotrail_head SET tip=?2,commits=commits+1
    WHERE branch=?1 AND tip=?3";
#[cfg(feature = "compute")]
pub const SET_HEAD: &str = "UPDATE knotrail_head SET tip=?2,commits=?3 WHERE branch=?1";
#[cfg(feature = "compute")]
pub const ADD_FEATURE: &str =
    "INSERT INTO knotrail_feature(name,version,need) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
pub const COUNT_HEAD: &str = "UPDATE knotrail_head SET commits=?2 WHERE branch=?1";
