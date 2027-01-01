//! Every statement of a repository.

/// All of it is made in one transaction. The number that tells it from the
/// databases of other programs is set there too.
pub const SCHEMA: &str = "CREATE TABLE knotrail_meta(
      format INTEGER NOT NULL,
      lineage BLOB NOT NULL CHECK(length(lineage)=32),
      copy BLOB NOT NULL CHECK(length(copy)=32),
      state INTEGER NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32)) STRICT;
    CREATE TABLE knotrail_sum(
      part TEXT PRIMARY KEY,
      rows INTEGER NOT NULL,
      sum BLOB NOT NULL CHECK(length(sum)=32)) STRICT, WITHOUT ROWID;
    CREATE TABLE knotrail_feature(
      name TEXT PRIMARY KEY,
      version INTEGER NOT NULL,
      need TEXT NOT NULL) STRICT;
    CREATE TABLE knotrail_head(
      branch TEXT PRIMARY KEY,
      tip BLOB NOT NULL CHECK(length(tip)=32),
      commits INTEGER NOT NULL,
      digest BLOB NOT NULL CHECK(length(digest)=32)) STRICT, WITHOUT ROWID;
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
    "INSERT INTO knotrail_meta(format,lineage,copy,state,digest) VALUES(?1,?2,?3,?4,?5)";
pub const FORMAT: &str = "SELECT format FROM knotrail_meta";
pub const META: &str = "SELECT format,lineage,copy,state,digest FROM knotrail_meta";
pub const SET_DIGEST: &str = "UPDATE knotrail_meta SET digest=?1";
pub const SUMS: &str = "SELECT part,rows,sum FROM knotrail_sum ORDER BY part";
#[cfg(feature = "compute")]
pub const OTHER_SUMS: &str =
    "SELECT part,rows,sum FROM knotrail_sum WHERE part<>'sessions' ORDER BY part";
pub const SUM: &str = "SELECT rows,sum FROM knotrail_sum WHERE part=?1";
pub const ADD_SUM: &str = "INSERT INTO knotrail_sum(part,rows,sum) VALUES(?1,?2,?3)";
pub const SET_SUM: &str = "UPDATE knotrail_sum SET rows=?2,sum=?3 WHERE part=?1";
pub const NEW_COPY: &str = "UPDATE knotrail_meta SET copy=?1, state=?2";
pub const SET_STATE: &str = "UPDATE knotrail_meta SET state=?1";
pub const FEATURES: &str = "SELECT name,version,need FROM knotrail_feature ORDER BY name";

pub const HAS_FEATURE: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_feature WHERE name=?1)";

/// All later reads see the database as the first one does.
pub const ONE_MOMENT: &str = "BEGIN DEFERRED";
pub const FLUSH_DEVICE: &str = "fullfsync";
pub const FLUSH_CHECKPOINT: &str = "checkpoint_fullfsync";
pub const ONLY_READ: &str = "query_only";
/// Another number says that another connection has written.
pub const VERSION: &str = "PRAGMA data_version";
/// For a file that nobody has seen yet and that is flushed as a whole.
pub const NO_JOURNAL: &str = "PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF;";
pub const COPY: &str = "VACUUM INTO ?1";

pub const ADD_NOTE: &str =
    "INSERT INTO knotrail_note(sequence,kind,pin,data) VALUES(?1,?2,?3,?4) ON CONFLICT DO NOTHING";
pub const LAST_NOTE: &str = "SELECT coalesce(max(sequence),0) FROM knotrail_note";
/// From the table itself, since the index is another copy of kinds and pins.
pub const NOTES: &str = "SELECT sequence,kind,pin,CASE WHEN kind=?1 THEN data END
    FROM knotrail_note NOT INDEXED ORDER BY sequence";
pub const NOTE_CONTENTS: &str = "SELECT pin,data FROM knotrail_note NOT INDEXED";

/// Newest first, since what is asked for is most often new.
pub const SEGMENTS: &str =
    "SELECT sequence,level,pin,length,objects,part FROM knotrail_segment ORDER BY sequence DESC";
pub const ADD_SEGMENT: &str = "INSERT INTO knotrail_segment(sequence,level,pin,length,objects,part)
    VALUES(?1,?2,?3,?4,?5,?6)";
pub const HAS_SEGMENT: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_segment WHERE pin=?1)
    OR EXISTS(SELECT 1 FROM knotrail_pack WHERE pin=?1)";
pub const RAISE_SEGMENT: &str = "UPDATE knotrail_segment SET level=?3 WHERE sequence=?1 AND pin=?2";
pub const DROP_SEGMENT: &str =
    "DELETE FROM knotrail_segment WHERE sequence=?1 AND pin=?2 AND part=?3";
