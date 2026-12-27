//! What every kind of SQLite file needs when it is opened.
use rusqlite::{Connection, ErrorCode};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// How long to wait for others who open the same file.
const PATIENCE: Duration = Duration::from_secs(5);
/// The bundled SQLite reads a name that begins like this as a URI.
#[cfg(feature = "ordered2")]
const URI: &[u8] = b"file:";

/// The only name that asks for a database in memory.
pub(crate) const IN_MEMORY: &str = ":memory:";

#[cfg(feature = "ordered2")]
pub(crate) fn is_uri(file: &Path) -> bool {
    file.as_os_str().as_encoded_bytes().starts_with(URI)
}
/// Create or open a file. A URI or an empty path can also give a database that
/// is gone when it is closed. Whoever gave a path expects a file, so that is
/// refused.
pub(crate) fn connect(file: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(file)?;
    match db.path() {
        None | Some("") if file != Path::new(IN_MEMORY) => {
            Err(rusqlite::Error::InvalidPath(file.to_path_buf()))
        }
        _ => Ok(db),
    }
}
/// Do this again while others are in the way. SQLite needs the file for a moment
/// without anybody else to turn on or open the log, and does not wait for that.
pub(crate) fn patiently<T>(mut step: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let start = Instant::now();
    loop {
        match step() {
            Err(e)
                if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && start.elapsed() < PATIENCE =>
            {
                thread::sleep(Duration::from_millis(1));
            }
            done => return done,
        }
    }
}
