//! Every statement of a repository.
pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS ordered2_segment(
      sequence INTEGER PRIMARY KEY,
      pin BLOB NOT NULL UNIQUE CHECK(length(pin)=32),
      data BLOB NOT NULL) STRICT;
    CREATE TABLE IF NOT EXISTS ordered2_pack(
      pin BLOB PRIMARY KEY CHECK(length(pin)=32)) STRICT;
    CREATE TABLE IF NOT EXISTS ordered2_head(
      branch TEXT PRIMARY KEY,
      tip BLOB NOT NULL CHECK(length(tip)=32)) STRICT;";
pub const NOTE_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS ordered2_note(
      sequence INTEGER PRIMARY KEY,
      kind TEXT NOT NULL,
      pin BLOB NOT NULL CHECK(length(pin)=32),
      data BLOB NOT NULL,
      UNIQUE(kind,pin)) STRICT;";
pub const HAS_NOTES: &str =
    "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='ordered2_note'";
pub const ADD_NOTE: &str =
    "INSERT INTO ordered2_note(kind,pin,data) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
pub const NOTES: &str = "SELECT pin,data FROM ordered2_note WHERE kind=?1 ORDER BY sequence";
/// All later reads see the database as the first one does.
pub const ONE_MOMENT: &str = "BEGIN DEFERRED";
pub const FLUSH_DEVICE: &str = "fullfsync";
pub const SEGMENTS: &str = "SELECT pin,data FROM ordered2_segment ORDER BY sequence";
pub const SEGMENT_PINS: &str = "SELECT pin FROM ordered2_segment";
pub const ADD_SEGMENT: &str =
    "INSERT INTO ordered2_segment(pin,data) VALUES(?1,?2) ON CONFLICT DO NOTHING";
pub const HAS_SEGMENT: &str = "SELECT EXISTS(SELECT 1 FROM ordered2_segment WHERE pin=?1)
    OR EXISTS(SELECT 1 FROM ordered2_pack WHERE pin=?1)";
pub const HAS_TIP: &str = "SELECT EXISTS(SELECT 1 FROM ordered2_head WHERE tip=?1)";
pub const DROP_SEGMENT: &str = "DELETE FROM ordered2_segment WHERE pin=?1";
pub const PACKS: &str = "SELECT pin FROM ordered2_pack ORDER BY pin";
pub const ADD_PACK: &str = "INSERT INTO ordered2_pack(pin) VALUES(?1) ON CONFLICT DO NOTHING";
pub const DROP_PACK: &str = "DELETE FROM ordered2_pack WHERE pin=?1";
pub const COPY: &str = "VACUUM INTO ?1";
pub const HEAD: &str = "SELECT tip FROM ordered2_head WHERE branch=?1";
pub const HEADS: &str = "SELECT branch,tip FROM ordered2_head ORDER BY branch";
pub const CREATE_HEAD: &str =
    "INSERT INTO ordered2_head(branch,tip) VALUES(?1,?2) ON CONFLICT DO NOTHING";
pub const MOVE_HEAD: &str = "UPDATE ordered2_head SET tip=?2 WHERE branch=?1 AND tip=?3";