pub const LAST_PART: &str = "SELECT coalesce(max(part),0) FROM knotrail_part";
pub const PART: &str = "SELECT data FROM knotrail_part WHERE part=?1";
#[cfg(feature = "dense")]
pub const FIRST_BYTES: &str = "SELECT substr(data,1,8) FROM knotrail_part WHERE part=?1";
pub const ADD_PART: &str = "INSERT INTO knotrail_part(part,data) VALUES(?1,?2)";
pub const IS_PART: &str = "SELECT data=?2 FROM knotrail_part WHERE part=?1";
/// One at a time. A range goes on from where it begins, over whatever lies there.
pub const DROP_PART: &str = "DELETE FROM knotrail_part WHERE part=?1";

/// The statements that made a table and its indexes, the table first.
pub const MADE_BY: &str = "SELECT sql FROM sqlite_schema WHERE tbl_name=?1 AND sql IS NOT NULL
     AND name NOT LIKE 'sqlite%' ORDER BY type DESC";

/// Every index that is a tree of its own, and the table that it follows from.
pub const INDEXES: &str =
    "SELECT name,tbl_name FROM sqlite_schema WHERE type='index' AND rootpage>0 ORDER BY name";
/// The tables of results, which can be made again from the logs.
pub const DERIVED: [&str; 3] = ["knotrail_placed", "knotrail_result", "knotrail_derived"];

/// The numbers as the rows lie there.
pub const SEQUENCES: &str = "SELECT sequence FROM knotrail_segment NOT INDEXED";
pub const PART_NUMBERS: &str = "SELECT part FROM knotrail_part NOT INDEXED";

pub const PACKS: &str = "SELECT pin,length,objects FROM knotrail_pack ORDER BY pin";
pub const ADD_PACK: &str =
    "INSERT INTO knotrail_pack(pin,length,objects) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
/// From the table itself, since the index is another copy of the pins.
pub const HAS_PACK: &str = "SELECT EXISTS(SELECT 1 FROM knotrail_pack NOT INDEXED
    WHERE pin=?1 AND length=?2 AND objects=?3)";
pub const DROP_PACK: &str = "DELETE FROM knotrail_pack WHERE pin=?1";

pub const HEAD: &str = "SELECT tip,commits,digest FROM knotrail_head WHERE branch=?1";
pub const HEADS: &str = "SELECT branch,tip,commits,digest FROM knotrail_head ORDER BY branch";
pub const START_HEAD: &str =
    "INSERT INTO knotrail_head(branch,tip,commits,digest) VALUES(?1,?2,?3,?4)";
pub const MOVE_HEAD: &str = "UPDATE knotrail_head SET tip=?2,commits=?3,digest=?4 WHERE branch=?1";
#[cfg(feature = "dense")]
pub const MUST_BE_READ: &str =
    "SELECT EXISTS(SELECT 1 FROM knotrail_feature WHERE name=?1 AND need='read')";
#[cfg(feature = "dense")]
pub const DROP_FEATURE: &str = "DELETE FROM knotrail_feature WHERE name=?1";
#[cfg(any(feature = "compute", feature = "dense"))]
pub const ADD_FEATURE: &str =
    "INSERT INTO knotrail_feature(name,version,need) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
/// From the table itself, since the index is another copy of the names.
pub const SESSIONS: &str =
    "SELECT id,name,format,digest FROM knotrail_session NOT INDEXED ORDER BY id";
#[cfg(feature = "compute")]
pub const ONE_SESSION: &str = "SELECT id,name,format,digest FROM knotrail_session WHERE id=?1";
#[cfg(feature = "compute")]
pub const NAMED_SESSION: &str = "SELECT id,name,format,digest FROM knotrail_session WHERE name=?1";
#[cfg(feature = "compute")]
pub const SCHEMA_VERSION: &str = "PRAGMA schema_version";
#[cfg(feature = "compute")]
pub const PAGE_SIZE: &str = "PRAGMA page_size";
/// Whether no page moves by itself, and changed ones can be written before a commit.
#[cfg(feature = "compute")]
pub const HAS_PLAIN_PAGES: &str = "SELECT (SELECT auto_vacuum FROM pragma_auto_vacuum)=0
    AND (SELECT cache_spill FROM pragma_cache_spill)>0";
/// Reads every page of a table. Whoever stops earlier pays less.
#[cfg(feature = "compute")]
pub const PAGES_OF: &str = "SELECT pageno,pagetype,path FROM dbstat WHERE name=?1";
#[cfg(feature = "compute")]
pub const FREE_PAGES: &str = "PRAGMA freelist_count";
#[cfg(feature = "compute")]
pub const ALL_PAGES: &str = "PRAGMA page_count";
/// Every tree of the file, with its first page.
#[cfg(feature = "compute")]
pub const TREES: &str = "SELECT 'sqlite_schema',1 UNION ALL
    SELECT name,rootpage FROM sqlite_schema WHERE rootpage>0";
