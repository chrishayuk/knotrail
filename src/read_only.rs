//! Open a SQLite file that is only read, and leave no trace beside it.
use crate::database::plain;
use rusqlite::{config::DbConfig, Connection, ErrorCode, OpenFlags, Result};
use std::{
    ffi::OsString,
    fmt::Write as _,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// Where the header of a database says how it is written, and what stands there
/// for a write-ahead log.
const WRITTEN_BY: usize = 18;
const LOG: u8 = 2;
/// How often to ask again for an index that is being written, and after how long.
const TRIES: usize = 100;
const PAUSE: Duration = Duration::from_millis(10);

/// A plain read-only connection still creates the two files of a write-ahead
/// log if they are not there, so this looks for them first.
///
/// - **With a log,** the index beside it is only read. SQLite builds one in
///   memory after a process was killed. Without that file it refuses.
/// - **Without one,** the file is complete by itself. SQLite then takes it as one
///   that nobody changes, so what another process writes meanwhile can be missed
///   or spoil a read.
pub(crate) fn open(file: &Path) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if !has_log_mode(file) {
        return Connection::open_with_flags(plain(file), flags);
    }
    // SQLite looks for the log beside the file that a link leads to.
    let real = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let mut log = OsString::from(&real);
    log.push("-wal");
    let has_log = fs::metadata(PathBuf::from(log)).is_ok_and(|log| log.len() > 0);
    let how = match has_log {
        true => "readonly_shm=1",
        false => "immutable=1",
    };
    flags |= OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(format!("{}?{how}", uri(&real)), flags)?;
    // Whoever closes last would otherwise move the log into the database.
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    // Another process may be about to write the index, which SQLite reports as a
    // database that cannot be written. After one read the index stays in place.
    for _ in 0..TRIES {
        let read = db.query_row("PRAGMA schema_version", [], |_| Ok(()));
        if read.err().and_then(|e| e.sqlite_error_code()) != Some(ErrorCode::ReadOnly) {
            break;
        }
        thread::sleep(PAUSE);
    }
    Ok(db)
}
fn has_log_mode(file: &Path) -> bool {
    let mut header = [0; WRITTEN_BY + 1];
    let read = File::open(file).and_then(|mut file| file.read_exact(&mut header));
    read.is_ok() && header[WRITTEN_BY] == LOG
}
/// The name of a file as a URI, with every byte that could mean something else
/// written as a number.
fn uri(file: &Path) -> String {
    let mut uri = String::from("file:");
    if file.is_absolute() {
        // An empty host, so that a path is never taken for one.
        uri.push_str("//");
    }
    for byte in file.as_os_str().as_encoded_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => {
                uri.push(char::from(*byte));
            }
            _ => _ = write!(uri, "%{byte:02X}"),
        }
    }
    uri
}
