//! What every kind of SQLite file needs when it is opened.
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};
use std::{
    borrow::Cow,
    ffi::OsString,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
#[cfg(feature = "ordered2")]
use std::{
    fs::File,
    io::{self, Seek, SeekFrom, Write},
};

/// How long to wait for others who open or create the same file.
const PATIENCE: Duration = Duration::from_secs(5);
/// The write-ahead log needs one flush per commit instead of several.
#[cfg(feature = "ordered2")]
const LOG: &str = "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;";
/// Where the header of a SQLite file has the versions that writing and reading it
/// take, one byte each, and the version with a log.
/// See <https://www.sqlite.org/fileformat.html#file_format_version_numbers>.
#[cfg(feature = "ordered2")]
const FORMAT_VERSIONS: u64 = 18;
#[cfg(feature = "ordered2")]
const WITH_LOG: u8 = 2;
/// What SQLite puts behind the name of a database for its journal, for its
/// write-ahead log and for the index of that.
#[cfg(feature = "ordered2")]
pub(crate) const JOURNAL: &str = "-journal";
pub(crate) const LOG_FILE: &str = "-wal";
pub(crate) const LOG_INDEX: &str = "-shm";
const IS_EMPTY: &str = "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)";
const HAS_TABLE: &str = "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)";

/// The bundled SQLite reads a name that begins like this as a URI, whatever it is
/// told, and creates another file or none.
const URI: &[u8] = b"file:";

/// The same file under a name that is only ever a path.
pub(crate) fn plain(file: &Path) -> Cow<'_, Path> {
    match file.as_os_str().as_encoded_bytes().starts_with(URI) {
        true => Path::new(".").join(file).into(),
        false => file.into(),
    }
}
/// The file whose name is that of this one with something behind it.
pub(crate) fn sibling(file: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(file);
    name.push(suffix);
    name.into()
}
pub(crate) fn connect(file: &Path, more: OpenFlags) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX | more;
    Connection::open_with_flags(plain(file), flags)
}
/// Whether nothing was ever written to it. Ask in a transaction before writing.
pub(crate) fn is_empty(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(IS_EMPTY, [], |r| r.get(0))
}
pub(crate) fn has_table(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.query_row(HAS_TABLE, [name], |r| r.get(0))
}
/// Give an empty file its tables, and leave any other as it is.
pub(crate) fn create(db: &mut Connection, schema: &str) -> rusqlite::Result<()> {
    if !patiently(|| is_empty(db))? {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Somebody else may have done it meanwhile.
    if is_empty(&tx)? {
        tx.execute_batch(schema)?;
    }
    tx.commit()
}
/// Do this, again and again while others are in the way. Some steps need the
/// file for a moment without anybody else, and SQLite does not wait for that.
pub(crate) fn patiently<T>(mut step: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let start = Instant::now();
    loop {
        match step() {
            Err(e) if is_busy(&e) && start.elapsed() < PATIENCE => {
                thread::sleep(Duration::from_millis(1));
            }
            done => return done,
        }
    }
}
fn is_busy(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}
#[cfg(feature = "ordered2")]
pub(crate) fn log_ahead(db: &Connection) -> rusqlite::Result<()> {
    patiently(|| db.execute_batch(LOG))
}
/// Say in the header of a closed database that it has a write-ahead log, as
/// `PRAGMA journal_mode=WAL` does. Opening it for writing would do that later,
/// under its name, and a process that is stopped then leaves a journal to undo.
#[cfg(feature = "ordered2")]
pub(crate) fn use_log(file: &mut File) -> io::Result<()> {
    file.seek(SeekFrom::Start(FORMAT_VERSIONS))?;
    file.write_all(&[WITH_LOG; 2])
}
