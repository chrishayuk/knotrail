//! Read a SQLite file and leave no trace beside it.
//!
//! A plain read-only connection creates the two files of a write-ahead log if
//! they are not there. The ways around that depend on what is there now, so a
//! connection is good for one reading and is not kept.
use crate::database::{plain, sibling, LOG_FILE, LOG_INDEX};
use rusqlite::{
    ffi::{SQLITE_CANTOPEN, SQLITE_READONLY_ROLLBACK},
    Connection, ErrorCode, OpenFlags,
};
use std::{
    fmt::Write as _,
    fs,
    io::{self, ErrorKind},
    path::Path,
    thread,
    time::{Duration, SystemTime},
};

/// How often to begin again while others write, and after how long.
const TRIES: usize = 20;
const PAUSE: Duration = Duration::from_millis(50);
/// How often to see what a stopped process left before it counts as that. A
/// process that is closing looks the same for a moment. The same goes for a file
/// that is missing: a writer shows its commit a moment after it wrote the log,
/// so whoever begins in between reads what was before.
const SURE: usize = 3;
/// A log that is no longer than its header has nothing in it.
const LOG_HEADER: u64 = 32;
/// Steps in which file systems keep times: two seconds on FAT and one on some
/// others, which shows as a time in whole seconds, and up to ten milliseconds
/// on the rest.
const COARSE: Duration = Duration::from_secs(2);
const FINE: Duration = Duration::from_millis(20);

/// What SQLite takes behind the name of a file.
mod option {
    pub const KEEP_INDEX: &str = "readonly_shm=1";
    pub const UNCHANGING: &str = "immutable=1";
    pub const NO_LOCKS: &str = "nolock=1";
}
const SCHEME: &str = "file:";
/// An empty host, so that a path is never taken for one.
const NO_HOST: &str = "//";
/// Any read that needs the first page.
const TOUCH: &str = "PRAGMA schema_version";
const CHANGING: &str = "it keeps changing while it is read, so try again";

/// How to say what only this module finds out.
pub(crate) trait Refusal: From<rusqlite::Error> {
    /// What repairs a file after a process was stopped.
    const REPAIR: &'static str;
    fn refused(kind: ErrorKind, what: &str, file: &Path) -> Self;
    fn database(&self) -> Option<&rusqlite::Error>;
    /// Whether a file that the database names is not there.
    fn is_missing(&self) -> bool;
}
/// What tells whether a file was written.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    written: SystemTime,
    /// Unlike the time before, nobody can set this one back.
    changed: (i64, i64),
}
impl Stamp {
    fn of(file: &Path) -> io::Result<Option<Self>> {
        match fs::metadata(file) {
            Ok(info) => Ok(Some(Self {
                len: info.len(),
                written: info.modified()?,
                changed: changed(&info),
            })),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// How long to wait until the next write must give another time. Until then
    /// it can fall into the same step of the clock.
    fn is_too_new(&self) -> Option<Duration> {
        let since = self.written.duration_since(SystemTime::UNIX_EPOCH);
        let is_whole = since.is_ok_and(|since| since.subsec_nanos() == 0);
        let step = if is_whole { COARSE } else { FINE };
        // A time to come is that of another clock. One step is all to be done.
        let age = self.written.elapsed().unwrap_or_default();
        step.checked_sub(age).filter(|rest| !rest.is_zero())
    }
}
#[cfg(unix)]
fn changed(info: &fs::Metadata) -> (i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (info.ctime(), info.ctime_nsec())
}
#[cfg(not(unix))]
fn changed(_: &fs::Metadata) -> (i64, i64) {
    (0, 0)
}
/// What changes with every publication.
#[derive(Clone, Copy, PartialEq, Eq)]
struct State {
    main: Option<Stamp>,
    /// None if nothing is in it.
    log: Option<Stamp>,
}
impl State {
    fn of(file: &Path) -> io::Result<Self> {
        let log = Stamp::of(&sibling(file, LOG_FILE))?;
        Ok(Self {
            main: Stamp::of(file)?,
            log: log.filter(|log| log.len > LOG_HEADER),
        })
    }
}
/// How to open a file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Like any reader, under locks.
    Plain,
    /// Under locks too. The index of the log is only read. SQLite builds one in
    /// memory if no process has the file open.
    WithLog,
    /// The file is complete by itself. SQLite takes it as one that nobody
    /// changes, so whoever reads has to look whether that was so.
    Alone,
    /// Only to ask how the file is written. It cannot read one with a log.
    Unlocked,
}
impl Way {
    fn of(file: &Path, state: State) -> Self {
        if state.log.is_some() {
            return Self::WithLog;
        }
        // SQLite removes a journal beside an empty file if it has no locks.
        if state.main.is_none_or(|main| main.len == 0) {
            return Self::Plain;
        }
        // Reading the header without SQLite would end the locks that this
        // process has on the file.
        let read = Self::Unlocked.open(file).and_then(|db| touch(&db));
        match read.as_ref().err().and_then(rusqlite::Error::sqlite_error) {
            Some(e) if e.extended_code == SQLITE_CANTOPEN => Self::Alone,
            _ => Self::Plain,
        }
    }
    fn open(self, file: &Path) -> rusqlite::Result<Connection> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let option = match self {
            Self::Plain => return Connection::open_with_flags(plain(file), flags),
            Self::WithLog => option::KEEP_INDEX,
            Self::Alone => option::UNCHANGING,
            Self::Unlocked => option::NO_LOCKS,
        };
        let name = format!("{}?{option}", uri(file));
        Connection::open_with_flags(name, flags | OpenFlags::SQLITE_OPEN_URI)
    }
}
fn touch(db: &Connection) -> rusqlite::Result<()> {
    db.query_row(TOUCH, [], |_| Ok(()))
}
/// Whether a process was stopped here and left what only a writer can put in
/// order: a journal to undo, or a log without its index.
fn is_stopped(file: &Path, error: &rusqlite::Error) -> bool {
    let code = error.sqlite_error().map(|e| e.extended_code);
    let lacks_index = || {
        let has_log = State::of(file).is_ok_and(|state| state.log.is_some());
        has_log && matches!(sibling(file, LOG_INDEX).try_exists(), Ok(false))
    };
    code == Some(SQLITE_READONLY_ROLLBACK) || code == Some(SQLITE_CANTOPEN) && lacks_index()
}
/// Whether an error can be that of a moment, while another process opens or
/// closes the file.
fn is_passing(error: &rusqlite::Error) -> bool {
    let code = error.sqlite_error_code();
    matches!(code, Some(ErrorCode::ReadOnly | ErrorCode::CannotOpen))
}
/// Read a file, and again if somebody spoiled that.
pub(crate) fn look<T, E: Refusal>(
    file: &Path,
    mut read: impl FnMut(Connection) -> Result<T, E>,
) -> Result<T, E> {
    let unread = |e: io::Error| E::refused(e.kind(), "it cannot be read", file);
    // SQLite looks for the log beside the file that a link leads to.
    let real = fs::canonicalize(file).map_err(unread)?;
    let (mut seen_stopped, mut seen_missing) = (0, 0);
    let mut last = None;
    for _ in 0..TRIES {
        let before = State::of(&real).map_err(unread)?;
        let way = Way::of(&real, before);
        let too_new = before.main.and_then(|main| main.is_too_new());
        if let Some(rest) = too_new.filter(|_| way == Way::Alone) {
            thread::sleep(rest);
            if State::of(&real).map_err(unread)? != before {
                continue;
            }
        }
        let found = way.open(&real).map_err(E::from).and_then(&mut read);
        let is_same = State::of(&real).map_err(unread)? == before;
        last = match found {
            Ok(found) if is_same || way != Way::Alone => return Ok(found),
            Ok(_) => None,
            Err(e) if e.database().is_some_and(|e| is_stopped(&real, e)) => {
                seen_stopped += 1;
                if seen_stopped == SURE {
                    let what = format!("a process was stopped here, and {}", E::REPAIR);
                    return Err(E::refused(ErrorKind::Interrupted, &what, file));
                }
                None
            }
            Err(e) if is_same && e.is_missing() && seen_missing + 1 < SURE => {
                seen_missing += 1;
                Some(e)
            }
            Err(e) if is_same && !e.database().is_some_and(is_passing) => return Err(e),
            Err(e) => is_same.then_some(e),
        };
        thread::sleep(PAUSE);
    }
    Err(last.unwrap_or_else(|| E::refused(ErrorKind::ResourceBusy, CHANGING, file)))
}
/// The name of a file as a URI, with every byte that could mean something else
/// written as a number.
fn uri(file: &Path) -> String {
    let mut uri = String::from(SCHEME);
    if file.is_absolute() {
        uri.push_str(NO_HOST);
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
